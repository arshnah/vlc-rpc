//! Links to list.arshnah.in.
//!
//! The Discord card links to the page of what is playing: the title's page on the list wall
//! (`/arsh/film/12-angry-men-0qvz3a8aj7y`), or the wall itself when the title is not on it. The
//! address is worked out the same way the list site works it out (a slug of the title plus an id
//! hashed from the title), then checked with a request, because a page only exists once the title
//! has been put on the wall.

use crate::lookup::Found;
use crate::parse::{Info, Kind};
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

pub const SITE: &str = "https://list.arshnah.in";
/// A title that was not on the wall is looked at again after this long, in case it was added.
const RECHECK: Duration = Duration::from_secs(10 * 60);

static NON_ASCII_FREE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]+").unwrap());
static NON_ALNUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^a-z0-9]+").unwrap());

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ListKind {
    Film,
    Tv,
}

impl ListKind {
    fn key(self) -> &'static str {
        match self {
            ListKind::Film => "film",
            ListKind::Tv => "tv",
        }
    }
    /// The word the site uses for this kind in an address.
    fn word(self) -> &'static str {
        match self {
            ListKind::Film => "film",
            ListKind::Tv => "show",
        }
    }
}

fn strip_marks(s: &str) -> String {
    s.nfkd().filter(|c| !is_combining_mark(*c)).collect()
}

/// The site's `norm`: lower case, punctuation and accents gone, single spaces.
fn norm(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    if s.chars().all(|c| (' '..='~').contains(&c)) {
        let lower = s.to_lowercase();
        let t = NON_ALNUM.replace_all(&lower, " ");
        return t.trim().to_string();
    }
    let lower = strip_marks(s).to_lowercase();
    NON_ASCII_FREE.replace_all(&lower, " ").trim().to_string()
}

/// The site's `keyOf` for films and shows.
fn key_of(kind: ListKind, title: &str) -> String {
    let t = norm(title);
    let t = if t.is_empty() { title.trim().to_lowercase() } else { t };
    format!("{}:{}", kind.key(), t)
}

/// The site's `titleId`: a short, steady id worked out from the key.
pub fn title_id(key: &str) -> String {
    let (mut a, mut b): (u32, u32) = (0xdead_beef, 0x41c6_ce57);
    for ch in key.chars() {
        let c = ch as u32;
        a = (a ^ c).wrapping_mul(2_654_435_761);
        b = (b ^ c).wrapping_mul(1_597_334_677);
    }
    a = (a ^ (a >> 16)).wrapping_mul(2_246_822_507) ^ (b ^ (b >> 13)).wrapping_mul(3_266_489_909);
    b = (b ^ (b >> 16)).wrapping_mul(2_246_822_507) ^ (a ^ (a >> 13)).wrapping_mul(3_266_489_909);
    let mut n: u64 = (((b & 0x1F_FFFF) as u64) << 32) | a as u64;
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    while n > 0 {
        out.push(digits[(n % 36) as usize]);
        n /= 36;
    }
    while out.len() < 11 {
        out.push(b'0');
    }
    out.reverse();
    String::from_utf8(out).unwrap()
}

fn slug(title: &str) -> String {
    let lower = strip_marks(title).to_lowercase();
    let t = NON_ALNUM.replace_all(&lower, "-");
    let t = t.trim_matches('-');
    t.chars().take(60).collect::<String>().trim_end_matches('-').to_string()
}

/// The path of a title page, for example `/film/12-angry-men-0qvz3a8aj7y`.
pub fn title_path(kind: ListKind, title: &str) -> String {
    let s = slug(title);
    let id = title_id(&key_of(kind, title));
    let tail = if s.is_empty() { id } else { format!("{s}-{id}") };
    format!("/{}/{}", kind.word(), tail)
}

fn handle() -> String {
    std::env::var("VLC_RPC_LIST_HANDLE").ok().filter(|h| !h.trim().is_empty()).unwrap_or_else(|| "arsh".to_string())
}

/// The wall's own address.
pub fn wall_url() -> String {
    format!("{SITE}/{}", handle())
}

fn exists(url: &str) -> bool {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(6))
        .user_agent("vlc-rpc")
        .build()
        .get(url)
        .call()
        .is_ok()
}

/// Finds the right list page for what is playing and remembers the answer.
pub struct ListPages {
    cache: HashMap<String, (Option<String>, Instant)>,
    check: Box<dyn Fn(&str) -> bool>,
}

impl ListPages {
    pub fn new() -> ListPages {
        ListPages { cache: HashMap::new(), check: Box::new(exists) }
    }

    /// For tests: decide which addresses exist without touching the network.
    pub fn with_check(check: impl Fn(&str) -> bool + 'static) -> ListPages {
        ListPages { cache: HashMap::new(), check: Box::new(check) }
    }

