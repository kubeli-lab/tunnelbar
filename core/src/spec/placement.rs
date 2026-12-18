//! Where an entry runs: the one answer that start, stop, the view and the idle watch share.

use super::{Kind, TunnelSpec};

/// What runs an entry. Exactly one of these, whatever the entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// A Forward: this process's engine, through the Kubernetes API. No `cloudflared`.
    Forward,
    /// A tunnel that serves a cluster Service: a hidden Forward first, then `cloudflared`.
    Chain,
    /// `cloudflared` as a process of this Mac.
    Process,
    /// `cloudflared` as a Deployment in a cluster, driven through `kubectl`.
    Deployment,
}

impl Placement {
    /// Whether the app stops it when it quits. A Deployment keeps running in its cluster.
    pub fn ends_with_the_app(self) -> bool {
        !matches!(self, Placement::Deployment)
    }
}

impl TunnelSpec {
    /// Where this entry runs. A spec cannot ask for two places (`validate` refuses it); if one
    /// does anyway, a Forward is a Forward, then a cluster origin wins over a cluster to run in.
    pub fn placement(&self) -> Placement {
        if self.kind == Kind::Forward {
            Placement::Forward
        } else if self.is_chained() {
            Placement::Chain
        } else if self.in_cluster() {
            Placement::Deployment
        } else {
            Placement::Process
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{ClusterOrigin, K8s, Kind, Resource, TunnelSpec};

    fn spec(kind: Kind, cluster: bool, origin: bool) -> TunnelSpec {
        TunnelSpec {
            id: "x".into(),
            name: "x".into(),
            kind,
            k8s: if cluster {
                K8s {
                    context: "c".into(),
                    namespace: "n".into(),
                }
            } else {
                K8s::default()
            },
            origin: origin.then(|| ClusterOrigin {
                context: "c".into(),
                namespace: "n".into(),
                resource: Resource::Service("s".into()),
                port: 80,
                local_port: 0,
            }),
            ..TunnelSpec::default()
        }
    }

    #[test]
    fn every_kind_runs_in_one_place() {
        let table = [
            (Kind::Forward, false, false, Placement::Forward),
            (Kind::Quick, false, false, Placement::Process),
            (Kind::Quick, false, true, Placement::Chain),
            (Kind::Named, false, false, Placement::Process),
            (Kind::Managed, false, false, Placement::Process),
            (Kind::Managed, false, true, Placement::Chain),
            (Kind::Managed, true, false, Placement::Deployment),
        ];
        for (kind, cluster, origin, placement) in table {
            assert_eq!(
                spec(kind, cluster, origin).placement(),
                placement,
                "{kind:?}, cluster {cluster}, origin {origin}"
            );
        }
    }

    #[test]
    fn a_spec_that_asks_for_two_places_goes_where_the_ladders_always_sent_it() {
        // `validate` refuses these; the order is the one every `start`, `stop` and view had.
        assert_eq!(
            spec(Kind::Forward, true, true).placement(),
            Placement::Forward
        );
        assert_eq!(
            spec(Kind::Managed, true, true).placement(),
            Placement::Chain
        );
    }

    #[test]
    fn only_a_deployment_survives_quitting_the_app() {
        for placement in [Placement::Forward, Placement::Chain, Placement::Process] {
            assert!(placement.ends_with_the_app(), "{placement:?}");
        }
        assert!(!Placement::Deployment.ends_with_the_app());
    }
}
