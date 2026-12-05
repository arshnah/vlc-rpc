//! Local file covers.
//!
//! Discord can only show images it can fetch from the web, so a cover that is a file on this
//! computer (`C:\Users\me\Pictures\poster.jpg`, `file:///C:/...`, `~/poster.png`) is uploaded once
//! to a public image host and the resulting link is what gets sent to Discord. The link is cached
//! per file (path, size and modified time), so a file is only uploaded again after it changes.
//!
//! The default host is catbox.moe (anonymous, no key). Override it with `VLC_RPC_UPLOAD_URL` for any
//! host that accepts the same form (`reqtype=fileupload`, `fileToUpload=<file>`) and answers with the
//! file's URL as plain text. Uploaded images are public to anyone who has the link.

use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_UPLOAD_URL: &str = "https://catbox.moe/user/api.php";
/// Posters are small; this keeps a stray huge file from being sent anywhere.
pub const MAX_BYTES: u64 = 10 * 1024 * 1024;
const EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "png", "webp", "gif"];
/// After a failed upload, wait this long before trying the same file again.
const RETRY: Duration = Duration::from_secs(120);

/// Returns the file path if `input` names a file on this computer, or None for a web address
/// (or anything else). Understands plain paths, `file://` URLs (percent-encoded, with or without a
/// drive letter), quoted paths ("Copy as path" in Explorer adds the quotes) and `~/`.
pub fn local_path(input: &str) -> Option<PathBuf> {
    let t = input.trim().trim_matches('"').trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("data:") {
        return None;
    }

    if lower.starts_with("file://") {
        let rest = &t["file://".len()..];
        let decoded = urlencoding::decode(rest).map(|c| c.into_owned()).unwrap_or_else(|_| rest.to_string());
        // file:///C:/dir/x.png -> /C:/dir/x.png -> C:/dir/x.png
        let bytes = decoded.as_bytes();
        if decoded.starts_with('/') && bytes.len() >= 3 && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
            return Some(PathBuf::from(&decoded[1..]));
        }
        if let Some(path) = decoded.strip_prefix("localhost/") {
            return Some(PathBuf::from(format!("/{path}")));
        }
        if decoded.starts_with('/') {
            return Some(PathBuf::from(decoded));
        }
        // file://server/share/x.png is a network share
        return Some(PathBuf::from(format!("//{decoded}")));
    }

    let bytes = t.as_bytes();
    let drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/');
    if drive || t.starts_with("\\\\") || t.starts_with('/') {
        return Some(PathBuf::from(t));
    }
    if let Some(rest) = t.strip_prefix("~/").or_else(|| t.strip_prefix("~\\")) {
        return dirs::home_dir().map(|h| h.join(rest));
    }
    None
}

pub fn is_local(input: &str) -> bool {
    local_path(input).is_some()
}

