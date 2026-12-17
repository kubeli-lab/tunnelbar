//! UniFFI bridge between `tunnelbar-core` and the SwiftUI app.
//!
//! Swift sees saved Tunnels with their live state, and the Cloudflare account's Tunnels. This
//! crate only translates: records for Swift, errors for the UI, a listener for process threads.
//! What the app does lives in `tunnelbar_core::Workspace`. The core has no async runtime: process
//! threads call `TunnelListener::changed` when a state changes; calls that reach the network or
//! run `kubectl` block, so Swift runs them off the main thread. The Cloudflare API token is
//! passed in per call: Swift keeps it in a file (mode 0600), the core never stores or logs it.

use std::sync::Arc;

use tunnelbar_core::api::{Account, RemoteTunnel, Route};
use tunnelbar_core::cli::CliError;
use tunnelbar_core::entries;
use tunnelbar_core::workspace::{self, GlobalState, Listing, RunState as CoreRunState};
use tunnelbar_core::{
    ApiError, ConfigError, Env, Health, InstallError, K8s, Kind, KubeError, Problem, ProcessError,
    Remote, SpecError, TunnelSpec, Workspace, discover, idle,
};

uniffi::setup_scaffolding!();

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KindView {
    Quick,
    Named,
    Managed,
}

/// A Forward: a saved entry the app does not list yet.
// Issue #11 gives the app a Forward case; until then the bridge leaves these entries out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotShownYet;

impl TryFrom<Kind> for KindView {
    type Error = NotShownYet;

