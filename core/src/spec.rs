//! What the user saves: a Tunnel to start with `cloudflared`.

use serde::{Deserialize, Serialize};

/// Quick Tunnel (temporary `trycloudflare.com` address), a named Tunnel whose credentials
/// are already on this Mac, or a Managed Tunnel: created in the Cloudflare account by this
/// app, with its public hostname, and deleted with it. A Forward is not a Cloudflare Tunnel at
/// all: a local port that reaches a Service or a Pod of a Kubernetes cluster, run in this process.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Quick,
    Named,
    Managed,
    Forward,
}

/// A saved, named Tunnel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelSpec {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// Quick and Managed: the local service to expose (`http://localhost:13000`).
    /// Named: the tunnel name or UUID given to `cloudflared tunnel run`.
    /// A Forward has none: it names its target in `forward`.
    #[serde(default)]
    pub target: String,
    /// Quick: emails allowed through `--allowed-mail` (empty = open to anyone with the URL).
    /// Managed: who the Cloudflare Access application lets in. `me@x.fr` is one address,
    /// `*@x.fr` (or `@x.fr`) a whole domain.
    #[serde(default)]
    pub allowed_mail: Vec<String>,
    /// Managed only: deliberately served with no Access in front. Without it, a Managed Tunnel
    /// that has no Access application does not start.
    #[serde(default)]
    pub public: bool,
    /// Managed only: public hostname (`multica.example.com`).
    #[serde(default)]
    pub hostname: String,
    /// Managed, and Named created by the app: what exists in Cloudflare, kept to update and
    /// delete it. Set by the core after the creation succeeded, never typed by the user.
    #[serde(default)]
    pub remote: Remote,
    /// Named created by the app: the per-tunnel `cloudflared` config file it wrote.
    #[serde(default)]
    pub config_path: String,
    /// Managed only: run `cloudflared` as a Deployment in this Kubernetes namespace instead of
    /// on this Mac. Empty namespace = on this Mac.
    /// Forward: the context and namespace of the cluster it reaches.
    #[serde(default)]
    pub k8s: K8s,
    /// Forward only: what it reaches, and the two ports.
    #[serde(default, skip_serializing_if = "ForwardTarget::is_unset")]
    pub forward: ForwardTarget,
    /// Quick and Managed only: a Service or Pod of a cluster as the origin, in place of `target`.
    /// Starting the Tunnel starts a hidden Forward first, then `cloudflared` pointed at it.
    /// Not `k8s`: that says where `cloudflared` runs, this says what it serves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<ClusterOrigin>,
    /// Minutes without traffic before this Tunnel is stopped. `None` = the app-wide timeout;
    /// `Some(0)` = never stop this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_minutes: Option<u32>,
}

/// Where in Kubernetes a Managed Tunnel's `cloudflared` runs. Neither field is a secret.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct K8s {
    /// kubeconfig context; empty = the current one.
    pub context: String,
    /// Namespace of the Deployment, next to the service it exposes. Empty = not in Kubernetes.
    pub namespace: String,
}

/// What a Forward reaches in its namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Resource {
    /// The pod behind the Service is looked up again whenever it changes.
    Service(String),
    /// One pod by name, for when there is no Service in front of it.
    Pod(String),
}

impl Resource {
    pub fn name(&self) -> &str {
        match self {
            Self::Service(name) | Self::Pod(name) => name,
        }
    }
}

impl Default for Resource {
    fn default() -> Self {
        Self::Service(String::new())
    }
}

/// Where a Forward goes: a Service or Pod of its `k8s` namespace, and the two ports.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ForwardTarget {
    pub resource: Resource,
    /// The Service's port (or the Pod's port).
    pub remote_port: u16,
    /// Listened on `127.0.0.1` (and `[::1]`) of this Mac.
    pub local_port: u16,
}

impl ForwardTarget {
    /// Nothing set: the state of every spec that is not a Forward, kept out of the saved file.
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }

    /// Where the Forward listens, as `host:port`.
    pub fn local_address(&self) -> String {
        format!("127.0.0.1:{}", self.local_port)
    }
}

/// What a chained Tunnel serves: a Service or Pod that this app reaches through a hidden Forward,
/// with `cloudflared` pointed at the Forward's local port.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterOrigin {
    /// kubeconfig context; the engine reads it by name, so it cannot be empty.
    pub context: String,
    pub namespace: String,
    pub resource: Resource,
    /// The Service's port (or the Pod's).
    pub port: u16,
    /// Where the hidden Forward listens on `127.0.0.1`, and where `cloudflared` is pointed.
    ///
    /// Managed: chosen once, when the Tunnel is saved, and kept. Its ingress URL
    /// (`http://127.0.0.1:<local_port>`) lives in the Cloudflare account, so the port must be the
    /// same at every start; when something else holds it at start, the Tunnel fails with
    /// `Reason::PortInUse` and the port is not changed behind the user's back.
    /// Quick: always 0 in what is saved. A free port is picked at each start, because
    /// `cloudflared` is given its URL on the command line and nothing else remembers it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub local_port: u16,
}

fn is_zero(port: &u16) -> bool {
    *port == 0
}

impl ClusterOrigin {
    /// What `cloudflared` is pointed at.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.local_port)
    }

    /// Where the hidden Forward listens, as `host:port`.
    pub fn local_address(&self) -> String {
        format!("127.0.0.1:{}", self.local_port)
    }
}

/// A Kubernetes namespace: lowercase letters, digits and dashes, 63 characters at most.
pub fn valid_namespace(ns: &str) -> bool {
    !ns.is_empty()
        && ns.len() <= 63
        && !ns.starts_with('-')
        && !ns.ends_with('-')
        && ns
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Cloudflare objects behind a Managed Tunnel. None of these is a secret.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remote {
    pub account_id: String,
    pub tunnel_id: String,
    pub zone_id: String,
    pub dns_record_id: String,
    /// The Access application protecting the hostname, empty when there is none.
    #[serde(default)]
    pub access_app_id: String,
}

/// What a form field is missing, before the spec is checked in full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Name,
    Target,
    Hostname,
    Mails,
    /// A Forward or a cluster origin: no kubeconfig context chosen.
    Context,
    /// A Forward or a cluster origin: no valid namespace.
    Namespace,
    /// A Forward or a cluster origin: a port is 0.
    Port,
}

