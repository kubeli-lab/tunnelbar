//! UniFFI bridge between `tunnelbar-core` and the SwiftUI app.
//!
//! Swift sees saved Tunnels with their live state, and the Cloudflare account's named
//! Tunnels. The core has no async runtime: process threads call `TunnelListener::changed`
//! when a state changes; calls that reach the network (`fetch_*`) block, so Swift runs
//! them off the main thread. The Cloudflare API token is passed in per call: Swift keeps
//! it in the Keychain, the core never stores or logs it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use tunnelbar_core::api::pick_zone;
use tunnelbar_core::cli::{self, Cli, CliError};
use tunnelbar_core::{
    ApiError, Client, ClusterState, Config, ConfigError, Health, IdleTracker, InstallError,
    Installer, K8s, Kind, KubeError, Kubectl, ProcessError, Remote, SpecError, State, Supervisor,
    TunnelSpec, discover, idle, locate_cloudflared, locate_kubectl, manage, managed_cloudflared,
};

uniffi::setup_scaffolding!();

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KindView {
    Quick,
    Named,
    Managed,
}

impl From<Kind> for KindView {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Quick => Self::Quick,
            Kind::Named => Self::Named,
            Kind::Managed => Self::Managed,
        }
    }
}

impl From<KindView> for Kind {
    fn from(kind: KindView) -> Self {
        match kind {
            KindView::Quick => Self::Quick,
            KindView::Named => Self::Named,
            KindView::Managed => Self::Managed,
        }
    }
}

/// What the form edits and the panel lists.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SpecView {
    pub id: String,
    pub name: String,
    pub kind: KindView,
    pub target: String,
    pub allowed_mail: Vec<String>,
    /// Managed: public hostname.
    pub hostname: String,
    /// Managed: Cloudflare objects the app created. Empty until the creation succeeded.
    pub account_id: String,
    pub tunnel_id: String,
    pub zone_id: String,
    pub dns_record_id: String,
    /// Managed: the Access application in front of the hostname (empty = none).
    pub access_app_id: String,
    /// Managed: served on purpose with no Access in front.
    pub public: bool,
    /// Managed: run `cloudflared` as a Deployment in this Kubernetes namespace (empty = on this Mac).
    pub k8s_context: String,
    pub k8s_namespace: String,
    /// Named created by the app: its per-tunnel config file.
    pub config_path: String,
    /// Minutes without traffic before this tunnel is stopped; `None` = the app-wide setting,
    /// `Some(0)` = never.
    pub idle_minutes: Option<u32>,
}

impl From<TunnelSpec> for SpecView {
    fn from(spec: TunnelSpec) -> Self {
        Self {
            id: spec.id,
            name: spec.name,
            kind: spec.kind.into(),
            target: spec.target,
            allowed_mail: spec.allowed_mail,
            hostname: spec.hostname,
            account_id: spec.remote.account_id,
            tunnel_id: spec.remote.tunnel_id,
            zone_id: spec.remote.zone_id,
            dns_record_id: spec.remote.dns_record_id,
            access_app_id: spec.remote.access_app_id,
            public: spec.public,
            k8s_context: spec.k8s.context,
            k8s_namespace: spec.k8s.namespace,
            config_path: spec.config_path,
            idle_minutes: spec.idle_minutes,
        }
    }
}

impl From<SpecView> for TunnelSpec {
    fn from(view: SpecView) -> Self {
        Self {
            id: view.id,
            name: view.name,
            kind: view.kind.into(),
            target: view.target,
            allowed_mail: view.allowed_mail,
            hostname: view.hostname,
            public: view.public,
            k8s: K8s {
                context: view.k8s_context,
                namespace: view.k8s_namespace,
            },
            remote: Remote {
                account_id: view.account_id,
                tunnel_id: view.tunnel_id,
                zone_id: view.zone_id,
                dns_record_id: view.dns_record_id,
                access_app_id: view.access_app_id,
            },
            config_path: view.config_path,
            idle_minutes: view.idle_minutes,
        }
    }
}