    /// The title's page on the wall (or the site-wide title page) if it exists, otherwise None.
    pub fn page(&mut self, info: &Info, found: &Option<Found>, shown: &str) -> Option<String> {
        let anime = info.anime || found.as_ref().map(|f| f.source == "AniList").unwrap_or(false);
        // A film is tried as a film first, a show as a show; anime can be either.
        let kinds: &[ListKind] = match (info.kind, anime) {
            (_, true) => &[ListKind::Tv, ListKind::Film],
            (Kind::Movie, false) => &[ListKind::Film, ListKind::Tv],
            (Kind::Show, false) => &[ListKind::Tv, ListKind::Film],
        };
        let mut titles: Vec<String> = Vec::new();
        for t in [shown, found.as_ref().map(|f| f.name.as_str()).unwrap_or(""), info.title.as_str()] {
            if !t.is_empty() && !titles.iter().any(|x| x == t) {
                titles.push(t.to_string());
            }
        }
        let memo = format!("{:?}|{}", kinds[0], titles.join("|"));
        if let Some((answer, when)) = self.cache.get(&memo) {
            if answer.is_some() || when.elapsed() < RECHECK {
                return answer.clone();
            }
        }
        let wall = wall_url();
        let mut answer = None;
        'search: for title in &titles {
            for kind in kinds {
                let path = title_path(*kind, title);
                for url in [format!("{wall}{path}"), format!("{SITE}{path}")] {
                    if (self.check)(&url) {
                        answer = Some(url);
                        break 'search;
                    }
                }
            }
        }
        self.cache.insert(memo, (answer.clone(), Instant::now()));
        answer
    }
}

impl Default for ListPages {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Every value below comes from the list site's own code (titles.ts and room.ts) and was
    /// confirmed against the live site, where these addresses load.
    #[test]
    fn addresses_match_the_list_site() {
        let cases = [
            (ListKind::Film, "12 Angry Men", "/film/12-angry-men-0qvz3a8aj7y"),
            (ListKind::Film, "The Godfather", "/film/the-godfather-2g5xldjfvl2"),
            (ListKind::Tv, "Better Call Saul", "/show/better-call-saul-1mbxx2xtulr"),
            (ListKind::Tv, "Frieren: Beyond Journey's End", "/show/frieren-beyond-journey-s-end-27zf3jpcxcp"),
            (ListKind::Film, "Amélie", "/film/amelie-0mvw7nmq3y7"),
            (ListKind::Film, "Se7en", "/film/se7en-052c0ucxrth"),
            (ListKind::Tv, "Re:ZERO -Starting Life in Another World-", "/show/re-zero-starting-life-in-another-world-0npdf3dd8h8"),
            (ListKind::Film, "Interstellar", "/film/interstellar-0vdsq9xwtts"),
            (ListKind::Tv, "Twin Peaks", "/show/twin-peaks-1ta87mprb2q"),
        ];
        for (kind, title, path) in cases {
            assert_eq!(title_path(kind, title), path, "{title}");
        }
    }

    #[test]
    fn ids_are_eleven_characters() {
        assert_eq!(title_id("film:a").len(), 11);
        assert_eq!(title_id("").len(), 11);
    }

    fn info(kind: Kind, title: &str, anime: bool) -> Info {
        Info { kind, title: title.to_string(), season: None, episode: None, year: None, anime }
    }

    #[test]
    fn prefers_the_wall_then_the_site_wide_page_then_nothing() {
        let both = format!("{SITE}/arsh{}", title_path(ListKind::Film, "12 Angry Men"));
        let mut pages = ListPages::with_check({
            let both = both.clone();
            move |u| u == both
        });
        let i = info(Kind::Movie, "12 Angry Men", false);
        assert_eq!(pages.page(&i, &None, "12 Angry Men"), Some(both));

        let global = format!("{SITE}{}", title_path(ListKind::Film, "Memento"));
        let mut pages = ListPages::with_check({
            let global = global.clone();
            move |u| u == global
        });
        assert_eq!(pages.page(&info(Kind::Movie, "Memento", false), &None, "Memento"), Some(global));

        let mut pages = ListPages::with_check(|_| false);
        assert_eq!(pages.page(&info(Kind::Movie, "Nothing Here", false), &None, "Nothing Here"), None);
    }

    #[test]
    fn anime_and_shows_are_tried_as_shows_and_a_second_name_is_used() {
        let want = format!("{SITE}/arsh{}", title_path(ListKind::Tv, "Frieren: Beyond Journey's End"));
        let mut pages = ListPages::with_check({
            let want = want.clone();
            move |u| u == want
        });
        let found = Some(Found { name: "Frieren: Beyond Journey's End".into(), source: "AniList".into(), ..Default::default() });
        // the file name gave "Frieren"; the looked-up name is the one on the wall
        assert_eq!(pages.page(&info(Kind::Show, "Frieren", true), &found, "Frieren"), Some(want));
    }

    #[test]
    fn answers_are_remembered() {
        let calls = Rc::new(RefCell::new(0));
        let counter = calls.clone();
        let mut pages = ListPages::with_check(move |_| {
            *counter.borrow_mut() += 1;
            false
        });
        let i = info(Kind::Movie, "Unknown Film", false);
        assert_eq!(pages.page(&i, &None, "Unknown Film"), None);
        let first = *calls.borrow();
        assert!(first > 0);
        assert_eq!(pages.page(&i, &None, "Unknown Film"), None);
        assert_eq!(*calls.borrow(), first, "a miss must not hit the network again within the re-check window");
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Talks to the real list site. Run on purpose with:
    ///   cargo test live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_site_finds_a_title_on_the_wall_and_not_a_made_up_one() {
        let mut pages = ListPages::new();
        let on_wall = Info { kind: Kind::Movie, title: "12 Angry Men".into(), season: None, episode: None, year: Some(1957), anime: false };
        let url = pages.page(&on_wall, &None, "12 Angry Men");
        println!("12 Angry Men -> {url:?}");
        assert_eq!(url.as_deref(), Some("https://list.arshnah.in/arsh/film/12-angry-men-0qvz3a8aj7y"));

        let made_up = Info { kind: Kind::Movie, title: "No Such Film Exists Anywhere".into(), season: None, episode: None, year: None, anime: false };
        assert_eq!(pages.page(&made_up, &None, "No Such Film Exists Anywhere"), None);
    }
}
