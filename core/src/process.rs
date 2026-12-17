//! Runs and watches the local `cloudflared` processes, one per saved Tunnel.
//!
//! One thread per process reads its stderr (where `cloudflared` logs), keeps the last
//! lines, spots the Quick Tunnel URL or the first registered connection, and records
//! how the process ended. No polling: state changes when a line arrives or the process exits.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::spec::{Kind, SpecError, TunnelSpec};

const LOG_LINES: usize = 200;
/// SIGTERM first; SIGKILL if the process is still there after this long.
const KILL_AFTER: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Process started, not connected yet.
    Starting,
    Running,
    /// Ended on its own (crash, bad config, network); `String` is the last useful line.
    Failed(String),
    /// Ended because the user stopped it.
    Stopped,
}

impl State {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Starting | Self::Running)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub id: String,
    pub state: State,
    /// Quick Tunnels only, once `cloudflared` announced it.
    pub url: Option<String>,
    pub logs: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    #[error("cloudflared not found: download it from the settings, or set its path")]
    NotInstalled,
    #[error("{0}")]
    Spec(#[from] crate::spec::SpecError),
    #[error("already running")]
    AlreadyRunning,
    #[error("cannot start cloudflared: {0}")]
    Spawn(std::io::Error),
}

/// A free port on the loopback interface (there is a short window before `cloudflared` takes it).
pub(crate) fn free_port() -> Option<u16> {
    std::net::TcpListener::bind("127.0.0.1:0")
        .ok()?
        .local_addr()
        .ok()
        .map(|a| a.port())
}

struct Entry {
    /// Where this process serves its own metrics (`127.0.0.1:<port>`), to tell if it is idle.
    metrics_port: Option<u16>,
    state: State,
    url: Option<String>,
    logs: VecDeque<String>,
    pid: Option<u32>,
    stop_requested: bool,
    /// Distinguishes two runs of the same Tunnel, so a late SIGKILL never hits the next one.
    run: u64,
}

type Shared = Arc<Mutex<Entry>>;

fn lock(entry: &Shared) -> MutexGuard<'_, Entry> {
    // A panic in the reader thread must not freeze the panel.
    entry
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The `https://<words>.trycloudflare.com` address in a log line, if any.
pub fn quick_url(line: &str) -> Option<String> {
    let end = line.find(".trycloudflare.com")? + ".trycloudflare.com".len();
    let start = line[..end].rfind("https://")?;
    let url = &line[start..end];
    let host = &url["https://".len()..];
    let valid = host.len() > ".trycloudflare.com".len()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    valid.then(|| url.to_owned())
}

/// A named Tunnel is up once one connection to the edge is registered.
fn registered(line: &str) -> bool {
    line.contains("Registered tunnel connection")
}

/// Last line that looks like an error, else the last line: what to show when a process dies.
fn last_useful(logs: &VecDeque<String>) -> String {
    logs.iter()
        .rev()
        .find(|l| l.contains(" ERR ") || l.contains("error") || l.contains("Error"))
        .or_else(|| logs.back())
        .cloned()
        .unwrap_or_default()
}

/// Called, from a reader thread, after a Tunnel's state or URL changed. Never while a lock is held.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

pub struct Supervisor {
    bin: PathBuf,
    entries: Mutex<HashMap<String, Shared>>,
    notify: Notify,
}

impl Supervisor {
    pub fn new(bin: PathBuf) -> Self {
        Self::with_notify(bin, Arc::new(|| {}))
    }

    pub fn with_notify(bin: PathBuf, notify: Notify) -> Self {
        Self {
            bin,
            entries: Mutex::new(HashMap::new()),
            notify,
        }
    }

    pub fn set_binary(&mut self, bin: PathBuf) {
        self.bin = bin;
    }

    /// There is a `cloudflared` to start: a start would not fail with `NotInstalled`.
    pub fn installed(&self) -> bool {
        self.bin.is_file()
    }

    pub fn start(&self, spec: &TunnelSpec) -> Result<(), ProcessError> {
        self.start_with_env(spec, &[])
    }

