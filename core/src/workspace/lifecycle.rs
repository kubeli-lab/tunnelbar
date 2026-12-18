//! Starting, stopping and deleting.

use super::*;

impl Workspace {
    // MARK: Running

    /// `api_token` is only used by Managed Tunnels, to fetch the token `cloudflared` runs with.
    /// That token goes to the process through its environment (or into a Secret of the cluster)
    /// and is never stored. A Forward needs none and starts at once: it is Starting until the
    /// cluster answers, and a refusal comes as its `Failed` state, not as an error here. A Tunnel
    /// that serves a cluster Service starts its hidden Forward the same way and returns `Starting`:
    /// `cloudflared` starts once the Forward is connected, and a Forward that fails stops the
    /// Tunnel with its reason as `Failed`.
    pub fn start(&self, id: &str, api_token: Option<&str>) -> Result<()> {
        let spec = self.find(id)?;
        // A new run gets its whole idle timeout, whatever the previous one had counted.
        lock(&self.idle).forget(id);
        let placement = spec.placement();
        if placement == Placement::Forward {
            spec.validate()?;
            let config = lock(&self.config);
            self.forwards
                .activate(&config.tunnels, config.idle_minutes, id, None);
            return Ok(());
        }
        if placement == Placement::Chain {
            return self.start_chained(&spec, api_token);
        }
        if spec.kind != Kind::Managed {
            lock(&self.supervisor).start(&spec)?;
            return Ok(());
        }
        let run_token = self.managed_run_token(&spec, api_token)?;
        let r = &spec.remote;
        if placement == Placement::Deployment {
            // The token goes into a Secret in the namespace, through kubectl's standard input.
            let name = k8s::resource_name(&r.tunnel_id)?;
            self.kubectl()?.apply(&spec.k8s, &name, &run_token, 1)?;
            self.set_cluster(id, ClusterState::Starting);
            return Ok(());
        }
        lock(&self.supervisor).start_with_env(&spec, &[("TUNNEL_TOKEN", run_token.as_str())])?;
        Ok(())
    }

    /// What stops a Managed Tunnel from starting, wherever it runs, and the token it runs with:
    /// no protection in front of its hostname, no Cloudflare credentials, no token to fetch.
    /// Only for a Managed Tunnel.
    pub(super) fn managed_run_token(
        &self,
        spec: &TunnelSpec,
        api_token: Option<&str>,
    ) -> Result<String> {
        // A public hostname with nothing in front of it never starts by accident.
        if spec.unprotected() {
            return Err(Error::NotProtected);
        }
        let auth = self.auth(api_token)?;
        let r = &spec.remote;
        Ok(self
            .env
            .client
            .run_token(&auth.token, &r.account_id, &r.tunnel_id)?)
    }

    /// Stops a Tunnel: ends its process, or scales its Deployment to zero when it runs in a
    /// cluster (then it blocks on `kubectl`). The Deployment and its Secret stay, so starting
    /// again is instant.
    pub fn stop(&self, id: &str) -> Result<()> {
        match self.find(id) {
            Ok(spec) => self.stop_spec(&spec),
            Err(_) => {
                self.stop_chain(id);
                lock(&self.supervisor).stop(id);
                Ok(())
            }
        }
    }

    pub(super) fn stop_spec(&self, spec: &TunnelSpec) -> Result<()> {
        match spec.placement() {
            Placement::Forward => {
                self.forwards.deactivate(&spec.id);
                return Ok(());
            }
            Placement::Chain => {
                self.stop_chain(&spec.id);
                return Ok(());
            }
            Placement::Process => {
                lock(&self.supervisor).stop(&spec.id);
                return Ok(());
            }
            Placement::Deployment => {}
        }
        let name = k8s::resource_name(&spec.remote.tunnel_id)?;
        match self.kubectl()?.scale(&spec.k8s, &name, 0) {
            Ok(()) => {}
            // Never deployed: already stopped.
            Err(KubeError::Failed(m)) if m.contains("NotFound") || m.contains("not found") => {}
            Err(e) => return Err(e.into()),
        }
        self.set_cluster(&spec.id, ClusterState::Stopped);
        Ok(())
    }

    /// Ends every process this app started. Call before quitting. A Tunnel that serves a cluster
    /// Service ends `cloudflared` first, then its Forward.
    pub fn shutdown(&self) {
        for id in self.chains.ids() {
            self.stop_chain(&id);
        }
        lock(&self.supervisor).stop_all();
        self.forwards.deactivate_all();
    }

