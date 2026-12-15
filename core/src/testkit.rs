//! Test support shared by the modules that talk to Cloudflare: a fake API server on a loopback
//! port and a fake `cloudflared` script.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::api::Client;

#[derive(Debug, Clone)]
pub(crate) struct Seen {
    pub method: String,
    pub path: String,
    pub body: String,
    pub auth: String,
}

/// A one-request-per-connection fake Cloudflare API. `reply` maps (method, path) to (status, JSON).
pub(crate) fn fake_api(
    reply: impl Fn(&str, &str) -> (u16, String) + Send + 'static,
) -> (Client, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            let (head, mut body) = loop {
                let n = stream.read(&mut buf).unwrap_or(0);
                raw.extend_from_slice(&buf[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    break (
                        String::from_utf8_lossy(&raw[..pos]).into_owned(),
                        raw[pos + 4..].to_vec(),
                    );
                }
                if n == 0 {
                    return;
                }
            };
            let length = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            while body.len() < length {
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&buf[..n]);
            }
            let mut first = head.lines().next().unwrap().split(' ');
            let (method, path) = (
                first.next().unwrap().to_owned(),
                first.next().unwrap().to_owned(),
            );
            let auth = head
                .lines()
                .find_map(|l| {
                    l.strip_prefix("authorization: ")
                        .or_else(|| l.strip_prefix("Authorization: "))
                })
                .unwrap_or("")
                .to_owned();
            let (status, json) = reply(&method, &path);
            log.lock().unwrap().push(Seen {
                method,
                path,
                body: String::from_utf8_lossy(&body).into_owned(),
                auth,
            });
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                json.len()
            );
        }
    });
    (Client::with_base(&base), seen)
}

pub(crate) fn ok(result: &str) -> (u16, String) {
    (
        200,
        format!(r#"{{"success":true,"errors":[],"result":{result}}}"#),
    )
}

pub(crate) fn failure(message: &str) -> (u16, String) {
    (
        400,
        format!(
            r#"{{"success":false,"errors":[{{"code":1,"message":"{message}"}}],"result":null}}"#
        ),
    )
}

/// An executable shell script. `script` is the body; every call is appended to `<dir>/calls`.
pub(crate) fn fake_bin(dir: &Path, name: &str, script: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let bin = dir.join(name);
    std::fs::write(
        &bin,
        format!(
            "#!/bin/sh\necho \"$@\" >> '{}/calls'\n{script}\n",
            dir.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin
}
