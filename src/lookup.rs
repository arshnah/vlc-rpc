use crate::parse::{Info, Kind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Default, Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Found {
    pub name: String,
    pub poster: Option<String>,
    pub link: Option<String>,
    pub id: Option<String>,
    pub source: String,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(8)).user_agent("vlc-rpc").build()
}

fn get_json(url: &str) -> Option<Value> {
    agent().get(url).call().ok()?.into_json().ok()
}

pub fn cache_path() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from(".")).join("vlc-rpc").join("lookups-v2.json")
}

pub fn load_cache() -> HashMap<String, Found> {
    std::fs::read_to_string(cache_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_cache(cache: &HashMap<String, Found>) {
    let p = cache_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(s) = serde_json::to_string(cache) {
        let _ = std::fs::write(p, s);
    }
}

pub fn key(info: &Info) -> String {
    format!("{:?}|{}|{}|{:?}", info.kind, info.anime, info.title.to_lowercase(), info.year)
}

const ANILIST_QUERY: &str = "query ($search: String) { Media(search: $search, type: ANIME, sort: SEARCH_MATCH) { title { english romaji } coverImage { extraLarge large } siteUrl } }";

fn anilist(title: &str) -> Option<Found> {
    let body = json!({"query": ANILIST_QUERY, "variables": {"search": title}});
    let v: Value = agent().post("https://graphql.anilist.co").send_json(body).ok()?.into_json().ok()?;
    let m = &v["data"]["Media"];
    if m.is_null() {
        return None;
    }
    let name = m["title"]["english"].as_str().or(m["title"]["romaji"].as_str())?.to_string();
    let poster = m["coverImage"]["extraLarge"].as_str().or(m["coverImage"]["large"].as_str()).map(String::from);
    Some(Found { name, poster, link: m["siteUrl"].as_str().map(String::from), id: None, source: "AniList".into() })
}

fn cinemeta(kind: &str, title: &str, year: Option<u32>) -> Option<Found> {
    let url = format!("https://v3-cinemeta.strem.io/catalog/{kind}/top/search={}.json", urlencoding::encode(title));
    let v = get_json(&url)?;
    let metas = v["metas"].as_array()?;
    let pick = year
        .and_then(|y| metas.iter().find(|m| m["releaseInfo"].as_str().map(|r| r.contains(&y.to_string())).unwrap_or(false)))
        .or_else(|| metas.first())?;
    let id = pick["imdb_id"].as_str().map(String::from);
    Some(Found {
        name: pick["name"].as_str()?.to_string(),
        poster: pick["poster"].as_str().map(|p| p.replace("/poster/small/", "/poster/large/")),
        link: id.as_ref().map(|i| format!("https://www.imdb.com/title/{i}/")),
        id,
        source: "IMDb".into(),
    })
}

pub fn lookup(info: &Info, cache: &mut HashMap<String, Found>) -> Option<Found> {
    let k = key(info);
    if let Some(f) = cache.get(&k) {
        return Some(f.clone());
    }
    let found = if info.anime {
        anilist(&info.title).or_else(|| cinemeta("series", &info.title, None))
    } else if info.kind == Kind::Show {
        cinemeta("series", &info.title, None).or_else(|| anilist(&info.title))
    } else {
        cinemeta("movie", &info.title, info.year).or_else(|| cinemeta("series", &info.title, None))
    }?;
    cache.insert(k, found.clone());
    save_cache(cache);
    Some(found)
}

pub fn episode_title(id: &str, season: u32, episode: u32) -> Option<String> {
    let v = get_json(&format!("https://v3-cinemeta.strem.io/meta/series/{id}.json"))?;
    v["meta"]["videos"].as_array()?.iter().find_map(|x| {
        let s = x["season"].as_u64()?;
        let e = x["episode"].as_u64().or(x["number"].as_u64())?;
        if s == season as u64 && e == episode as u64 {
            x["name"].as_str().or(x["title"].as_str()).map(String::from)
        } else {
            None
        }
    })
}
