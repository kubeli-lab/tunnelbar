//! UniFFI bridge between `tunnelbar-core` and the SwiftUI app.
//!
//! Swift sees saved Tunnels with their live state (a Forward, and a Tunnel that serves a cluster
//! Service, have the typed state of their Forward besides), the lists the creation form of a
//! Forward reads from the cluster, and the Cloudflare account's Tunnels. This crate only translates: records for Swift, errors for the UI, a listener for process threads.
//! What the app does lives in `tunnelbar_core::Workspace`. The core has no async runtime: process
//! threads call `TunnelListener::changed` when a state changes; calls that reach the network or
//! run `kubectl` block, so Swift runs them off the main thread. The Cloudflare API token is
//! passed in per call: Swift keeps it in a file (mode 0600), the core never stores or logs it.

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use tunnelbar_core::api::{Account, RemoteTunnel, Route};
use tunnelbar_core::cli::CliError;
use tunnelbar_core::entries;
use tunnelbar_core::forward::catalog::{PortChoice, TargetChoice};
// Swift sees the core's own `Reason` under this name: it is the view of a cause.
use tunnelbar_core::forward::{ForwardStatus, RealState, Reason as ReasonView, Target};
use tunnelbar_core::workspace::{
    self, DiscoveryError, GlobalState, Listing, RunState as CoreRunState,
};
use tunnelbar_core::{
    ApiError, ClusterOrigin, ConfigError, Env, ForwardTarget, Health, ImportReport, InstallError,
    K8s, Kind, KubeError, Problem, ProcessError, Remote, Resource, SpecError, TunnelSpec,
    Workspace, discover, idle,
};

uniffi::setup_scaffolding!();

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum KindView {
    Quick,
    Named,
    Managed,
    /// A port of this Mac that reaches a Service or a Pod of a Kubernetes cluster.
    Forward,
}

impl From<Kind> for KindView {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Quick => Self::Quick,
            Kind::Named => Self::Named,
            Kind::Managed => Self::Managed,
            Kind::Forward => Self::Forward,
        }
    }
}

impl From<KindView> for Kind {
    fn from(kind: KindView) -> Self {
        match kind {
            KindView::Quick => Self::Quick,
            KindView::Named => Self::Named,
            KindView::Managed => Self::Managed,
            KindView::Forward => Self::Forward,
        }
    }
}

/// What a Forward reaches in its namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ResourceKindView {
    /// The pod behind the Service is looked up again whenever it changes.
    Service,
    /// One pod, by name.
    Pod,
}

/// What a Quick or Managed tunnel serves when it is not a URL: a Service or a Pod of a cluster,
/// reached through a Forward of this app that the tunnel starts and stops with itself.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ClusterOriginView {
    /// kubeconfig context; it cannot be empty.
    pub context: String,
    pub namespace: String,
    pub resource_kind: ResourceKindView,
    pub resource_name: String,
    /// The Service's port (or the Pod's).
    pub port: u16,
    /// Where the hidden Forward listens, and `cloudflared` is pointed, on `127.0.0.1`.
    /// Managed: chosen by the core when the tunnel is saved, and kept: leave 0 to let it pick, and
    /// send back what `save` returned when editing. Quick: always 0 as saved; while the tunnel
    /// runs, `TunnelView::spec` shows the port of this run.
    pub local_port: u16,
}

impl From<ClusterOrigin> for ClusterOriginView {
    fn from(origin: ClusterOrigin) -> Self {
        let (resource_kind, resource_name) = match origin.resource {
            Resource::Service(name) => (ResourceKindView::Service, name),
            Resource::Pod(name) => (ResourceKindView::Pod, name),
        };
        Self {
            context: origin.context,
            namespace: origin.namespace,
            resource_kind,
            resource_name,
            port: origin.port,
            local_port: origin.local_port,
        }
    }
}

