use serde_json::{json, Value};
use std::io::{Read, Write};

#[cfg(unix)]
type Stream = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Stream = std::fs::File;

pub struct Ipc {
    stream: Stream,
    nonce: u64,
}

#[cfg(unix)]
fn socket_dirs() -> Vec<String> {
    let mut dirs = Vec::new();
    if let Ok(d) = std::env::var("XDG_RUNTIME_DIR") {
        dirs.push(format!("{d}/app/com.discordapp.Discord"));
        dirs.push(format!("{d}/snap.discord"));
        dirs.push(d);
    }
    dirs.push("/tmp".to_string());
    dirs
}

#[cfg(unix)]
fn open() -> Option<Stream> {
    use std::time::Duration;
    for dir in socket_dirs() {
        for i in 0..10 {
            if let Ok(stream) = Stream::connect(format!("{dir}/discord-ipc-{i}")) {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                return Some(stream);
            }
        }
    }
    None
}

#[cfg(windows)]
fn open() -> Option<Stream> {
    (0..10).find_map(|i| {
        std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{i}")).ok()
    })
}

impl Ipc {
    pub fn connect(client_id: &str) -> Result<Ipc, String> {
        let stream = open().ok_or("discord is not running")?;
        let mut ipc = Ipc { stream, nonce: 0 };
        ipc.write(0, &json!({"v": 1, "client_id": client_id}))?;
        let (_, reply) = ipc.read()?;
        if reply["evt"] == "READY" {
            Ok(ipc)
        } else {
            Err(format!("handshake failed: {reply}"))
        }
    }

    fn write(&mut self, op: u32, value: &Value) -> Result<(), String> {
        let body = value.to_string();
        let mut buf = Vec::with_capacity(8 + body.len());
        buf.extend_from_slice(&op.to_le_bytes());
        buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
        buf.extend_from_slice(body.as_bytes());
        self.stream.write_all(&buf).map_err(|e| e.to_string())
    }

    fn read(&mut self) -> Result<(u32, Value), String> {
        let mut head = [0u8; 8];
        self.stream.read_exact(&mut head).map_err(|e| e.to_string())?;
        let op = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let mut body = vec![0u8; len];
        self.stream.read_exact(&mut body).map_err(|e| e.to_string())?;
        let value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
        Ok((op, value))
    }

    pub fn set_activity(&mut self, activity: Option<Value>) -> Result<(), String> {
        self.nonce += 1;
        let payload = json!({
            "cmd": "SET_ACTIVITY",
            "args": {"pid": std::process::id(), "activity": activity},
            "nonce": self.nonce.to_string(),
        });
        self.write(1, &payload)?;
        loop {
            let (op, value) = self.read()?;
            match op {
                2 => return Err("discord closed the connection".to_string()),
                3 => {
                    self.write(4, &value)?;
                    continue;
                }
                _ => {}
            }
            if value["evt"] == "ERROR" {
                return Err(value["data"]["message"].as_str().unwrap_or("activity rejected").to_string());
            }
            return Ok(());
        }
    }
}
