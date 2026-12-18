//! The Forwards the engine runs, and the shape of a Forward in a Kubeport configuration file.
//!
//! ```toml
//! [[forward]]
//! name = "postgres-staging"
//! context = "docker-desktop"
//! namespace = "db"
//! service = "postgres"     # or: pod = "postgres-0"
//! remote_port = 5432
//! local_port = 5432        # optional, defaults to remote_port
//! idle_timeout = 60        # optional: minutes, or "never"; absent: default setting
//! ```
//!
//! TunnelBar builds its `Config` in memory from its saved entries and never writes one. Reading a
//! Kubeport file is `kubeport::parse`, which turns each `[[forward]]` table into a `Forward`.

use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;

/// Kubernetes resource targeted by a Forward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Service(String),
    Pod(String),
}

/// Whole minutes in a duration, rounded up (an Idle timeout is set in minutes).
pub fn minutes(duration: Duration) -> u32 {
    u32::try_from(duration.as_secs().div_ceil(60)).unwrap_or(u32::MAX)
}

impl IdleTimeout {
    /// From a number of minutes: 0 means never.
    pub fn from_minutes(minutes: u32) -> Self {
        if minutes == 0 {
            Self::Never
        } else {
            Self::After(Duration::from_secs(u64::from(minutes) * 60))
        }
    }
}

/// A Forward's own Idle timeout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IdleTimeout {
    /// Follows the config's default setting.
    #[default]
    Inherit,
    /// Never deactivated automatically.
    Never,
    /// Deactivated after this long with no open connection.
    After(Duration),
}

/// A configured port-forward. Its `name` identifies it uniquely.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "RawForward")]
pub struct Forward {
    pub name: String,
    pub context: String,
    pub namespace: String,
    pub target: Target,
    pub remote_port: u16,
    pub local_port: u16,
    pub idle_timeout: IdleTimeout,
}

/// What the engine runs: the Forwards, and two settings.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Config {
    /// Setting: forced kubeconfig. Absent: the login shell's, then `~/.kube/config`.
    pub kubeconfig: Option<PathBuf>,
    /// Setting: default Idle timeout, in minutes. Absent: never.
    pub idle_timeout_minutes: Option<u32>,
    pub forwards: Vec<Forward>,
}

impl Config {
    /// Effective Idle timeout of a Forward; `None`: never.
    pub fn idle_timeout(&self, forward: &Forward) -> Option<Duration> {
        match forward.idle_timeout {
            IdleTimeout::Inherit => self
                .idle_timeout_minutes
                .filter(|m| *m > 0)
                .map(|m| Duration::from_secs(u64::from(m) * 60)),
            IdleTimeout::Never => None,
            IdleTimeout::After(d) => Some(d),
        }
    }

    pub fn get(&self, name: &str) -> Option<&Forward> {
        self.forwards.iter().find(|f| f.name == name)
    }

    /// Competing Forwards of `name`: those sharing its local port.
    pub fn rivals(&self, name: &str) -> Vec<&Forward> {
        let Some(forward) = self.get(name) else {
            return Vec::new();
        };
        self.forwards
            .iter()
            .filter(|f| f.name != name && f.local_port == forward.local_port)
            .collect()
    }
}

/// TOML shape of a Forward: `service` and `pod` are mutually exclusive keys.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawForward {
    name: String,
    context: String,
    namespace: String,
    #[serde(default)]
    service: Option<String>,
    #[serde(default)]
    pod: Option<String>,
    remote_port: u16,
    #[serde(default)]
    local_port: Option<u16>,
    #[serde(default)]
    idle_timeout: Option<RawIdle>,
}

/// `idle_timeout = 60` (minutes) or `idle_timeout = "never"`.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawIdle {
    Minutes(u32),
    Keyword(String),
}

impl TryFrom<RawForward> for Forward {
    type Error = String;

