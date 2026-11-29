use crate::lookup::Found;
use crate::parse::{Info, Kind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FileOverride {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ep_title: Option<String>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub series: BTreeMap<String, Meta>,
    pub files: BTreeMap<String, FileOverride>,
}

pub fn path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("vlc-rpc").join("overrides.json")
}

pub fn load() -> Data {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(data: &Data) {
    let p = path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(s) = serde_json::to_string_pretty(data) {
        let _ = std::fs::write(p, s);
    }
}

pub fn mtime() -> Option<SystemTime> {
    std::fs::metadata(path()).and_then(|m| m.modified()).ok()
}

pub fn apply(info: &Info, found: Option<Found>, ep: Option<String>, url: &str, data: &Data) -> (Info, Option<Found>, Option<String>) {
    let series = data.series.get(&info.title.to_lowercase()).cloned().unwrap_or_default();
    let file = data.files.get(url).cloned().unwrap_or_default();
    let mut info = info.clone();
    let mut ep = ep;

    if file.season.is_some() || file.episode.is_some() {
        info.kind = Kind::Show;
        if file.season.is_some() {
            info.season = file.season;
        }
        if file.episode.is_some() {
            info.episode = file.episode;
        }
        ep = None;
    }
    if let Some(t) = file.ep_title.filter(|t| !t.is_empty()) {
        ep = Some(t);
    }

    let name = file.name.or(series.name).filter(|s| !s.is_empty());
    let cover = file.cover.or(series.cover).filter(|s| !s.is_empty());
    let mut found = found;
    if name.is_some() || cover.is_some() {
        let mut f = found.unwrap_or_default();
        if let Some(n) = name {
            f.name = n;
        }
        if let Some(c) = cover {
            f.poster = Some(c);
        }
        found = Some(f);
    }
    (info, found, ep)
}
