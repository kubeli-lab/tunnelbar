//! A Tunnel that serves a cluster Service: a hidden Forward first, then `cloudflared` pointed at
//! the Forward's local port; stopped in the opposite order.
//!
//! Starting returns at once. A small thread per run (the coordinator) waits for the Forward to
//! connect, starts `cloudflared`, then keeps watching the pair until the run ends: a Forward that
//! errors stops the tunnel with its reason, `cloudflared` that exits takes the Forward down with
//! it, and a stop (or a delete, an edit, `shutdown`) ends the run from outside.
//!
//! The coordinator sleeps on one condition variable and is woken by everything it waits for: the
//! engine thread's status changes, the supervisor's state changes, and a stop. Each run has a
//! number; a stop takes the run's entry away, so a coordinator that wakes up afterwards sees that
//! it is no longer current and does nothing more. Nothing is polled and nothing is guessed from
//! elapsed time except the one timeout the Forward is given to connect.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::forward::{HeldPort, RealState, Reason};

/// How long the hidden Forward is given to connect before the tunnel gives up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Time `begin` waits for the run that is still shutting down.
const STOPPING_WAIT: Duration = Duration::from_secs(10);
/// Time the engine thread is given to switch a Forward off.
const FORWARD_STOP_WAIT: Duration = Duration::from_secs(3);

/// Why a run ended on its own. `forward` is the Forward's last status, kept because switching the
/// Forward off clears it, and the typed reason is what the app translates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Failure {
    pub text: String,
    pub forward: Option<ForwardStatus>,
}