impl From<ClusterOriginView> for ClusterOrigin {
    fn from(view: ClusterOriginView) -> Self {
        Self {
            context: view.context,
            namespace: view.namespace,
            resource: match view.resource_kind {
                ResourceKindView::Service => Resource::Service(view.resource_name),
                ResourceKindView::Pod => Resource::Pod(view.resource_name),
            },
            port: view.port,
            local_port: view.local_port,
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
    /// Forward: the context and namespace of the cluster it reaches.
    pub k8s_context: String,
    pub k8s_namespace: String,
    /// Forward: a Service or a Pod, and its name.
    pub forward_resource_kind: ResourceKindView,
    pub forward_resource_name: String,
    /// Forward: the Service's port (or the Pod's) and the port listened on at `127.0.0.1`.
    pub forward_remote_port: u16,
    pub forward_local_port: u16,
    /// Quick and Managed: serve a Service or a Pod of a cluster instead of the `target` URL. A
    /// hidden Forward is started first and `cloudflared` is pointed at it. `target` is then empty,
    /// and the tunnel does not run in the cluster (`k8s_*` empty).
    #[uniffi(default = None)]
    pub origin: Option<ClusterOriginView>,
    /// Named created by the app: its per-tunnel config file.
    pub config_path: String,
    /// Minutes without traffic before this tunnel is stopped; `None` = the app-wide setting,
    /// `Some(0)` = never.
    pub idle_minutes: Option<u32>,
}

impl From<TunnelSpec> for SpecView {
    fn from(spec: TunnelSpec) -> Self {
        let (forward_resource_kind, forward_resource_name) = match spec.forward.resource {
            Resource::Service(name) => (ResourceKindView::Service, name),
            Resource::Pod(name) => (ResourceKindView::Pod, name),
        };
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
            forward_resource_kind,
            forward_resource_name,
            forward_remote_port: spec.forward.remote_port,
            forward_local_port: spec.forward.local_port,
            origin: spec.origin.map(Into::into),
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
            forward: ForwardTarget {
                resource: match view.forward_resource_kind {
                    ResourceKindView::Service => Resource::Service(view.forward_resource_name),
                    ResourceKindView::Pod => Resource::Pod(view.forward_resource_name),
                },
                remote_port: view.forward_remote_port,
                local_port: view.forward_local_port,
            },
            origin: view.origin.map(Into::into),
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
    /// A Forward only: what the engine says about it, typed.
    pub forward: Option<ForwardView>,
    /// The user turned it on and has not turned it off. A Forward in `Error` still is. Decides
    /// Start or Stop, and whether Edit and Delete are open. Not the same as running.
    pub switched_on: bool,
    /// A tunnel with a cluster origin only: the hidden Forward in front of it, typed. While it
    /// connects the tunnel is `Starting`. When it fails the tunnel is `Failed`, and this keeps its
    /// last state (`Error` with the typed reason, or `Reconnecting` after a timeout) though the
    /// Forward is off. `forward` stays `None`: the Forward is not an entry.
    pub origin_forward: Option<ForwardView>,
    /// Minutes without traffic before it is stopped (its own setting, else the app-wide one);
    /// 0 = never.
    pub idle_minutes: u32,
}

// The core's own cause of a Reconnecting or Error state, exported as it is: UniFFI checks each
// variant below against the core type at compile time, so a new cause breaks the build here
// until Swift can translate it, and no conversion code is needed.

/// Cause of a Reconnecting or Error state, translated on the Swift side. `detail` is what the
/// cluster or the system said, in its own words, for display after the translated message.
#[uniffi::remote(Enum)]
pub enum ReasonView {
    // Transient causes (Reconnecting); ApiError is an Error for a client error that a retry
    // cannot fix.
    ConnectingToCluster,
    SearchingPod,
    NoReadyPod,
    PodNotReady { pod: String },
    ApiUnreachable { detail: String },
    ApiError { code: u16, detail: String },
    // Causes that need human action (Error).
    PortInUse { port: u16 },
    PortUnavailable { port: u16, detail: String },
    AuthFailed { detail: String },
    AccessDenied { detail: String },
    NotFound { detail: String },
    ServiceNotFound { namespace: String, service: String },
    ExternalNameService,
    ServiceWithoutSelector,
    PortNotExposed { port: u16 },
    InvalidTargetPort { value: i32 },
    ContextMissing { context: String },
    Kubeconfig { detail: String },
}

/// What a Forward is doing.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ForwardStateView {
    /// Switched off: its local port is closed.
    Inactive,
    /// Switched on, and the engine has not reported yet.
    Starting,
    /// The local port is listening and `pod` receives new connections.
    Connected { pod: String },
    /// A cause that heals on its own: the engine retries.
    Reconnecting { reason: ReasonView },
    /// A cause that needs human action: no more retries until it is switched off and on.
    Error { reason: ReasonView },
}

/// A Forward as the engine sees it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ForwardView {
    pub state: ForwardStateView,
    /// When the idle timeout switches it off if no connection is opened before then, seconds
    /// since the epoch. `None` = no countdown (not active, never idle, or a connection is open).
    pub idle_deadline_unix: Option<u64>,
    /// Where it listens, `127.0.0.1:<port>`.
    pub local_address: String,
}

impl ForwardView {
    fn new(spec: &TunnelSpec, status: ForwardStatus) -> Self {
        Self::at(spec.forward.local_address(), status)
    }

    /// The hidden Forward of a tunnel with a cluster origin. A Quick tunnel has no port until it
    /// starts: no address either.
    fn of_origin(spec: &TunnelSpec, status: ForwardStatus) -> Self {
        let address = spec.origin.as_ref().filter(|o| o.local_port != 0);
        Self::at(
            address
                .map(ClusterOrigin::local_address)
                .unwrap_or_default(),
            status,
        )
    }

    fn at(local_address: String, status: ForwardStatus) -> Self {
        let state = match (status.active, status.real) {
            (false, _) => ForwardStateView::Inactive,
            (true, None) => ForwardStateView::Starting,
            (true, Some(RealState::Connected { pod })) => ForwardStateView::Connected { pod },
            (true, Some(RealState::Reconnecting(reason))) => {
                ForwardStateView::Reconnecting { reason }
            }
            (true, Some(RealState::Error(reason))) => ForwardStateView::Error { reason },
        };
        Self {
            state,
            idle_deadline_unix: status
                .idle_deadline
                .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                .map(|since| since.as_secs()),
            local_address,
        }
    }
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
    /// The Kubeport configuration could not be read: the file is unreadable or not TOML. Its path
    /// is in `detail`.
    #[error("import: {detail}")]
    Import { detail: String },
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
    /// A list for the Forward form could not be read: the cluster was not reached, or the context
    /// is not in the kubeconfig. The reason is typed like a Forward's.
    #[error("cluster: {reason}")]
    Cluster { reason: ReasonView },
    /// A list for the Forward form: the cluster answered with an error, in its own words.
    #[error("cluster: {detail}")]
    ClusterApi { detail: String },
}

impl From<DiscoveryError> for TunnelbarError {
    fn from(e: DiscoveryError) -> Self {
        match e {
            DiscoveryError::Cluster(reason) => Self::Cluster { reason },
            DiscoveryError::Api(detail) => Self::ClusterApi { detail },
        }
    }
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

/// A port a Service or a Pod offers.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PortView {
    pub port: u16,
    pub name: Option<String>,
}

/// What a Forward can reach, as the cluster offers it to the form.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TargetView {
    pub kind: ResourceKindView,
    pub name: String,
    pub ports: Vec<PortView>,
}

