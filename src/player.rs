#[derive(Clone, Debug)]
pub struct Player {
    pub status: String,
    pub position: f64,
    pub length: f64,
    pub url: String,
    pub title: String,
}

#[cfg(not(windows))]
pub use mpris::read;
#[cfg(windows)]
pub use web::read;

#[cfg(not(windows))]
mod mpris {
    use super::Player;
    use std::process::Command;

    const FORMAT: &str = "{{status}}\t{{position}}\t{{mpris:length}}\t{{xesam:url}}\t{{xesam:title}}";

    pub fn read() -> Option<Player> {
        let out = Command::new("playerctl")
            .args(["-p", "vlc", "metadata", "--format", FORMAT])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout).trim_end_matches('\n').to_string();
        if text.is_empty() {
            return None;
        }
        let mut parts = text.split('\t');
        let status = parts.next()?.to_string();
        let position = parts.next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0) / 1_000_000.0;
        let length = parts.next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0) / 1_000_000.0;
        let url = parts.next().unwrap_or("").to_string();
        let title = parts.next().unwrap_or("").to_string();
        if url.is_empty() {
            return None;
        }
        Some(Player { status, position, length, url, title })
    }
}

/// Windows has no MPRIS, so this reads VLC's web interface (Lua HTTP).
/// Port and password come from VLC_RPC_HTTP_PORT / VLC_RPC_HTTP_PASSWORD,
/// falling back to what is saved in VLC's own vlcrc.
#[cfg(windows)]
mod web {
    use super::Player;
    use base64::Engine;
    use serde_json::Value;
    use std::sync::{LazyLock, Mutex};
    use std::time::{Duration, SystemTime};

    #[derive(Default)]
    struct State {
        loaded: bool,
        rc_mtime: Option<SystemTime>,
        port: u16,
        auth: String,
        // (playlist id, file name, uri) of the last item, so the playlist is only fetched on change
        item: Option<(i64, String, String)>,
        last_error: String,
    }

    static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);
    static AGENT: LazyLock<ureq::Agent> =
        LazyLock::new(|| ureq::AgentBuilder::new().timeout(Duration::from_secs(2)).build());

    fn setting(text: &str, key: &str) -> Option<String> {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    fn load_conf(st: &mut State) {
        let path = dirs::config_dir().unwrap_or_default().join("vlc").join("vlcrc");
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if st.loaded && mtime == st.rc_mtime {
            return;
        }
        let text = std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        st.port = env("VLC_RPC_HTTP_PORT")
            .or_else(|| setting(&text, "http-port"))
            .and_then(|p| p.parse().ok())
            .unwrap_or(8080);
        let password = env("VLC_RPC_HTTP_PASSWORD").or_else(|| setting(&text, "http-password")).unwrap_or_default();
        st.auth = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!(":{password}")));
        st.rc_mtime = mtime;
        st.loaded = true;
    }

    /// Err(None) is the normal "VLC is not running" case and stays quiet.
    fn get(st: &State, path: &str) -> Result<Value, Option<String>> {
        let url = format!("http://127.0.0.1:{}{path}", st.port);
        match AGENT.get(&url).set("Authorization", &st.auth).call() {
            Ok(r) => r.into_json().map_err(|e| Some(e.to_string())),
            Err(ureq::Error::Status(401, _)) => {
                Err(Some("web interface password is wrong, set it in VLC or VLC_RPC_HTTP_PASSWORD".into()))
            }
            Err(ureq::Error::Status(403, _)) => Err(Some("web interface has no password set in VLC".into())),
            Err(ureq::Error::Status(code, _)) => Err(Some(format!("web interface answered {code}"))),
            Err(_) => Err(None),
        }
    }

    fn find_uri(node: &Value, id: &str) -> Option<String> {
        if node["type"] == "leaf" && node["id"] == id {
            return node["uri"].as_str().map(String::from);
        }
        node["children"].as_array()?.iter().find_map(|c| find_uri(c, id))
    }

    pub fn read() -> Option<Player> {
        let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let st = &mut *guard;
        load_conf(st);

        let status = match get(st, "/requests/status.json") {
            Ok(v) => {
                st.last_error.clear();
                v
            }
            Err(e) => {
                if let Some(msg) = e.filter(|m| *m != st.last_error) {
                    eprintln!("vlc: {msg}");
                    st.last_error = msg;
                }
                return None;
            }
        };

        let plid = status["currentplid"].as_i64().unwrap_or(-1);
        if plid < 0 {
            return None;
        }
        let meta = &status["information"]["category"]["meta"];
        let filename = meta["filename"].as_str().unwrap_or("").to_string();
        let title = meta["title"].as_str().unwrap_or(&filename).to_string();
        let state = match status["state"].as_str()? {
            "playing" => "Playing",
            "paused" => "Paused",
            _ => "Stopped",
        };
        let length = status["length"].as_f64().unwrap_or(0.0);
        let position = match status["position"].as_f64() {
            Some(p) if length > 0.0 => p * length,
            _ => status["time"].as_f64().unwrap_or(0.0),
        };

        let cached = st.item.as_ref().filter(|(id, name, _)| *id == plid && *name == filename).map(|i| i.2.clone());
        let url = match cached {
            Some(u) => u,
            None => match get(st, "/requests/playlist.json").ok().and_then(|v| find_uri(&v, &plid.to_string())) {
                Some(u) => {
                    st.item = Some((plid, filename.clone(), u.clone()));
                    u
                }
                None => filename,
            },
        };
        if url.is_empty() {
            return None;
        }
        Some(Player { status: state.to_string(), position, length, url, title })
    }
}