impl Failure {
    fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            forward: None,
        }
    }

    fn of_forward(status: &ForwardStatus, reason: &Reason) -> Self {
        Self {
            text: reason.to_string(),
            forward: Some(status.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Phase {
    /// The hidden Forward is switched on and has not connected yet.
    Connecting,
    /// `cloudflared` is started. Its own state says whether it is up.
    Serving,
    /// The coordinator ended the run and is switching `cloudflared` and the Forward off.
    Stopping(Failure),
    /// Ended on its own; kept to tell the user why, until the next start or stop.
    Failed(Failure),
}

impl Phase {
    fn running(&self) -> bool {
        matches!(self, Self::Connecting | Self::Serving)
    }
}

/// What a read of a tunnel's run shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RunView {
    pub phase: Phase,
    /// The Forward's local port in this run.
    pub local_port: u16,
}

struct Entry {
    run: u64,
    phase: Phase,
    local_port: u16,
}

#[derive(Default)]
struct Book {
    next_run: u64,
    /// Counts every change a waiter may care about, so a change between a waiter's look and its
    /// sleep is never missed.
    tick: u64,
    entries: HashMap<String, Entry>,
}

pub(super) struct Chains {
    book: Mutex<Book>,
    changed: Condvar,
    connect_ms: AtomicU64,
}

impl Chains {
    pub fn new() -> Self {
        Self {
            book: Mutex::default(),
            changed: Condvar::new(),
            connect_ms: AtomicU64::new(CONNECT_TIMEOUT.as_millis() as u64),
        }
    }

    #[cfg(test)]
    pub fn set_connect_timeout(&self, timeout: Duration) {
        self.connect_ms
            .store(timeout.as_millis() as u64, Ordering::Relaxed);
    }

    fn connect_timeout(&self) -> Duration {
        Duration::from_millis(self.connect_ms.load(Ordering::Relaxed))
    }

    /// Something a waiter may be waiting for changed: a status of the engine or the supervisor.
    pub fn wake(&self) {
        lock(&self.book).tick += 1;
        self.changed.notify_all();
    }

    pub fn snapshot(&self) -> HashMap<String, RunView> {
        lock(&self.book)
            .entries
            .iter()
            .map(|(id, e)| {
                (
                    id.clone(),
                    RunView {
                        phase: e.phase.clone(),
                        local_port: e.local_port,
                    },
                )
            })
            .collect()
    }

    /// The ids of the tunnels that have a run, over or not.
    pub fn ids(&self) -> Vec<String> {
        lock(&self.book).entries.keys().cloned().collect()
    }

    /// Opens a run whose Forward listens on `local_port`. A run that is going refuses it; one
    /// that is shutting down is waited for, as its Forward still holds the port.
    pub fn begin(&self, id: &str, local_port: u16) -> std::result::Result<u64, ProcessError> {
        let deadline = Instant::now() + STOPPING_WAIT;
        let mut book = lock(&self.book);
        loop {
            match book.entries.get(id).map(|e| &e.phase) {
                Some(phase) if phase.running() => return Err(ProcessError::AlreadyRunning),
                Some(Phase::Stopping(_)) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(ProcessError::AlreadyRunning);
                    }
                    book = self
                        .changed
                        .wait_timeout(book, left)
                        .unwrap_or_else(|p| p.into_inner())
                        .0;
                }
                _ => break,
            }
        }
        book.next_run += 1;
        let run = book.next_run;
        book.entries.insert(
            id.to_owned(),
            Entry {
                run,
                phase: Phase::Connecting,
                local_port,
            },
        );
        book.tick += 1;
        Ok(run)
    }

    /// Whether `run` is still the tunnel's current run and has not ended.
    pub fn is_current(&self, id: &str, run: u64) -> bool {
        lock(&self.book)
            .entries
            .get(id)
            .is_some_and(|e| e.run == run && e.phase.running())
    }

    /// Takes the run away, whatever its phase: no coordinator acts for it any more. Returns
    /// whether there was one.
    pub fn take(&self, id: &str) -> bool {
        let mut book = lock(&self.book);
        let had = book.entries.remove(id).is_some();
        book.tick += 1;
        drop(book);
        self.changed.notify_all();
        had
    }

    /// Takes every run away: nothing keeps waiting once the workspace is gone.
    pub fn cancel_all(&self) {
        let mut book = lock(&self.book);
        book.entries.clear();
        book.tick += 1;
        drop(book);
        self.changed.notify_all();
    }

    /// `Connecting` to `Serving`, once `start` has started `cloudflared`. `start` runs with the
    /// run held: a stop that comes in meanwhile waits for it, so what it starts is stopped too.
    /// `Ok(false)` when the run is no longer current: `start` was not called.
    fn serve<E>(
        &self,
        id: &str,
        run: u64,
        start: impl FnOnce() -> std::result::Result<(), E>,
    ) -> std::result::Result<bool, E> {
        let mut book = lock(&self.book);
        let Some(entry) = book
            .entries
            .get_mut(id)
            .filter(|e| e.run == run && e.phase == Phase::Connecting)
        else {
            return Ok(false);
        };
        start()?;
        entry.phase = Phase::Serving;
        book.tick += 1;
        drop(book);
        self.changed.notify_all();
        Ok(true)
    }

    /// The run ends on its own: its coordinator switches the pair off, then `settle`s. `false`
    /// when the run is no longer current (someone stopped it, and does the switching off).
    fn fail(&self, id: &str, run: u64, failure: Failure) -> bool {
        self.move_to(id, run, Phase::running, Phase::Stopping(failure))
    }

    /// The pair is off: the failure stays on show.
    fn settle(&self, id: &str, run: u64) {
        let mut book = lock(&self.book);
        if let Some(entry) = book.entries.get_mut(id).filter(|e| e.run == run)
            && let Phase::Stopping(failure) = &entry.phase
        {
            entry.phase = Phase::Failed(failure.clone());
        }
        book.tick += 1;
        drop(book);
        self.changed.notify_all();
    }

    /// A start that could not even begin: the tunnel is `Failed`, nothing runs.
    pub fn refuse(&self, id: &str, run: u64, failure: Failure) {
        self.move_to(id, run, Phase::running, Phase::Failed(failure));
    }

    fn move_to(&self, id: &str, run: u64, from: fn(&Phase) -> bool, to: Phase) -> bool {
        let mut book = lock(&self.book);
        let moved = book
            .entries
            .get_mut(id)
            .filter(|e| e.run == run && from(&e.phase))
            .map(|e| e.phase = to)
            .is_some();
        book.tick += 1;
        drop(book);
        self.changed.notify_all();
        moved
    }

    /// Sleeps until `done` is true, or `timeout` passes. `done` is looked at whenever `wake` or
    /// any change of a run happened, and once more at the start; it takes no lock of this book.
    pub fn wait_for(&self, timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let tick = lock(&self.book).tick;
            if done() {
                return true;
            }
            let mut book = lock(&self.book);
            while book.tick == tick {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return false;
                }
                book = self
                    .changed
                    .wait_timeout(book, left)
                    .unwrap_or_else(|p| p.into_inner())
                    .0;
            }
        }
    }
}

/// What the coordinator and the stop share with the `Workspace`.
#[derive(Clone)]
pub(super) struct Shared {
    pub supervisor: Arc<Mutex<Supervisor>>,
    pub forwards: Arc<Forwards>,
    pub chains: Arc<Chains>,
    pub notify: Notify,
}

