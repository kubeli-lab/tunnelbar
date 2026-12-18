//! What Tunnelbar keeps between launches: the saved Tunnels and two settings.
//! One TOML file, written atomically. The Cloudflare API token is never stored here
//! (the app keeps it in a file of its own, mode 0600).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::spec::{SpecError, TunnelSpec};

/// A running Tunnel with no traffic for this long is stopped, unless the user chose otherwise.
pub const DEFAULT_IDLE_MINUTES: u32 = 30;

fn default_idle_minutes() -> u32 {
    DEFAULT_IDLE_MINUTES
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Full path to `cloudflared`; empty = look it up (see `locate_cloudflared`).
    #[serde(default)]
    pub cloudflared_path: String,
    /// Cloudflare account used to list named Tunnels; empty = not chosen yet.
    #[serde(default)]
    pub account_id: String,
    /// Minutes without traffic before a running Tunnel is stopped; 0 = never.
    #[serde(default = "default_idle_minutes")]
    pub idle_minutes: u32,
    /// The first-launch import of a Kubeport configuration ran. A Forward the user deletes later
    /// is not brought back by the next launch. Absent from the file until it is set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub imported_kubeport: bool,
    #[serde(default, rename = "tunnel")]
    pub tunnels: Vec<TunnelSpec>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            cloudflared_path: String::new(),
            account_id: String::new(),
            idle_minutes: DEFAULT_IDLE_MINUTES,
            imported_kubeport: false,
            tunnels: Vec::new(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot parse {path}: {detail}")]
    Parse { path: PathBuf, detail: String },
    #[error("cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(transparent)]
    Spec(#[from] SpecError),
}

impl Config {
    /// A missing file is an empty configuration, not an error.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|e| ConfigError::Parse {
                path: path.to_owned(),
                detail: e.to_string(),
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(ConfigError::Read {
                path: path.to_owned(),
                source,
            }),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let write = |source| ConfigError::Write {
            path: path.to_owned(),
            source,
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(write)?;
        }
        let text = toml::to_string_pretty(self).expect("Config always serializes");
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(write)?;
        std::fs::rename(&tmp, path).map_err(write)
    }

    /// Adds the spec, or replaces the one with the same id.
    pub fn upsert(&mut self, spec: TunnelSpec) -> Result<(), ConfigError> {
        spec.validate()?;
        match self.tunnels.iter_mut().find(|t| t.id == spec.id) {
            Some(slot) => *slot = spec,
            None => self.tunnels.push(spec),
        }
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.tunnels.len();
        self.tunnels.retain(|t| t.id != id);
        self.tunnels.len() != before
    }
}

/// The `cloudflared` binary to run: the configured path, else the usual install locations, else
/// the copy this app downloaded into `managed_dir`. A GUI app does not inherit the shell `PATH`,
/// so Homebrew's directories are listed explicitly.
pub fn locate_cloudflared(configured: &str, managed_dir: &Path) -> Option<PathBuf> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let path = PathBuf::from(configured);
        return path.is_file().then_some(path);
    }
    [
        "/opt/homebrew/bin/cloudflared",
        "/usr/local/bin/cloudflared",
        "/usr/bin/cloudflared",
    ]
    .iter()
    .map(PathBuf::from)
    .chain(std::iter::once(crate::install::managed_cloudflared(
        managed_dir,
    )))
    .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::Kind;

    fn spec(id: &str) -> TunnelSpec {
        TunnelSpec {
            id: id.into(),
            name: format!("tunnel {id}"),
            kind: Kind::Quick,
            target: "http://localhost:1".into(),
            allowed_mail: vec!["a@x.fr".into()],
            ..TunnelSpec::default()
        }
    }

    fn temp_file(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tunnelbar-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("config.toml")
    }

    #[test]
    fn missing_file_is_an_empty_config() {
        let path = temp_file("missing");
        assert_eq!(Config::load(&path).unwrap(), Config::default());
    }

    #[test]
    fn round_trips_through_the_file() {
        let path = temp_file("roundtrip");
        let mut config = Config {
            account_id: "acc".into(),
            ..Config::default()
        };
        config.upsert(spec("1")).unwrap();
        config.upsert(spec("2")).unwrap();
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);
        assert!(!path.with_extension("toml.tmp").exists());
    }

    #[test]
    fn upsert_replaces_by_id_and_remove_deletes() {
        let mut config = Config::default();
        config.upsert(spec("1")).unwrap();
        let mut renamed = spec("1");
        renamed.name = "renamed".into();
        config.upsert(renamed).unwrap();
        assert_eq!(config.tunnels.len(), 1);
        assert_eq!(config.tunnels[0].name, "renamed");
        assert!(config.remove("1"));
        assert!(!config.remove("1"));
    }

    #[test]
    fn upsert_refuses_an_invalid_spec() {
        let mut config = Config::default();
        let mut bad = spec("1");
        bad.target = "ftp://nope".into();
        assert!(matches!(
            config.upsert(bad),
            Err(ConfigError::Spec(SpecError::BadQuickUrl))
        ));
        assert!(config.tunnels.is_empty());
    }

    #[test]
    fn a_broken_file_is_a_parse_error() {
        let path = temp_file("broken");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "tunnel = [[[").unwrap();
        assert!(matches!(
            Config::load(&path),
            Err(ConfigError::Parse { .. })
        ));
    }

    #[test]
    fn a_managed_tunnel_saved_before_access_existed_can_still_be_saved() {
        let mut config = Config::default();
        let legacy = TunnelSpec {
            id: "m".into(),
            name: "multica".into(),
            kind: Kind::Managed,
            target: "http://localhost:13000".into(),
            hostname: "multica.example.com".into(),
            ..TunnelSpec::default()
        };
        assert!(config.upsert(legacy).is_ok());
        assert_eq!(config.tunnels.len(), 1);
    }

    #[test]
    fn the_idle_timeout_defaults_to_thirty_minutes_and_can_be_switched_off() {
        // A config written before the setting existed gets the default.
        let old: Config = toml::from_str("account_id = \"a\"").unwrap();
        assert_eq!(old.idle_minutes, 30);
        assert_eq!(Config::default().idle_minutes, 30);
        let never: Config = toml::from_str("idle_minutes = 0").unwrap();
        assert_eq!(never.idle_minutes, 0);
    }

    #[test]
    fn a_config_saved_before_forwards_existed_loads_unchanged_and_is_written_back_the_same() {
        let path = temp_file("before-forwards");
        let mut config = Config::default();
        config.upsert(spec("1")).unwrap();
        config.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("forward"), "{text}");
        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded, config);
        assert!(loaded.tunnels[0].forward.is_unset());
        loaded.save(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }

    /// Written by the code of the Forwards release, with every kind of Tunnel in it.
    const BEFORE_ORIGIN: &str = include_str!("testdata/config-before-origin.toml");

    #[test]
    fn a_config_saved_before_cluster_origins_is_written_back_byte_for_byte() {
        let path = temp_file("before-origin");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, BEFORE_ORIGIN).unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.tunnels.len(), 6);
        assert!(config.tunnels.iter().all(|t| t.origin.is_none()));
        config.save(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), BEFORE_ORIGIN);
    }

    #[test]
    fn the_kubeport_import_flag_is_absent_until_set_and_survives_a_save() {
        let path = temp_file("imported-flag");
        let mut config = Config::default();
        config.upsert(spec("1")).unwrap();
        config.save(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("imported"));
        assert!(!Config::load(&path).unwrap().imported_kubeport);

        config.imported_kubeport = true;
        config.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("imported_kubeport = true"), "{text}");
        assert_eq!(Config::load(&path).unwrap(), config);
    }

    #[test]
    fn a_cluster_origin_is_saved_with_its_tunnel_and_read_back() {
        use crate::spec::{ClusterOrigin, Resource};
        let path = temp_file("origin");
        let mut config = Config::default();
        config
            .upsert(TunnelSpec {
                id: "o".into(),
                name: "site".into(),
                kind: Kind::Managed,
                hostname: "site.example.com".into(),
                public: true,
                origin: Some(ClusterOrigin {
                    context: "orbstack".into(),
                    namespace: "web".into(),
                    resource: Resource::Service("site".into()),
                    port: 80,
                    local_port: 43210,
                }),
                ..TunnelSpec::default()
            })
            .unwrap();
        config.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[tunnel.origin]"), "{text}");
        assert_eq!(Config::load(&path).unwrap(), config);
    }

    #[test]
    fn a_forward_is_saved_as_kind_forward_and_read_back() {
        use crate::spec::{ForwardTarget, K8s, Resource};
        let path = temp_file("forward");
        let mut config = Config::default();
        for (id, resource) in [
            ("svc", Resource::Service("postgres".into())),
            ("pod", Resource::Pod("postgres-0".into())),
        ] {
            config
                .upsert(TunnelSpec {
                    id: id.into(),
                    name: id.into(),
                    kind: Kind::Forward,
                    k8s: K8s {
                        context: "orbstack".into(),
                        namespace: "data".into(),
                    },
                    forward: ForwardTarget {
                        resource,
                        remote_port: 5432,
                        local_port: 15432,
                    },
                    idle_minutes: Some(0),
                    ..TunnelSpec::default()
                })
                .unwrap();
        }
        config.upsert(spec("q")).unwrap();
        config.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("kind = \"forward\"").count(), 2, "{text}");
        assert_eq!(Config::load(&path).unwrap(), config);
    }

    #[test]
    fn upsert_refuses_an_invalid_forward() {
        let mut config = Config::default();
        let bad = TunnelSpec {
            id: "f".into(),
            name: "db".into(),
            kind: Kind::Forward,
            ..TunnelSpec::default()
        };
        assert!(matches!(
            config.upsert(bad),
            Err(ConfigError::Spec(SpecError::BadCluster(_)))
        ));
    }

    #[test]
    fn a_tunnel_idle_setting_survives_a_save_and_is_absent_when_unset() {
        let dir = std::env::temp_dir().join(format!("tunnelbar-idle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut config = Config::default();
        let mut own = spec("own");
        own.idle_minutes = Some(0);
        config.upsert(own).unwrap();
        config.upsert(spec("plain")).unwrap();
        config.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text.matches("idle_minutes").count(),
            2,
            "one for the app, one for the tunnel: {text}"
        );
        let back = Config::load(&path).unwrap();
        assert_eq!(back.tunnels[0].idle_minutes, Some(0));
        assert_eq!(back.tunnels[1].idle_minutes, None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
