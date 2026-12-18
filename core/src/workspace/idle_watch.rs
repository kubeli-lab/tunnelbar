//! Stopping the Tunnels that carry no traffic.

use super::*;

impl Workspace {
    // MARK: Idle timeout

    pub fn idle_timeout_minutes(&self) -> u32 {
        lock(&self.config).idle_minutes
    }

    /// The app-wide idle timeout; 0 = never. A new limit starts counting from now.
    pub fn set_idle_timeout_minutes(&self, minutes: u32) -> Result<()> {
        self.edit(|config| {
            config.idle_minutes = minutes;
            Ok(())
        })?;
        lock(&self.idle).clear();
        Ok(())
    }

    /// Looks at the traffic of every running Tunnel and stops the ones that carried none for the
    /// whole idle timeout. Returns the names of the Tunnels it stopped. Call it every half minute
    /// or so. It asks the cluster for pod metrics: off the main thread. A Forward counts its own
    /// idle time: the engine stops it, and this reports it here once.
    pub fn enforce_idle_timeout(&self) -> Vec<String> {
        self.enforce_idle_timeout_at(Instant::now())
    }

    pub(super) fn enforce_idle_timeout_at(&self, now: Instant) -> Vec<String> {
        let (default_minutes, specs, all) = {
            let config = lock(&self.config);
            let local = config
                .tunnels
                .iter()
                .filter(|spec| spec.placement() != Placement::Forward)
                .cloned()
                .collect::<Vec<_>>();
            (config.idle_minutes, local, config.tunnels.clone())
        };
        let kubectl = self
            .env
            .kubectl()
            .map(|bin| Kubectl::new(bin).with_timeout(Duration::from_secs(6)));
        // Looking is slow (it may reach a cluster): done before the tracker is taken.
        let looks: Vec<_> = specs
            .into_iter()
            .map(|spec| {
                // The tunnel's own timeout, else the app-wide one; none = it never idles out.
                let limit = spec.idle_limit(default_minutes);
                let look = limit.map(|_| self.look(&spec, kubectl.as_ref()));
                (spec, limit, look)
            })
            .collect();
        let mut due = Vec::new();
        {
            let mut tracker = lock(&self.idle);
            for (spec, limit, look) in looks {
                match (limit, look) {
                    (Some(limit), Some(Look::Read(reading))) => {
                        if tracker.observe(&spec.id, reading, now) >= limit {
                            due.push(spec);
                        }
                    }
                    // A reading that could not be taken is never a reason to stop: no guessing.
                    (Some(_), Some(Look::Unreadable)) => {}
                    _ => tracker.forget(&spec.id),
                }
            }
        }
        let mut stopped = Vec::new();
        for spec in due {
            // A stop that failed stays due: the next call tries again.
            if self.stop_spec(&spec).is_ok() {
                lock(&self.idle).forget(&spec.id);
                stopped.push(spec.name);
            }
        }
        for id in self.forwards.take_expired() {
            // Deleted since: the name it had is gone with it.
            if let Some(spec) = all.iter().find(|spec| spec.id == id) {
                stopped.push(spec.name.clone());
            }
        }
        stopped
    }

    /// One look at a Tunnel's traffic counters.
    fn look(&self, spec: &TunnelSpec, kubectl: Option<&Kubectl>) -> Look {
        if spec.placement() == Placement::Deployment {
            if !matches!(
                lock(&self.clusters).get(&spec.id),
                Some(ClusterState::Running)
            ) {
                return Look::NotRunning;
            }
            return kubectl
                .and_then(|kubectl| {
                    let name = k8s::resource_name(&spec.remote.tunnel_id).ok()?;
                    idle::parse_metrics(&kubectl.metrics(&spec.k8s, &name).ok()?)
                })
                .map_or(Look::Unreadable, Look::Read);
        }
        match lock(&self.supervisor).metrics_port(&spec.id) {
            None => Look::NotRunning,
            Some(port) => idle::fetch_local(port).map_or(Look::Unreadable, Look::Read),
        }
    }
}