    /// `env` is added to the child's environment (the Managed Tunnel's `TUNNEL_TOKEN`):
    /// unlike arguments, it does not show in `ps`.
    pub fn start_with_env(
        &self,
        spec: &TunnelSpec,
        env: &[(&str, &str)],
    ) -> Result<(), ProcessError> {
        spec.validate()?;
        if spec.kind == Kind::Forward {
            return Err(SpecError::ForwardIsNotAProcess.into());
        }
        if !self.bin.is_file() {
            return Err(ProcessError::NotInstalled);
        }
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let previous_run = match entries.get(&spec.id) {
            Some(existing) => {
                let existing = lock(existing);
                if existing.state.is_active() {
                    return Err(ProcessError::AlreadyRunning);
                }
                existing.run
            }
            None => 0,
        };

        let mut args = spec.args();
        let metrics_port = free_port();
        if let Some(port) = metrics_port {
            // Global flags of `tunnel`, before its subcommand: right after `tunnel --no-autoupdate`.
            args.splice(2..2, ["--metrics".to_owned(), format!("127.0.0.1:{port}")]);
        }
        let mut child = Command::new(&self.bin)
            .args(args)
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(ProcessError::Spawn)?;
        let stderr = child.stderr.take().expect("stderr is piped");
        let run = previous_run + 1;
        let entry: Shared = Arc::new(Mutex::new(Entry {
            metrics_port,
            state: State::Starting,
            url: None,
            logs: VecDeque::new(),
            pid: Some(child.id()),
            stop_requested: false,
            run,
        }));
        entries.insert(spec.id.clone(), Arc::clone(&entry));

        let kind = spec.kind;
        let notify = Arc::clone(&self.notify);
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let changed = {
                    let mut e = lock(&entry);
                    if e.logs.len() == LOG_LINES {
                        e.logs.pop_front();
                    }
                    let before = (e.state.clone(), e.url.clone());
                    match kind {
                        Kind::Quick => {
                            if let Some(url) = quick_url(&line) {
                                e.url = Some(url);
                                e.state = State::Running;
                            }
                        }
                        Kind::Named | Kind::Managed | Kind::Forward => {
                            if registered(&line) {
                                e.state = State::Running;
                            }
                        }
                    }
                    e.logs.push_back(line);
                    before != (e.state.clone(), e.url.clone())
                };
                if changed {
                    notify();
                }
            }
            // stderr closed: the process is gone or about to be. `wait` reaps it.
            let status = child.wait();
            {
                let mut e = lock(&entry);
                e.pid = None;
                e.state = if e.stop_requested {
                    State::Stopped
                } else {
                    let how = match status {
                        Ok(s) => format!("exited with {s}"),
                        Err(err) => format!("lost: {err}"),
                    };
                    let last = last_useful(&e.logs);
                    State::Failed(if last.is_empty() {
                        how
                    } else {
                        format!("{how}: {last}")
                    })
                };
            }
            notify();
        });
        Ok(())
    }

    /// Asks the process to end; returns at once, the state turns Stopped when it is gone.
    pub fn stop(&self, id: &str) {
        let entry = {
            let entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
            match entries.get(id) {
                Some(entry) => Arc::clone(entry),
                None => return,
            }
        };
        let (pid, run) = {
            let mut e = lock(&entry);
            let Some(pid) = e.pid else { return };
            e.stop_requested = true;
            (pid, e.run)
        };
        signal(pid, libc::SIGTERM);
        std::thread::spawn(move || {
            std::thread::sleep(KILL_AFTER);
            let e = lock(&entry);
            if e.run == run && e.pid == Some(pid) {
                signal(pid, libc::SIGKILL);
            }
        });
    }

    pub fn stop_all(&self) {
        let ids: Vec<String> = self
            .entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .keys()
            .cloned()
            .collect();
        for id in ids {
            self.stop(&id);
        }
    }

    pub fn status(&self, id: &str) -> Option<Status> {
        let entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let e = lock(entries.get(id)?);
        Some(Status {
            id: id.to_owned(),
            state: e.state.clone(),
            url: e.url.clone(),
            logs: e.logs.iter().cloned().collect(),
        })
    }

    /// The metrics port of a running process, `None` if it is not running.
    pub fn metrics_port(&self, id: &str) -> Option<u16> {
        let entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let e = lock(entries.get(id)?);
        (e.state == State::Running)
            .then_some(e.metrics_port)
            .flatten()
    }

    pub fn statuses(&self) -> Vec<Status> {
        let ids: Vec<String> = self
            .entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .keys()
            .cloned()
            .collect();
        ids.iter().filter_map(|id| self.status(id)).collect()
    }

    /// Forgets a finished run (used when a saved Tunnel is deleted).
    pub fn forget(&self, id: &str) {
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        if entries.get(id).is_some_and(|e| !lock(e).state.is_active()) {
            entries.remove(id);
        }
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        // A menu bar app that quits must not leave tunnels open behind it.
        self.stop_all();
    }
}