/// What a cluster origin is missing. The local port is not asked for: the core picks it.
fn origin_problem(origin: &ClusterOrigin) -> Option<Problem> {
    if origin.resource.name().is_empty() {
        Some(Problem::Target)
    } else if origin.context.is_empty() {
        Some(Problem::Context)
    } else if !valid_namespace(&origin.namespace) {
        Some(Problem::Namespace)
    } else if origin.port == 0 {
        Some(Problem::Port)
    } else {
        None
    }
}

/// Trimmed, no blanks, no duplicates.
pub fn clean_mails(mails: Vec<String>) -> Vec<String> {
    let mut clean: Vec<String> = Vec::new();
    for mail in mails.into_iter().map(|m| m.trim().to_owned()) {
        if !mail.is_empty() && !clean.contains(&mail) {
            clean.push(mail);
        }
    }
    clean
}

/// Why a spec cannot be saved.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpecError {
    #[error("name is empty")]
    EmptyName,
    #[error("a name may not start with '-'")]
    BadName,
    #[error("target is empty")]
    EmptyTarget,
    #[error("a Quick Tunnel needs an http:// or https:// URL")]
    BadQuickUrl,
    #[error("a name or UUID may not start with '-'")]
    BadNamedTarget,
    #[error("invalid email filter: {0}")]
    BadMail(String),
    #[error("invalid hostname: {0}")]
    BadHostname(String),
    #[error("give at least one email to let in, or choose a public tunnel")]
    NeedsAccess,
    #[error("invalid Kubernetes namespace or context: {0}")]
    BadCluster(String),
    #[error("only a Domain tunnel can run in Kubernetes")]
    ClusterNeedsManaged,
    #[error("a Forward needs the name of a Service or a Pod")]
    EmptyForwardTarget,
    #[error("ports are 1 to 65535")]
    ZeroPort,
    #[error("a Forward has no {0}")]
    ForwardWithTunnelField(&'static str),
    #[error("a Forward does not run cloudflared")]
    ForwardIsNotAProcess,
    #[error("only a Quick or a Domain tunnel can serve a cluster Service")]
    OriginNeedsQuickOrManaged,
    #[error("give a URL or a cluster Service to serve, not both")]
    TargetAndOrigin,
    #[error(
        "a tunnel that runs in Kubernetes reaches its Service itself: it takes no cluster origin"
    )]
    OriginInCluster,
    #[error("a cluster origin needs the name of a Service or a Pod")]
    EmptyOriginTarget,
}

/// One email, or a whole domain as `*@x.fr` / `@x.fr`. No option-looking or blank values: it may
/// end up on a command line (Quick) or in a Cloudflare policy (Managed).
pub fn valid_mail(mail: &str) -> bool {
    !mail.is_empty()
        && !mail.starts_with('-')
        && mail.chars().all(|c| !c.is_whitespace() && !c.is_control())
}

