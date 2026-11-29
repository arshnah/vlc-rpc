use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Movie,
    Show,
}

#[derive(Clone, Debug)]
pub struct Info {
    pub kind: Kind,
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub year: Option<u32>,
    pub anime: bool,
}

static NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(2160p|1080p|720p|480p|4k|uhd|bluray|blu-ray|bdrip|brrip|webrip|web-dl|webdl|web|hdtv|dvdrip|x264|x265|h264|h265|hevc|avc|10bit|8bit|aac|ac3|dts|ddp?5?\.?1?|atmos|flac|opus|hdr|hdr10|dv|remux|repack|proper|extended|unrated|dual[ -]audio|multi|subbed|dubbed|joy|yify|yts|rarbg|ettv|psa|amzn|nf|hmax|dsnp|hulu)\b.*$",
    )
    .unwrap()
});
static BRACKETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]*\]").unwrap());
static SEPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[._]+").unwrap());
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
static EPISODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[Ss](\d{1,2})[ ._-]*[Ee](\d{1,3})").unwrap());
static EPISODE_ALT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(\d{1,2})x(\d{2,3})\b").unwrap());
static ANIME_EP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s-\s(\d{1,4})(?:v\d)?(?:\s|$|\[|\()").unwrap());
static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\(\[.\s](19\d{2}|20\d{2})[\)\].\s]?").unwrap());
static SEASON_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)season.*").unwrap());

fn clean(text: &str) -> String {
    let t = BRACKETS.replace_all(text, " ");
    let t = NOISE.replace(&t, "");
    let t = SEPS.replace_all(&t, " ");
    let t = SPACES.replace_all(&t, " ");
    t.trim_matches(|c: char| c == ' ' || c == '-').to_string()
}

pub fn decode_path(url: &str) -> String {
    let raw = url.strip_prefix("file://").unwrap_or(url);
    urlencoding::decode(raw).map(|c| c.into_owned()).unwrap_or_else(|_| raw.to_string())
}

pub fn file_name(url: &str) -> String {
    Path::new(&decode_path(url))
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn parse(url: &str, title_tag: &str) -> Info {
    let path = decode_path(url);
    let p = Path::new(&path);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let parent = p
        .parent()
        .and_then(|d| d.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut info = Info { kind: Kind::Movie, title: String::new(), season: None, episode: None, year: None, anime: false };

    let caps = EPISODE.captures(&stem).or_else(|| EPISODE_ALT.captures(&stem));
    if let Some(c) = caps {
        info.kind = Kind::Show;
        info.season = c[1].parse().ok();
        info.episode = c[2].parse().ok();
        let head = &stem[..c.get(0).unwrap().start()];
        let t = clean(head);
        info.title = if t.is_empty() { clean(&SEASON_WORD.replace(&parent, "")) } else { t };
    } else if stem.starts_with('[') || ANIME_EP.is_match(&stem) {
        info.kind = Kind::Show;
        info.anime = true;
        if let Some(c) = ANIME_EP.captures(&stem) {
            info.episode = c[1].parse().ok();
            info.title = clean(&stem[..c.get(0).unwrap().start()]);
        } else {
            info.title = clean(&stem);
        }
    } else if let Some(c) = YEAR.captures(&stem) {
        info.year = c[1].parse().ok();
        info.title = clean(&stem[..c.get(0).unwrap().start()]);
    } else {
        info.title = clean(&stem);
    }

    if info.title.is_empty() && !title_tag.is_empty() {
        info.title = clean(title_tag);
    }
    if info.title.is_empty() {
        let t = clean(&stem);
        info.title = if t.is_empty() { stem } else { t };
    }
    if info.kind == Kind::Show && !info.anime && info.season.is_none() {
        info.season = Some(1);
    }
    info
}
