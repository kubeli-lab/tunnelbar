//! Which fields of a `TunnelSpec` each kind owns: the one table that validation, normalisation,
//! the draft cleaner and the problem a form reports all read.

use super::{ForwardTarget, K8s, Kind, Remote, TunnelSpec};

/// A field of a `TunnelSpec` that only some kinds use. `id`, `name`, `kind` and `idle_minutes`
/// belong to every kind and are not listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Target,
    Hostname,
    AllowedMail,
    Public,
    Remote,
    ConfigPath,
    Origin,
    K8s,
    Forward,
}

impl Field {
    /// Every field, in the order a Forward is told about a stray one.
    pub const ALL: [Field; 9] = [
        Field::Target,
        Field::Hostname,
        Field::AllowedMail,
        Field::Public,
        Field::Remote,
        Field::ConfigPath,
        Field::Origin,
        Field::K8s,
        Field::Forward,
    ];

    /// How the field is named in an error.
    pub fn label(self) -> &'static str {
        match self {
            Field::Target => "target",
            Field::Hostname => "hostname",
            Field::AllowedMail => "allowed mail",
            Field::Public => "public setting",
            Field::Remote => "Cloudflare objects",
            Field::ConfigPath => "cloudflared config",
            Field::Origin => "cluster origin",
            Field::K8s => "cluster",
            Field::Forward => "forward target",
        }
    }

    /// Whether the spec holds something in this field.
    pub fn is_set(self, spec: &TunnelSpec) -> bool {
        match self {
            Field::Target => !spec.target.trim().is_empty(),
            Field::Hostname => !spec.hostname.trim().is_empty(),
            Field::AllowedMail => !spec.allowed_mail.is_empty(),
            Field::Public => spec.public,
            Field::Remote => spec.remote != Remote::default(),
            Field::ConfigPath => !spec.config_path.is_empty(),
            Field::Origin => spec.origin.is_some(),
            Field::K8s => spec.k8s != K8s::default(),
            Field::Forward => !spec.forward.is_unset(),
        }
    }

    pub(super) fn clear(self, spec: &mut TunnelSpec) {
        match self {
            Field::Target => spec.target.clear(),
            Field::Hostname => spec.hostname.clear(),
            Field::AllowedMail => spec.allowed_mail.clear(),
            Field::Public => spec.public = false,
            Field::Remote => spec.remote = Remote::default(),
            Field::ConfigPath => spec.config_path.clear(),
            Field::Origin => spec.origin = None,
            Field::K8s => spec.k8s = K8s::default(),
            Field::Forward => spec.forward = ForwardTarget::default(),
        }
    }

    /// The position in `ALL`, written as a match so that a new field cannot be left out of it.
    #[cfg(test)]
    fn position(self) -> usize {
        match self {
            Field::Target => 0,
            Field::Hostname => 1,
            Field::AllowedMail => 2,
            Field::Public => 3,
            Field::Remote => 4,
            Field::ConfigPath => 5,
            Field::Origin => 6,
            Field::K8s => 7,
            Field::Forward => 8,
        }
    }
}

impl Kind {
    /// Whether a spec of this kind uses `field`. A new field is one more arm here, and every
    /// rule that depends on the kind follows.
    ///
    /// `K8s` is the cluster `cloudflared` runs in for a Managed tunnel, and the cluster a Forward
    /// reaches. `Origin` and `K8s` still exclude each other on a Managed tunnel (see `for_kind`).
    pub const fn owns(self, field: Field) -> bool {
        match field {
            Field::Target => !matches!(self, Kind::Forward),
            Field::Hostname => matches!(self, Kind::Named | Kind::Managed),
            Field::AllowedMail | Field::Origin => matches!(self, Kind::Quick | Kind::Managed),
            Field::Public => matches!(self, Kind::Managed),
            Field::Remote => matches!(self, Kind::Named | Kind::Managed),
            Field::ConfigPath => matches!(self, Kind::Named),
            Field::K8s => matches!(self, Kind::Managed | Kind::Forward),
            Field::Forward => matches!(self, Kind::Forward),
        }
    }
}