impl Shared {
    /// `cloudflared` first, and the Forward once it is gone: it may be serving a last request.
    pub fn tear_down(&self, id: &str) {
        lock(&self.supervisor).stop(id);
        self.chains.wait_for(STOP_WAIT, || {
            !lock(&self.supervisor)
                .status(id)
                .is_some_and(|s| s.state.is_active())
        });
        self.forwards.deactivate(id);
        // The engine thread answers when it can; a start that follows must not find the old
        // run's status.
        self.chains
            .wait_for(FORWARD_STOP_WAIT, || !self.forwards.status(id).active);
    }
}

/// One run, from the thread that coordinates it.
struct Coordinator {
    shared: Shared,
    id: String,
    run: u64,
    /// The spec with this run's local port.
    spec: TunnelSpec,
    /// A Managed tunnel's run token, for the environment of `cloudflared` and nowhere else.
    token: Option<String>,
    timeout: Duration,
}

enum Wait {
    Connected,
    Cancelled,
    Failed(Failure),
}

/// What the Forward's status says about the run. `None`: nothing yet, or it heals on its own.
fn forward_failure(status: &ForwardStatus) -> Option<Failure> {
    match (&status.real, status.active) {
        (Some(RealState::Error(reason)), true) => Some(Failure::of_forward(status, reason)),
        _ => None,
    }
}

impl Coordinator {
    fn run(mut self) {
        match self.await_forward() {
            Wait::Cancelled => return,
            Wait::Failed(failure) => return self.give_up(failure),
            Wait::Connected => {}
        }
        let token = self.token.take();
        let env: Vec<(&str, &str)> = token
            .iter()
            .map(|token| ("TUNNEL_TOKEN", token.as_str()))
            .collect();
        let shared = &self.shared;
        match shared.chains.serve(&self.id, self.run, || {
            lock(&shared.supervisor).start_with_env(&self.spec, &env)
        }) {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => return self.give_up(Failure::text(e.to_string())),
        }
        drop(token);
        (self.shared.notify)();
        if let Some(failure) = self.watch() {
            self.give_up(failure);
        }
    }

    /// Waits until the Forward is `Connected`. A Forward that reconnects is waited for; an error
    /// ends the wait, and so does the timeout.
    fn await_forward(&self) -> Wait {
        let (shared, id) = (&self.shared, self.id.as_str());
        let mut verdict = None;
        let mut seen_active = false;
        let mut last = ForwardStatus::default();
        shared.chains.wait_for(self.timeout, || {
            if !shared.chains.is_current(id, self.run) {
                verdict = Some(Wait::Cancelled);
                return true;
            }
            let status = shared.forwards.status(id);
            if let Some(failure) = forward_failure(&status) {
                verdict = Some(Wait::Failed(failure));
            } else if matches!(status.real, Some(RealState::Connected { .. })) && status.active {
                verdict = Some(Wait::Connected);
            } else if seen_active && !status.active {
                // Switched off from outside: another Forward took its port.
                verdict = Some(Wait::Failed(Failure::text("the Forward was stopped")));
            }
            seen_active |= status.active;
            if status.active {
                last = status;
            }
            verdict.is_some()
        });
        match verdict {
            Some(verdict) => verdict,
            None => {
                let after = match self.timeout.as_millis() {
                    ms if ms % 1000 == 0 => format!("{} s", ms / 1000),
                    ms => format!("{ms} ms"),
                };
                let why = match &last.real {
                    Some(real) => format!(": {real}"),
                    None => String::new(),
                };
                Wait::Failed(Failure {
                    text: format!("the Forward did not connect within {after}{why}"),
                    forward: last.active.then_some(last),
                })
            }
        }
    }

    /// Watches the pair while `cloudflared` runs. `None` when the run was ended from outside.
    fn watch(&self) -> Option<Failure> {
        let (shared, id) = (&self.shared, self.id.as_str());
        loop {
            let mut verdict = None;
            let cancelled = shared.chains.wait_for(Duration::from_secs(3600), || {
                if !shared.chains.is_current(id, self.run) {
                    return true;
                }
                let status = shared.forwards.status(id);
                if let Some(failure) = forward_failure(&status) {
                    verdict = Some(failure);
                } else if !status.active {
                    verdict = Some(Failure::text("the Forward was stopped"));
                } else if let Some(process) = lock(&shared.supervisor).status(id) {
                    match process.state {
                        State::Failed(detail) => verdict = Some(Failure::text(detail)),
                        State::Stopped => verdict = Some(Failure::text("cloudflared stopped")),
                        State::Starting | State::Running => {}
                    }
                }
                verdict.is_some()
            });
            if verdict.is_some() {
                return verdict;
            }
            if cancelled {
                return None;
            }
        }
    }