/// Checks a cover file is a real, reasonably small image file. Returns (size, extension).
pub fn check(path: &Path) -> Result<(u64, String), String> {
    let meta = std::fs::metadata(path).map_err(|_| format!("cover file not found: {}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("cover is not a file: {}", path.display()));
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if !EXTENSIONS.contains(&ext.as_str()) {
        return Err(format!("cover must be a jpg, png, webp or gif image (got .{ext})"));
    }
    if meta.len() == 0 {
        return Err("cover file is empty".to_string());
    }
    if meta.len() > MAX_BYTES {
        return Err(format!("cover file is {} MB; the limit is {} MB", meta.len() / 1024 / 1024, MAX_BYTES / 1024 / 1024));
    }
    Ok((meta.len(), ext))
}

fn mime(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "image/jpeg",
    }
}

/// Builds a multipart/form-data body: text fields followed by one file part.
pub fn multipart(boundary: &str, fields: &[(&str, &str)], file_field: &str, file_name: &str, mime: &str, data: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(data.len() + 512);
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{file_field}\"; filename=\"{file_name}\"\r\nContent-Type: {mime}\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(data);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

/// Uploads one image to `endpoint` and returns its public URL.
/// The upload always names the file `cover.<ext>`, so the local file name is never sent.
pub fn upload(endpoint: &str, path: &Path) -> Result<String, String> {
    let (_, ext) = check(path)?;
    let data = std::fs::read(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let boundary = format!("----vlcrpc{nanos:x}");
    let body = multipart(
        &boundary,
        &[("reqtype", "fileupload"), ("userhash", "")],
        "fileToUpload",
        &format!("cover.{ext}"),
        mime(&ext),
        &data,
    );
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(30)).user_agent("vlc-rpc").build();
    let response = agent
        .post(endpoint)
        .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
        .send_bytes(&body);
    let text = match response {
        Ok(r) => r.into_string().map_err(|e| format!("bad reply from the image host: {e}"))?,
        Err(ureq::Error::Status(code, _)) => return Err(format!("the image host answered HTTP {code}")),
        Err(e) => return Err(format!("could not reach the image host: {e}")),
    };
    let url = text.trim();
    if (url.starts_with("https://") || url.starts_with("http://")) && !url.contains(char::is_whitespace) {
        Ok(url.to_string())
    } else {
        let said: String = url.chars().take(120).collect();
        Err(format!("the image host did not return a link: {said}"))
    }
}

fn cache_path() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(|| PathBuf::from(".")).join("vlc-rpc").join("uploads-v1.json")
}

/// Turns local cover files into web links, remembering what it has already uploaded.
pub struct Uploader {
    endpoint: String,
    uploaded: HashMap<String, String>,
    failed: HashMap<String, (Instant, String)>,
    save_to: Option<PathBuf>,
}

impl Uploader {
    pub fn new() -> Uploader {
        let endpoint = std::env::var("VLC_RPC_UPLOAD_URL").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| DEFAULT_UPLOAD_URL.to_string());
        let path = cache_path();
        let uploaded = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        Uploader { endpoint, uploaded, failed: HashMap::new(), save_to: Some(path) }
    }

    /// For tests: a fixed endpoint, nothing read from or written to disk.
    pub fn with_endpoint(endpoint: &str) -> Uploader {
        Uploader { endpoint: endpoint.to_string(), uploaded: HashMap::new(), failed: HashMap::new(), save_to: None }
    }

    fn save(&self) {
        let Some(p) = &self.save_to else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string(&self.uploaded) {
            let _ = std::fs::write(p, s);
        }
    }

    /// Web addresses pass through unchanged. A local file becomes the link of its upload.
    pub fn resolve(&mut self, cover: &str) -> Result<String, String> {
        let Some(path) = local_path(cover) else { return Ok(cover.to_string()) };
        let (len, _) = check(&path)?;
        let mtime = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // C:\x\p.jpg and file:///C:/x/p.jpg are the same file, so key on the canonical path
        let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        let key = format!("{}|{len}|{mtime}", canonical.display());

        if let Some(url) = self.uploaded.get(&key) {
            return Ok(url.clone());
        }
        if let Some((when, msg)) = self.failed.get(&key) {
            if when.elapsed() < RETRY {
                return Err(msg.clone());
            }
        }
        match upload(&self.endpoint, &path) {
            Ok(url) => {
                self.failed.remove(&key);
                self.uploaded.insert(key, url.clone());
                self.save();
                Ok(url)
            }
            Err(e) => {
                self.failed.insert(key, (Instant::now(), e.clone()));
                Err(e)
            }
        }
    }
}

impl Default for Uploader {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    fn temp_file(name: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vlc-rpc-test-{}-{}", std::process::id(), name.replace('.', "-")));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn web_addresses_are_not_local() {
        assert!(local_path("https://example.com/a.jpg").is_none());
        assert!(local_path("HTTP://example.com/a.jpg").is_none());
        assert!(local_path("data:image/png;base64,AAAA").is_none());
        assert!(local_path("").is_none());
        assert!(local_path("   ").is_none());
        assert!(local_path("just some words").is_none());
    }

    #[test]
    fn windows_paths_and_file_urls_are_understood() {
        // the exact value saved from the GUI for 12 Angry Men
        assert_eq!(
            local_path("file:///C:/Users/Arsh/Downloads/images%20(1).jpg").unwrap(),
            PathBuf::from("C:/Users/Arsh/Downloads/images (1).jpg")
        );
        assert_eq!(local_path(r"C:\Users\Arsh\Pictures\poster.png").unwrap(), PathBuf::from(r"C:\Users\Arsh\Pictures\poster.png"));
        assert_eq!(local_path("G:/Entertainment/cover.webp").unwrap(), PathBuf::from("G:/Entertainment/cover.webp"));
        // Explorer's "Copy as path" wraps the path in quotes
        assert_eq!(local_path("\"C:\\a b\\c.jpg\"").unwrap(), PathBuf::from("C:\\a b\\c.jpg"));
        assert_eq!(local_path("file:///home/arsh/a%20b.jpg").unwrap(), PathBuf::from("/home/arsh/a b.jpg"));
        assert_eq!(local_path("/home/arsh/a.png").unwrap(), PathBuf::from("/home/arsh/a.png"));
        assert_eq!(local_path("file://nas/share/a.png").unwrap(), PathBuf::from("//nas/share/a.png"));
        assert!(local_path("~/Pictures/a.png").unwrap().ends_with("Pictures/a.png") || dirs::home_dir().is_none());
    }

    #[test]
    fn check_rejects_bad_files() {
        assert!(check(Path::new("definitely/not/here.png")).unwrap_err().contains("not found"));
        let txt = temp_file("note.txt", b"hello");
        assert!(check(&txt).unwrap_err().contains("jpg, png, webp or gif"));
        let empty = temp_file("empty.png", b"");
        assert!(check(&empty).unwrap_err().contains("empty"));
        let ok = temp_file("ok.PNG", b"\x89PNG....");
        assert_eq!(check(&ok).unwrap().1, "png");
    }