impl TunnelSpec {
    /// Takes out each of `fields` that this spec's kind does not own.
    pub(super) fn drop_unowned(&mut self, fields: &[Field]) {
        for field in fields {
            if !self.kind.owns(*field) {
                field.clear(self);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{
        ClusterOrigin, ForwardTarget, K8s, Kind, Remote, Resource, SpecError, TunnelSpec,
    };

    const KINDS: [Kind; 4] = [Kind::Quick, Kind::Named, Kind::Managed, Kind::Forward];

    fn origin() -> ClusterOrigin {
        ClusterOrigin {
            context: "orbstack".into(),
            namespace: "web".into(),
            resource: Resource::Service("site".into()),
            port: 80,
            local_port: 43210,
        }
    }

    /// Sets one field to a value that is valid for any kind that owns it.
    fn fill(spec: &mut TunnelSpec, field: Field) {
        match field {
            Field::Target => spec.target = "http://localhost:3000".into(),
            Field::Hostname => spec.hostname = "app.example.com".into(),
            Field::AllowedMail => spec.allowed_mail = vec!["me@x.fr".into()],
            Field::Public => spec.public = true,
            Field::Remote => {
                spec.remote = Remote {
                    account_id: "acc".into(),
                    tunnel_id: "abc-123".into(),
                    zone_id: "zone".into(),
                    dns_record_id: "dns".into(),
                    access_app_id: String::new(),
                }
            }
            Field::ConfigPath => spec.config_path = "/tmp/c.yml".into(),
            Field::Origin => spec.origin = Some(origin()),
            Field::K8s => {
                spec.k8s = K8s {
                    context: "orbstack".into(),
                    namespace: "data".into(),
                }
            }
            Field::Forward => {
                spec.forward = ForwardTarget {
                    resource: Resource::Service("postgres".into()),
                    remote_port: 5432,
                    local_port: 15432,
                }
            }
        }
    }

    fn named(kind: Kind) -> TunnelSpec {
        TunnelSpec {
            id: "x".into(),
            name: "x".into(),
            kind,
            ..TunnelSpec::default()
        }
    }

    #[test]
    fn the_list_of_fields_names_each_field_once() {
        for (index, field) in Field::ALL.into_iter().enumerate() {
            assert_eq!(Field::ALL[field.position()], field);
            assert_eq!(field.position(), index);
        }
    }

    #[test]
    fn a_draft_for_a_kind_keeps_exactly_the_fields_the_kind_owns() {
        for kind in KINDS {
            for with_origin in [false, true] {
                let mut spec = named(kind);
                for field in Field::ALL {
                    if field != Field::Origin || with_origin {
                        fill(&mut spec, field);
                    }
                }
                let clean = spec.for_kind();
                // A cluster origin replaces the URL, and `cloudflared` then runs on this Mac.
                let chained = clean.origin.is_some();
                for field in Field::ALL {
                    let replaced = chained && matches!(field, Field::Target | Field::K8s);
                    let filled = field != Field::Origin || with_origin;
                    let kept = filled && kind.owns(field) && !replaced;
                    assert_eq!(
                        field.is_set(&clean),
                        kept,
                        "{kind:?} with origin {with_origin}: {}",
                        field.label()
                    );
                }
                assert_eq!(
                    clean.validate(),
                    Ok(()),
                    "{kind:?} with origin {with_origin}"
                );
            }
        }
    }

    #[test]
    fn a_forward_refuses_each_field_it_does_not_own() {
        for field in Field::ALL.into_iter().filter(|f| !Kind::Forward.owns(*f)) {
            let mut spec = named(Kind::Forward);
            fill(&mut spec, Field::K8s);
            fill(&mut spec, Field::Forward);
            assert_eq!(spec.validate(), Ok(()));
            fill(&mut spec, field);
            assert_eq!(
                spec.validate(),
                Err(SpecError::ForwardWithTunnelField(field.label())),
                "{}",
                field.label()
            );
        }
    }

    #[test]
    fn only_a_forward_has_no_target_and_only_a_managed_tunnel_is_public() {
        assert!(!Kind::Forward.owns(Field::Target));
        assert!(
            KINDS
                .into_iter()
                .filter(|k| *k != Kind::Forward)
                .all(|k| k.owns(Field::Target))
        );
        assert_eq!(
            KINDS
                .into_iter()
                .filter(|k| k.owns(Field::Public))
                .collect::<Vec<_>>(),
            [Kind::Managed]
        );
    }
}