    fn try_from(raw: RawForward) -> Result<Self, Self::Error> {
        let target = match (raw.service, raw.pod) {
            (Some(service), None) => Target::Service(service),
            (None, Some(pod)) => Target::Pod(pod),
            _ => {
                return Err(format!(
                    "Forward {:?}: set either `service` or `pod`",
                    raw.name
                ));
            }
        };
        if raw.remote_port == 0 || raw.local_port == Some(0) {
            return Err(format!("Forward {:?}: port 0 is not allowed", raw.name));
        }
        let idle_timeout = match raw.idle_timeout {
            None => IdleTimeout::Inherit,
            Some(RawIdle::Minutes(m)) => IdleTimeout::from_minutes(m),
            Some(RawIdle::Keyword(k)) if k == "never" => IdleTimeout::Never,
            Some(RawIdle::Keyword(k)) => {
                return Err(format!(
                    "Forward {:?}: idle_timeout must be minutes or \"never\", not {k:?}",
                    raw.name
                ));
            }
        };
        Ok(Forward {
            local_port: raw.local_port.unwrap_or(raw.remote_port),
            name: raw.name,
            context: raw.context,
            namespace: raw.namespace,
            target,
            remote_port: raw.remote_port,
            idle_timeout,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kubeport;

    fn config(text: &str) -> Config {
        Config {
            forwards: kubeport::parse(text)
                .unwrap()
                .entries
                .into_iter()
                .map(|entry| entry.unwrap())
                .collect(),
            ..Config::default()
        }
    }

    const SAMPLE: &str = r#"
[[forward]]
name = "pg-staging"
context = "staging"
namespace = "db"
service = "postgres"
remote_port = 5432

[[forward]]
name = "pg-prod"
context = "prod"
namespace = "db"
service = "postgres"
remote_port = 5432

[[forward]]
name = "redis-0"
context = "prod"
namespace = "cache"
pod = "redis-0"
remote_port = 6379
local_port = 16379
"#;

    #[test]
    fn parses_both_target_kinds_and_the_default_local_port() {
        let config = config(SAMPLE);
        let pg = config.get("pg-staging").unwrap();
        assert_eq!(pg.target, Target::Service("postgres".into()));
        assert_eq!(pg.local_port, 5432);
        let redis = config.get("redis-0").unwrap();
        assert_eq!(redis.target, Target::Pod("redis-0".into()));
        assert_eq!(redis.local_port, 16379);
    }

    #[test]
    fn rejects_service_and_pod_together() {
        let text = r#"
[[forward]]
name = "x"
context = "c"
namespace = "n"
service = "s"
pod = "p"
remote_port = 80
"#;
        let entries = kubeport::parse(text).unwrap().entries;
        let reason = &entries[0].as_ref().unwrap_err().reason;
        assert!(reason.contains("either `service` or `pod`"), "{reason}");
    }

    #[test]
    fn competing_forwards_share_the_local_port() {
        let config = config(SAMPLE);
        let rivals: Vec<_> = config
            .rivals("pg-staging")
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        assert_eq!(rivals, ["pg-prod"]);
        assert!(config.rivals("redis-0").is_empty());
    }

    #[test]
    fn default_and_per_forward_idle_timeout() {
        let text = r#"
[[forward]]
name = "inherits"
context = "c"
namespace = "n"
service = "s"
remote_port = 80

[[forward]]
name = "no-timeout"
context = "c"
namespace = "n"
service = "s"
remote_port = 81
idle_timeout = "never"

[[forward]]
name = "short"
context = "c"
namespace = "n"
service = "s"
remote_port = 82
idle_timeout = 15
"#;
        let config = Config {
            idle_timeout_minutes: Some(60),
            ..config(text)
        };
        let minutes = |name: &str| {
            config
                .idle_timeout(config.get(name).unwrap())
                .map(|d| d.as_secs() / 60)
        };
        assert_eq!(minutes("inherits"), Some(60));
        assert_eq!(minutes("no-timeout"), None);
        assert_eq!(minutes("short"), Some(15));
        let bad = text.replace("\"never\"", "\"soon\"");
        assert!(kubeport::parse(&bad).unwrap().entries[1].is_err());
    }
}
