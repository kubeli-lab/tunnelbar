//! The merged list the window shows: the Tunnels saved on this Mac and the Tunnels of the
//! Cloudflare account, matched when they are the same Tunnel.

use crate::api::{Health, RemoteTunnel};
use crate::spec::Kind;
use crate::workspace::{RunState, TunnelStatus};

/// One line of the list. `local` and `cloud` index the slices given to `merge`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The saved id, or `cloud-<id>` for a Tunnel only the account knows.
    pub id: String,
    pub local: Option<usize>,
    pub cloud: Option<usize>,
    /// Runs on this Mac (or in a cluster it was started in), or failed here and needs a look.
    pub runs_here: bool,
    /// Runs here, or Cloudflare says it is connected from somewhere.
    pub is_live: bool,
}

/// Saved Tunnels first, in order, then the account's Tunnels this app does not know. Matched by
/// Tunnel id; an older Named tunnel, only run by name, matches on that name.
pub fn merge(tunnels: &[TunnelStatus], clouds: &[RemoteTunnel]) -> Vec<Entry> {
    let mut used = vec![false; clouds.len()];
    let mut entries: Vec<Entry> = tunnels
        .iter()
        .enumerate()
        .map(|(local, tunnel)| {
            let spec = &tunnel.spec;
            let by_id = || {
                clouds.iter().position(|c| {
                    !spec.remote.tunnel_id.is_empty() && c.id == spec.remote.tunnel_id
                })
            };
            let by_name = || {
                (spec.kind == Kind::Named && !spec.is_driven())
                    .then(|| clouds.iter().position(|c| c.name == spec.target))
                    .flatten()
            };
            let cloud = by_id().or_else(by_name);
            if let Some(cloud) = cloud {
                used[cloud] = true;
            }
            let runs_here = tunnel.state.is_active() || matches!(tunnel.state, RunState::Failed(_));
            let connected = cloud
                .is_some_and(|c| matches!(clouds[c].health, Health::Healthy | Health::Degraded));
            Entry {
                id: spec.id.clone(),
                local: Some(local),
                cloud,
                runs_here,
                is_live: runs_here || connected,
            }
        })
        .collect();
    for (cloud, tunnel) in clouds.iter().enumerate().filter(|(i, _)| !used[*i]) {
        entries.push(Entry {
            id: format!("cloud-{}", tunnel.id),
            local: None,
            cloud: Some(cloud),
            runs_here: false,
            is_live: matches!(tunnel.health, Health::Healthy | Health::Degraded),
        });
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Remote, TunnelSpec};

    fn local(id: &str, kind: Kind, tunnel_id: &str, target: &str, state: RunState) -> TunnelStatus {
        TunnelStatus {
            spec: TunnelSpec {
                id: id.into(),
                name: id.into(),
                kind,
                target: target.into(),
                remote: Remote {
                    tunnel_id: tunnel_id.into(),
                    ..Remote::default()
                },
                ..TunnelSpec::default()
            },
            state,
            url: None,
            logs: Vec::new(),
            forward: None,
            origin_forward: None,
            idle_minutes: 30,
        }
    }

    fn cloud(id: &str, name: &str, health: Health) -> RemoteTunnel {
        RemoteTunnel {
            id: id.into(),
            name: name.into(),
            health,
            remotely_managed: true,
            created_at: String::new(),
        }
    }

    #[test]
    fn a_saved_tunnel_matches_its_cloud_twin_by_id_and_an_old_named_one_by_name() {
        let tunnels = [
            local("a", Kind::Managed, "t-1", "http://x", RunState::Idle),
            local("b", Kind::Named, "", "legacy", RunState::Running),
        ];
        let clouds = [
            cloud("t-1", "x", Health::Healthy),
            cloud("t-2", "legacy", Health::Down),
            cloud("t-3", "other", Health::Degraded),
        ];
        let entries = merge(&tunnels, &clouds);
        assert_eq!(entries.len(), 3);
        assert_eq!((entries[0].local, entries[0].cloud), (Some(0), Some(0)));
        assert_eq!((entries[1].local, entries[1].cloud), (Some(1), Some(1)));
        assert_eq!(entries[2].id, "cloud-t-3");
        assert_eq!((entries[2].local, entries[2].cloud), (None, Some(2)));
    }

    #[test]
    fn live_means_running_here_or_connected_somewhere() {
        let tunnels = [
            local("a", Kind::Managed, "t-1", "", RunState::Idle),
            local("b", Kind::Quick, "", "", RunState::Failed("boom".into())),
            local("c", Kind::Quick, "", "", RunState::Idle),
        ];
        let clouds = [cloud("t-1", "x", Health::Degraded)];
        let entries = merge(&tunnels, &clouds);
        assert!(!entries[0].runs_here && entries[0].is_live);
        assert!(entries[1].runs_here && entries[1].is_live);
        assert!(!entries[2].runs_here && !entries[2].is_live);
    }

    #[test]
    fn a_forward_has_no_cloud_twin_and_is_live_while_it_runs() {
        let tunnels = [
            local("f", Kind::Forward, "", "", RunState::Running),
            local("g", Kind::Forward, "", "", RunState::Idle),
        ];
        let clouds = [cloud("t-1", "", Health::Healthy)];
        let entries = merge(&tunnels, &clouds);
        assert_eq!(entries[0].cloud, None);
        assert!(entries[0].runs_here && entries[0].is_live);
        assert!(!entries[1].is_live);
        assert_eq!(entries[2].id, "cloud-t-1");
    }
}