/// `a.b.example.com`: lowercase letters, digits, dashes and dots, at least two labels.
pub fn valid_hostname(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    host.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

impl TunnelSpec {
    /// How long this Tunnel may go without traffic before it is stopped: its own setting if it
    /// has one, else `default_minutes` (the app-wide one). `None` = never.
    pub fn idle_limit(&self, default_minutes: u32) -> Option<std::time::Duration> {
        match self.idle_minutes.unwrap_or(default_minutes) {
            0 => None,
            minutes => Some(std::time::Duration::from_secs(u64::from(minutes) * 60)),
        }
    }

    /// `http://127.0.0.1:<local_port>`: where `cloudflared` is pointed when this Tunnel serves a
    /// cluster Service through its hidden Forward. `None` for a Tunnel with a typed `target`.
    pub fn origin_url(&self) -> Option<String> {
        self.origin.as_ref().map(ClusterOrigin::url)
    }

    /// What `cloudflared` proxies to: the cluster origin's local URL, else the typed target. This
    /// is what the command line (Quick `--url`) and the Cloudflare ingress (Managed) carry.
    pub fn target_url(&self) -> String {
        self.origin_url()
            .unwrap_or_else(|| self.target.trim().to_owned())
    }

    /// Serves a cluster Service or Pod through a hidden Forward started before `cloudflared`.
    pub fn is_chained(&self) -> bool {
        self.origin.is_some()
    }

    /// The local port this entry keeps for itself, if it keeps one: a Forward's, or the port a
    /// Managed tunnel's origin was given, because its address in Cloudflare points at it. A Quick
    /// tunnel picks a free port at each start and keeps none. `None` while no port is chosen.
    pub fn claimed_local_port(&self) -> Option<u16> {
        let port = match (self.kind, &self.origin) {
            (Kind::Forward, _) => self.forward.local_port,
            (Kind::Managed, Some(origin)) => origin.local_port,
            _ => 0,
        };
        (port != 0).then_some(port)
    }

    /// Rejects what would break the `cloudflared` command line.
    /// The spec is the only input that reaches the argument list, so it is checked here.
    pub fn validate(&self) -> Result<(), SpecError> {
        if self.name.trim().is_empty() {
            return Err(SpecError::EmptyName);
        }
        if self.name.trim().starts_with('-') {
            return Err(SpecError::BadName);
        }
        if self.kind == Kind::Forward {
            return self.validate_forward();
        }
        let target = self.target.trim();
        match &self.origin {
            Some(origin) => self.validate_origin(origin)?,
            None if target.is_empty() => return Err(SpecError::EmptyTarget),
            None => {
                if matches!(self.kind, Kind::Quick | Kind::Managed)
                    && !(target.starts_with("http://") || target.starts_with("https://"))
                {
                    return Err(SpecError::BadQuickUrl);
                }
            }
        }
        if self.k8s != K8s::default() {
            if self.kind != Kind::Managed {
                return Err(SpecError::ClusterNeedsManaged);
            }
            let (ctx, ns) = (&self.k8s.context, &self.k8s.namespace);
            // The context goes on the kubectl command line: nothing option-like or blank.
            let ctx_ok =
                !ctx.starts_with('-') && ctx.chars().all(|c| !c.is_whitespace() && !c.is_control());
            if !valid_namespace(ns) || !ctx_ok {
                return Err(SpecError::BadCluster(format!("{ctx} / {ns}")));
            }
        }
        match self.kind {
            Kind::Managed => {
                if !valid_hostname(&self.hostname) {
                    return Err(SpecError::BadHostname(self.hostname.clone()));
                }
                if let Some(bad) = self.allowed_mail.iter().find(|m| !valid_mail(m)) {
                    return Err(SpecError::BadMail(bad.clone()));
                }
            }
            Kind::Quick => {
                if let Some(bad) = self.allowed_mail.iter().find(|m| !valid_mail(m)) {
                    return Err(SpecError::BadMail(bad.clone()));
                }
            }
            Kind::Named if self.is_driven() => {
                if !valid_hostname(&self.hostname) {
                    return Err(SpecError::BadHostname(self.hostname.clone()));
                }
                if !target.starts_with("http://") && !target.starts_with("https://") {
                    return Err(SpecError::BadQuickUrl);
                }
                let id = &self.remote.tunnel_id;
                if !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
                    || self.config_path.starts_with('-')
                {
                    return Err(SpecError::BadNamedTarget);
                }
            }
            Kind::Named => {
                if target.starts_with('-') || target.chars().any(char::is_whitespace) {
                    return Err(SpecError::BadNamedTarget);
                }
            }
            Kind::Forward => unreachable!("checked first"),
        }
        Ok(())
    }

    /// A cluster origin replaces the target URL, and `cloudflared` reaches it through a Forward of
    /// this process: the cluster is reached like a Forward's, not through `kubectl`.
    fn validate_origin(&self, origin: &ClusterOrigin) -> Result<(), SpecError> {
        if !matches!(self.kind, Kind::Quick | Kind::Managed) {
            return Err(SpecError::OriginNeedsQuickOrManaged);
        }
        if !self.target.trim().is_empty() {
            return Err(SpecError::TargetAndOrigin);
        }
        if self.kind == Kind::Managed && self.k8s != K8s::default() {
            return Err(SpecError::OriginInCluster);
        }
        let (ctx, ns) = (origin.context.trim(), &origin.namespace);
        if ctx.is_empty() || !valid_namespace(ns) {
            return Err(SpecError::BadCluster(format!("{ctx} / {ns}")));
        }
        if origin.resource.name().trim().is_empty() {
            return Err(SpecError::EmptyOriginTarget);
        }
        // A Managed port is stored in Cloudflare's ingress: it is chosen at save, never at start.
        if origin.port == 0 || (self.kind == Kind::Managed && origin.local_port == 0) {
            return Err(SpecError::ZeroPort);
        }
        Ok(())
    }

    /// A Forward is run by this process through the Kubernetes API: no command line, so the
    /// only rules are the ones the engine needs, and nothing that belongs to a Tunnel.
    fn validate_forward(&self) -> Result<(), SpecError> {
        let (ctx, ns) = (self.k8s.context.trim(), &self.k8s.namespace);
        if ctx.is_empty() || !valid_namespace(ns) {
            return Err(SpecError::BadCluster(format!("{ctx} / {ns}")));
        }
        if self.forward.resource.name().trim().is_empty() {
            return Err(SpecError::EmptyForwardTarget);
        }
        if self.forward.remote_port == 0 || self.forward.local_port == 0 {
            return Err(SpecError::ZeroPort);
        }
        let stray = [
            ("target", !self.target.trim().is_empty()),
            ("hostname", !self.hostname.trim().is_empty()),
            ("allowed mail", !self.allowed_mail.is_empty()),
            ("public setting", self.public),
            ("Cloudflare objects", self.remote != Remote::default()),
            ("cloudflared config", !self.config_path.is_empty()),
            ("cluster origin", self.origin.is_some()),
        ];
        match stray.into_iter().find(|(_, set)| *set) {
            Some((field, _)) => Err(SpecError::ForwardWithTunnelField(field)),
            None => Ok(()),
        }
    }

    /// Arguments after the `cloudflared` binary. A Forward has no `cloudflared`: none.
    pub fn args(&self) -> Vec<String> {
        if self.kind == Kind::Forward {
            return Vec::new();
        }
        let mut args = vec!["tunnel".to_owned(), "--no-autoupdate".to_owned()];
        match self.kind {
            Kind::Quick => {
                args.push("--url".to_owned());
                args.push(self.target_url());
                for mail in &self.allowed_mail {
                    args.push("--allowed-mail".to_owned());
                    args.push(mail.clone());
                }
            }
            Kind::Named if self.is_driven() => {
                args.push("--config".to_owned());
                args.push(self.config_path.clone());
                args.push("run".to_owned());
                args.push(self.remote.tunnel_id.clone());
            }
            Kind::Named => {
                args.push("run".to_owned());
                args.push(self.target.trim().to_owned());
            }
            // The token comes from the TUNNEL_TOKEN environment variable, not the command line.
            Kind::Managed => args.push("run".to_owned()),
            Kind::Forward => unreachable!("returned above"),
        }
        args
    }

    /// A Named Tunnel the app created itself (with its hostname and config file), as opposed to
    /// one that already existed and is only run by name.
    pub fn is_driven(&self) -> bool {
        self.kind == Kind::Named && !self.remote.tunnel_id.is_empty()
    }

    /// Creating or protecting a Managed Tunnel needs someone to let in, or an explicit public
    /// choice. Not part of `validate`: a Tunnel saved before Access existed has neither, and must
    /// still be loadable and editable (it just cannot start, see `unprotected`).
    pub fn check_access(&self) -> Result<(), SpecError> {
        if self.kind == Kind::Managed && self.allowed_mail.is_empty() && !self.public {
            return Err(SpecError::NeedsAccess);
        }
        Ok(())
    }

    /// A Managed Tunnel whose `cloudflared` runs in a Kubernetes namespace. A Forward is not one:
    /// it also has a namespace, but it runs in this process.
    pub fn in_cluster(&self) -> bool {
        self.kind == Kind::Managed && !self.k8s.namespace.is_empty()
    }

    /// A Managed Tunnel that would answer anyone: no Access application and not marked public.
    pub fn unprotected(&self) -> bool {
        self.kind == Kind::Managed && !self.public && self.remote.access_app_id.is_empty()
    }

    /// Where a running Managed or driven Named Tunnel answers.
    pub fn public_url(&self) -> Option<String> {
        (self.kind == Kind::Managed || self.is_driven())
            .then(|| format!("https://{}", self.hostname))
    }

    /// Exists in the Cloudflare account because of this app: deleting it there is part of
    /// deleting it here, and its name and hostname no longer change.
    pub fn remote_backed(&self) -> bool {
        self.kind == Kind::Managed || self.is_driven()
    }

    /// A Managed Tunnel with an Access application in front of its hostname.
    pub fn protected_by_access(&self) -> bool {
        self.kind == Kind::Managed && !self.remote.access_app_id.is_empty()
    }

    /// The spec as it is saved, whoever typed it: text trimmed, hostname in lowercase, and only
    /// the fields that mean something for the kind. A public Managed Tunnel is public on purpose,
    /// so it carries no emails.
    /// A draft with what its kind does not use taken out, so that a form can hold everything the
    /// user typed, switch kinds, and still send a spec the core accepts. The core keeps refusing
    /// stray fields on a saved spec (`validate`): this is the one place that drops them.
    ///
    /// A Forward uses a cluster and a target resource, nothing of a tunnel. A tunnel uses no
    /// Forward fields. Only a Quick or a Managed tunnel can serve a cluster Service, and then the
    /// Service replaces the URL, and `cloudflared` runs on this Mac, not in a cluster. Only a
    /// Managed tunnel can run `cloudflared` in a cluster.
    pub fn for_kind(mut self) -> Self {
        if self.kind == Kind::Forward {
            self.target.clear();
            self.hostname.clear();
            self.allowed_mail.clear();
            self.public = false;
            self.remote = Remote::default();
            self.config_path.clear();
            self.origin = None;
            return self;
        }
        self.forward = ForwardTarget::default();
        if !matches!(self.kind, Kind::Quick | Kind::Managed) {
            self.origin = None;
        }
        if self.origin.is_some() {
            self.target.clear();
        }
        if self.kind != Kind::Managed || self.origin.is_some() {
            self.k8s = K8s::default();
        }
        self
    }

    pub fn normalized(mut self) -> Self {
        self.name = self.name.trim().to_owned();
        self.target = self.target.trim().to_owned();
        self.hostname = self.hostname.trim().to_lowercase();
        let mails = clean_mails(std::mem::take(&mut self.allowed_mail));
        if let Some(origin) = &mut self.origin {
            origin.context = origin.context.trim().to_owned();
            origin.namespace = origin.namespace.trim().to_owned();
            let name = origin.resource.name().trim().to_owned();
            origin.resource = match origin.resource {
                Resource::Service(_) => Resource::Service(name),
                Resource::Pod(_) => Resource::Pod(name),
            };
            if self.kind == Kind::Quick {
                // Picked at each start: nothing of it is kept.
                origin.local_port = 0;
            }
        }
        match self.kind {
            Kind::Quick => {
                self.allowed_mail = mails;
                self.public = false;
                self.k8s = K8s::default();
            }
            Kind::Named => {
                self.public = false;
                self.k8s = K8s::default();
            }
            Kind::Managed => {
                if !self.public {
                    self.allowed_mail = mails;
                }
            }
            // What a Forward does not use is not trimmed away here: `validate` refuses it.
            Kind::Forward => {
                self.allowed_mail = mails;
                self.k8s.context = self.k8s.context.trim().to_owned();
                self.k8s.namespace = self.k8s.namespace.trim().to_owned();
                let name = self.forward.resource.name().trim().to_owned();
                self.forward.resource = match self.forward.resource {
                    Resource::Service(_) => Resource::Service(name),
                    Resource::Pod(_) => Resource::Pod(name),
                };
            }
        }
        if self.kind != Kind::Forward {
            self.forward = ForwardTarget::default();
        }
        self
    }

    fn forward_problem(&self) -> Option<Problem> {
        if self.forward.resource.name().is_empty() {
            Some(Problem::Target)
        } else if self.k8s.context.is_empty() {
            Some(Problem::Context)
        } else if !valid_namespace(&self.k8s.namespace) {
            Some(Problem::Namespace)
        } else if self.forward.remote_port == 0 || self.forward.local_port == 0 {
            Some(Problem::Port)
        } else {
            None
        }
    }

    /// The first thing that stops a draft from being saved, for a form to say before any round
    /// trip. `creating`: the Tunnel does not exist yet (a new Named Tunnel needs its hostname).
    pub fn first_problem(&self, creating: bool) -> Option<Problem> {
        let spec = self.clone().normalized();
        if spec.name.is_empty() {
            return Some(Problem::Name);
        }
        if spec.kind == Kind::Forward {
            return spec.forward_problem();
        }
        match &spec.origin {
            Some(origin) => {
                if let Some(problem) = origin_problem(origin) {
                    return Some(problem);
                }
            }
            None if spec.target.is_empty() => return Some(Problem::Target),
            None => {}
        }
        let needs_hostname = match spec.kind {
            Kind::Managed => true,
            Kind::Named => creating || spec.is_driven(),
            Kind::Quick | Kind::Forward => false,
        };
        if needs_hostname && !valid_hostname(&spec.hostname) {
            return Some(Problem::Hostname);
        }
        if spec.check_access().is_err() {
            return Some(Problem::Mails);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quick(target: &str, mails: &[&str]) -> TunnelSpec {
        TunnelSpec {
            id: "a".into(),
            name: "web".into(),
            kind: Kind::Quick,
            target: target.into(),
            allowed_mail: mails.iter().map(|m| (*m).to_owned()).collect(),
            ..TunnelSpec::default()
        }
    }

    fn managed(mails: &[&str], public: bool) -> TunnelSpec {
        TunnelSpec {
            id: "m".into(),
            name: "multica".into(),
            kind: Kind::Managed,
            target: "http://localhost:13000".into(),
            hostname: "multica.example.com".into(),
            allowed_mail: mails.iter().map(|m| (*m).to_owned()).collect(),
            public,
            ..TunnelSpec::default()
        }
    }

    fn forward() -> TunnelSpec {
        TunnelSpec {
            id: "f".into(),
            name: "db".into(),
            kind: Kind::Forward,
            k8s: K8s {
                context: "orbstack".into(),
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

    #[test]
    fn a_forward_is_valid_and_runs_in_this_process() {
        let spec = forward();
        assert_eq!(spec.validate(), Ok(()));
        assert!(!spec.in_cluster());
        assert!(!spec.remote_backed() && !spec.unprotected() && spec.public_url().is_none());
        assert_eq!(spec.first_problem(true), None);
        let pod = TunnelSpec {
            forward: ForwardTarget {
                resource: Resource::Pod("postgres-0".into()),
                ..spec.forward
            },
            ..spec
        };
        assert_eq!(pod.validate(), Ok(()));
    }

    #[test]
    fn an_invalid_forward_is_refused_with_its_own_error() {
        let with = |change: &dyn Fn(&mut TunnelSpec)| {
            let mut spec = forward();
            change(&mut spec);
            spec.validate()
        };
        assert_eq!(with(&|s| s.name = " ".into()), Err(SpecError::EmptyName));
        assert_eq!(with(&|s| s.name = "-x".into()), Err(SpecError::BadName));
        for ns in ["", "Bad", "-x", "a b"] {
            assert!(
                matches!(
                    with(&|s| s.k8s.namespace = ns.into()),
                    Err(SpecError::BadCluster(_))
                ),
                "{ns:?}"
            );
        }
        // The engine reads the context by name: there is no "current" one to fall back on.
        assert!(matches!(
            with(&|s| s.k8s.context.clear()),
            Err(SpecError::BadCluster(_))
        ));
        for name in ["", "  "] {
            for resource in [Resource::Service(name.into()), Resource::Pod(name.into())] {
                assert_eq!(
                    with(&|s| s.forward.resource = resource.clone()),
                    Err(SpecError::EmptyForwardTarget)
                );
            }
        }
        assert_eq!(
            with(&|s| s.forward.remote_port = 0),
            Err(SpecError::ZeroPort)
        );
        assert_eq!(
            with(&|s| s.forward.local_port = 0),
            Err(SpecError::ZeroPort)
        );
        let stray = |change: &dyn Fn(&mut TunnelSpec), field: &'static str| {
            assert_eq!(with(change), Err(SpecError::ForwardWithTunnelField(field)));
        };
        stray(&|s| s.target = "http://localhost:1".into(), "target");
        stray(&|s| s.hostname = "a.example.com".into(), "hostname");
        stray(&|s| s.allowed_mail = vec!["me@x.fr".into()], "allowed mail");
        stray(&|s| s.public = true, "public setting");
        stray(&|s| s.remote.tunnel_id = "t".into(), "Cloudflare objects");
        stray(&|s| s.config_path = "/x.yml".into(), "cloudflared config");
    }

    #[test]
    fn a_forward_draft_names_its_first_problem() {
        let with = |change: &dyn Fn(&mut TunnelSpec)| {
            let mut spec = forward();
            change(&mut spec);
            spec.first_problem(true)
        };
        assert_eq!(with(&|s| s.name.clear()), Some(Problem::Name));
        assert_eq!(
            with(&|s| s.forward.resource = Resource::Pod(" ".into())),
            Some(Problem::Target)
        );
        assert_eq!(with(&|s| s.k8s.context.clear()), Some(Problem::Context));
        assert_eq!(
            with(&|s| s.k8s.namespace = "Bad".into()),
            Some(Problem::Namespace)
        );
        assert_eq!(with(&|s| s.forward.local_port = 0), Some(Problem::Port));
        // A Forward needs no hostname.
        assert_eq!(with(&|_| {}), None);
    }

    #[test]
    fn only_a_forward_keeps_its_forward_fields() {
        let draft = TunnelSpec {
            name: " db ".into(),
            k8s: K8s {
                context: " orbstack ".into(),
                namespace: " data ".into(),
            },
            forward: ForwardTarget {
                resource: Resource::Service(" postgres ".into()),
                ..forward().forward
            },
            ..forward()
        };
        let kept = draft.clone().normalized();
        assert_eq!(kept.k8s.context, "orbstack");
        assert_eq!(kept.k8s.namespace, "data");
        assert_eq!(kept.forward.resource, Resource::Service("postgres".into()));
        let quick = TunnelSpec {
            kind: Kind::Quick,
            ..draft
        }
        .normalized();
        assert!(quick.forward.is_unset());
    }

    #[test]
    fn a_forward_has_no_command_line() {
        assert!(forward().args().is_empty());
    }

    fn origin() -> ClusterOrigin {
        ClusterOrigin {
            context: "orbstack".into(),
            namespace: "web".into(),
            resource: Resource::Service("site".into()),
            port: 80,
            local_port: 0,
        }
    }

    /// A Quick tunnel with a cluster origin in place of its URL.
    fn chained_quick() -> TunnelSpec {
        TunnelSpec {
            origin: Some(origin()),
            ..quick("", &[])
        }
    }

    /// A Managed tunnel with a cluster origin: its local port is already chosen.
    fn chained_managed() -> TunnelSpec {
        TunnelSpec {
            origin: Some(ClusterOrigin {
                local_port: 43210,
                ..origin()
            }),
            target: String::new(),
            ..managed(&["me@x.fr"], false)
        }
    }

    #[test]
    fn a_forward_and_a_managed_origin_claim_their_local_port_a_quick_one_does_not() {
        let forward = TunnelSpec {
            kind: Kind::Forward,
            forward: ForwardTarget {
                local_port: 15432,
                ..ForwardTarget::default()
            },
            ..TunnelSpec::default()
        };
        assert_eq!(forward.claimed_local_port(), Some(15432));
        assert_eq!(chained_managed().claimed_local_port(), Some(43210));
        // A Quick tunnel picks a free port at each start: nothing is kept for it.
        let mut quick = chained_quick();
        quick.origin.as_mut().unwrap().local_port = 5555;
        assert_eq!(quick.claimed_local_port(), None);
        // No port chosen yet, and no cluster: nothing claimed.
        assert_eq!(forward_without_port().claimed_local_port(), None);
        assert_eq!(managed(&[], false).claimed_local_port(), None);
    }

    fn forward_without_port() -> TunnelSpec {
        TunnelSpec {
            kind: Kind::Forward,
            ..TunnelSpec::default()
        }
    }

    #[test]
    fn a_draft_for_its_kind_drops_what_the_kind_does_not_use() {
        // A Forward form that still holds what was typed for a tunnel before the kind was switched:
        // the core refuses it as it is, and accepts it once it is cleaned.
        let stray = TunnelSpec {
            target: "http://localhost:3000".into(),
            hostname: "app.example.com".into(),
            allowed_mail: vec!["me@x.fr".into()],
            public: true,
            config_path: "/tmp/c.yml".into(),
            origin: Some(origin()),
            ..forward()
        };
        assert_eq!(
            stray.validate(),
            Err(SpecError::ForwardWithTunnelField("target"))
        );
        let clean = stray.for_kind();
        assert_eq!(clean.validate(), Ok(()));
        assert!(clean.target.is_empty() && clean.hostname.is_empty() && clean.origin.is_none());
        assert!(clean.allowed_mail.is_empty() && !clean.public && clean.config_path.is_empty());
        assert_eq!(
            clean.forward,
            forward().forward,
            "what a Forward uses stays"
        );

        // A tunnel keeps no Forward fields.
        let tunnel = TunnelSpec {
            forward: forward().forward,
            ..managed(&["me@x.fr"], false)
        };
        assert_eq!(tunnel.for_kind().forward, ForwardTarget::default());
    }

    #[test]
    fn a_cluster_origin_replaces_the_url_and_cloudflared_in_the_cluster() {
        let in_cluster = K8s {
            context: "orbstack".into(),
            namespace: "web".into(),
        };
        // Managed: the origin wins over the URL and over `cloudflared` in a cluster.
        let both = TunnelSpec {
            // A Managed tunnel keeps the local port it was given.
            origin: Some(ClusterOrigin {
                local_port: 43210,
                ..origin()
            }),
            k8s: in_cluster.clone(),
            ..managed(&["me@x.fr"], false)
        }
        .for_kind();
        assert!(both.target.is_empty() && both.k8s == K8s::default());
        assert!(both.is_chained() && !both.in_cluster());
        assert_eq!(both.validate(), Ok(()));
        // No origin: `cloudflared` in a cluster stays, with its URL.
        let deployed = TunnelSpec {
            k8s: in_cluster.clone(),
            ..managed(&["me@x.fr"], false)
        }
        .for_kind();
        assert!(deployed.in_cluster() && !deployed.target.is_empty());
        // Only a Quick or a Managed tunnel can serve a Service.
        let named = TunnelSpec {
            kind: Kind::Named,
            origin: Some(origin()),
            ..quick("web", &[])
        }
        .for_kind();
        assert!(named.origin.is_none());
        // A Quick tunnel runs on this Mac: no cluster of its own.
        let quick = TunnelSpec {
            k8s: in_cluster,
            ..quick("http://localhost:3000", &[])
        }
        .for_kind();
        assert_eq!(quick.k8s, K8s::default());
    }

    #[test]
    fn a_chained_tunnel_serves_the_local_port_of_its_forward() {
        let managed = chained_managed();
        assert_eq!(managed.validate(), Ok(()));
        assert!(managed.is_chained());
        assert_eq!(
            managed.origin_url().as_deref(),
            Some("http://127.0.0.1:43210")
        );
        assert_eq!(managed.target_url(), "http://127.0.0.1:43210");
        assert!(!managed.in_cluster(), "cloudflared runs on this Mac");

        let mut quick = chained_quick();
        quick.origin.as_mut().unwrap().local_port = 5555;
        assert_eq!(quick.validate(), Ok(()));
        assert_eq!(
            quick.args(),
            [
                "tunnel",
                "--no-autoupdate",
                "--url",
                "http://127.0.0.1:5555"
            ]
        );
        // A tunnel with a typed target has no origin URL, and serves its target.
        let typed = self::quick(" http://localhost:3000 ", &[]);
        assert_eq!(typed.origin_url(), None);
        assert_eq!(typed.target_url(), "http://localhost:3000");
    }

    #[test]
    fn a_tunnel_has_a_target_or_a_cluster_origin_never_both_never_neither() {
        assert_eq!(chained_quick().validate(), Ok(()));
        let mut both = chained_quick();
        both.target = "http://localhost:3000".into();
        assert_eq!(both.validate(), Err(SpecError::TargetAndOrigin));
        let mut both = chained_managed();
        both.target = "http://localhost:3000".into();
        assert_eq!(both.validate(), Err(SpecError::TargetAndOrigin));
        let neither = quick("", &[]);
        assert_eq!(neither.validate(), Err(SpecError::EmptyTarget));
        // A URL is still checked when there is no origin.
        assert_eq!(
            quick("ftp://x", &[]).validate(),
            Err(SpecError::BadQuickUrl)
        );
    }

    #[test]
    fn a_cluster_origin_is_for_quick_and_managed_tunnels_only() {
        let named = TunnelSpec {
            kind: Kind::Named,
            ..chained_quick()
        };
        assert_eq!(named.validate(), Err(SpecError::OriginNeedsQuickOrManaged));
        let mut forward = forward();
        forward.origin = Some(origin());
        assert_eq!(
            forward.validate(),
            Err(SpecError::ForwardWithTunnelField("cluster origin"))
        );
    }

    #[test]
    fn a_tunnel_that_runs_in_the_cluster_takes_no_cluster_origin() {
        let mut spec = chained_managed();
        spec.k8s = K8s {
            context: "orbstack".into(),
            namespace: "multica".into(),
        };
        assert_eq!(spec.validate(), Err(SpecError::OriginInCluster));
        // Quick keeps its own error for any cluster placement.
        let mut quick = chained_quick();
        quick.k8s.namespace = "ok".into();
        assert_eq!(quick.validate(), Err(SpecError::ClusterNeedsManaged));
    }

    #[test]
    fn a_cluster_origin_is_checked_like_a_forward() {
        let with = |change: &dyn Fn(&mut ClusterOrigin)| {
            let mut spec = chained_managed();
            change(spec.origin.as_mut().unwrap());
            spec.validate()
        };
        assert!(matches!(
            with(&|o| o.context.clear()),
            Err(SpecError::BadCluster(_))
        ));
        for ns in ["", "Bad", "-x", "a b"] {
            assert!(
                matches!(
                    with(&|o| o.namespace = ns.into()),
                    Err(SpecError::BadCluster(_))
                ),
                "{ns:?}"
            );
        }
        for name in ["", "  "] {
            for resource in [Resource::Service(name.into()), Resource::Pod(name.into())] {
                assert_eq!(
                    with(&|o| o.resource = resource.clone()),
                    Err(SpecError::EmptyOriginTarget)
                );
            }
        }
        assert_eq!(with(&|o| o.port = 0), Err(SpecError::ZeroPort));
        // Managed: its local port is in Cloudflare's ingress, so it cannot be left for the start.
        assert_eq!(with(&|o| o.local_port = 0), Err(SpecError::ZeroPort));
        // Quick: picked at each start.
        assert_eq!(chained_quick().validate(), Ok(()));
    }

    #[test]
    fn a_cluster_origin_draft_names_its_first_problem() {
        let with = |change: &dyn Fn(&mut ClusterOrigin)| {
            let mut spec = chained_quick();
            change(spec.origin.as_mut().unwrap());
            spec.first_problem(true)
        };
        assert_eq!(with(&|_| {}), None, "no local port to ask for");
        assert_eq!(
            with(&|o| o.resource = Resource::Pod(" ".into())),
            Some(Problem::Target)
        );
        assert_eq!(with(&|o| o.context.clear()), Some(Problem::Context));
        assert_eq!(
            with(&|o| o.namespace = "Bad".into()),
            Some(Problem::Namespace)
        );
        assert_eq!(with(&|o| o.port = 0), Some(Problem::Port));
        // A draft with an origin has a target by definition.
        let mut managed = chained_managed();
        managed.origin.as_mut().unwrap().local_port = 0;
        assert_eq!(managed.first_problem(true), None);
    }

    #[test]
    fn normalizing_trims_an_origin_and_a_quick_one_keeps_no_port() {
        let draft = TunnelSpec {
            origin: Some(ClusterOrigin {
                context: " orbstack ".into(),
                namespace: " web ".into(),
                resource: Resource::Pod(" site-0 ".into()),
                port: 80,
                local_port: 4000,
            }),
            ..chained_quick()
        };
        let quick = draft.clone().normalized();
        let origin = quick.origin.unwrap();
        assert_eq!(
            (origin.context.as_str(), origin.namespace.as_str()),
            ("orbstack", "web")
        );
        assert_eq!(origin.resource, Resource::Pod("site-0".into()));
        assert_eq!(origin.local_port, 0, "a Quick port is picked at each start");
        let managed = TunnelSpec {
            kind: Kind::Managed,
            public: true,
            hostname: "a.example.com".into(),
            ..draft
        }
        .normalized();
        assert_eq!(managed.origin.unwrap().local_port, 4000);
    }

    #[test]
    fn a_spec_without_an_origin_is_saved_as_before() {
        let text = toml::to_string_pretty(&managed(&["me@x.fr"], false)).unwrap();
        assert!(!text.contains("origin"), "{text}");
        let back: TunnelSpec = toml::from_str(&text).unwrap();
        assert_eq!(back.origin, None);
        // With one, it round trips, and a Quick's port is not written.
        let chained = chained_quick();
        let text = toml::to_string_pretty(&chained).unwrap();
        assert!(text.contains("[origin]"), "{text}");
        assert!(!text.contains("local_port"), "{text}");
        assert_eq!(toml::from_str::<TunnelSpec>(&text).unwrap(), chained);
    }

    #[test]
    fn a_managed_tunnel_needs_emails_or_an_explicit_public_choice() {
        assert_eq!(
            managed(&[], false).check_access(),
            Err(SpecError::NeedsAccess)
        );
        assert_eq!(managed(&["me@x.fr"], false).check_access(), Ok(()));
        assert_eq!(managed(&[], true).check_access(), Ok(()));
        // A Tunnel saved before Access existed still validates, so it can be loaded and edited.
        assert_eq!(managed(&[], false).validate(), Ok(()));
        assert_eq!(
            managed(&["--x"], false).validate(),
            Err(SpecError::BadMail("--x".into()))
        );
    }

    #[test]
    fn a_managed_tunnel_without_an_access_app_is_unprotected_unless_public() {
        let mut spec = managed(&["me@x.fr"], false);
        assert!(spec.unprotected());
        spec.remote.access_app_id = "app-1".into();
        assert!(!spec.unprotected());
        assert!(!managed(&[], true).unprotected());
        assert!(!quick("http://localhost:1", &[]).unprotected());
    }

    #[test]
    fn a_cluster_placement_is_checked() {
        let mut spec = managed(&["me@x.fr"], false);
        assert!(!spec.in_cluster());
        spec.k8s = K8s {
            context: "orbstack".into(),
            namespace: "multica".into(),
        };
        assert_eq!(spec.validate(), Ok(()));
        assert!(spec.in_cluster());
        for bad in ["", "Bad", "-x", "a b", "x_y"] {
            spec.k8s.namespace = bad.into();
            assert!(spec.validate().is_err(), "{bad:?}");
        }
        spec.k8s = K8s {
            context: "--token=x".into(),
            namespace: "ok".into(),
        };
        assert!(matches!(spec.validate(), Err(SpecError::BadCluster(_))));
        let mut named = quick("http://localhost:1", &[]);
        named.k8s.namespace = "ok".into();
        assert_eq!(named.validate(), Err(SpecError::ClusterNeedsManaged));
    }

    #[test]
    fn quick_args_carry_url_and_each_mail() {
        let spec = quick("http://localhost:13000", &["a@x.fr", "*@y.fr"]);
        assert_eq!(
            spec.args(),
            [
                "tunnel",
                "--no-autoupdate",
                "--url",
                "http://localhost:13000",
                "--allowed-mail",
                "a@x.fr",
                "--allowed-mail",
                "*@y.fr"
            ]
        );
    }

    #[test]
    fn named_args_run_the_tunnel() {
        let spec = TunnelSpec {
            kind: Kind::Named,
            target: "multica".into(),
            ..quick("", &[])
        };
        assert_eq!(spec.args(), ["tunnel", "--no-autoupdate", "run", "multica"]);
    }

    #[test]
    fn rejects_flag_injection() {
        let named = TunnelSpec {
            kind: Kind::Named,
            target: "--url".into(),
            ..quick("", &[])
        };
        assert_eq!(named.validate(), Err(SpecError::BadNamedTarget));
        assert_eq!(
            quick("ftp://x", &[]).validate(),
            Err(SpecError::BadQuickUrl)
        );
        assert_eq!(
            quick("http://x", &["--token"]).validate(),
            Err(SpecError::BadMail("--token".into()))
        );
        assert_eq!(
            quick("http://x", &["a b"]).validate(),
            Err(SpecError::BadMail("a b".into()))
        );
    }

    #[test]
    fn managed_runs_without_a_token_on_the_command_line() {
        let spec = TunnelSpec {
            kind: Kind::Managed,
            hostname: "multica.example.com".into(),
            public: true,
            ..quick("http://localhost:13000", &[])
        };
        assert_eq!(spec.validate(), Ok(()));
        assert_eq!(spec.args(), ["tunnel", "--no-autoupdate", "run"]);
        assert_eq!(
            spec.public_url().as_deref(),
            Some("https://multica.example.com")
        );
    }

    #[test]
    fn a_driven_named_tunnel_runs_from_its_own_config_file() {
        let spec = TunnelSpec {
            kind: Kind::Named,
            hostname: "multica.example.com".into(),
            config_path: "/cfg/1111.yml".into(),
            remote: Remote {
                tunnel_id: "1111-aaaa".into(),
                ..Remote::default()
            },
            ..quick("http://localhost:13000", &[])
        };
        assert!(spec.is_driven());
        assert_eq!(spec.validate(), Ok(()));
        assert_eq!(
            spec.args(),
            [
                "tunnel",
                "--no-autoupdate",
                "--config",
                "/cfg/1111.yml",
                "run",
                "1111-aaaa"
            ]
        );
        assert_eq!(
            spec.public_url().as_deref(),
            Some("https://multica.example.com")
        );
    }

    #[test]
    fn managed_needs_a_real_hostname() {
        for bad in [
            "",
            "localhost",
            "-a.example.com",
            "a..com",
            "A.example.com",
            "a b.com",
            "a_b.com",
        ] {
            let spec = TunnelSpec {
                kind: Kind::Managed,
                hostname: bad.into(),
                ..quick("http://localhost:1", &[])
            };
            assert_eq!(
                spec.validate(),
                Err(SpecError::BadHostname(bad.into())),
                "{bad}"
            );
        }
    }

    #[test]
    fn accepts_a_plain_spec() {
        assert_eq!(
            quick("http://localhost:13000", &["a@x.fr"]).validate(),
            Ok(())
        );
    }

    #[test]
    fn a_tunnel_setting_replaces_the_app_wide_idle_timeout() {
        use std::time::Duration;
        let mut spec = quick("http://localhost:1", &[]);
        // No setting of its own: the default applies; 0 there means never.
        assert_eq!(spec.idle_limit(30), Some(Duration::from_secs(30 * 60)));
        assert_eq!(spec.idle_limit(0), None);
        // Its own setting wins over the default, in both directions.
        spec.idle_minutes = Some(5);
        assert_eq!(spec.idle_limit(30), Some(Duration::from_secs(5 * 60)));
        assert_eq!(spec.idle_limit(0), Some(Duration::from_secs(5 * 60)));
        // Its own 0 means never, even when the default is a timeout.
        spec.idle_minutes = Some(0);
        assert_eq!(spec.idle_limit(30), None);
    }
    #[test]
    fn normalizing_keeps_only_what_the_kind_uses() {
        let draft = TunnelSpec {
            name: "  web ".into(),
            target: " http://localhost:3000 ".into(),
            hostname: " Web.Example.COM ".into(),
            allowed_mail: vec![" a@x.fr ".into(), "".into(), "a@x.fr".into()],
            public: true,
            k8s: K8s {
                context: "c".into(),
                namespace: "n".into(),
            },
            ..quick("x", &[])
        };
        let quick_spec = draft.clone().normalized();
        assert_eq!(quick_spec.name, "web");
        assert_eq!(quick_spec.hostname, "web.example.com");
        assert_eq!(quick_spec.allowed_mail, ["a@x.fr"]);
        assert!(!quick_spec.public && quick_spec.k8s == K8s::default());

        let named = TunnelSpec {
            kind: Kind::Named,
            ..draft.clone()
        }
        .normalized();
        assert!(named.allowed_mail.is_empty());

        // Public is a choice: it wins over typed emails.
        let public = TunnelSpec {
            kind: Kind::Managed,
            ..draft.clone()
        }
        .normalized();
        assert!(public.public && public.allowed_mail.is_empty());
        assert_eq!(public.k8s.namespace, "n");

        let guarded = TunnelSpec {
            kind: Kind::Managed,
            public: false,
            ..draft
        }
        .normalized();
        assert_eq!(guarded.allowed_mail, ["a@x.fr"]);
    }

    #[test]
    fn a_draft_names_its_first_problem() {
        let mut spec = managed(&[], false);
        spec.hostname = "multica.example.com".into();
        assert_eq!(spec.first_problem(true), Some(Problem::Mails));
        spec.public = true;
        assert_eq!(spec.first_problem(true), None);
        spec.hostname = "nodots".into();
        assert_eq!(spec.first_problem(true), Some(Problem::Hostname));
        spec.name = "  ".into();
        assert_eq!(spec.first_problem(true), Some(Problem::Name));

        // A Named Tunnel run by name (legacy) needs no hostname; a new one does.
        let legacy = TunnelSpec {
            kind: Kind::Named,
            ..quick("my-tunnel", &[])
        };
        assert_eq!(legacy.first_problem(false), None);
        assert_eq!(legacy.first_problem(true), Some(Problem::Hostname));
    }
}