    fn try_from(kind: Kind) -> std::result::Result<Self, NotShownYet> {
        match kind {
            Kind::Quick => Ok(Self::Quick),
            Kind::Named => Ok(Self::Named),
            Kind::Managed => Ok(Self::Managed),
            Kind::Forward => Err(NotShownYet),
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

impl TryFrom<TunnelSpec> for SpecView {
    type Error = NotShownYet;

    fn try_from(spec: TunnelSpec) -> std::result::Result<Self, NotShownYet> {
        Ok(Self {
            id: spec.id,
            name: spec.name,
            kind: spec.kind.try_into()?,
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
        })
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
            // The app has no Forward to send yet.
            forward: Default::default(),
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
    /// Minutes without traffic before it is stopped (its own setting, else the app-wide one);
    /// 0 = never.
    pub idle_minutes: u32,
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
    /// `cloudflared tunnel login` was done: the certificate exists.
    pub logged_in: bool,
    /// What the certificate was issued for. Ids are not secrets; the token in the certificate is
    /// only read at the moment of an API call, and never shown.
    pub account_id: String,
    pub zone_id: String,
    /// When the login happened, seconds since the epoch; 0 when unknown.
    pub since_unix: u64,
    pub cert_path: String,
}

/// Implemented on the Swift side. Called from a process thread, never the main thread.
#[uniffi::export(callback_interface)]
pub trait TunnelListener: Send + Sync {
    /// A local process changed state or announced its URL: re-read `tunnels()`.
    fn changed(&self);
}

/// Error cases of the core, one for one with the messages the UI translates.
impl From<workspace::Error> for TunnelbarError {
    fn from(e: workspace::Error) -> Self {
        use workspace::Error as E;
        match e {
            E::UnknownTunnel => Self::UnknownTunnel,
            E::NotProtected => Self::NotProtected,
            E::KubectlMissing => Self::KubectlMissing,
            E::NoToken => Self::NoToken,
            E::NoAccount => Self::NoAccount,
            E::NotLoggedIn => Self::NotLoggedIn,
            E::Invalid(detail) => Self::InvalidSpec { detail },
            E::Process(e) => e.into(),
            E::Spec(e) => e.into(),
            E::Config(e) => e.into(),
            E::Cli(e) => e.into(),
            E::Api(e) => e.into(),
            E::Kube(e) => e.into(),
            E::Install(e) => e.into(),
            // Typed in the next change of the bridge.
            E::Discovery(e) => Self::Kube {
                detail: e.to_string(),
            },
        }
    }
}

impl From<CoreRunState> for RunState {
    fn from(state: CoreRunState) -> Self {
        match state {
            CoreRunState::Idle => Self::Idle,
            CoreRunState::Starting => Self::Starting,
            CoreRunState::Running => Self::Running,
            CoreRunState::Failed(detail) => Self::Failed { detail },
        }
    }
}

impl From<RunState> for CoreRunState {
    fn from(state: RunState) -> Self {
        match state {
            RunState::Idle => Self::Idle,
            RunState::Starting => Self::Starting,
            RunState::Running => Self::Running,
            RunState::Failed { detail } => Self::Failed(detail),
        }
    }
}

impl TryFrom<workspace::TunnelStatus> for TunnelView {
    type Error = NotShownYet;

    fn try_from(t: workspace::TunnelStatus) -> std::result::Result<Self, NotShownYet> {
        Ok(Self {
            spec: t.spec.try_into()?,
            state: t.state.into(),
            url: t.url,
            logs: t.logs,
            idle_minutes: t.idle_minutes,
        })
    }
}

impl From<TunnelView> for workspace::TunnelStatus {
    fn from(t: TunnelView) -> Self {
        Self {
            spec: t.spec.into(),
            state: t.state.into(),
            url: t.url,
            logs: t.logs,
            // `entries::merge` does not read it.
            forward: None,
            idle_minutes: t.idle_minutes,
        }
    }
}

impl From<RemoteTunnel> for RemoteTunnelView {
    fn from(t: RemoteTunnel) -> Self {
        Self {
            id: t.id,
            name: t.name,
            health: t.health.into(),
            remotely_managed: t.remotely_managed,
            created_at: t.created_at,
        }
    }
}

impl From<HealthView> for Health {
    fn from(health: HealthView) -> Self {
        match health {
            HealthView::Healthy => Self::Healthy,
            HealthView::Degraded => Self::Degraded,
            HealthView::Down => Self::Down,
            HealthView::Inactive => Self::Inactive,
            HealthView::Unknown => Self::Unknown,
        }
    }
}

impl From<RemoteTunnelView> for RemoteTunnel {
    fn from(t: RemoteTunnelView) -> Self {
        Self {
            id: t.id,
            name: t.name,
            health: t.health.into(),
            remotely_managed: t.remotely_managed,
            created_at: t.created_at,
        }
    }
}

impl From<Account> for AccountView {
    fn from(a: Account) -> Self {
        Self {
            id: a.id,
            name: a.name,
        }
    }
}

impl From<Route> for RouteView {
    fn from(r: Route) -> Self {
        Self {
            hostname: r.hostname,
            service: r.service,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum GlobalStateView {
    /// No Tunnel runs.
    Idle,
    /// At least one runs, none failed.
    Active,
    /// At least one failed.
    Error,
}

/// What the menu bar icon and the background watchers need to know about the Tunnels.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SummaryView {
    pub global: GlobalStateView,
    pub running: u32,
    /// A Tunnel started from this Mac dies with the app; one in a cluster keeps running.
    pub quit_stops_tunnels: bool,
    /// Some running Tunnel has an idle timeout: its traffic is worth looking at.
    pub needs_idle_watch: bool,
    /// Some saved Tunnel runs in a cluster: its Deployment is worth re-reading.
    pub has_cluster_tunnels: bool,
}

/// Everything one screen refresh needs, read at once.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Snapshot {
    pub tunnels: Vec<TunnelView>,
    pub summary: SummaryView,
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

impl From<workspace::CliStatus> for CliStatus {
    fn from(s: workspace::CliStatus) -> Self {
        Self {
            installed: s.installed,
            logged_in: s.logged_in,
            account_id: s.account_id,
            zone_id: s.zone_id,
            since_unix: s.since_unix,
            cert_path: s.cert_path,
        }
    }
}

impl From<workspace::Snapshot> for Snapshot {
    fn from(s: workspace::Snapshot) -> Self {
        // The app lists what it can show, so what it counts must be the same set.
        let shown: Vec<workspace::TunnelStatus> = s
            .tunnels
            .into_iter()
            .filter(|t| t.spec.kind != Kind::Forward)
            .collect();
        let summary = workspace::Summary::of(&shown);
        Self {
            tunnels: shown
                .into_iter()
                .filter_map(|t| TunnelView::try_from(t).ok())
                .collect(),
            summary: SummaryView {
                global: match summary.global {
                    GlobalState::Idle => GlobalStateView::Idle,
                    GlobalState::Active => GlobalStateView::Active,
                    GlobalState::Error => GlobalStateView::Error,
                },
                running: summary.running,
                quit_stops_tunnels: summary.quit_stops_tunnels,
                needs_idle_watch: summary.needs_idle_watch,
                has_cluster_tunnels: summary.has_cluster_tunnels,
            },
            account_id: s.account_id,
            cloudflared_path: s.cloudflared_path,
            cloudflared_setting: s.cloudflared_setting,
            cloudflared_downloaded: s.cloudflared_downloaded,
            idle_minutes: s.idle_minutes,
            cli: s.cli.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RemoteKind {
    /// No API token and no `cloudflared` login.
    NotConfigured,
    /// An API token that sees several accounts: `accounts` lists them, one has to be chosen.
    NeedsAccount,
    Api,
    /// Through `cloudflared tunnel list`: no health or routes, only whether a connector runs.
    ViaCli,
}

/// The Cloudflare side of the list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteListing {
    pub kind: RemoteKind,
    pub tunnels: Vec<RemoteTunnelView>,
    pub accounts: Vec<AccountView>,
}

impl From<Listing> for RemoteListing {
    fn from(listing: Listing) -> Self {
        let (kind, tunnels, accounts) = match listing {
            Listing::NotConfigured => (RemoteKind::NotConfigured, Vec::new(), Vec::new()),
            Listing::NeedsAccount(a) => (RemoteKind::NeedsAccount, Vec::new(), a),
            Listing::Api(t) => (RemoteKind::Api, t, Vec::new()),
            Listing::ViaCli(t) => (RemoteKind::ViaCli, t, Vec::new()),
        };
        Self {
            kind,
            tunnels: tunnels.into_iter().map(Into::into).collect(),
            accounts: accounts.into_iter().map(Into::into).collect(),
        }
    }
}

/// What `save` did.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Saved {
    pub spec: SpecView,
    /// The edit changed what a running process was started with: it picks it up at its next start.
    pub restart_needed: bool,
}

/// One line of the merged list. `local` and `cloud` index the arrays given to `merge_entries`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EntryView {
    pub id: String,
    pub local: Option<u32>,
    pub cloud: Option<u32>,
    /// Runs on this Mac (or in a cluster it was started in), or failed here and needs a look.
    pub runs_here: bool,
    /// Runs here, or Cloudflare says it is connected from somewhere.
    pub is_live: bool,
}

/// The Tunnels saved on this Mac and the Tunnels of the Cloudflare account, matched when they are
/// the same Tunnel: saved ones first, then the account's others.
#[uniffi::export]
pub fn merge_entries(tunnels: Vec<TunnelView>, clouds: Vec<RemoteTunnelView>) -> Vec<EntryView> {
    let tunnels: Vec<workspace::TunnelStatus> = tunnels.into_iter().map(Into::into).collect();
    let clouds: Vec<RemoteTunnel> = clouds.into_iter().map(Into::into).collect();
    entries::merge(&tunnels, &clouds)
        .into_iter()
        .map(|e| EntryView {
            id: e.id,
            local: e.local.map(|i| i as u32),
            cloud: e.cloud.map(|i| i as u32),
            runs_here: e.runs_here,
            is_live: e.is_live,
        })
        .collect()
}

/// What a spec is, as the core decides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct SpecFacts {
    /// A Named Tunnel the app created itself (it has an id and a config file).
    pub driven: bool,
    /// Exists in the Cloudflare account because of this app: deleting it there is part of
    /// deleting it here.
    pub remote_backed: bool,
    /// `cloudflared` runs as a Deployment in a Kubernetes namespace, not on this Mac.
    pub in_cluster: bool,
    /// A Managed Tunnel with an Access application in front of its hostname.
    pub protected: bool,
    /// A Managed Tunnel that would answer anyone, and was not made public on purpose: it will not
    /// start.
    pub unprotected: bool,
}

#[uniffi::export]
pub fn spec_facts(spec: SpecView) -> SpecFacts {
    let spec: TunnelSpec = spec.into();
    SpecFacts {
        driven: spec.is_driven(),
        remote_backed: spec.remote_backed(),
        in_cluster: spec.in_cluster(),
        protected: spec.protected_by_access(),
        unprotected: spec.unprotected(),
    }
}

/// What a form field is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpecProblem {
    Name,
    Target,
    Hostname,
    Mails,
}

/// The first thing that stops a draft from being saved, before any round trip. `creating`: the
/// Tunnel does not exist yet.
#[uniffi::export]
pub fn spec_problem(spec: SpecView, creating: bool) -> Option<SpecProblem> {
    TunnelSpec::from(spec)
        .first_problem(creating)
        .map(|problem| match problem {
            Problem::Name => SpecProblem::Name,
            Problem::Target => SpecProblem::Target,
            Problem::Hostname => SpecProblem::Hostname,
            Problem::Mails => SpecProblem::Mails,
            // The form cannot make a Forward yet: issue #11 gives these their own cases.
            Problem::Context | Problem::Namespace | Problem::Port => SpecProblem::Target,
        })
}

/// The idle timeouts a user can pick, in minutes; 0 = never.
#[uniffi::export]
pub fn idle_choices() -> Vec<u32> {
    idle::CHOICES_MINUTES.to_vec()
}

/// The link that opens Cloudflare's "create API token" page with Tunnelbar's permissions ticked.
/// The scope is chosen in the dashboard.
#[uniffi::export]
pub fn token_template_url() -> String {
    tunnelbar_core::token::template_url()
}

#[derive(uniffi::Object)]
pub struct Tunnelbar {
    ws: Workspace,
}

type Result<T> = std::result::Result<T, TunnelbarError>;

#[uniffi::export]
impl Tunnelbar {
    /// `config_path`: `None` = `~/Library/Application Support/Tunnelbar/config.toml`.
    #[uniffi::constructor]
    pub fn new(
        config_path: Option<String>,
        listener: Box<dyn TunnelListener>,
    ) -> Result<Arc<Self>> {
        let env = Env::system(config_path.map(Into::into));
        let listener: Arc<dyn TunnelListener> = Arc::from(listener);
        let ws = Workspace::open(env, Arc::new(move || listener.changed()))?;
        Ok(Arc::new(Self { ws }))
    }

    /// Saved Tunnels with their live state, the settings, and what `cloudflared` can do.
    pub fn snapshot(&self) -> Snapshot {
        self.ws.snapshot().into()
    }

    /// Saves a Tunnel, new or edited, whatever its kind: the core normalizes the draft and does
    /// what the kind needs (a Managed Tunnel is created in Cloudflare, a driven Named Tunnel
    /// through `cloudflared`). Network: blocks, call off the main thread.
    pub fn save(&self, api_token: Option<String>, spec: SpecView) -> Result<Saved> {
        let saved = self.ws.save(api_token.as_deref(), spec.into())?;
        Ok(Saved {
            spec: saved
                .spec
                .try_into()
                .map_err(|NotShownYet| TunnelbarError::InvalidSpec {
                    detail: "this app does not edit a Forward yet".into(),
                })?,
            restart_needed: saved.restart_needed,
        })
    }

    /// `api_token` is only used by Managed Tunnels. Network: blocks, call off the main thread.
    pub fn start(&self, id: String, api_token: Option<String>) -> Result<()> {
        Ok(self.ws.start(&id, api_token.as_deref())?)
    }

    /// Stops a Tunnel; one in a cluster is scaled to zero (blocks on `kubectl`: off the main
    /// thread).
    pub fn stop(&self, id: String) -> Result<()> {
        Ok(self.ws.stop(&id)?)
    }

    /// Removes the saved Tunnel from this app only. A Managed Tunnel stays in Cloudflare.
    pub fn forget(&self, id: String) -> Result<()> {
        Ok(self.ws.forget(&id)?)
    }

    /// Deletes what the app created in Cloudflare for this Tunnel, then the saved Tunnel. If
    /// Cloudflare refuses, it stays saved. Returns whether its DNS record was removed too.
    /// Network: blocks, call off the main thread.
    pub fn delete_remote_backed(&self, api_token: Option<String>, id: String) -> Result<bool> {
        Ok(self.ws.delete_remote_backed(api_token.as_deref(), &id)?)
    }

    /// Ends every process this app started. Call before quitting.
    pub fn shutdown(&self) {
        self.ws.shutdown();
    }

    /// Re-reads what each in-cluster Tunnel's Deployment is doing. Returns whether anything
    /// changed. Network: blocks, call off the main thread.
    pub fn refresh_clusters(&self) -> bool {
        self.ws.refresh_clusters()
    }

    /// The last lines the in-cluster pod wrote. Network: blocks, call off the main thread.
    pub fn cluster_logs(&self, id: String) -> Vec<String> {
        self.ws.cluster_logs(&id)
    }

    pub fn kubectl_installed(&self) -> bool {
        self.ws.kubectl_installed()
    }

    /// kubeconfig contexts. Runs a process: call off the main thread.
    pub fn kube_contexts(&self) -> Result<Vec<String>> {
        Ok(self.ws.kube_contexts()?)
    }

    /// Namespaces of a cluster (empty context = the current one). Network: call off the main
    /// thread.
    pub fn kube_namespaces(&self, context: String) -> Result<Vec<String>> {
        Ok(self.ws.kube_namespaces(&context)?)
    }

    /// The domain new subdomains go under; empty when unknown.
    /// Network: blocks, call off the main thread.
    pub fn suggest_domain(&self, api_token: Option<String>) -> String {
        self.ws.suggest_domain(api_token.as_deref())
    }

    /// Docker (Compose) containers and Kubernetes Services that can be put behind a tunnel, each
    /// with a suggested name and subdomain under `base_domain`. Call off the main thread.
    pub fn detect_services(&self, base_domain: String) -> Vec<ServiceView> {
        self.ws
            .detect_services(&base_domain)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// The app-wide idle timeout; 0 = never.
    pub fn set_idle_timeout_minutes(&self, minutes: u32) -> Result<()> {
        Ok(self.ws.set_idle_timeout_minutes(minutes)?)
    }

    /// Stops the running Tunnels that carried no traffic for their whole idle timeout and returns
    /// their names. Call it every half minute or so. Network: call off the main thread.
    pub fn enforce_idle_timeout(&self) -> Vec<String> {
        self.ws.enforce_idle_timeout()
    }

    /// An API call can be made: with the settings token (and a chosen account), or with the
    /// `cloudflared` login.
    pub fn credentials_ready(&self, api_token: Option<String>) -> bool {
        self.ws.credentials_ready(api_token.as_deref())
    }

    pub fn set_account(&self, account_id: String) -> Result<()> {
        Ok(self.ws.set_account(&account_id)?)
    }

    /// The accounts the settings token can see. Network: blocks, call off the main thread.
    pub fn fetch_accounts(&self, api_token: Option<String>) -> Result<Vec<AccountView>> {
        Ok(self
            .ws
            .fetch_accounts(api_token.as_deref())?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// The account's Tunnels, with what is needed when they cannot be listed yet.
    /// Network: blocks, call off the main thread.
    pub fn list_remote(&self, api_token: Option<String>) -> Result<RemoteListing> {
        Ok(self.ws.list_remote(api_token.as_deref())?.into())
    }

    /// Network: blocks, call off the main thread.
    pub fn fetch_routes(
        &self,
        api_token: Option<String>,
        tunnel_id: String,
    ) -> Result<Vec<RouteView>> {
        Ok(self
            .ws
            .fetch_routes(api_token.as_deref(), &tunnel_id)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Runs `cloudflared tunnel login`: the browser opens and this returns once a domain was
    /// authorized (up to 5 minutes). Call off the main thread.
    pub fn cli_login(&self) -> Result<()> {
        Ok(self.ws.cli_login()?)
    }

    /// Deletes `cert.pem`. Running tunnels are unaffected.
    pub fn cli_logout(&self) -> Result<()> {
        Ok(self.ws.cli_logout()?)
    }

    /// Sets the `cloudflared` binary; empty = automatic lookup.
    pub fn set_cloudflared_path(&self, path: String) -> Result<()> {
        Ok(self.ws.set_cloudflared_path(&path)?)
    }

    /// Downloads the latest `cloudflared`, checks it and keeps it next to this app's config.
    /// Returns its version line. Network: call off the main thread.
    pub fn install_cloudflared(&self) -> Result<String> {
        Ok(self.ws.install_cloudflared()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Silent;
    impl TunnelListener for Silent {
        fn changed(&self) {}
    }

    fn core_in(tag: &str) -> (std::path::PathBuf, Arc<Tunnelbar>) {
        let dir = std::env::temp_dir().join(format!("tunnelbar-ffi-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config.toml");
        let core =
            Tunnelbar::new(Some(path.to_string_lossy().into_owned()), Box::new(Silent)).unwrap();
        (dir, core)
    }

    fn quick() -> SpecView {
        TunnelSpec {
            id: "q1".into(),
            name: " web ".into(),
            target: "http://localhost:3000".into(),
            ..TunnelSpec::default()
        }
        .try_into()
        .unwrap()
    }

    #[test]
    fn a_saved_tunnel_comes_back_in_the_next_snapshot_and_survives_a_restart() {
        let (dir, core) = core_in("roundtrip");
        let saved = core.save(None, quick()).unwrap();
        assert_eq!(saved.spec.name, "web");
        let snapshot = core.snapshot();
        assert_eq!(snapshot.tunnels.len(), 1);
        assert_eq!(snapshot.tunnels[0].state, RunState::Idle);
        assert_eq!(snapshot.idle_minutes, 30);
        let path = dir.join("config.toml");
        let again =
            Tunnelbar::new(Some(path.to_string_lossy().into_owned()), Box::new(Silent)).unwrap();
        assert_eq!(again.snapshot().tunnels[0].spec.name, "web");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_forward_is_left_out_of_what_the_app_sees() {
        let dir =
            std::env::temp_dir().join(format!("tunnelbar-ffi-{}-forward", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("config.toml"),
            r#"
[[tunnel]]
id = "f1"
name = "db"
kind = "forward"
[tunnel.k8s]
context = "dev"
namespace = "data"
[tunnel.forward]
resource = { service = "postgres" }
remote_port = 5432
local_port = 5432
"#,
        )
        .unwrap();
        let core = Tunnelbar::new(
            Some(dir.join("config.toml").to_string_lossy().into_owned()),
            Box::new(Silent),
        )
        .unwrap();
        core.save(None, quick()).unwrap();
        let snapshot = core.snapshot();
        assert_eq!(snapshot.tunnels.len(), 1);
        assert_eq!(snapshot.tunnels[0].spec.id, "q1");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn core_errors_reach_swift_as_the_cases_it_translates() {
        let (dir, core) = core_in("errors");
        assert_eq!(
            core.start("nope".into(), None),
            Err(TunnelbarError::UnknownTunnel)
        );
        assert!(matches!(
            core.save(
                None,
                SpecView {
                    name: " ".into(),
                    ..quick()
                }
            ),
            Err(TunnelbarError::InvalidSpec { .. })
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_rules_swift_shows_are_the_cores() {
        let managed = SpecView {
            kind: KindView::Managed,
            ..quick()
        };
        let facts = spec_facts(managed.clone());
        assert!(facts.remote_backed && facts.unprotected && !facts.in_cluster && !facts.driven);
        assert_eq!(spec_problem(managed, true), Some(SpecProblem::Hostname));
        assert_eq!(idle_choices(), [0, 5, 15, 30, 60, 120]);
    }
}