    /// Forwards the engine stopped since the last call because another Forward took their local
    /// port: `(stopped, by)`, as names. Call it when notified, like `enforce_idle_timeout`.
    pub fn take_displaced(&self) -> Vec<(String, String)> {
        let name = |id: &str| {
            self.find(id)
                .map_or_else(|_| id.to_owned(), |spec| spec.name)
        };
        self.forwards
            .take_displaced()
            .into_iter()
            .map(|d| (name(&d.id), name(&d.by)))
            .collect()
    }

    // MARK: Deleting

    /// Removes the saved Tunnel from this app only. A Managed Tunnel stays in Cloudflare.
    pub fn forget(&self, id: &str) -> Result<()> {
        self.stop_chain(id);
        lock(&self.supervisor).stop(id);
        self.forwards.deactivate(id);
        self.edit(|config| {
            config.remove(id);
            Ok(())
        })?;
        lock(&self.supervisor).forget(id);
        Ok(())
    }

    /// Deletes what the app created in Cloudflare for this Tunnel, then the saved Tunnel. If
    /// Cloudflare refuses, it stays saved so the deletion can be retried. Returns whether its DNS
    /// record was removed too (a Named Tunnel's record has no CLI command: it needs a token that
    /// may be missing).
    pub fn delete_remote_backed(&self, api_token: Option<&str>, id: &str) -> Result<bool> {
        let spec = self.find(id)?;
        match spec.kind {
            Kind::Managed => self.delete_managed(api_token, &spec).map(|()| true),
            Kind::Named if spec.is_driven() => self.delete_named(api_token, &spec),
            _ => Err(Error::Invalid(
                "this tunnel was not created by the app".into(),
            )),
        }
    }

    fn delete_managed(&self, api_token: Option<&str>, spec: &TunnelSpec) -> Result<()> {
        let auth = self.auth(api_token)?;
        self.stop_and_wait(&spec.id);
        if spec.placement() == Placement::Deployment {
            // Before the Cloudflare side: a Deployment left running would crash-loop on a token
            // for a Tunnel that no longer exists. If the cluster is unreachable the deletion stops
            // here and can be retried.
            let name = k8s::resource_name(&spec.remote.tunnel_id)?;
            self.kubectl()?.delete(&spec.k8s, &name)?;
            lock(&self.clusters).remove(&spec.id);
        }
        manage::delete(&self.env.client, &auth.token, spec)?;
        self.forget(&spec.id)
    }

    fn delete_named(&self, api_token: Option<&str>, spec: &TunnelSpec) -> Result<bool> {
        self.stop_and_wait(&spec.id);
        let cli = self.cli();
        if !cli.logged_in() {
            return Err(Error::NotLoggedIn);
        }
        // The settings token, else the login certificate's: either one can remove the record.
        let dns_removed = self
            .auth(api_token)
            .is_ok_and(|auth| self.remove_dns(&auth, spec));
        cli.delete_tunnel(&spec.remote.tunnel_id)?;
        cli.remove_files(&spec.remote.tunnel_id);
        self.forget(&spec.id)?;
        Ok(dns_removed)
    }

    /// Cloudflare refuses to delete a Tunnel with live connections: let the process end first.
    pub(super) fn stop_and_wait(&self, id: &str) {
        self.stop_chain(id);
        lock(&self.supervisor).stop(id);
        let deadline = Instant::now() + STOP_WAIT;
        while Instant::now() < deadline
            && lock(&self.supervisor)
                .status(id)
                .is_some_and(|s| s.state.is_active())
        {
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Best effort: deletes the CNAME `cloudflared tunnel route dns` created, which has no CLI
    /// command. Only a record pointing at this very tunnel is touched.
    fn remove_dns(&self, auth: &Auth, spec: &TunnelSpec) -> bool {
        let client = &self.env.client;
        let content = format!("{}.cfargotunnel.com", spec.remote.tunnel_id);
        let removed = || -> std::result::Result<bool, ApiError> {
            let zone = match &auth.zone {
                Some(zone) => zone.clone(),
                None => {
                    let zones = client.zones(&auth.token, &auth.account)?;
                    match pick_zone(&spec.hostname, &zones) {
                        Some(zone) => zone.id.clone(),
                        None => return Ok(false),
                    }
                }
            };
            let Some(record) = client.find_dns(&auth.token, &zone, &spec.hostname, &content)?
            else {
                return Ok(false);
            };
            client.delete_dns(&auth.token, &zone, &record)?;
            Ok(true)
        };
        removed().unwrap_or(false)
    }
}