    /// The run ends here, with `failure`: unless a stop got there first, `cloudflared` and the
    /// Forward are switched off, in that order, and the failure stays on show.
    fn give_up(&self, failure: Failure) {
        let (shared, id) = (&self.shared, self.id.as_str());
        if !shared.chains.fail(id, self.run, failure) {
            return;
        }
        (shared.notify)();
        shared.tear_down(id);
        shared.chains.settle(id, self.run);
        (shared.notify)();
    }
}

impl Workspace {
    pub(super) fn shared(&self) -> Shared {
        Shared {
            supervisor: Arc::clone(&self.supervisor),
            forwards: Arc::clone(&self.forwards),
            chains: Arc::clone(&self.chains),
            notify: Arc::clone(&self.notify),
        }
    }

    /// Starts a Tunnel that serves a cluster Service. What stops a start comes first, as for any
    /// Managed tunnel: no protection, no token. Then the hidden Forward is switched on and the
    /// call returns; `cloudflared` starts once the Forward is connected (see the module).
    pub(super) fn start_chained(&self, spec: &TunnelSpec, api_token: Option<&str>) -> Result<()> {
        spec.validate()?;
        let token = match spec.kind {
            Kind::Managed => {
                // A public hostname with nothing in front of it never starts by accident.
                if spec.unprotected() {
                    return Err(Error::NotProtected);
                }
                let auth = self.auth(api_token)?;
                let r = &spec.remote;
                Some(
                    self.env
                        .client
                        .run_token(&auth.token, &r.account_id, &r.tunnel_id)?,
                )
            }
            _ => None,
        };
        if !lock(&self.supervisor).installed() {
            return Err(ProcessError::NotInstalled.into());
        }
        let origin = spec
            .origin
            .as_ref()
            .expect("a chained tunnel has an origin");
        // A Managed tunnel's port is in Cloudflare's ingress and never changes behind the user's
        // back: the engine binds it, and says `PortInUse` when it cannot. A Quick tunnel takes a
        // free one, and holds it until the engine takes it over: nothing else can be given it
        // meanwhile, and nothing outside this run knows it.
        let held = match spec.kind {
            Kind::Managed => None,
            _ => Some(HeldPort::pick().ok_or_else(|| Error::Invalid("no free local port".into()))?),
        };
        let local_port = held.as_ref().map_or(origin.local_port, HeldPort::port);
        let mut run_spec = spec.clone();
        run_spec
            .origin
            .as_mut()
            .expect("a chained tunnel has an origin")
            .local_port = local_port;

        let run = self.chains.begin(&spec.id, local_port)?;
        let (specs, idle) = {
            let config = lock(&self.config);
            (config.tunnels.clone(), config.idle_minutes)
        };
        if spec.kind == Kind::Quick {
            self.forwards.set_run_port(&spec.id, local_port);
        }
        if self.forwards.port_held_by_another(&specs, idle, &spec.id) {
            // Switching it on would switch the other one off: the port is taken, as for any other.
            let reason = Reason::PortInUse { port: local_port };
            let status = ForwardStatus {
                active: true,
                real: Some(RealState::Error(reason.clone())),
                idle_deadline: None,
            };
            self.chains
                .refuse(&spec.id, run, Failure::of_forward(&status, &reason));
            return Ok(());
        }
        // The engine thread may already hold a `Config` without this run's port.
        self.forwards.replace(&specs, idle);
        self.forwards.activate(&specs, idle, &spec.id, held);
        let coordinator = Coordinator {
            shared: self.shared(),
            id: spec.id.clone(),
            run,
            spec: run_spec,
            token,
            timeout: self.chains.connect_timeout(),
        };
        std::thread::Builder::new()
            .name("tunnelbar-chain".into())
            .spawn(move || coordinator.run())
            .expect("the OS gave a thread");
        Ok(())
    }

    /// Ends the run of a chained tunnel, if there is one: `cloudflared` first, then its Forward.
    /// Blocks until both are off, for as long as `cloudflared` takes to end (a few seconds at most).
    pub(super) fn stop_chain(&self, id: &str) {
        if self.chains.take(id) {
            self.shared().tear_down(id);
        }
    }
}
