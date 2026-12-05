use crate::cover;
use crate::ipc::Ipc;
use crate::listsite;
use crate::lookup::{self, Found};
use crate::overrides;
use crate::parse::{self, Info, Kind};
use crate::player::{self, Player};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const POLL: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(120);
const PAUSE_CLEAR: Duration = Duration::from_secs(15 * 60);
const FALLBACK_IMAGE: &str = "https://upload.wikimedia.org/wikipedia/commons/thumb/e/e6/VLC_Icon.svg/512px-VLC_Icon.svg.png";

struct Current {
    url: String,
    found: Option<Found>,
    ep: Option<String>,
    retry_at: Instant,
}

struct Sent {
    sig: String,
    playing: bool,
    start: i64,
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n - 1).collect();
        t.push('…');
        t
    }
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The name shown on the card: the looked-up (or overridden) name, else the name parsed from the file.
fn shown_name(info: &Info, found: &Option<Found>) -> String {
    found.as_ref().map(|f| f.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| info.title.clone())
}

fn build(player: &Player, info: &Info, found: &Option<Found>, ep: &Option<String>, list_page: &Option<String>) -> Value {
    let shown = shown_name(info, found);

    let mut state = if info.kind == Kind::Show {
        let tag = match (info.season, info.episode) {
            (Some(s), Some(e)) => format!("S{s:02}E{e:02}"),
            (None, Some(e)) => format!("Episode {e}"),
            _ => String::new(),
        };
        let joined = [tag, ep.clone().unwrap_or_default()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        if joined.is_empty() { "Watching".to_string() } else { joined }
    } else {
        info.year.map(|y| y.to_string()).unwrap_or_else(|| "Movie".to_string())
    };
    if player.status != "Playing" {
        state = format!("Paused · {state}");
    }

    let poster = found.as_ref().and_then(|f| f.poster.clone()).unwrap_or_else(|| FALLBACK_IMAGE.to_string());
    let mut activity = json!({
        "type": 3,
        // Discord shows this in place of the application's own name ("Watching <name>")
        "name": clip(&shown, 128),
        "status_display_type": 2,
        "details": clip(&shown, 128),
        "state": clip(&state, 128),
        "assets": {"large_image": poster, "large_text": clip(&shown, 128)},
    });
    // Clicking the name opens the title on the list wall; titles that are not on it fall back to IMDb or AniList.
    let fallback = found.as_ref().and_then(|f| f.link.clone());
    if let Some(link) = list_page.clone().or(fallback) {
        activity["details_url"] = json!(link);
    }
    activity["buttons"] = json!([
        {"label": "List", "url": list_page.clone().unwrap_or_else(listsite::wall_url)},
        {"label": "Portfolio", "url": "https://arshnah.in"},
    ]);
    activity
}

fn clear(ipc: &mut Option<Ipc>) {
    if let Some(c) = ipc.as_mut() {
        if c.set_activity(None).is_err() {
            *ipc = None;
        }
    }
}

pub fn run() {
    let client_id = std::env::var("VLC_RPC_CLIENT_ID").unwrap_or_else(|_| "1539979776322965555".to_string());
    let mut cache = lookup::load_cache();
    let mut uploader = cover::Uploader::new();
    let mut list_pages = listsite::ListPages::new();
    let mut cover_error: Option<String> = None;
    let mut ov = overrides::load();
    let mut ov_mtime = overrides::mtime();
    let mut ipc: Option<Ipc> = None;
    let mut current: Option<Current> = None;
    let mut sent: Option<Sent> = None;
    let mut paused_since: Option<Instant> = None;
    let mut ep_cache: HashMap<(String, u32, u32), Option<String>> = HashMap::new();
    let mut first = true;

    loop {
        if !first {
            std::thread::sleep(POLL);
        }
        first = false;

        let Some(player) = player::read().filter(|p| p.status != "Stopped") else {
            if sent.is_some() {
                clear(&mut ipc);
                sent = None;
            }
            current = None;
            paused_since = None;
            continue;
        };

        if overrides::mtime() != ov_mtime {
            ov_mtime = overrides::mtime();
            ov = overrides::load();
            sent = None;
        }

        let info = parse::parse(&player.url, &player.title);
        let need = match &current {
            Some(c) => c.url != player.url || (c.found.is_none() && Instant::now() >= c.retry_at),
            None => true,
        };
        if need {
            let found = lookup::lookup(&info, &mut cache);
            let mut ep = None;
            if info.kind == Kind::Show {
                if let (Some(f), Some(s), Some(e)) = (&found, info.season, info.episode) {
                    if let Some(id) = &f.id {
                        let k = (id.clone(), s, e);
                        ep = ep_cache.entry(k).or_insert_with(|| lookup::episode_title(id, s, e)).clone();
                    }
                }
            }
            current = Some(Current { url: player.url.clone(), found, ep, retry_at: Instant::now() + RETRY });
            sent = None;
        }
        let cur = current.as_ref().unwrap();

        let playing = player.status == "Playing";
        if playing {
            paused_since = None;
        } else {
            paused_since.get_or_insert_with(Instant::now);
        }
        if paused_since.map(|t| t.elapsed() > PAUSE_CLEAR).unwrap_or(false) {
            if sent.is_some() {
                clear(&mut ipc);
                sent = None;
            }
            continue;
        }

        let (vinfo, mut vfound, vep) = overrides::apply(&info, cur.found.clone(), cur.ep.clone(), &player.url, &ov);
        // A cover that is a file on this computer is uploaded once and replaced by its web link,
        // because Discord can only load images from the web. If that fails, show the looked-up poster.
        if let Some(f) = vfound.as_mut() {
            if let Some(local) = f.poster.clone().filter(|p| cover::is_local(p)) {
                match uploader.resolve(&local) {
                    Ok(url) => {
                        f.poster = Some(url);
                        cover_error = None;
                    }
                    Err(e) => {
                        if cover_error.as_deref() != Some(e.as_str()) {
                            eprintln!("cover: {e}");
                            cover_error = Some(e);
                        }
                        f.poster = cur.found.as_ref().and_then(|c| c.poster.clone());
                    }
                }
            }
        }
        let list_page = list_pages.page(&vinfo, &vfound, &shown_name(&vinfo, &vfound));
        let mut activity = build(&player, &vinfo, &vfound, &vep, &list_page);
        let sig = activity.to_string();
        let start = now_secs() - player.position as i64;

        let changed = match &sent {
            None => true,
            Some(s) => s.sig != sig || s.playing != playing || (playing && (s.start - start).abs() > 3),
        };
        if !changed {
            continue;
        }

        if playing {
            let mut ts = json!({"start": start});
            if player.length > 0.0 {
                ts["end"] = json!(start + player.length as i64);
            }
            activity["timestamps"] = ts;
        }

        if ipc.is_none() {
            match Ipc::connect(&client_id) {
                Ok(c) => ipc = Some(c),
                Err(e) => {
                    eprintln!("discord: {e}");
                    continue;
                }
            }
        }
        match ipc.as_mut().unwrap().set_activity(Some(activity)) {
            Ok(()) => {
                println!("{}: {}", player.status, sig);
                sent = Some(Sent { sig, playing, start });
            }
            Err(e) => {
                eprintln!("discord: {e}");
                ipc = None;
                sent = None;
            }
        }
    }
}
