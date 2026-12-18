//! Everything the app does with its Tunnels, behind one interface: list them with their live
//! state, save, start, stop, delete, watch their traffic, list the Cloudflare account.
//!
//! The workflows that span several systems live here and nowhere else: a Managed Tunnel is
//! created in Cloudflare and recorded on disk, and when recording fails the Cloudflare side is
//! undone; an edit applies its remote steps one at a time and records each one as it succeeds, so
//! what is saved is always what is true. The outside world (API root, `kubectl`, home directory)
//! comes in through `Env`, so tests run the same code against fakes.
//!
//! The Cloudflare API token is never stored: callers pass it per call. Calls that reach the
//! network or run `kubectl` block, so the UI runs them off its main thread.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::api::{Account, ApiError, RemoteTunnel, pick_zone};
use crate::cli::{self, CliError, ListedTunnel};
use crate::config::{Config, ConfigError};
use crate::discover;
use crate::env::Env;
use crate::forward::ForwardStatus;
use crate::idle::{self, IdleTracker};
use crate::install::{InstallError, Installer, managed_cloudflared};
use crate::k8s::{self, ClusterState, KubeError, Kubectl};
use crate::kubeport::ImportError;
use crate::manage;
use crate::process::{Notify, ProcessError, State, Supervisor};
use crate::spec::{Kind, Placement, SpecError, TunnelSpec};
use chain::Chains;
pub use forwards::DiscoveryError;
use forwards::Forwards;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("unknown tunnel")]
    UnknownTunnel,
    #[error("this tunnel has no Access protection")]
    NotProtected,
    #[error("kubectl is not installed")]
    KubectlMissing,
    #[error("no API token")]
    NoToken,
    #[error("no account selected")]
    NoAccount,
    #[error("not logged in to Cloudflare")]
    NotLoggedIn,
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Process(#[from] ProcessError),
    #[error(transparent)]
    Spec(#[from] SpecError),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Cli(#[from] CliError),
    #[error(transparent)]
    Api(#[from] ApiError),
    #[error(transparent)]
    Kube(#[from] KubeError),
    #[error(transparent)]
    Install(#[from] InstallError),
    #[error(transparent)]
    Discovery(#[from] DiscoveryError),
    #[error(transparent)]
    Import(#[from] ImportError),
}

/// Actual state of a Tunnel. Messages are the UI's to translate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    /// Saved, not started (or stopped by the user).
    Idle,
    Starting,
    Running,
    Failed(String),
}

impl RunState {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Starting | Self::Running)
    }
}

/// A saved Tunnel with what it is doing now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelStatus {
    pub spec: TunnelSpec,
    pub state: RunState,
    /// The public address, once known.
    pub url: Option<String>,
    /// Last log lines, oldest first (local processes only).
    pub logs: Vec<String>,
    /// A Forward only: what the engine says about it, read together with `state`.
    pub forward: Option<ForwardStatus>,
    /// A Tunnel that serves a cluster Service only: the hidden Forward in front of it. While it
    /// connects, the Tunnel is `Starting`; when it fails, the Tunnel is `Failed` and this keeps
    /// the Forward's last status, with its typed reason, even though the Forward is switched off.
    pub origin_forward: Option<ForwardStatus>,
    /// Minutes without traffic before it is stopped: its own setting, else the app-wide one;
    /// 0 = never.
    pub idle_minutes: u32,
}

impl TunnelStatus {
    /// The user turned it on and has not turned it off. A Tunnel is switched on while it starts or
    /// runs. A Forward is switched on in every state but `Inactive`, so one in `Error` still is:
    /// the engine stops retrying, and only switching it off and on again starts it over. Not the
    /// same as running: see `Summary::running`.
    pub fn switched_on(&self) -> bool {
        match &self.forward {
            Some(forward) => forward.active,
            None => self.state.is_active(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalState {
    /// No Tunnel runs.
    Idle,
    /// At least one runs, none failed.
    Active,
    /// At least one failed.
    Error,
}

/// What the menu bar icon and the background watchers need to know about the Tunnels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub global: GlobalState,
    pub running: u32,
    /// A Tunnel started from this Mac dies with the app; one in a cluster keeps running.
    pub quit_stops_tunnels: bool,
    /// Some running Tunnel has an idle timeout: the traffic is worth looking at.
    pub needs_idle_watch: bool,
    /// Some saved Tunnel runs in a cluster: its Deployment is worth re-reading.
    pub has_cluster_tunnels: bool,
}

impl Summary {
    pub fn of(tunnels: &[TunnelStatus]) -> Self {
        let active = |t: &&TunnelStatus| t.state.is_active();
        let global = if tunnels
            .iter()
            .any(|t| matches!(t.state, RunState::Failed(_)))
        {
            GlobalState::Error
        } else if tunnels.iter().any(|t| active(&t)) {
            GlobalState::Active
        } else {
            GlobalState::Idle
        };
        Self {
            global,
            running: tunnels.iter().filter(active).count() as u32,
            quit_stops_tunnels: tunnels
                .iter()
                .any(|t| t.state.is_active() && t.spec.placement().ends_with_the_app()),
            // A Forward's idle timeout is the engine's, but its stop is only reported to the app
            // by `enforce_idle_timeout`, so the app has to call it while one runs.
            needs_idle_watch: tunnels
                .iter()
                .any(|t| t.state.is_active() && t.idle_minutes > 0),
            has_cluster_tunnels: tunnels
                .iter()
                .any(|t| t.spec.placement() == Placement::Deployment),
        }
    }
}

/// What `cloudflared` can do for Named Tunnels right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliStatus {
    pub installed: bool,
    /// `cloudflared tunnel login` was done: `cert.pem` exists.
    pub logged_in: bool,
    /// What the certificate was issued for.
    pub account_id: String,
    pub zone_id: String,
    /// When the login happened, seconds since the epoch; 0 when unknown.
    pub since_unix: u64,
    pub cert_path: String,
}

/// Everything one screen refresh needs, read at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub tunnels: Vec<TunnelStatus>,
    pub summary: Summary,
    pub account_id: String,
    pub cloudflared_path: Option<String>,
    /// The path typed in the settings (empty = automatic lookup).
    pub cloudflared_setting: String,
    /// The `cloudflared` in use is the copy this app downloaded (and can update).
    pub cloudflared_downloaded: bool,
    /// The app-wide idle timeout, minutes; 0 = never.
    pub idle_minutes: u32,
    pub cli: CliStatus,
}

/// The Cloudflare side of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listing {
    /// No API token and no `cloudflared` login.
    NotConfigured,
    /// An API token that sees several accounts: one has to be chosen first.
    NeedsAccount(Vec<Account>),
    Api(Vec<RemoteTunnel>),
    /// Through `cloudflared tunnel list`: no health or routes, only whether a connector runs.
    ViaCli(Vec<RemoteTunnel>),
}

/// What `save` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub spec: TunnelSpec,
    /// The edit changed what a running process was started with: it picks it up at its next start.
    pub restart_needed: bool,
}

/// Credentials for one API call. Not `Debug`: it holds a secret.
struct Auth {
    token: String,
    account: String,
    /// Known only for the login certificate, which is bound to one zone.
    zone: Option<String>,
}

/// What one look at a Tunnel's metrics gave.
enum Look {
    NotRunning,
    /// Running, but the metrics could not be read this time.
    Unreadable,
    Read(idle::Reading),
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn typed(token: Option<&str>) -> Option<&str> {
    token.filter(|t| !t.trim().is_empty())
}

/// Time the supervisor is given to end a process before a delete goes on.
const STOP_WAIT: Duration = Duration::from_secs(6);

pub struct Workspace {
    env: Env,
    config: Mutex<Config>,
    /// Shared with the coordinator threads of the Tunnels that serve a cluster Service.
    supervisor: Arc<Mutex<Supervisor>>,
    /// Last known state of each in-cluster Tunnel, by saved id. Filled by `refresh_clusters`, so
    /// `tunnels()` stays instant and never waits on `kubectl`.
    clusters: Mutex<HashMap<String, ClusterState>>,
    /// How long each running Tunnel has been without traffic.
    idle: Mutex<IdleTracker>,
    /// The Forwards: they run in this process, on a thread that starts with the first one.
    forwards: Arc<Forwards>,
    /// The runs of the Tunnels that serve a cluster Service.
    chains: Arc<Chains>,
    /// What the app gave, and wakes the coordinators too.
    notify: Notify,
}

impl Workspace {
    /// `notify` is called from a process thread whenever a state or an address changed.
    pub fn open(env: Env, notify: Notify) -> Result<Self> {
        Self::open_with(env, notify, Forwards::kube)
    }

    /// `forwards` is given the callback the engine thread calls: the app's, and the one that wakes
    /// the coordinators of the Tunnels that serve a cluster Service.
    fn open_with(
        env: Env,
        notify: Notify,
        forwards: impl FnOnce(Notify) -> Forwards,
    ) -> Result<Self> {
        let config = Config::load(&env.config_path)?;
        let bin = env
            .cloudflared(&config.cloudflared_path)
            .unwrap_or_default();
        let chains = Arc::new(Chains::new());
        let notify: Notify = {
            let (chains, app) = (Arc::clone(&chains), notify);
            Arc::new(move || {
                chains.wake();
                app();
            })
        };
        Ok(Self {
            supervisor: Arc::new(Mutex::new(Supervisor::with_notify(
                bin,
                Arc::clone(&notify),
            ))),
            config: Mutex::new(config),
            clusters: Mutex::new(HashMap::new()),
            idle: Mutex::new(IdleTracker::default()),
            forwards: Arc::new(forwards(Arc::clone(&notify))),
            chains,
            notify,
            env,
        })
    }

    /// Like `open`, with the engine's in-memory clusters instead of the real ones.
    #[cfg(test)]
    fn open_in_memory(
        env: Env,
        notify: Notify,
        clusters: HashMap<String, crate::forward::cluster::memory::MemoryCluster>,
        idle_minute: Duration,
    ) -> Result<Self> {
        Self::open_with(env, notify, move |notify| {
            Forwards::with_connector(notify, move || {
                crate::forward::cluster::memory::MemoryConnector {
                    clusters: clusters.clone(),
                }
            })
            .with_minute(idle_minute)
        })
    }

    // MARK: Reading

    /// The name of another saved entry that keeps `port` on this Mac, for the form to warn about.
    /// `except` is the entry being edited, which never conflicts with itself.
    pub fn port_conflict(&self, port: u16, except: Option<&str>) -> Option<String> {
        if port == 0 {
            return None;
        }
        let config = lock(&self.config);
        config
            .tunnels
            .iter()
            .find(|t| Some(t.id.as_str()) != except && t.claimed_local_port() == Some(port))
            .map(|t| t.name.clone())
    }

    /// Saved Tunnels, in config order, with their live state.
    pub fn tunnels(&self) -> Vec<TunnelStatus> {
        let (specs, default_idle) = {
            let config = lock(&self.config);
            (config.tunnels.clone(), config.idle_minutes)
        };
        let clusters = lock(&self.clusters).clone();
        // Read before the supervisor is locked: the coordinators take them in the other order.
        let chains = self.chains.snapshot();
        let supervisor = lock(&self.supervisor);
        specs
            .into_iter()
            .map(|mut spec| {
                let idle_minutes = spec.idle_minutes.unwrap_or(default_idle);
                let placement = spec.placement();
                let forward =
                    (placement == Placement::Forward).then(|| self.forwards.status(&spec.id));
                let mut origin_forward = None;
                let (state, url, logs) = if let Some(status) = &forward {
                    forward_view(&spec, status)
                } else if placement == Placement::Chain {
                    let live = self.forwards.status(&spec.id);
                    let run = chains.get(&spec.id);
                    if let (Some(origin), Some(run)) = (spec.origin.as_mut(), run) {
                        // The port of this run, which a Quick tunnel only learns at its start.
                        origin.local_port = run.local_port;
                    }
                    let (view, shown) = chain_view(
                        &spec,
                        run.map(|r| &r.phase),
                        live,
                        supervisor.status(&spec.id),
                    );
                    origin_forward = Some(shown);
                    view
                } else if placement == Placement::Deployment {
                    cluster_view(&spec, clusters.get(&spec.id))
                } else {
                    local_view(&spec, supervisor.status(&spec.id))
                };
                TunnelStatus {
                    spec,
                    state,
                    url,
                    logs,
                    forward,
                    origin_forward,
                    idle_minutes,
                }
            })
            .collect()
    }

    pub fn snapshot(&self) -> Snapshot {
        let tunnels = self.tunnels();
        let (account_id, setting, idle_minutes) = {
            let config = lock(&self.config);
            (
                config.account_id.clone(),
                config.cloudflared_path.clone(),
                config.idle_minutes,
            )
        };
        let located = self.env.cloudflared(&setting);
        Snapshot {
            summary: Summary::of(&tunnels),
            tunnels,
            account_id,
            cloudflared_downloaded: located
                .as_ref()
                .is_some_and(|p| *p == managed_cloudflared(&self.env.bin_dir())),
            cloudflared_path: located.map(|p| p.display().to_string()),
            cloudflared_setting: setting,
            idle_minutes,
            cli: self.cli_status(),
        }
    }

    fn find(&self, id: &str) -> Result<TunnelSpec> {
        lock(&self.config)
            .tunnels
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or(Error::UnknownTunnel)
    }

    // MARK: Writing the configuration

    /// Clone the configuration, change the clone, write it, and only then swap it in: a failed
    /// write leaves memory and disk as they were.
    fn edit(
        &self,
        change: impl FnOnce(&mut Config) -> std::result::Result<(), ConfigError>,
    ) -> Result<()> {
        self.edit_if_changed(|config| change(config).map(|()| true))
            .map(|_| ())
    }

    /// Like `edit`, for a change that may find nothing to do: it says so by returning `false`, and
    /// then nothing is written.
    fn edit_if_changed(
        &self,
        change: impl FnOnce(&mut Config) -> std::result::Result<bool, ConfigError>,
    ) -> Result<bool> {
        let mut config = lock(&self.config);
        let mut next = config.clone();
        if !change(&mut next)? {
            return Ok(false);
        }
        next.save(&self.env.config_path)?;
        // A Forward that was edited or deleted becomes Inactive; one that did not change runs on.
        self.forwards.replace(&next.tunnels, next.idle_minutes);
        *config = next;
        Ok(true)
    }

    /// Records the spec. A new idle limit starts counting from now.
    fn commit(&self, spec: TunnelSpec) -> Result<()> {
        let idle_changed = self
            .find(&spec.id)
            .is_ok_and(|old| old.idle_minutes != spec.idle_minutes);
        let id = spec.id.clone();
        self.edit(|config| config.upsert(spec))?;
        if idle_changed {
            lock(&self.idle).forget(&id);
        }
        Ok(())
    }
}

impl Drop for Workspace {
    /// The coordinator threads hold the supervisor and the engine: they end with the workspace.
    fn drop(&mut self) {
        self.chains.cancel_all();
    }
}

fn cluster_view(
    spec: &TunnelSpec,
    state: Option<&ClusterState>,
) -> (RunState, Option<String>, Vec<String>) {
    let state = match state {
        None | Some(ClusterState::NotDeployed | ClusterState::Stopped) => RunState::Idle,
        Some(ClusterState::Starting) => RunState::Starting,
        Some(ClusterState::Running) => RunState::Running,
        Some(ClusterState::Failed(detail)) => RunState::Failed(detail.clone()),
    };
    let url = (state == RunState::Running)
        .then(|| spec.public_url())
        .flatten();
    (state, url, Vec::new())
}

fn forward_view(
    spec: &TunnelSpec,
    status: &ForwardStatus,
) -> (RunState, Option<String>, Vec<String>) {
    use crate::forward::RealState;
    if !status.active {
        return (RunState::Idle, None, Vec::new());
    }
    let state = match &status.real {
        Some(RealState::Connected { .. }) => RunState::Running,
        Some(RealState::Error(reason)) => RunState::Failed(reason.to_string()),
        Some(RealState::Reconnecting(_)) | None => RunState::Starting,
    };
    (state, Some(spec.forward.local_address()), Vec::new())
}

/// A chained Tunnel's state is the pair's: `Starting` while the Forward connects and while
/// `cloudflared` comes up, `Running` when `cloudflared` is up, `Failed` when the run ended with a
/// reason. Returns the Forward's status to show beside it: the live one, or the last one before a
/// failure switched it off.
fn chain_view(
    spec: &TunnelSpec,
    phase: Option<&chain::Phase>,
    live: ForwardStatus,
    process: Option<crate::process::Status>,
) -> ((RunState, Option<String>, Vec<String>), ForwardStatus) {
    use chain::Phase;
    match phase {
        // No run: whatever `cloudflared` last did is what there is to show (nothing, once stopped).
        None => (local_view(spec, process), live),
        // Not started yet: what `cloudflared` logged in an earlier run is not about this one.
        Some(Phase::Connecting) => ((RunState::Starting, None, Vec::new()), live),
        Some(Phase::Serving) => (local_view(spec, process), live),
        Some(Phase::Stopping(failure) | Phase::Failed(failure)) => {
            let logs = process.map(|p| p.logs).unwrap_or_default();
            (
                (RunState::Failed(failure.text.clone()), None, logs),
                failure.forward.clone().unwrap_or(live),
            )
        }
    }
}

fn local_view(
    spec: &TunnelSpec,
    status: Option<crate::process::Status>,
) -> (RunState, Option<String>, Vec<String>) {
    let Some(status) = status else {
        return (RunState::Idle, None, Vec::new());
    };
    let state = match status.state {
        State::Starting => RunState::Starting,
        State::Running => RunState::Running,
        State::Stopped => RunState::Idle,
        State::Failed(detail) => RunState::Failed(detail),
    };
    // A stopped Quick Tunnel's address is dead: do not show it.
    // A Managed Tunnel's address is its hostname, known in advance.
    let url = match state {
        RunState::Idle => None,
        RunState::Running => status.url.or_else(|| spec.public_url()),
        _ => status.url,
    };
    (state, url, status.logs)
}

mod account;
mod chain;
mod cluster;
mod forwards;
mod idle_watch;
mod import;
mod lifecycle;
mod save;

#[cfg(test)]
mod chain_tests;
#[cfg(test)]
mod forward_tests;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod tests;