    #[test]
    fn multipart_body_has_fields_and_file() {
        let body = multipart("XX", &[("reqtype", "fileupload")], "fileToUpload", "cover.png", "image/png", b"DATA");
        let text = String::from_utf8(body).unwrap();
        assert!(text.contains("--XX\r\nContent-Disposition: form-data; name=\"reqtype\"\r\n\r\nfileupload\r\n"));
        assert!(text.contains("name=\"fileToUpload\"; filename=\"cover.png\"\r\nContent-Type: image/png\r\n\r\nDATA\r\n--XX--\r\n"));
    }

    /// A one-request HTTP server: sends the raw request it received over the channel, then replies.
    fn mock_host(reply_status: &str, reply_body: &'static str) -> (String, mpsc::Receiver<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        let status = reply_status.to_string();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut s) = conn else { continue };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(h) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..h]).to_ascii_lowercase();
                        let len = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()))
                            .unwrap_or(0);
                        if buf.len() >= h + 4 + len {
                            break;
                        }
                    }
                }
                let _ = tx.send(buf);
                let _ = s.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply_body}", reply_body.len()).as_bytes());
            }
        });
        (format!("http://{addr}/user/api.php"), rx)
    }

    #[test]
    fn upload_sends_the_file_without_its_real_name_and_returns_the_link() {
        let (endpoint, rx) = mock_host("200 OK", "https://files.catbox.moe/abc123.png\n");
        let file = temp_file("my private holiday photo.png", b"PNGDATA-test-bytes");
        let url = upload(&endpoint, &file).unwrap();
        assert_eq!(url, "https://files.catbox.moe/abc123.png");
        let request = String::from_utf8_lossy(&rx.recv_timeout(Duration::from_secs(5)).unwrap()).into_owned();
        assert!(request.contains("reqtype"), "form field missing");
        assert!(request.contains("filename=\"cover.png\""), "must be named cover.png");
        assert!(!request.contains("holiday"), "the local file name must never be sent");
        assert!(request.contains("PNGDATA-test-bytes"), "file bytes missing");
    }

    #[test]
    fn upload_reports_host_errors() {
        let (endpoint, _rx) = mock_host("500 Internal Server Error", "boom");
        let file = temp_file("e.png", b"png");
        assert!(upload(&endpoint, &file).unwrap_err().contains("HTTP 500"));
        let (endpoint, _rx) = mock_host("200 OK", "Something went wrong");
        assert!(upload(&endpoint, &file).unwrap_err().contains("did not return a link"));
    }

    #[test]
    fn resolver_uploads_once_per_file_version_and_backs_off_after_failure() {
        let (endpoint, rx) = mock_host("200 OK", "https://files.catbox.moe/once.jpg");
        let file = temp_file("once.jpg", b"jpeg-bytes");
        let mut up = Uploader::with_endpoint(&endpoint);
        let first = up.resolve(&file.display().to_string()).unwrap();
        let second = up.resolve(&format!("file:///{}", file.display().to_string().replace('\\', "/"))).unwrap();
        assert_eq!(first, "https://files.catbox.moe/once.jpg");
        assert_eq!(second, first, "second call must come from the cache");
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "only one upload may happen");
        // web addresses are untouched
        assert_eq!(up.resolve("https://example.com/p.jpg").unwrap(), "https://example.com/p.jpg");

        // a failing host is not hammered on every poll
        let (bad, bad_rx) = mock_host("500 Internal Server Error", "no");
        let f2 = temp_file("failing.jpg", b"jpeg");
        let mut up2 = Uploader::with_endpoint(&bad);
        assert!(up2.resolve(&f2.display().to_string()).is_err());
        assert!(up2.resolve(&f2.display().to_string()).is_err());
        bad_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(bad_rx.recv_timeout(Duration::from_millis(300)).is_err(), "must not retry within the back-off window");
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Talks to the real image host. Run on purpose with:
    ///   VLC_RPC_TEST_IMAGE=<path to a small image> cargo test live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_host_roundtrip() {
        let path = std::env::var("VLC_RPC_TEST_IMAGE").expect("set VLC_RPC_TEST_IMAGE to an image file");
        let path = PathBuf::from(path);
        let mut up = Uploader::with_endpoint(DEFAULT_UPLOAD_URL);
        let url = up.resolve(&path.display().to_string()).expect("upload failed");
        println!("uploaded to {url}");
        assert!(url.starts_with("https://"));
        let got = ureq::get(&url).timeout(Duration::from_secs(20)).call().expect("could not fetch the uploaded link");
        let ctype = got.header("content-type").unwrap_or("").to_string();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut got.into_reader(), &mut bytes).unwrap();
        assert_eq!(bytes, std::fs::read(&path).unwrap(), "the hosted file differs from the local file");
        assert!(ctype.starts_with("image/"), "host serves it as {ctype}");
        println!("fetched {} bytes back, content-type {ctype}", bytes.len());
    }
}