impl From<PortChoice> for PortView {
    fn from(p: PortChoice) -> Self {
        Self {
            port: p.port,
            name: p.name,
        }
    }
}

impl From<TargetChoice> for TargetView {
    fn from(t: TargetChoice) -> Self {
        let (kind, name) = match t.target {
            Target::Service(name) => (ResourceKindView::Service, name),
            Target::Pod(name) => (ResourceKindView::Pod, name),
        };
        Self {
            kind,
            name,
            ports: t.ports.into_iter().map(Into::into).collect(),
        }
    }
}

/// A Forward the engine switched off because another one took its local port, by name.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DisplacedView {
    pub stopped: String,
    pub by: String,
}

/// A Kubeport entry that was left out of an import.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InvalidEntryView {
    /// Its name in the Kubeport file, or its position when it has none.
    pub name: String,
    /// Why, in the core's words (English): shown as the detail of the translated message.
    pub reason: String,
}

/// What an import of a Kubeport configuration did. The Kubeport file is never changed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImportReportView {
    /// The file that was looked at.
    pub path: String,
    /// False when there is no file there: nothing to import, not an error.
    pub found: bool,
    /// The names the new entries were saved under; a name already in use got a suffix.
    pub added: Vec<String>,
    /// Kubeport names of the entries TunnelBar already had (same cluster, namespace, target and
    /// ports).
    pub already_present: Vec<String>,
    pub invalid: Vec<InvalidEntryView>,
    /// The file names its own kubeconfig; TunnelBar reads the one of the login shell, so the
    /// contexts of the imported Forwards may not exist there.
    pub kubeconfig: Option<String>,
}

