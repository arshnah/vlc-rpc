use std::process::Command;

const FORMAT: &str = "{{status}}\t{{position}}\t{{mpris:length}}\t{{xesam:url}}\t{{xesam:title}}";

#[derive(Clone, Debug)]
pub struct Player {
    pub status: String,
    pub position: f64,
    pub length: f64,
    pub url: String,
    pub title: String,
}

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