fn signal(pid: u32, sig: i32) {
    // SAFETY: `kill` takes plain integers and only sends a signal; `pid` comes from a child
    // this process spawned and has not yet reaped (see `Entry::pid`).
    unsafe {
        libc::kill(pid as libc::pid_t, sig);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    fn fake_cloudflared(tag: &str, body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tunnelbar-proc-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cloudflared");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn spec(id: &str, kind: Kind) -> TunnelSpec {
        TunnelSpec {
            id: id.into(),
            name: id.into(),
            kind,
            target: if kind == Kind::Quick {
                "http://localhost:1".into()
            } else {
                "demo".into()
            },
            allowed_mail: vec![],
            ..TunnelSpec::default()
        }
    }

    fn wait_for(sup: &Supervisor, id: &str, ok: impl Fn(&State) -> bool) -> Status {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(s) = sup.status(id).filter(|s| ok(&s.state)) {
                return s;
            }
            assert!(
                Instant::now() < deadline,
                "timeout, last: {:?}",
                sup.status(id)
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn finds_the_quick_url_in_a_log_box() {
        let line = "2026-12-15T10:00:00Z INF |  https://sunny-fox-quiet-lake.trycloudflare.com   |";
        assert_eq!(
            quick_url(line).as_deref(),
            Some("https://sunny-fox-quiet-lake.trycloudflare.com")
        );
        assert_eq!(
            quick_url("INF Requesting new quick Tunnel on trycloudflare.com..."),
            None
        );
        assert_eq!(quick_url("https://.trycloudflare.com"), None);
    }

    #[test]
    fn quick_tunnel_runs_then_stops() {
        let bin = fake_cloudflared(
            "quick",
            "echo 'INF |  https://a-b-c.trycloudflare.com  |' >&2\nexec sleep 30",
        );
        let sup = Supervisor::new(bin);
        sup.start(&spec("q", Kind::Quick)).unwrap();
        let s = wait_for(&sup, "q", |s| *s == State::Running);
        assert_eq!(s.url.as_deref(), Some("https://a-b-c.trycloudflare.com"));
        assert!(matches!(
            sup.start(&spec("q", Kind::Quick)),
            Err(ProcessError::AlreadyRunning)
        ));
        sup.stop("q");
        wait_for(&sup, "q", |s| *s == State::Stopped);
    }

    #[test]
    fn named_tunnel_runs_once_a_connection_registers() {
        let bin = fake_cloudflared(
            "named",
            "echo 'INF Registered tunnel connection connIndex=0' >&2\nexec sleep 30",
        );
        let sup = Supervisor::new(bin);
        sup.start(&spec("n", Kind::Named)).unwrap();
        wait_for(&sup, "n", |s| *s == State::Running);
    }

    #[test]
    fn a_crash_is_a_failure_with_the_last_error() {
        let bin = fake_cloudflared("crash", "echo 'ERR tunnel credentials missing' >&2\nexit 3");
        let sup = Supervisor::new(bin);
        sup.start(&spec("c", Kind::Named)).unwrap();
        let s = wait_for(&sup, "c", |s| matches!(s, State::Failed(_)));
        let State::Failed(why) = s.state else {
            unreachable!()
        };
        assert!(
            why.contains("exited with") && why.contains("credentials missing"),
            "{why}"
        );
        // A failed Tunnel can be started again.
        sup.start(&spec("c", Kind::Named)).unwrap();
    }

    #[test]
    fn notifies_on_state_changes() {
        let bin = fake_cloudflared(
            "notify",
            "echo 'INF Registered tunnel connection' >&2\nexit 0",
        );
        let calls = Arc::new(Mutex::new(0u32));
        let counter = Arc::clone(&calls);
        let sup = Supervisor::with_notify(bin, Arc::new(move || *counter.lock().unwrap() += 1));
        sup.start(&spec("m", Kind::Named)).unwrap();
        wait_for(&sup, "m", |s| matches!(s, State::Failed(_)));
        // Running, then the exit.
        let deadline = Instant::now() + Duration::from_secs(10);
        while *calls.lock().unwrap() < 2 {
            assert!(
                Instant::now() < deadline,
                "calls: {}",
                calls.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn the_token_reaches_the_process_through_its_environment_only() {
        // The script reports whether the variable is set, never its value.
        let bin = fake_cloudflared(
            "env",
            "if [ -n \"$TUNNEL_TOKEN\" ]; then echo 'INF Registered tunnel connection token-present' >&2; fi\nexec sleep 30",
        );
        let sup = Supervisor::new(bin);
        let mut managed = spec("e", Kind::Managed);
        managed.target = "http://localhost:1".into();
        managed.hostname = "a.example.com".into();
        managed.public = true;
        assert!(
            !managed
                .args()
                .iter()
                .any(|a| a.contains("secret-run-token"))
        );
        sup.start_with_env(&managed, &[("TUNNEL_TOKEN", "secret-run-token")])
            .unwrap();
        let s = wait_for(&sup, "e", |s| *s == State::Running);
        assert!(s.logs.iter().any(|l| l.contains("token-present")));
        assert!(!s.logs.iter().any(|l| l.contains("secret-run-token")));
    }

    #[test]
    fn missing_binary_is_reported() {
        let sup = Supervisor::new(PathBuf::from("/nonexistent/cloudflared"));
        assert!(matches!(
            sup.start(&spec("x", Kind::Quick)),
            Err(ProcessError::NotInstalled)
        ));
    }

    #[test]
    fn dropping_the_supervisor_ends_its_processes() {
        let bin = fake_cloudflared(
            "drop",
            "echo 'INF Registered tunnel connection' >&2\nexec sleep 30",
        );
        let sup = Supervisor::new(bin);
        sup.start(&spec("d", Kind::Named)).unwrap();
        wait_for(&sup, "d", |s| *s == State::Running);
        let entry = Arc::clone(sup.entries.lock().unwrap().get("d").unwrap());
        drop(sup);
        let deadline = Instant::now() + Duration::from_secs(10);
        while lock(&entry).state.is_active() {
            assert!(Instant::now() < deadline, "process still active");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_running_process_is_given_a_metrics_port() {
        // The fake prints its arguments, then a Quick Tunnel address so it counts as running.
        let bin = fake_cloudflared(
            "metrics",
            "echo \"args: $@\" >&2\necho 'INF |  https://calm-otter-blue-lake.trycloudflare.com  |' >&2\nexec sleep 30",
        );
        let sup = Supervisor::new(bin);
        assert_eq!(sup.metrics_port("q"), None);
        sup.start(&spec("q", Kind::Quick)).unwrap();
        let s = wait_for(&sup, "q", |s| *s == State::Running);
        let port = sup
            .metrics_port("q")
            .expect("running process has a metrics port");
        let args = s.logs.iter().find(|l| l.starts_with("args:")).unwrap();
        assert!(
            args.contains(&format!(
                "tunnel --no-autoupdate --metrics 127.0.0.1:{port} --url"
            )),
            "{args}"
        );
        sup.stop("q");
        wait_for(&sup, "q", |s| *s == State::Stopped);
        assert_eq!(sup.metrics_port("q"), None);
    }
}