impl From<ImportReport> for ImportReportView {
    fn from(report: ImportReport) -> Self {
        Self {
            path: report.path.display().to_string(),
            found: report.found,
            added: report.added,
            already_present: report.already_present,
            invalid: report
                .invalid
                .into_iter()
                .map(|i| InvalidEntryView {
                    name: i.name,
                    reason: i.reason,
                })
                .collect(),
            kubeconfig: report.kubeconfig.map(|p| p.display().to_string()),
        }
    }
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
            E::Discovery(e) => e.into(),
            E::Import(e) => Self::Import {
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

impl From<workspace::TunnelStatus> for TunnelView {
    fn from(t: workspace::TunnelStatus) -> Self {
        let switched_on = t.switched_on();
        let forward = t.forward.map(|status| ForwardView::new(&t.spec, status));
        let origin_forward = t
            .origin_forward
            .map(|status| ForwardView::of_origin(&t.spec, status));
        Self {
            spec: t.spec.into(),
            state: t.state.into(),
            url: t.url,
            logs: t.logs,
            forward,
            switched_on,
            origin_forward,
            idle_minutes: t.idle_minutes,
        }
    }
}

impl From<TunnelView> for workspace::TunnelStatus {
    fn from(t: TunnelView) -> Self {
        Self {
            spec: t.spec.into(),
            state: t.state.into(),
            url: t.url,
            logs: t.logs,
            // `entries::merge` does not read them.
            forward: None,
            origin_forward: None,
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
        let summary = s.summary;
        Self {
            tunnels: s.tunnels.into_iter().map(Into::into).collect(),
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
    /// Serves a cluster Service or Pod through a hidden Forward (it has an `origin`).
    pub chained: bool,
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
        chained: spec.is_chained(),
    }
}

/// A draft with what its kind does not use taken out (a Forward has no hostname, a tunnel no
/// Forward fields, a cluster origin replaces the URL). The form keeps everything typed and asks
/// this before it asks `spec_problem` or saves.
#[uniffi::export]
pub fn spec_for_kind(spec: SpecView) -> SpecView {
    TunnelSpec::from(spec).for_kind().into()
}

/// What a form field is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpecProblem {
    Name,
    /// The URL or name to expose; a Forward or a cluster origin: the Service or Pod to reach.
    Target,
    Hostname,
    Mails,
    /// A Forward or a cluster origin: no kubeconfig context chosen.
    Context,
    /// A Forward or a cluster origin: no valid namespace.
    Namespace,
    /// A Forward or a cluster origin: a port is 0. The local port of an origin is not asked for.
    Port,
}

impl From<Problem> for SpecProblem {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Name => Self::Name,
            Problem::Target => Self::Target,
            Problem::Hostname => Self::Hostname,
            Problem::Mails => Self::Mails,
            Problem::Context => Self::Context,
            Problem::Namespace => Self::Namespace,
            Problem::Port => Self::Port,
        }
    }
}

/// The first thing that stops a draft from being saved, before any round trip. `creating`: the
/// Tunnel does not exist yet.
#[uniffi::export]
pub fn spec_problem(spec: SpecView, creating: bool) -> Option<SpecProblem> {
    TunnelSpec::from(spec)
        .first_problem(creating)
        .map(Into::into)
}

/// Whether something already listens on this local port (127.0.0.1 or [::1]), as the engine would
/// find it at the start. Cheap: bind and release. A port of 0 is never in use.
#[uniffi::export]
pub fn local_port_in_use(port: u16) -> bool {
    tunnelbar_core::forward::HeldPort::in_use(port)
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
            spec: saved.spec.into(),
            restart_needed: saved.restart_needed,
        })
    }

    /// `api_token` is only used by Managed Tunnels. Network: blocks, call off the main thread. A
    /// tunnel with a cluster origin returns at once with the tunnel `Starting`: its Forward is
    /// started, and `cloudflared` once the Forward is connected. A Forward that fails turns the
    /// tunnel `Failed` (see `TunnelView::origin_forward`), and `changed` is called.
    pub fn start(&self, id: String, api_token: Option<String>) -> Result<()> {
        Ok(self.ws.start(&id, api_token.as_deref())?)
    }

    /// Stops a Tunnel; one in a cluster is scaled to zero (blocks on `kubectl`: off the main
    /// thread). One with a cluster origin ends `cloudflared` first and its Forward after it, and
    /// blocks for as long as `cloudflared` takes to end: off the main thread too.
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

    /// The kubeconfig contexts a Forward can use, sorted. The first call starts the Forward engine,
    /// which asks the login shell for its environment: it takes a moment. Blocks: call off the
    /// main thread.
    pub fn forward_contexts(&self) -> Result<Vec<String>> {
        Ok(self.ws.forward_contexts()?)
    }

    /// The namespaces of a context, sorted. Network: blocks, call off the main thread.
    pub fn forward_namespaces(&self, context: String) -> Result<Vec<String>> {
        Ok(self.ws.forward_namespaces(&context)?)
    }

    /// What a Forward can reach in a namespace: the Services that have pods behind them, with
    /// their ports, then the running Pods. Network: blocks, call off the main thread.
    pub fn forward_targets(&self, context: String, namespace: String) -> Result<Vec<TargetView>> {
        Ok(self
            .ws
            .forward_targets(&context, &namespace)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// The name of another saved Forward, or Managed tunnel that serves a cluster Service, that
    /// keeps this local port. `except_id`: the entry being edited. Cheap: reads the saved list.
    pub fn port_conflict(&self, local_port: u16, except_id: Option<String>) -> Option<String> {
        self.ws.port_conflict(local_port, except_id.as_deref())
    }

    /// Forwards the engine switched off since the last call because another Forward took their
    /// local port, by name. Call it when notified, like `enforce_idle_timeout`.
    pub fn take_displaced(&self) -> Vec<DisplacedView> {
        self.ws
            .take_displaced()
            .into_iter()
            .map(|(stopped, by)| DisplacedView { stopped, by })
            .collect()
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

    /// Saves the Forwards of a Kubeport configuration as Forward entries, on demand. `path`: the
    /// file to read; `None` = where Kubeport keeps it. The file is only read. Entries TunnelBar
    /// already has are skipped, a name in use gets a suffix, and an entry that cannot be saved is
    /// in the report. Nothing is started. No file is a report with `found` false, not an error.
    /// Reads a file: call off the main thread.
    pub fn import_kubeport(&self, path: Option<String>) -> Result<ImportReportView> {
        Ok(self
            .ws
            .import_kubeport(path.as_deref().map(std::path::Path::new))?
            .into())
    }

    /// The import of the first launch: `Some` the one time it runs, `None` every time after. It
    /// records that it ran whatever it found, so what the user deletes later does not come back.
    /// Reads a file: call off the main thread.
    pub fn import_kubeport_on_first_launch(&self) -> Result<Option<ImportReportView>> {
        Ok(self.ws.import_kubeport_on_first_launch()?.map(Into::into))
    }

    /// The app-wide idle timeout; 0 = never.
    pub fn set_idle_timeout_minutes(&self, minutes: u32) -> Result<()> {
        Ok(self.ws.set_idle_timeout_minutes(minutes)?)
    }

    /// Stops the running Tunnels that carried no traffic for their whole idle timeout and returns
    /// their names, Forwards included (the engine stopped those: this reports each once). Call it
    /// every half minute or so while `SummaryView::needs_idle_watch`. Network: call off the main
    /// thread.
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
        .into()
    }

    fn forward_spec() -> TunnelSpec {
        TunnelSpec {
            id: "f1".into(),
            name: "db".into(),
            kind: Kind::Forward,
            k8s: K8s {
                context: "dev".into(),
                namespace: "data".into(),
            },
            forward: ForwardTarget {
                resource: Resource::Service("postgres".into()),
                remote_port: 5432,
                local_port: 15432,
            },
            ..TunnelSpec::default()
        }
    }

    fn status(forward: Option<ForwardStatus>, state: CoreRunState) -> workspace::TunnelStatus {
        workspace::TunnelStatus {
            spec: forward_spec(),
            state,
            url: Some("127.0.0.1:15432".into()),
            logs: Vec::new(),
            forward,
            origin_forward: None,
            idle_minutes: 30,
        }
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
    fn a_saved_forward_is_in_the_snapshot_with_its_forward_fields() {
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
local_port = 15432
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
        assert_eq!(snapshot.tunnels.len(), 2);
        let forward = &snapshot.tunnels[0];
        assert_eq!(forward.spec.kind, KindView::Forward);
        assert_eq!(forward.spec.forward_resource_name, "postgres");
        assert_eq!(forward.spec.forward_remote_port, 5432);
        assert_eq!(forward.state, RunState::Idle);
        assert_eq!(
            forward.forward,
            Some(ForwardView {
                state: ForwardStateView::Inactive,
                idle_deadline_unix: None,
                local_address: "127.0.0.1:15432".into(),
            })
        );
        assert_eq!(snapshot.tunnels[1].forward, None, "a Quick Tunnel has none");
        // Switched off, nothing displaced, and nothing asked of the cluster.
        assert!(core.take_displaced().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_view_says_whether_an_entry_is_switched_on() {
        let on_in_error = ForwardStatus {
            active: true,
            real: Some(RealState::Error(ReasonView::NoReadyPod)),
            idle_deadline: None,
        };
        let view: TunnelView = status(
            Some(on_in_error),
            CoreRunState::Failed("no Ready pod".into()),
        )
        .into();
        assert!(view.switched_on);
        let off: TunnelView = status(Some(ForwardStatus::default()), CoreRunState::Idle).into();
        assert!(!off.switched_on);
        let running: TunnelView = status(None, CoreRunState::Running).into();
        assert!(running.switched_on);
    }

    #[test]
    fn a_forwards_typed_state_and_idle_deadline_reach_the_view() {
        let at = |secs| UNIX_EPOCH + std::time::Duration::from_secs(secs);
        let active = |real, idle_deadline| ForwardStatus {
            active: true,
            real,
            idle_deadline,
        };
        let state = |s: ForwardStatus| ForwardView::new(&forward_spec(), s).state;
        assert_eq!(
            state(active(
                Some(RealState::Connected { pod: "pg-0".into() }),
                None
            )),
            ForwardStateView::Connected { pod: "pg-0".into() }
        );
        assert_eq!(
            state(active(
                Some(RealState::Reconnecting(ReasonView::NoReadyPod)),
                None
            )),
            ForwardStateView::Reconnecting {
                reason: ReasonView::NoReadyPod
            }
        );
        let denied = ReasonView::AccessDenied {
            detail: "forbidden".into(),
        };
        assert_eq!(
            state(active(Some(RealState::Error(denied.clone())), None)),
            ForwardStateView::Error { reason: denied }
        );
        assert_eq!(state(active(None, None)), ForwardStateView::Starting);
        // Not active: whatever the engine remembers, the switch is off.
        assert_eq!(
            state(ForwardStatus {
                active: false,
                real: Some(RealState::Connected { pod: "pg-0".into() }),
                idle_deadline: None,
            }),
            ForwardStateView::Inactive
        );
        let view = ForwardView::new(
            &forward_spec(),
            active(
                Some(RealState::Connected { pod: "pg-0".into() }),
                Some(at(1_800_000_000)),
            ),
        );
        assert_eq!(view.idle_deadline_unix, Some(1_800_000_000));
        assert_eq!(view.local_address, "127.0.0.1:15432");
    }

    #[test]
    fn the_snapshot_and_its_summary_count_the_forwards() {
        let connected = ForwardStatus {
            active: true,
            real: Some(RealState::Connected { pod: "pg-0".into() }),
            idle_deadline: None,
        };
        let broken = ForwardStatus {
            active: true,
            real: Some(RealState::Error(ReasonView::PortInUse { port: 15432 })),
            idle_deadline: None,
        };
        let snapshot = |tunnels: Vec<workspace::TunnelStatus>| {
            let (dir, core) = core_in("summary");
            let mut snapshot = core.ws.snapshot();
            let _ = std::fs::remove_dir_all(dir);
            snapshot.summary = workspace::Summary::of(&tunnels);
            snapshot.tunnels = tunnels;
            Snapshot::from(snapshot)
        };
        let ok = snapshot(vec![status(Some(connected), CoreRunState::Running)]);
        assert_eq!(ok.tunnels.len(), 1);
        assert_eq!(ok.summary.running, 1);
        assert_eq!(ok.summary.global, GlobalStateView::Active);
        assert!(ok.summary.quit_stops_tunnels);
        assert!(ok.summary.needs_idle_watch);
        assert!(matches!(
            ok.tunnels[0].forward.as_ref().unwrap().state,
            ForwardStateView::Connected { .. }
        ));
        let failed = snapshot(vec![status(
            Some(broken),
            CoreRunState::Failed("port 15432 already in use".into()),
        )]);
        assert_eq!(failed.summary.global, GlobalStateView::Error);
        assert_eq!(
            failed.tunnels[0].state,
            RunState::Failed {
                detail: "port 15432 already in use".into()
            }
        );
    }

    #[test]
    fn a_forward_survives_the_trip_through_the_view() {
        for resource in [
            Resource::Service("postgres".into()),
            Resource::Pod("postgres-0".into()),
        ] {
            let spec = TunnelSpec {
                forward: ForwardTarget {
                    resource,
                    remote_port: 5432,
                    local_port: 15432,
                },
                idle_minutes: Some(5),
                ..forward_spec()
            };
            let view = SpecView::from(spec.clone());
            assert_eq!(view.kind, KindView::Forward);
            assert_eq!(view.k8s_context, "dev");
            assert_eq!(view.k8s_namespace, "data");
            assert_eq!(view.forward_local_port, 15432);
            assert_eq!(TunnelSpec::from(view), spec);
        }
        // A spec that is not a Forward keeps the defaults of the Forward fields, both ways.
        let quick = quick();
        assert_eq!(quick.forward_resource_kind, ResourceKindView::Service);
        assert_eq!(quick.forward_resource_name, "");
        assert_eq!(
            (quick.forward_remote_port, quick.forward_local_port),
            (0, 0)
        );
        assert_eq!(SpecView::from(TunnelSpec::from(quick.clone())), quick);
    }

    #[test]
    fn every_problem_of_a_draft_has_a_case_swift_can_name() {
        let with = |change: &dyn Fn(&mut TunnelSpec)| {
            let mut spec = forward_spec();
            change(&mut spec);
            spec_problem(SpecView::from(spec), true)
        };
        assert_eq!(with(&|_| {}), None);
        assert_eq!(with(&|s| s.name = " ".into()), Some(SpecProblem::Name));
        assert_eq!(
            with(&|s| s.forward.resource = Resource::Pod(String::new())),
            Some(SpecProblem::Target)
        );
        assert_eq!(with(&|s| s.k8s.context.clear()), Some(SpecProblem::Context));
        assert_eq!(
            with(&|s| s.k8s.namespace = "Not Valid".into()),
            Some(SpecProblem::Namespace)
        );
        assert_eq!(
            with(&|s| s.forward.remote_port = 0),
            Some(SpecProblem::Port)
        );
        assert_eq!(with(&|s| s.forward.local_port = 0), Some(SpecProblem::Port));
        // The cases a Forward never meets still come out as themselves.
        let managed = SpecView {
            kind: KindView::Managed,
            ..quick()
        };
        assert_eq!(spec_problem(managed, true), Some(SpecProblem::Hostname));
        let open_quick = SpecView {
            target: String::new(),
            ..quick()
        };
        assert_eq!(spec_problem(open_quick, true), Some(SpecProblem::Target));
        // A Managed Tunnel with a hostname, no mail to let in and not public.
        let mails = SpecView {
            kind: KindView::Managed,
            hostname: "app.example.com".into(),
            ..quick()
        };
        assert_eq!(spec_problem(mails, true), Some(SpecProblem::Mails));
    }

    fn service_origin() -> ClusterOriginView {
        ClusterOriginView {
            context: "dev".into(),
            namespace: "web".into(),
            resource_kind: ResourceKindView::Service,
            resource_name: "site".into(),
            port: 80,
            local_port: 0,
        }
    }

    /// A Quick tunnel that serves a Service of a cluster, as the form will send it.
    fn quick_origin() -> SpecView {
        SpecView {
            target: String::new(),
            origin: Some(service_origin()),
            ..quick()
        }
    }

    #[test]
    fn the_form_asks_the_core_what_its_draft_is_for_its_kind() {
        // The form holds a typed URL and a chosen Service at once. For a Quick tunnel the Service
        // wins: the URL goes, and the draft is chained.
        let both = SpecView {
            target: "http://localhost:3000".into(),
            ..quick_origin()
        };
        let cleaned = spec_for_kind(both);
        assert!(cleaned.target.is_empty());
        assert!(spec_facts(cleaned).chained);
        // The same Service on a Forward is not a tunnel's origin.
        let forward = SpecView {
            kind: KindView::Forward,
            ..quick_origin()
        };
        assert!(spec_for_kind(forward).origin.is_none());
        // A Named tunnel cannot serve a Service either.
        let named = SpecView {
            kind: KindView::Named,
            ..quick_origin()
        };
        assert!(!spec_facts(spec_for_kind(named)).chained);
    }

    #[test]
    fn a_cluster_origin_goes_through_the_bridge_both_ways() {
        for resource_kind in [ResourceKindView::Service, ResourceKindView::Pod] {
            let view = ClusterOriginView {
                resource_kind,
                local_port: 4242,
                ..service_origin()
            };
            let core: ClusterOrigin = view.clone().into();
            assert_eq!(core.local_port, 4242);
            assert_eq!(ClusterOriginView::from(core), view);
        }
        let spec: TunnelSpec = quick_origin().into();
        assert_eq!(
            spec.origin.as_ref().unwrap().resource,
            Resource::Service("site".into())
        );
        assert_eq!(SpecView::from(spec), quick_origin());
        // A spec without one stays without.
        assert_eq!(SpecView::from(TunnelSpec::from(quick())).origin, None);
    }

    #[test]
    fn a_tunnel_with_a_cluster_origin_is_saved_and_listed_with_its_hidden_forward() {
        let (dir, core) = core_in("origin");
        let saved = core.save(None, quick_origin()).unwrap();
        assert_eq!(saved.spec.origin, Some(service_origin()));
        let snapshot = core.snapshot();
        let tunnel = &snapshot.tunnels[0];
        assert_eq!(snapshot.tunnels.len(), 1, "the Forward is not an entry");
        assert_eq!(tunnel.spec.origin, Some(service_origin()));
        assert_eq!(tunnel.state, RunState::Idle);
        // Not a Forward to the app, but its hidden Forward is there to read: off, no address.
        assert_eq!(tunnel.forward, None);
        assert_eq!(
            tunnel.origin_forward,
            Some(ForwardView {
                state: ForwardStateView::Inactive,
                idle_deadline_unix: None,
                local_address: String::new(),
            })
        );
        assert!(spec_facts(tunnel.spec.clone()).chained);
        assert!(!spec_facts(quick()).chained);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_tunnel_with_a_url_and_a_cluster_origin_is_refused() {
        let (dir, core) = core_in("origin-both");
        let both = SpecView {
            target: "http://localhost:3000".into(),
            ..quick_origin()
        };
        match core.save(None, both) {
            Err(TunnelbarError::InvalidSpec { detail }) => {
                assert!(detail.contains("not both"), "{detail}")
            }
            other => panic!("{other:?}"),
        }
        assert!(core.snapshot().tunnels.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_cluster_origin_draft_names_what_is_missing() {
        let with = |change: &dyn Fn(&mut ClusterOriginView)| {
            let mut spec = quick_origin();
            change(spec.origin.as_mut().unwrap());
            spec_problem(spec, true)
        };
        assert_eq!(with(&|_| {}), None);
        assert_eq!(
            with(&|o| o.resource_name.clear()),
            Some(SpecProblem::Target)
        );
        assert_eq!(with(&|o| o.context.clear()), Some(SpecProblem::Context));
        assert_eq!(
            with(&|o| o.namespace = "Not Valid".into()),
            Some(SpecProblem::Namespace)
        );
        assert_eq!(with(&|o| o.port = 0), Some(SpecProblem::Port));
    }

    #[test]
    fn the_hidden_forward_of_a_failed_tunnel_keeps_its_typed_reason_and_address() {
        let failed = workspace::TunnelStatus {
            spec: TunnelSpec {
                origin: Some(ClusterOrigin {
                    context: "dev".into(),
                    namespace: "web".into(),
                    resource: Resource::Service("site".into()),
                    port: 80,
                    local_port: 4242,
                }),
                ..TunnelSpec::default()
            },
            state: CoreRunState::Failed("Service web/site not found".into()),
            url: None,
            logs: Vec::new(),
            forward: None,
            origin_forward: Some(ForwardStatus {
                active: true,
                real: Some(RealState::Error(ReasonView::ServiceNotFound {
                    namespace: "web".into(),
                    service: "site".into(),
                })),
                idle_deadline: None,
            }),
            idle_minutes: 30,
        };
        let view = TunnelView::from(failed);
        assert_eq!(view.forward, None);
        assert_eq!(
            view.state,
            RunState::Failed {
                detail: "Service web/site not found".into()
            }
        );
        let hidden = view.origin_forward.unwrap();
        assert_eq!(hidden.local_address, "127.0.0.1:4242");
        assert_eq!(
            hidden.state,
            ForwardStateView::Error {
                reason: ReasonView::ServiceNotFound {
                    namespace: "web".into(),
                    service: "site".into()
                }
            }
        );
    }

    /// Adding a `Reason` to the core breaks this match, and so the build, until the app can say
    /// what it means: the list is every cause, once, in the order of the core's enum.
    #[test]
    fn every_reason_reaches_swift_with_its_fields() {
        let all = [
            ReasonView::ConnectingToCluster,
            ReasonView::SearchingPod,
            ReasonView::NoReadyPod,
            ReasonView::PodNotReady { pod: "p".into() },
            ReasonView::ApiUnreachable { detail: "d".into() },
            ReasonView::ApiError {
                code: 500,
                detail: "d".into(),
            },
            ReasonView::PortInUse { port: 1 },
            ReasonView::PortUnavailable {
                port: 1,
                detail: "d".into(),
            },
            ReasonView::AuthFailed { detail: "d".into() },
            ReasonView::AccessDenied { detail: "d".into() },
            ReasonView::NotFound { detail: "d".into() },
            ReasonView::ServiceNotFound {
                namespace: "n".into(),
                service: "s".into(),
            },
            ReasonView::ExternalNameService,
            ReasonView::ServiceWithoutSelector,
            ReasonView::PortNotExposed { port: 80 },
            ReasonView::InvalidTargetPort { value: -1 },
            ReasonView::ContextMissing {
                context: "c".into(),
            },
            ReasonView::Kubeconfig { detail: "d".into() },
        ];
        let position = |reason: &ReasonView| match reason {
            ReasonView::ConnectingToCluster => 0,
            ReasonView::SearchingPod => 1,
            ReasonView::NoReadyPod => 2,
            ReasonView::PodNotReady { .. } => 3,
            ReasonView::ApiUnreachable { .. } => 4,
            ReasonView::ApiError { .. } => 5,
            ReasonView::PortInUse { .. } => 6,
            ReasonView::PortUnavailable { .. } => 7,
            ReasonView::AuthFailed { .. } => 8,
            ReasonView::AccessDenied { .. } => 9,
            ReasonView::NotFound { .. } => 10,
            ReasonView::ServiceNotFound { .. } => 11,
            ReasonView::ExternalNameService => 12,
            ReasonView::ServiceWithoutSelector => 13,
            ReasonView::PortNotExposed { .. } => 14,
            ReasonView::InvalidTargetPort { .. } => 15,
            ReasonView::ContextMissing { .. } => 16,
            ReasonView::Kubeconfig { .. } => 17,
        };
        let positions: Vec<usize> = all.iter().map(position).collect();
        assert_eq!(positions, (0..all.len()).collect::<Vec<_>>());
        // Each one, as a Forward's state: the reason comes out unchanged.
        for reason in all {
            let status = ForwardStatus {
                active: true,
                real: Some(RealState::Error(reason.clone())),
                idle_deadline: None,
            };
            assert_eq!(
                ForwardView::new(&forward_spec(), status).state,
                ForwardStateView::Error { reason }
            );
        }
    }

    #[test]
    fn what_the_form_reads_from_the_cluster_reaches_swift_typed() {
        let targets: Vec<TargetView> = [
            TargetChoice {
                target: Target::Service("web".into()),
                ports: vec![PortChoice {
                    port: 80,
                    name: Some("http".into()),
                }],
            },
            TargetChoice {
                target: Target::Pod("db-0".into()),
                ports: vec![],
            },
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        assert_eq!(
            targets,
            [
                TargetView {
                    kind: ResourceKindView::Service,
                    name: "web".into(),
                    ports: vec![PortView {
                        port: 80,
                        name: Some("http".into())
                    }],
                },
                TargetView {
                    kind: ResourceKindView::Pod,
                    name: "db-0".into(),
                    ports: vec![],
                },
            ]
        );
        assert_eq!(
            TunnelbarError::from(workspace::Error::from(DiscoveryError::Cluster(
                ReasonView::ContextMissing {
                    context: "nowhere".into()
                }
            ))),
            TunnelbarError::Cluster {
                reason: ReasonView::ContextMissing {
                    context: "nowhere".into()
                }
            }
        );
        assert_eq!(
            TunnelbarError::from(DiscoveryError::Api("forbidden".into())),
            TunnelbarError::ClusterApi {
                detail: "forbidden".into()
            }
        );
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

    /// The delete dialog offers "delete in Cloudflare" to exactly the entries that have something
    /// there, and the app reads it from here: `remote_backed` is the whole rule.
    #[test]
    fn only_what_the_app_created_in_cloudflare_is_remote_backed() {
        let kind = |kind, tunnel_id: &str| {
            spec_facts(
                TunnelSpec {
                    kind,
                    remote: Remote {
                        tunnel_id: tunnel_id.into(),
                        ..Remote::default()
                    },
                    ..TunnelSpec::default()
                }
                .into(),
            )
            .remote_backed
        };
        assert!(kind(Kind::Managed, "t1"));
        assert!(kind(Kind::Named, "t1"), "a Named tunnel the app created");
        assert!(
            !kind(Kind::Named, ""),
            "an older Named tunnel: not ours to delete"
        );
        assert!(!kind(Kind::Quick, ""));
        assert!(!kind(Kind::Forward, ""));
    }

    #[test]
    fn the_form_probes_a_local_port_the_way_the_engine_binds_it() {
        let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        assert!(local_port_in_use(port));
        drop(held);
        assert!(!local_port_in_use(port));
        assert!(!local_port_in_use(0));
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

    #[test]
    fn an_import_report_reaches_swift_as_a_record() {
        let report = ImportReport {
            path: "/h/Library/Application Support/Kubeport/config.toml".into(),
            found: true,
            added: vec!["pg".into(), "api (Kubeport)".into()],
            already_present: vec!["redis".into()],
            invalid: vec![tunnelbar_core::Invalid {
                name: "broken".into(),
                reason: "port 0 is not allowed".into(),
            }],
            kubeconfig: Some("/h/.kube/work".into()),
        };
        assert_eq!(
            ImportReportView::from(report),
            ImportReportView {
                path: "/h/Library/Application Support/Kubeport/config.toml".into(),
                found: true,
                added: vec!["pg".into(), "api (Kubeport)".into()],
                already_present: vec!["redis".into()],
                invalid: vec![InvalidEntryView {
                    name: "broken".into(),
                    reason: "port 0 is not allowed".into()
                }],
                kubeconfig: Some("/h/.kube/work".into()),
            }
        );
    }

    #[test]
    fn an_import_error_reaches_swift_with_the_path_in_its_detail() {
        let (dir, core) = core_in("import-error");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("kubeport.toml");
        std::fs::write(&file, "[[forward]\n").unwrap();
        match core.import_kubeport(Some(file.to_string_lossy().into_owned())) {
            Err(TunnelbarError::Import { detail }) => {
                assert!(detail.contains("kubeport.toml"), "{detail}")
            }
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn importing_through_the_bridge_by_path_saves_forwards_and_leaves_the_flag_alone() {
        let (dir, core) = core_in("import-path");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("kubeport.toml");
        std::fs::write(
            &file,
            "[[forward]]\nname = \"pg\"\ncontext = \"c\"\nnamespace = \"db\"\nservice = \"postgres\"\nremote_port = 5432\nidle_timeout = \"never\"\n",
        )
        .unwrap();
        let path = Some(file.to_string_lossy().into_owned());
        let report = core.import_kubeport(path.clone()).unwrap();
        assert_eq!(report.added, ["pg"]);
        let snapshot = core.snapshot();
        assert_eq!(snapshot.tunnels[0].spec.kind, KindView::Forward);
        assert_eq!(snapshot.tunnels[0].spec.idle_minutes, Some(0));
        assert_eq!(core.import_kubeport(path).unwrap().already_present, ["pg"]);
        assert!(
            !std::fs::read_to_string(dir.join("config.toml"))
                .unwrap()
                .contains("imported_kubeport")
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
