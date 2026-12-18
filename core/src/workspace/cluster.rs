//! Kubernetes, and finding services to put behind a Tunnel.

use super::*;
use crate::forward::catalog::TargetChoice;

impl Workspace {
    // MARK: Kubernetes

    pub(super) fn kubectl(&self) -> Result<Kubectl> {
        self.env
            .kubectl()
            .map(Kubectl::new)
            .ok_or(Error::KubectlMissing)
    }

    pub(super) fn set_cluster(&self, id: &str, state: ClusterState) {
        lock(&self.clusters).insert(id.to_owned(), state);
    }

    pub fn kubectl_installed(&self) -> bool {
        self.env.kubectl().is_some()
    }

    /// kubeconfig contexts. Network-free but runs a process.
    pub fn kube_contexts(&self) -> Result<Vec<String>> {
        Ok(self.kubectl()?.contexts()?)
    }

    /// Namespaces of a cluster (empty context = the current one).
    pub fn kube_namespaces(&self, context: &str) -> Result<Vec<String>> {
        Ok(self.kubectl()?.namespaces(context)?)
    }

    // MARK: Forwards

    /// What the engine says about a saved Forward; `None` when `id` is not one. The same status
    /// `tunnels()` reads, with the typed state, the connected pod and the idle deadline.
    pub fn forward_status(&self, id: &str) -> Option<ForwardStatus> {
        let spec = self.find(id).ok()?;
        (spec.placement() == Placement::Forward).then(|| self.forwards.status(id))
    }

    /// The config the engine thread is started with, if a question starts it.
    fn engine_start(&self) -> (Vec<TunnelSpec>, u32) {
        let config = lock(&self.config);
        (config.tunnels.clone(), config.idle_minutes)
    }

    /// kubeconfig contexts, sorted, as the engine reads them. The first call starts the engine
    /// thread, which asks the login shell for `KUBECONFIG` and `PATH`: it can take a moment.
    /// Blocks: call off the main thread.
    pub fn forward_contexts(&self) -> Result<Vec<String>> {
        let (specs, idle) = self.engine_start();
        Ok(self.forwards.contexts(&specs, idle)?)
    }

    /// Namespaces of a context, sorted. Network: blocks, call off the main thread.
    pub fn forward_namespaces(&self, context: &str) -> Result<Vec<String>> {
        let (specs, idle) = self.engine_start();
        Ok(self.forwards.namespaces(&specs, idle, context)?)
    }

    /// What a Forward can reach in a namespace: its Services with their ports (those with pods
    /// behind them), then its running Pods. Network: blocks, call off the main thread.
    pub fn forward_targets(&self, context: &str, namespace: &str) -> Result<Vec<TargetChoice>> {
        let (specs, idle) = self.engine_start();
        Ok(self.forwards.targets(&specs, idle, context, namespace)?)
    }

    /// Re-reads what each in-cluster Tunnel's Deployment is doing. Returns whether anything
    /// changed, so the UI reloads only then.
    pub fn refresh_clusters(&self) -> bool {
        let specs: Vec<TunnelSpec> = lock(&self.config)
            .tunnels
            .iter()
            .filter(|s| s.placement() == Placement::Deployment)
            .cloned()
            .collect();
        let Ok(kubectl) = self.kubectl() else {
            return false;
        };
        let mut changed = false;
        for spec in specs {
            let state = k8s::resource_name(&spec.remote.tunnel_id)
                .and_then(|name| kubectl.state(&spec.k8s, &name))
                .unwrap_or_else(|e| ClusterState::Failed(e.to_string()));
            if lock(&self.clusters).insert(spec.id.clone(), state.clone()) != Some(state) {
                changed = true;
            }
        }
        changed
    }

    /// The last lines the in-cluster pod wrote.
    pub fn cluster_logs(&self, id: &str) -> Vec<String> {
        let Ok(spec) = self.find(id) else {
            return Vec::new();
        };
        let Ok(name) = k8s::resource_name(&spec.remote.tunnel_id) else {
            return Vec::new();
        };
        self.kubectl()
            .and_then(|k| k.logs(&spec.k8s, &name, 200).map_err(Into::into))
            .unwrap_or_default()
    }

    // MARK: Discovery

    /// Docker (Compose) containers publishing a port on this Mac and Kubernetes Services of the
    /// current context, each with a suggested name and subdomain under `base_domain`. Both
    /// lookups run at once and give up after a few seconds.
    pub fn detect_services(&self, base_domain: &str) -> Vec<discover::Found> {
        let (docker, kube) = std::thread::scope(|scope| {
            let docker = scope.spawn(|| {
                discover::locate_docker()
                    .map(|bin| discover::detect_docker(&bin))
                    .unwrap_or_default()
            });
            let kube = scope.spawn(|| {
                self.env
                    .kubectl()
                    .map(|bin| discover::detect_kubernetes(Kubectl::new(bin)))
                    .unwrap_or_default()
            });
            (
                docker.join().unwrap_or_default(),
                kube.join().unwrap_or_default(),
            )
        });
        let mut found: Vec<discover::Found> = docker.into_iter().chain(kube).collect();
        let existing = lock(&self.config).tunnels.clone();
        discover::suggest(&mut found, &existing, base_domain);
        found
    }

    /// The domain new subdomains go under. Taken from the saved Domain tunnels first (they share
    /// one), otherwise asked to Cloudflare: the zone of the cloudflared login, or the only zone of
    /// the account when a settings token is used. Empty when unknown.
    pub fn suggest_domain(&self, api_token: Option<&str>) -> String {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for spec in lock(&self.config)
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
        let client = &self.env.client;
        match &auth.zone {
            Some(zone) => client.zone_name(&auth.token, zone).unwrap_or_default(),
            None => match client.zones(&auth.token, &auth.account) {
                Ok(zones) if zones.len() == 1 => zones[0].name.clone(),
                _ => String::new(),
            },
        }
    }
}
