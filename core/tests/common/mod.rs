//! What the live tests share: a throwaway namespace of the cluster named by
//! `TUNNELBAR_TEST_CONTEXT`, the Deployment and Service it holds, and a few helpers.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Serves its own pod name on port 8080: `hostname` is the pod's name in Kubernetes.
pub const MANIFEST: &str = r#"
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
  namespace: NAMESPACE
spec:
  replicas: 1
  selector:
    matchLabels: {app: web}
  template:
    metadata:
      labels: {app: web}
    spec:
      terminationGracePeriodSeconds: 1
      containers:
        - name: web
          image: caddy:2.10-alpine
          imagePullPolicy: IfNotPresent
          command: ["sh", "-c", "caddy respond --listen :8080 --body \"pod=$(hostname)\""]
          readinessProbe:
            tcpSocket: {port: 8080}
            periodSeconds: 1
---
apiVersion: v1
kind: Service
metadata:
  name: web
  namespace: NAMESPACE
spec:
  selector: {app: web}
  ports:
    - port: 80
      targetPort: 8080
"#;

pub struct Cluster {
    pub context: String,
    pub namespace: String,
}

impl Cluster {
    /// The context named by `TUNNELBAR_TEST_CONTEXT` and a namespace of its own, which exists
    /// only for as long as this value does. `None` when the variable is not set.
    pub fn create() -> Option<Self> {
        let Ok(context) = std::env::var("TUNNELBAR_TEST_CONTEXT") else {
            eprintln!("TUNNELBAR_TEST_CONTEXT is not set: nothing to do");
            return None;
        };
        // Built before the namespace exists: a failure half way still deletes it.
        let cluster = Cluster {
            namespace: namespace_name(),
            context,
        };
        cluster.kubectl(&["create", "namespace", &cluster.namespace], None);
        Some(cluster)
    }

    /// `kubectl` on this context only, with the arguments given and nothing implicit.
    pub fn kubectl(&self, args: &[&str], input: Option<&str>) -> String {
        let mut child = Command::new("kubectl")
            .args(["--context", &self.context])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("kubectl runs");
        if let Some(input) = input {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
        }
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "kubectl {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    pub fn in_namespace(&self, args: &[&str]) -> String {
        let mut all = vec!["--namespace", &self.namespace];
        all.extend_from_slice(args);
        self.kubectl(&all, None)
    }
}

impl Drop for Cluster {
    /// The namespace goes even when an assertion failed: it is the only thing this test made.
    fn drop(&mut self) {
        let _ = Command::new("kubectl")
            .args(["--context", &self.context, "delete", "namespace"])
            .arg(&self.namespace)
            .args(["--ignore-not-found", "--wait=true", "--timeout=120s"])
            .status();
    }
}

/// `tunnelbar-test-` and six lowercase letters from the clock and the process id.
fn namespace_name() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    let mut seed = nanos ^ (u64::from(std::process::id()) << 32) | 1;
    let letters: String = (0..6)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            char::from(b'a' + (seed % 26) as u8)
        })
        .collect();
    format!("tunnelbar-test-{letters}")
}

pub fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// `GET /` on the local port: the status and the body, or why it failed. It stops reading at the
/// end of the body (`Content-Length`), not when the server closes the connection, which can take
/// half a second and says nothing about the Forward.
pub fn get(port: u16) -> Result<(u16, String), String> {
    let fail = |e: std::io::Error| e.to_string();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(fail)?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(fail)?;
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .map_err(fail)?;
    let mut reply = Vec::new();
    let mut chunk = [0u8; 512];
    loop {
        let text = String::from_utf8_lossy(&reply).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")?
                        .trim()
                        .parse()
                        .ok()
                })
                .unwrap_or(0);
            if body.len() >= length {
                let status = head
                    .split_whitespace()
                    .nth(1)
                    .and_then(|code| code.parse().ok())
                    .ok_or_else(|| format!("no HTTP status in {head:?}"))?;
                return Ok((status, body.trim().to_owned()));
            }
        }
        match stream.read(&mut chunk).map_err(fail)? {
            0 => return Err(format!("closed before the end of the answer: {text:?}")),
            n => reply.extend_from_slice(&chunk[..n]),
        }
    }
}

pub fn wait_for<T>(what: &str, limit: Duration, mut probe: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = probe() {
            return found;
        }
        assert!(started.elapsed() < limit, "{what}: not after {limit:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}