/// Actual state of a local process. Messages are translated on the Swift side.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum RunState {
    /// Saved, not started (or stopped by the user).
    Idle,
    Starting,
    Running,
    Failed {
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TunnelView {
    pub spec: SpecView,
    pub state: RunState,
    /// Quick Tunnels: the public address once announced.
    pub url: Option<String>,
    /// Last log lines, oldest first.
    pub logs: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HealthView {
    Healthy,
    Degraded,
    Down,
    Inactive,
    Unknown,
}

impl From<Health> for HealthView {
    fn from(health: Health) -> Self {
        match health {
            Health::Healthy => Self::Healthy,
            Health::Degraded => Self::Degraded,
            Health::Down => Self::Down,
            Health::Inactive => Self::Inactive,
            Health::Unknown => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountView {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteTunnelView {
    pub id: String,
    pub name: String,
    pub health: HealthView,
    pub remotely_managed: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RouteView {
    pub hostname: String,
    pub service: String,
}

/// Why a call failed. `detail` is for display; the case picks the translated message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum TunnelbarError {
    #[error("cloudflared not installed")]
    NotInstalled,
    #[error("already running")]
    AlreadyRunning,
    #[error("unknown tunnel")]
    UnknownTunnel,
    #[error("invalid tunnel: {detail}")]
    InvalidSpec { detail: String },
    #[error("config file: {detail}")]
    ConfigFile { detail: String },
    #[error("cannot start: {detail}")]
    StartFailed { detail: String },
    #[error("not logged in to Cloudflare")]
    NotLoggedIn,
    #[error("cloudflared: {detail}")]
    Cli { detail: String },
    #[error("no API token")]
    NoToken,
    #[error("this tunnel has no Access protection")]
    NotProtected,
    #[error("kubectl is not installed")]
    KubectlMissing,
    #[error("kubectl: {detail}")]
    Kube { detail: String },
    #[error("no account selected")]
    NoAccount,
    #[error("token rejected (HTTP {status})")]
    Unauthorized {
        status: u16,
        needs: String,
        reason: String,
    },
    #[error("{detail}")]
    Cloudflare { detail: String },
    #[error("network: {detail}")]
    Network { detail: String },
    #[error("cannot install cloudflared: {detail}")]
    Install { detail: String },
}

impl From<InstallError> for TunnelbarError {
    fn from(e: InstallError) -> Self {
        Self::Install {
            detail: e.to_string(),
        }
    }
}

impl From<ProcessError> for TunnelbarError {
    fn from(e: ProcessError) -> Self {
        match e {
            ProcessError::NotInstalled => Self::NotInstalled,
            ProcessError::AlreadyRunning => Self::AlreadyRunning,
            ProcessError::Spec(s) => s.into(),
            ProcessError::Spawn(io) => Self::StartFailed {
                detail: io.to_string(),
            },
        }
    }
}

impl From<SpecError> for TunnelbarError {
    fn from(e: SpecError) -> Self {
        Self::InvalidSpec {
            detail: e.to_string(),
        }
    }
}

impl From<ConfigError> for TunnelbarError {
    fn from(e: ConfigError) -> Self {
        match e {
            ConfigError::Spec(s) => s.into(),
            other => Self::ConfigFile {
                detail: other.to_string(),
            },
        }
    }
}

impl From<CliError> for TunnelbarError {
    fn from(e: CliError) -> Self {
        match e {
            CliError::NotInstalled => Self::NotInstalled,
            CliError::NotLoggedIn => Self::NotLoggedIn,
            other => Self::Cli {
                detail: other.to_string(),
            },
        }
    }
}

impl From<ApiError> for TunnelbarError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::NoToken => Self::NoToken,
            ApiError::NoAccount => Self::NoAccount,
            ApiError::Unauthorized(status, needs, reason) => Self::Unauthorized {
                status,
                needs: needs.to_owned(),
                reason,
            },
            ApiError::Unreachable(detail) => Self::Network { detail },
            ApiError::Api(detail) | ApiError::BadResponse(detail) => Self::Cloudflare { detail },
        }
    }
}

impl From<KubeError> for TunnelbarError {
    fn from(e: KubeError) -> Self {
        match e {
            KubeError::NotInstalled => Self::KubectlMissing,
            other => Self::Kube {
                detail: other.to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ServiceSource {
    Compose,
    Docker,
    Kubernetes,
}

/// Something found running locally that can be put behind a tunnel, with a suggested name and
/// subdomain.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServiceView {
    pub source: ServiceSource,
    /// Compose project or Kubernetes namespace; empty for a plain container.
    pub group: String,
    pub service: String,
    pub port: u16,
    /// What the tunnel points at.
    pub target: String,
    /// Kubernetes only.
    pub context: String,
    pub namespace: String,
    pub name: String,
    pub hostname: String,
    /// A saved tunnel already points here.
    pub taken: bool,
}

impl From<discover::Found> for ServiceView {
    fn from(f: discover::Found) -> Self {
        Self {
            source: match f.source {
                discover::Source::Compose => ServiceSource::Compose,
                discover::Source::Docker => ServiceSource::Docker,
                discover::Source::Kubernetes => ServiceSource::Kubernetes,
            },
            group: f.group,
            service: f.service,
            port: f.port,
            target: f.target,
            context: f.context,
            namespace: f.namespace,
            name: f.name,
            hostname: f.hostname,
            taken: f.taken,
        }
    }
}

/// What `cloudflared` can do for Named Tunnels right now.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CliStatus {
    pub installed: bool,
    /// `cloudflared tunnel login` was done: `~/.cloudflared/cert.pem` exists.
    pub logged_in: bool,
    /// What the certificate was issued for. Ids are not secrets; the token in the certificate is
    /// only read at the moment of an API call, and never shown.
    pub account_id: String,
    pub zone_id: String,
    /// When the login happened, seconds since the epoch; 0 when unknown.
    pub since_unix: u64,
}

/// A Tunnel of the account as `cloudflared tunnel list` shows it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CliTunnelView {
    pub id: String,
    pub name: String,
    pub created_at: String,
    /// Live connections: 0 = nothing is running it right now.
    pub connections: u32,
}

/// Implemented on the Swift side. Called from a process thread, never the main thread.
#[uniffi::export(callback_interface)]
pub trait TunnelListener: Send + Sync {
    /// A local process changed state or announced its URL: re-read `tunnels()`.
    fn changed(&self);
}

/// What one look at a Tunnel's metrics gave.
enum Look {
    NotRunning,
    /// Running, but the metrics could not be read this time.
    Unreadable,
    Read(idle::Reading),
}

/// Credentials for one API call. Not `Debug`: it holds a secret.
struct Auth {
    token: String,
    account: String,
    /// Known only for the login certificate, which is bound to one zone.
    zone: Option<String>,
}

#[derive(uniffi::Object)]
pub struct Tunnelbar {
    path: PathBuf,
    config: Mutex<Config>,
    supervisor: Mutex<Supervisor>,
    client: Client,
    /// Last known state of each in-cluster Tunnel, by saved id. Filled by `refresh_clusters`, so
    /// `tunnels()` stays instant and never waits on `kubectl`.
    clusters: Mutex<HashMap<String, ClusterState>>,
    /// How long each running Tunnel has been without traffic.
    idle: Mutex<IdleTracker>,
}

impl Tunnelbar {
    fn kubectl(&self) -> Result<Kubectl, TunnelbarError> {
        locate_kubectl()
            .map(Kubectl::new)
            .ok_or(TunnelbarError::KubectlMissing)
    }

    /// One look at a Tunnel's traffic counters.
    fn look(&self, spec: &TunnelSpec, kubectl: Option<&Kubectl>) -> Look {
        if spec.in_cluster() {
            if !matches!(self.clusters().get(&spec.id), Some(ClusterState::Running)) {
                return Look::NotRunning;
            }
            return kubectl
                .and_then(|kubectl| {
                    let name = tunnelbar_core::k8s::resource_name(&spec.remote.tunnel_id).ok()?;
                    idle::parse_metrics(&kubectl.metrics(&spec.k8s, &name).ok()?)
                })
                .map_or(Look::Unreadable, Look::Read);
        }
        match self.supervisor().metrics_port(&spec.id) {
            None => Look::NotRunning,
            Some(port) => idle::fetch_local(port).map_or(Look::Unreadable, Look::Read),
        }
    }

    fn clusters(&self) -> MutexGuard<'_, HashMap<String, ClusterState>> {
        self.clusters.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_cluster(&self, id: &str, state: ClusterState) {
        self.clusters().insert(id.to_owned(), state);
    }

    fn config(&self) -> MutexGuard<'_, Config> {
        self.config.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Where the `cloudflared` this app downloads lives, next to its config.
    fn bin_dir(&self) -> PathBuf {
        self.path
            .parent()
            .map_or_else(|| PathBuf::from("bin"), |p| p.join("bin"))
    }

    fn supervisor(&self) -> MutexGuard<'_, Supervisor> {
        self.supervisor.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The `cloudflared` driver. `~/.cloudflared` is where `cloudflared` itself keeps `cert.pem`;
    /// per-tunnel config files go next to this app's own config.
    fn cli(&self) -> Cli {
        let bin = locate_cloudflared(&self.config().cloudflared_path, &self.bin_dir())
            .unwrap_or_default();
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let config_dir = self
            .path
            .parent()
            .map(|d| d.join("tunnels"))
            .unwrap_or_default();
        Cli::new(bin, home.join(".cloudflared"), config_dir)
    }

    /// Where an API call gets its credentials. The token typed in the settings (kept in the
    /// Keychain by the app) wins; without one, the login certificate's own token is used, with
    /// the account and the single zone the certificate was issued for. That token is read from
    /// the file at each call and never stored.
    fn auth(&self, api_token: Option<String>) -> Result<Auth, TunnelbarError> {
        if let Some(token) = api_token.filter(|t| !t.trim().is_empty()) {
            let account = self.config().account_id.clone();
            if account.is_empty() {
                return Err(TunnelbarError::NoAccount);
            }
            return Ok(Auth {
                token,
                account,
                zone: None,
            });
        }
        let creds = self
            .cli()
            .cert_credentials()
            .ok_or(TunnelbarError::NoToken)?;
        Ok(Auth {
            token: creds.api_token().to_owned(),
            account: creds.account_id.clone(),
            zone: Some(creds.zone_id.clone()),
        })
    }

    /// Best effort: deletes the CNAME `cloudflared tunnel route dns` created, which has no CLI
    /// command. Only a record pointing at this very tunnel is touched.
    fn remove_dns(&self, auth: &Auth, spec: &TunnelSpec) -> bool {
        let content = format!("{}.cfargotunnel.com", spec.remote.tunnel_id);
        let removed = || -> Result<bool, ApiError> {
            let zone = match &auth.zone {
                Some(zone) => zone.clone(),
                None => {
                    let zones = self.client.zones(&auth.token, &auth.account)?;
                    match pick_zone(&spec.hostname, &zones) {
                        Some(zone) => zone.id.clone(),
                        None => return Ok(false),
                    }
                }
            };
            let Some(record) =
                self.client
                    .find_dns(&auth.token, &zone, &spec.hostname, &content)?
            else {
                return Ok(false);
            };
            self.client.delete_dns(&auth.token, &zone, &record)?;
            Ok(true)
        };
        removed().unwrap_or(false)
    }

    fn find(&self, id: &str) -> Result<TunnelSpec, TunnelbarError> {
        self.config()
            .tunnels
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or(TunnelbarError::UnknownTunnel)
    }
}

#[uniffi::export]
impl Tunnelbar {
    /// `config_path`: `None` = `~/Library/Application Support/Tunnelbar/config.toml`.
    #[uniffi::constructor]
    pub fn new(
        config_path: Option<String>,
        listener: Box<dyn TunnelListener>,
    ) -> Result<Arc<Self>, TunnelbarError> {
        let path = config_path.map(PathBuf::from).unwrap_or_else(default_path);
        let config = Config::load(&path)?;
        let bin_dir = path
            .parent()
            .map_or_else(|| PathBuf::from("bin"), |p| p.join("bin"));
        let bin = locate_cloudflared(&config.cloudflared_path, &bin_dir).unwrap_or_default();
        let listener: Arc<dyn TunnelListener> = Arc::from(listener);
        let supervisor = Supervisor::with_notify(bin, Arc::new(move || listener.changed()));
        Ok(Arc::new(Self {
            path,
            config: Mutex::new(config),
            supervisor: Mutex::new(supervisor),
            client: Client::new(),
            clusters: Mutex::new(HashMap::new()),
            idle: Mutex::new(IdleTracker::default()),
        }))
    }

    /// Saved Tunnels, in config order, with their live state.
    pub fn tunnels(&self) -> Vec<TunnelView> {
        let specs = self.config().tunnels.clone();
        let supervisor = self.supervisor();
        specs
            .into_iter()
            .map(|spec| {
                if spec.in_cluster() {
                    let state = match self.clusters().get(&spec.id) {
                        None | Some(ClusterState::NotDeployed | ClusterState::Stopped) => {
                            RunState::Idle
                        }
                        Some(ClusterState::Starting) => RunState::Starting,
                        Some(ClusterState::Running) => RunState::Running,
                        Some(ClusterState::Failed(detail)) => RunState::Failed {
                            detail: detail.clone(),
                        },
                    };
                    let url = matches!(state, RunState::Running)
                        .then(|| spec.public_url())
                        .flatten();
                    return TunnelView {
                        spec: spec.into(),
                        state,
                        url,
                        logs: Vec::new(),
                    };
                }
                let status = supervisor.status(&spec.id);
                let (state, url, logs) = match status {
                    None => (RunState::Idle, None, Vec::new()),
                    Some(s) => {
                        let state = match s.state {
                            State::Starting => RunState::Starting,
                            State::Running => RunState::Running,
                            State::Stopped => RunState::Idle,
                            State::Failed(detail) => RunState::Failed { detail },
                        };
                        // A stopped Quick Tunnel's address is dead: do not show it.
                        // A Managed Tunnel's address is its hostname, known in advance.
                        let url = match state {
                            RunState::Idle => None,
                            RunState::Running => s.url.or_else(|| spec.public_url()),
                            _ => s.url,
                        };
                        (state, url, s.logs)
                    }
                };
                TunnelView {
                    spec: spec.into(),
                    state,
                    url,
                    logs,
                }
            })
            .collect()
    }

    pub fn cloudflared_path(&self) -> Option<String> {
        let configured = self.config().cloudflared_path.clone();
        locate_cloudflared(&configured, &self.bin_dir()).map(|p| p.display().to_string())
    }

    /// The `cloudflared` in use is the copy this app downloaded (and can update).
    pub fn cloudflared_is_downloaded(&self) -> bool {
        let configured = self.config().cloudflared_path.clone();
        locate_cloudflared(&configured, &self.bin_dir())
            .is_some_and(|p| p == managed_cloudflared(&self.bin_dir()))
    }

    /// The link that opens Cloudflare's "create API token" page with Tunnelbar's permissions
    /// ticked. The scope is chosen in the dashboard.
    pub fn token_template_url(&self) -> String {
        tunnelbar_core::token::template_url()
    }

    /// Downloads the latest `cloudflared` from Cloudflare's GitHub release, checks it and keeps it
    /// next to this app's config. Returns its version line. Network: call off the main thread.
    pub fn install_cloudflared(&self) -> Result<String, TunnelbarError> {
        let dir = self.bin_dir();
        let version = Installer::official()?.install(&dir)?;
        let configured = self.config().cloudflared_path.clone();
        let bin = locate_cloudflared(&configured, &dir).unwrap_or_default();
        self.supervisor().set_binary(bin);
        Ok(version)
    }

    pub fn account_id(&self) -> String {
        self.config().account_id.clone()
    }

    /// Quick and Named Tunnels. A Managed Tunnel is created with `create_managed`.
    pub fn save(&self, spec: SpecView) -> Result<(), TunnelbarError> {
        if spec.kind == KindView::Managed {
            return Err(TunnelbarError::InvalidSpec {
                detail: "a managed tunnel is created with create_managed".into(),
            });
        }
        if spec.kind == KindView::Named && !spec.tunnel_id.is_empty() {
            return Err(TunnelbarError::InvalidSpec {
                detail: "a driven named tunnel is created with create_named".into(),
            });
        }
        let mut config = self.config();
        let mut next = config.clone();
        next.upsert(spec.into())?;
        next.save(&self.path)?;
        *config = next;
        Ok(())
    }

    /// Removes the saved Tunnel from this app only. A Managed Tunnel stays in Cloudflare:
    /// use `delete_managed` to delete it there too.
    pub fn delete(&self, id: String) -> Result<(), TunnelbarError> {
        self.supervisor().stop(&id);
        let mut config = self.config();
        let mut next = config.clone();
        if next.remove(&id) {
            next.save(&self.path)?;
            *config = next;
        }
        drop(config);
        self.supervisor().forget(&id);
        Ok(())
    }

    /// `api_token` is only used by Managed Tunnels, to fetch the token `cloudflared` runs with
    /// (network: blocks, call off the main thread). That token goes to the process through its
    /// environment and is never stored.
    pub fn start(&self, id: String, api_token: Option<String>) -> Result<(), TunnelbarError> {
        let spec = self.find(&id)?;
        // A new run gets its whole idle timeout, whatever the previous one had counted.
        self.idle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .forget(&id);
        if spec.kind != Kind::Managed {
            self.supervisor().start(&spec)?;
            return Ok(());
        }
        // A public hostname with nothing in front of it never starts by accident.
        if spec.unprotected() {
            return Err(TunnelbarError::NotProtected);
        }
        let auth = self.auth(api_token)?;
        let r = &spec.remote;
        let run_token = self
            .client
            .run_token(&auth.token, &r.account_id, &r.tunnel_id)?;
        if spec.in_cluster() {
            // The token goes into a Secret in the namespace, through kubectl's standard input.
            let name = tunnelbar_core::k8s::resource_name(&r.tunnel_id)?;
            self.kubectl()?.apply(&spec.k8s, &name, &run_token, 1)?;
            self.set_cluster(&id, ClusterState::Starting);
            return Ok(());
        }
        self.supervisor()
            .start_with_env(&spec, &[("TUNNEL_TOKEN", run_token.as_str())])?;
        Ok(())
    }

    pub fn stop(&self, id: String) {
        self.supervisor().stop(&id);
    }

    /// Stops an in-cluster Tunnel: scales its Deployment to zero. The Deployment and its Secret
    /// stay, so starting again is instant. Network: blocks, call off the main thread.
    pub fn stop_in_cluster(&self, id: String) -> Result<(), TunnelbarError> {
        let spec = self.find(&id)?;
        let name = tunnelbar_core::k8s::resource_name(&spec.remote.tunnel_id)?;
        match self.kubectl()?.scale(&spec.k8s, &name, 0) {
            Ok(()) => {}
            // Never deployed: already stopped.
            Err(KubeError::Failed(m)) if m.contains("NotFound") || m.contains("not found") => {}
            Err(e) => return Err(e.into()),
        }
        self.set_cluster(&id, ClusterState::Stopped);
        Ok(())
    }

    /// Re-reads what each in-cluster Tunnel's Deployment is doing. Returns whether anything
    /// changed, so Swift reloads only then. Network: blocks, call off the main thread.
    pub fn refresh_clusters(&self) -> bool {
        let specs: Vec<TunnelSpec> = self
            .config()
            .tunnels
            .iter()
            .filter(|s| s.in_cluster())
            .cloned()
            .collect();
        let Ok(kubectl) = self.kubectl() else {
            return false;
        };
        let mut changed = false;
        for spec in specs {
            let state = tunnelbar_core::k8s::resource_name(&spec.remote.tunnel_id)
                .and_then(|name| kubectl.state(&spec.k8s, &name))
                .unwrap_or_else(|e| ClusterState::Failed(e.to_string()));
            if self.clusters().insert(spec.id.clone(), state.clone()) != Some(state) {
                changed = true;
            }
        }
        changed
    }

    /// The last lines the in-cluster pod wrote. Network: blocks, call off the main thread.
    pub fn cluster_logs(&self, id: String) -> Vec<String> {
        let Ok(spec) = self.find(&id) else {
            return Vec::new();
        };
        let Ok(name) = tunnelbar_core::k8s::resource_name(&spec.remote.tunnel_id) else {
            return Vec::new();
        };
        self.kubectl()
            .and_then(|k| k.logs(&spec.k8s, &name, 200).map_err(Into::into))
            .unwrap_or_default()
    }

    /// The domain new subdomains go under. Taken from the saved Domain tunnels first (they share
    /// one), otherwise asked to Cloudflare: the zone of the cloudflared login, or the only zone of
    /// the account when a settings token is used. Empty when unknown.
    /// Network: blocks, call off the main thread.
    pub fn suggest_domain(&self, api_token: Option<String>) -> String {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for spec in self
            .config()
            .tunnels
            .iter()
            .filter(|s| s.kind == Kind::Managed)
        {
            if let Some((_, domain)) = spec.hostname.split_once('.') {
                match counts.iter_mut().find(|(d, _)| d == domain) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((domain.to_owned(), 1)),
                }
            }
        }
        if let Some((domain, _)) = counts.into_iter().max_by_key(|(_, n)| *n) {
            return domain;
        }
        let Ok(auth) = self.auth(api_token) else {
            return String::new();
        };
        match &auth.zone {
            Some(zone) => self.client.zone_name(&auth.token, zone).unwrap_or_default(),
            None => match self.client.zones(&auth.token, &auth.account) {
                Ok(zones) if zones.len() == 1 => zones[0].name.clone(),
                _ => String::new(),
            },
        }
    }

    /// Docker (Compose) containers publishing a port on this Mac and Kubernetes Services of the
    /// current context, each with a suggested name and subdomain under `base_domain`. Both
    /// lookups run at once and give up after a few seconds. Call off the main thread.
    pub fn detect_services(&self, base_domain: String) -> Vec<ServiceView> {
        let (docker, kube) = std::thread::scope(|scope| {
            let docker = scope.spawn(|| {
                discover::locate_docker()
                    .map(|bin| discover::detect_docker(&bin))
                    .unwrap_or_default()
            });
            let kube = scope.spawn(|| {
                locate_kubectl()
                    .map(|bin| discover::detect_kubernetes(Kubectl::new(bin)))
                    .unwrap_or_default()
            });
            (
                docker.join().unwrap_or_default(),
                kube.join().unwrap_or_default(),
            )
        });
        let mut found: Vec<discover::Found> = docker.into_iter().chain(kube).collect();
        let existing = self.config().tunnels.clone();
        discover::suggest(&mut found, &existing, &base_domain);
        found.into_iter().map(Into::into).collect()
    }

    /// Minutes without traffic after which a running Tunnel is stopped; 0 = never.
    pub fn idle_timeout_minutes(&self) -> u32 {
        self.config().idle_minutes
    }

    pub fn set_idle_timeout_minutes(&self, minutes: u32) -> Result<(), TunnelbarError> {
        let mut config = self.config();
        let mut next = config.clone();
        next.idle_minutes = minutes;
        next.save(&self.path)?;
        *config = next;
        drop(config);
        // A new limit starts counting from now.
        self.idle.lock().unwrap_or_else(|e| e.into_inner()).clear();
        Ok(())
    }

    /// Looks at the traffic of every running Tunnel and stops the ones that carried none for the
    /// whole idle timeout. Returns the names of the Tunnels it stopped. Call it every half minute
    /// or so. Network (it asks the cluster for pod metrics): call off the main thread.
    pub fn enforce_idle_timeout(&self) -> Vec<String> {
        let (default_minutes, specs) = {
            let config = self.config();
            (config.idle_minutes, config.tunnels.clone())
        };
        let mut tracker = self.idle.lock().unwrap_or_else(|e| e.into_inner());
        let kubectl = locate_kubectl()
            .map(|bin| Kubectl::new(bin).with_timeout(std::time::Duration::from_secs(6)));
        let mut stopped = Vec::new();
        for spec in specs {
            // The tunnel's own timeout, else the app-wide one; none = this tunnel never idles out.
            let Some(limit) = spec.idle_limit(default_minutes) else {
                tracker.forget(&spec.id);
                continue;
            };
            let reading = match self.look(&spec, kubectl.as_ref()) {
                Look::NotRunning => {
                    tracker.forget(&spec.id);
                    continue;
                }
                // A reading that could not be taken is never a reason to stop: no guessing.
                Look::Unreadable => continue,
                Look::Read(reading) => reading,
            };
            if tracker.observe(&spec.id, reading, std::time::Instant::now()) >= limit {
                tracker.forget(&spec.id);
                // Release the tracker while the (slow) stop runs.
                drop(tracker);
                if spec.in_cluster() {
                    let _ = self.stop_in_cluster(spec.id.clone());
                } else {
                    self.supervisor().stop(&spec.id);
                }
                stopped.push(spec.name.clone());
                tracker = self.idle.lock().unwrap_or_else(|e| e.into_inner());
            }
        }
        stopped
    }

    /// Sets (or, with `None`, clears) the idle timeout of one saved tunnel. Local: no network.
    pub fn set_tunnel_idle(&self, id: String, minutes: Option<u32>) -> Result<(), TunnelbarError> {
        let mut spec = self.find(&id)?;
        spec.idle_minutes = minutes;
        let mut config = self.config();
        let mut next = config.clone();
        next.upsert(spec)?;
        next.save(&self.path)?;
        *config = next;
        drop(config);
        // A new limit starts counting from now.
        self.idle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .forget(&id);
        Ok(())
    }

    pub fn kubectl_installed(&self) -> bool {
        locate_kubectl().is_some()
    }

    /// kubeconfig contexts. Network-free but runs a process: call off the main thread.
    pub fn kube_contexts(&self) -> Result<Vec<String>, TunnelbarError> {
        Ok(self.kubectl()?.contexts()?)
    }

    /// Namespaces of a cluster (empty context = the current one). Network: call off the main thread.
    pub fn kube_namespaces(&self, context: String) -> Result<Vec<String>, TunnelbarError> {
        Ok(self.kubectl()?.namespaces(&context)?)
    }

    /// The path typed in the settings (empty = automatic lookup).
    pub fn cloudflared_setting(&self) -> String {
        self.config().cloudflared_path.clone()
    }

    /// Sets the `cloudflared` binary; empty = automatic lookup.
    pub fn set_cloudflared_path(&self, path: String) -> Result<(), TunnelbarError> {
        let mut config = self.config();
        let mut next = config.clone();
        next.cloudflared_path = path.trim().to_owned();
        next.save(&self.path)?;
        let bin = locate_cloudflared(&next.cloudflared_path, &self.bin_dir()).unwrap_or_default();
        *config = next;
        drop(config);
        self.supervisor().set_binary(bin);
        Ok(())
    }

    /// Sets the Cloudflare account whose named Tunnels are listed.
    pub fn set_account(&self, account_id: String) -> Result<(), TunnelbarError> {
        let mut config = self.config();
        let mut next = config.clone();
        next.account_id = account_id.trim().to_owned();
        next.save(&self.path)?;
        *config = next;
        Ok(())
    }

    /// Creates the Tunnel in the Cloudflare account, publishes `hostname` → `service`, adds the DNS
    /// record, then saves it. Nothing is left in Cloudflare if a step fails.
    /// Network: blocks, call off the main thread.
    pub fn create_managed(
        &self,
        api_token: Option<String>,
        spec: SpecView,
    ) -> Result<SpecView, TunnelbarError> {
        let mut spec: TunnelSpec = spec.into();
        spec.kind = Kind::Managed;
        spec.allowed_mail = clean_mails(spec.allowed_mail);
        spec.public = spec.public && spec.allowed_mail.is_empty();
        spec.hostname = spec.hostname.trim().to_lowercase();
        spec.validate()?;
        spec.check_access()?;
        let auth = self.auth(api_token)?;
        let created = manage::create(
            &self.client,
            &auth.token,
            &auth.account,
            auth.zone.as_deref(),
            &spec,
        )?;
        let mut config = self.config();
        let mut next = config.clone();
        let saved = next
            .upsert(created.clone())
            .and_then(|()| next.save(&self.path));
        if let Err(e) = saved {
            // The Tunnel exists in Cloudflare but could not be recorded: do not leave it orphaned.
            drop(config);
            let _ = manage::delete(&self.client, &auth.token, &created);
            return Err(e.into());
        }
        *config = next;
        Ok(created.into())
    }

    /// Sets who may open a Managed Tunnel's hostname: creates the Cloudflare Access application
    /// that lets only `mails` in, or updates it. No emails plus `public` removes the protection;
    /// no emails and not `public` is refused, so a tunnel is never left open by omission.
    /// Network: blocks, call off the main thread.
    pub fn protect_managed(
        &self,
        api_token: Option<String>,
        id: String,
        mails: Vec<String>,
        public: bool,
    ) -> Result<SpecView, TunnelbarError> {
        let mut spec = self.find(&id)?;
        if spec.kind != Kind::Managed {
            return Err(TunnelbarError::UnknownTunnel);
        }
        spec.allowed_mail = clean_mails(mails);
        spec.public = public && spec.allowed_mail.is_empty();
        spec.validate()?;
        spec.check_access()?;
        let auth = self.auth(api_token)?;
        spec.remote.access_app_id =
            manage::protect(&self.client, &auth.token, &spec, &spec.allowed_mail)?;
        let mut config = self.config();
        let mut next = config.clone();
        next.upsert(spec.clone())?;
        next.save(&self.path)?;
        *config = next;
        Ok(spec.into())
    }

    /// Points a Managed Tunnel's hostname at another local service.
    /// Network: blocks, call off the main thread.
    pub fn update_managed(
        &self,
        api_token: Option<String>,
        id: String,
        service: String,
    ) -> Result<(), TunnelbarError> {
        let mut spec = self.find(&id)?;
        spec.target = service.trim().to_owned();
        spec.validate()?;
        let auth = self.auth(api_token)?;
        manage::update_service(&self.client, &auth.token, &spec, &spec.target)?;
        let mut config = self.config();
        let mut next = config.clone();
        next.upsert(spec)?;
        next.save(&self.path)?;
        *config = next;
        Ok(())
    }

    /// Stops a Managed Tunnel, deletes its DNS record and the Tunnel in Cloudflare, then forgets it.
    /// If Cloudflare refuses, the saved Tunnel is kept so the deletion can be retried.
    /// Network: blocks, call off the main thread.
    pub fn delete_managed(
        &self,
        api_token: Option<String>,
        id: String,
    ) -> Result<(), TunnelbarError> {
        let spec = self.find(&id)?;
        let auth = self.auth(api_token)?;
        self.supervisor().stop(&id);
        // Let the process end first: Cloudflare refuses to delete a Tunnel with live connections.
        for _ in 0..60 {
            let active = self
                .supervisor()
                .status(&id)
                .is_some_and(|s| s.state.is_active());
            if !active {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if spec.in_cluster() {
            // Before the Cloudflare side: a Deployment left running would crash-loop on a token
            // for a Tunnel that no longer exists. If the cluster is unreachable the deletion stops
            // here and can be retried.
            let name = tunnelbar_core::k8s::resource_name(&spec.remote.tunnel_id)?;
            self.kubectl()?.delete(&spec.k8s, &name)?;
            self.clusters().remove(&id);
        }
        manage::delete(&self.client, &auth.token, &spec)?;
        self.delete(id)
    }

    pub fn cli_status(&self) -> CliStatus {
        let cli = self.cli();
        let info = cli.login_info();
        CliStatus {
            installed: self.cloudflared_path().is_some(),
            logged_in: cli.logged_in(),
            account_id: info
                .as_ref()
                .map(|i| i.account_id.clone())
                .unwrap_or_default(),
            zone_id: info.as_ref().map(|i| i.zone_id.clone()).unwrap_or_default(),
            since_unix: info.map_or(0, |i| i.since_unix),
        }
    }

    /// The account's Tunnels through the login certificate (no API token needed).
    /// Network: blocks, call off the main thread.
    pub fn cli_tunnels(&self) -> Result<Vec<CliTunnelView>, TunnelbarError> {
        Ok(self
            .cli()
            .list_tunnels()?
            .into_iter()
            .map(|t| CliTunnelView {
                id: t.id,
                name: t.name,
                created_at: t.created_at,
                connections: t.connections,
            })
            .collect())
    }

    /// Runs `cloudflared tunnel login`: the browser opens and this returns once a domain was
    /// authorized (up to 5 minutes). Network: blocks, call off the main thread.
    pub fn cli_login(&self) -> Result<(), TunnelbarError> {
        Ok(self.cli().login()?)
    }

    /// Deletes `cert.pem`. Running tunnels are unaffected; creating or deleting one needs a new login.
    pub fn cli_logout(&self) -> Result<(), TunnelbarError> {
        Ok(self.cli().logout()?)
    }

    /// Named Tunnel, driven by the CLI: `tunnel create`, a config file, `tunnel route dns`; then saves it.
    /// Nothing is left in Cloudflare if a step fails. Network: blocks, call off the main thread.
    pub fn create_named(&self, spec: SpecView) -> Result<SpecView, TunnelbarError> {
        let mut spec: TunnelSpec = spec.into();
        spec.kind = Kind::Named;
        spec.allowed_mail.clear();
        spec.hostname = spec.hostname.trim().to_lowercase();
        // Validated as a driven tunnel with a placeholder id: the real one exists after `create`.
        let mut probe = spec.clone();
        probe.remote.tunnel_id = "0".into();
        probe.validate()?;
        let cli = self.cli();
        let created =
            cli::create_named(&cli, spec.name.trim(), &spec.hostname, spec.target.trim())?;
        spec.remote.tunnel_id = created.tunnel_id.clone();
        spec.config_path = created.config_path.display().to_string();
        let mut config = self.config();
        let mut next = config.clone();
        if let Err(e) = next
            .upsert(spec.clone())
            .and_then(|()| next.save(&self.path))
        {
            drop(config);
            let _ = cli.delete_tunnel(&created.tunnel_id);
            cli.remove_files(&created.tunnel_id);
            return Err(e.into());
        }
        *config = next;
        Ok(spec.into())
    }

    /// Rewrites a driven Named Tunnel's config for another local service. Local only: a running
    /// tunnel picks it up at its next start.
    pub fn update_named(&self, id: String, service: String) -> Result<(), TunnelbarError> {
        let mut spec = self.find(&id)?;
        spec.target = service.trim().to_owned();
        spec.validate()?;
        self.cli()
            .write_config(&spec.remote.tunnel_id, &spec.hostname, &spec.target)?;
        let mut config = self.config();
        let mut next = config.clone();
        next.upsert(spec)?;
        next.save(&self.path)?;
        *config = next;
        Ok(())
    }

    /// Stops the tunnel, deletes it in Cloudflare (`tunnel delete -f`), removes its files, forgets it.
    /// The DNS record has no CLI command: with an API token it is removed too. Returns whether it was.
    /// If Cloudflare refuses, the saved tunnel is kept. Network: blocks, call off the main thread.
    pub fn delete_named(
        &self,
        id: String,
        api_token: Option<String>,
    ) -> Result<bool, TunnelbarError> {
        let spec = self.find(&id)?;
        self.supervisor().stop(&id);
        for _ in 0..60 {
            if !self
                .supervisor()
                .status(&id)
                .is_some_and(|s| s.state.is_active())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let cli = self.cli();
        if !cli.logged_in() {
            return Err(TunnelbarError::NotLoggedIn);
        }
        // The settings token, else the login certificate's: either one can remove the record.
        let dns_removed = self
            .auth(api_token)
            .is_ok_and(|auth| self.remove_dns(&auth, &spec));
        cli.delete_tunnel(&spec.remote.tunnel_id)?;
        cli.remove_files(&spec.remote.tunnel_id);
        self.delete(id)?;
        Ok(dns_removed)
    }

    /// Ends every process this app started. Call before quitting.
    pub fn shutdown(&self) {
        self.supervisor().stop_all();
    }

    /// The accounts the settings token can see. Without one, the login certificate's own account.
    /// Network: blocks, call off the main thread.
    pub fn fetch_accounts(
        &self,
        api_token: Option<String>,
    ) -> Result<Vec<AccountView>, TunnelbarError> {
        if let Some(token) = api_token.filter(|t| !t.trim().is_empty()) {
            return Ok(self
                .client
                .accounts(&token)?
                .into_iter()
                .map(|a| AccountView {
                    id: a.id,
                    name: a.name,
                })
                .collect());
        }
        let creds = self
            .cli()
            .cert_credentials()
            .ok_or(TunnelbarError::NoToken)?;
        Ok(vec![AccountView {
            id: creds.account_id.clone(),
            name: String::new(),
        }])
    }

    /// Network: blocks, call off the main thread.
    pub fn fetch_remote_tunnels(
        &self,
        api_token: Option<String>,
    ) -> Result<Vec<RemoteTunnelView>, TunnelbarError> {
        let auth = self.auth(api_token)?;
        Ok(self
            .client
            .tunnels(&auth.token, &auth.account)?
            .into_iter()
            .map(|t| RemoteTunnelView {
                id: t.id,
                name: t.name,
                health: t.health.into(),
                remotely_managed: t.remotely_managed,
                created_at: t.created_at,
            })
            .collect())
    }

    /// Network: blocks, call off the main thread.
    pub fn fetch_routes(
        &self,
        api_token: Option<String>,
        tunnel_id: String,
    ) -> Result<Vec<RouteView>, TunnelbarError> {
        let auth = self.auth(api_token)?;
        Ok(self
            .client
            .routes(&auth.token, &auth.account, &tunnel_id)?
            .into_iter()
            .map(|r| RouteView {
                hostname: r.hostname,
                service: r.service,
            })
            .collect())
    }
}

/// Trimmed, no blanks, no duplicates.
fn clean_mails(mails: Vec<String>) -> Vec<String> {
    let mut clean: Vec<String> = Vec::new();
    for mail in mails.into_iter().map(|m| m.trim().to_owned()) {
        if !mail.is_empty() && !clean.contains(&mail) {
            clean.push(mail);
        }
    }
    clean
}

fn default_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join("Library/Application Support/Tunnelbar/config.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Silent;
    impl TunnelListener for Silent {
        fn changed(&self) {}
    }

    /// A config holding one Managed Tunnel as saved before Access existed: no Access app, not public.
    fn unprotected_config() -> (PathBuf, Arc<Tunnelbar>) {
        // One directory per test: they run in parallel and each removes its own.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tunnelbar-ffi-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(
            &path,
            r#"
[[tunnel]]
id = "m1"
name = "multica"
kind = "managed"
target = "http://localhost:13000"
hostname = "multica.example.com"
[tunnel.remote]
account_id = "abc123"
tunnel_id = "1a2b-3c"
zone_id = "beef01"
dns_record_id = "fe01"
"#,
        )
        .unwrap();
        let core =
            Tunnelbar::new(Some(path.to_string_lossy().into_owned()), Box::new(Silent)).unwrap();
        (dir, core)
    }

    #[test]
    fn an_unprotected_managed_tunnel_never_starts() {
        let (dir, core) = unprotected_config();
        // No token and no network involved: the refusal comes first.
        let result = core.start("m1".into(), Some("any-token".into()));
        assert!(
            matches!(result, Err(TunnelbarError::NotProtected)),
            "{result:?}"
        );
        assert!(!core.tunnels()[0].spec.public);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn protection_needs_emails_or_an_explicit_public_choice() {
        let (dir, core) = unprotected_config();
        let result = core.protect_managed(
            Some("any-token".into()),
            "m1".into(),
            vec!["  ".into()],
            false,
        );
        assert!(
            matches!(result, Err(TunnelbarError::InvalidSpec { .. })),
            "{result:?}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_tunnel_can_have_its_own_idle_timeout_and_give_it_back() {
        let (dir, core) = unprotected_config();
        assert_eq!(core.idle_timeout_minutes(), 30);
        assert_eq!(core.tunnels()[0].spec.idle_minutes, None);
        core.set_tunnel_idle("m1".into(), Some(0)).unwrap();
        assert_eq!(core.tunnels()[0].spec.idle_minutes, Some(0));
        // It is on disk: a new core reading the same file sees it.
        let path = dir.join("config.toml");
        let again =
            Tunnelbar::new(Some(path.to_string_lossy().into_owned()), Box::new(Silent)).unwrap();
        assert_eq!(again.tunnels()[0].spec.idle_minutes, Some(0));
        // The app-wide setting is separate and left alone.
        core.set_idle_timeout_minutes(10).unwrap();
        assert_eq!(core.tunnels()[0].spec.idle_minutes, Some(0));
        core.set_tunnel_idle("m1".into(), None).unwrap();
        assert_eq!(core.tunnels()[0].spec.idle_minutes, None);
        assert!(matches!(
            core.set_tunnel_idle("nope".into(), Some(5)),
            Err(TunnelbarError::UnknownTunnel)
        ));
        let _ = std::fs::remove_dir_all(dir);
    }
}
