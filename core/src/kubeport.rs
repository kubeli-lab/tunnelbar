//! Reading the configuration of a Kubeport app on this Mac, and turning its Forwards into saved
//! entries. Nothing here writes: the file is only read, and `plan` works on values.
//!
//! The file is TOML with one `[[forward]]` table per port-forward (see `forward::config`). Each
//! table is read on its own, so one that cannot be used is reported and the others still come in.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Deserialize;

use crate::forward::config::{Forward, IdleTimeout, Target, minutes};
use crate::spec::{ForwardTarget, K8s, Kind, Resource, TunnelSpec, valid_namespace};

/// Folder of Kubeport's configuration, relative to the home directory.
const DIR: &str = "Library/Application Support/Kubeport";
/// Folder Kubeport used before it had this name. Kubeport moves it to `DIR` at its next launch;
/// this code never does.
const LEGACY_DIR: &str = "Library/Application Support/k8s_forwarder";

/// Where Kubeport keeps its configuration under `home`: its folder, or the older one while that
/// is the only one that exists. Only looks.
pub fn default_path(home: &Path) -> PathBuf {
    let current = home.join(DIR);
    let legacy = home.join(LEGACY_DIR);
    if !current.exists() && legacy.is_dir() {
        legacy.join("config.toml")
    } else {
        current.join("config.toml")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot parse {path}: {detail}")]
    Parse { path: PathBuf, detail: String },
}

/// A Kubeport entry that was left out, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid {
    /// The entry's `name` in the Kubeport file, or its position when it has none.
    pub name: String,
    pub reason: String,
}

/// What an import did. The Kubeport file itself is never changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// The file that was looked at.
    pub path: PathBuf,
    /// False when there is no file there: nothing to import, not an error.
    pub found: bool,
    /// The names the new entries were saved under (a name already taken gets a suffix).
    pub added: Vec<String>,
    /// Kubeport names of the entries that were already in TunnelBar: same cluster, namespace,
    /// target and ports.
    pub already_present: Vec<String>,
    pub invalid: Vec<Invalid>,
    /// The file names its own kubeconfig. TunnelBar reads the one of the login shell, so the
    /// contexts of the imported Forwards may not exist there.
    pub kubeconfig: Option<PathBuf>,
}

impl ImportReport {
    /// What an import of a file that is not there reports.
    pub(crate) fn absent(path: PathBuf) -> Self {
        Self {
            path,
            found: false,
            added: Vec::new(),
            already_present: Vec::new(),
            invalid: Vec::new(),
            kubeconfig: None,
        }
    }
}

/// What the file holds.
#[derive(Debug)]
pub struct Parsed {
    pub kubeconfig: Option<PathBuf>,
    pub entries: Vec<Entry>,
}

pub type Entry = Result<Forward, Invalid>;

#[derive(Deserialize)]
struct File {
    kubeconfig: Option<PathBuf>,
    #[serde(default)]
    forward: Vec<toml::Table>,
}

pub fn parse(text: &str) -> Result<Parsed, String> {
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    let entries = file
        .forward
        .into_iter()
        .enumerate()
        .map(|(index, table)| {
            let name = match table.get("name") {
                Some(toml::Value::String(name)) if !name.trim().is_empty() => name.clone(),
                _ => format!("entry {}", index + 1),
            };
            table.try_into::<Forward>().map_err(|e| {
                // The engine's own messages start with the entry's name, which is listed apart.
                let message = e.message();
                let reason = message
                    .strip_prefix("Forward ")
                    .and_then(|rest| rest.split_once(": "))
                    .map_or(message, |(_, reason)| reason);
                Invalid {
                    name,
                    reason: reason.to_owned(),
                }
            })
        })
        .collect();
    Ok(Parsed {
        kubeconfig: file.kubeconfig,
        entries,
    })
}

/// Reads the file; `None` when there is none.
pub fn read(path: &Path) -> Result<Option<Parsed>, ImportError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(ImportError::Read {
                path: path.to_owned(),
                source,
            });
        }
    };
    parse(&text).map(Some).map_err(|detail| ImportError::Parse {
        path: path.to_owned(),
        detail,
    })
}

/// What makes two Forwards the same one: the cluster, the namespace, what they reach and the two
/// ports. The name and the idle setting are not part of it.
fn same_forward(spec: &TunnelSpec) -> (&str, &str, &Resource, u16, u16) {
    (
        &spec.k8s.context,
        &spec.k8s.namespace,
        &spec.forward.resource,
        spec.forward.remote_port,
        spec.forward.local_port,
    )
}

fn entry_spec(forward: Forward, id: String, name: String) -> TunnelSpec {
    let resource = match forward.target {
        Target::Service(name) => Resource::Service(name),
        Target::Pod(name) => Resource::Pod(name),
    };
    TunnelSpec {
        id,
        name,
        kind: Kind::Forward,
        k8s: K8s {
            context: forward.context,
            namespace: forward.namespace,
        },
        forward: ForwardTarget {
            resource,
            remote_port: forward.remote_port,
            local_port: forward.local_port,
        },
        idle_minutes: match forward.idle_timeout {
            IdleTimeout::Inherit => None,
            IdleTimeout::Never => Some(0),
            IdleTimeout::After(after) => Some(minutes(after)),
        },
        ..TunnelSpec::default()
    }
    .normalized()
}

/// `name`, or `name (Kubeport)`, `name (Kubeport 2)`… for the first one nobody uses.
fn free_name(name: &str, taken: &HashSet<String>) -> String {
    let is_free = |candidate: &str| !taken.contains(&candidate.to_lowercase());
    let name = name.trim();
    if is_free(name) {
        return name.to_owned();
    }
    (1u32..)
        .map(|n| match n {
            1 => format!("{name} (Kubeport)"),
            n => format!("{name} (Kubeport {n})"),
        })
        .find(|candidate| is_free(candidate))
        .expect("an unbounded range has a free name")
}

/// A random identifier in the shape of a version 4 UUID, like the ones the app gives its entries.
fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let mut bytes = [0u8; 16];
    for half in bytes.chunks_mut(8) {
        // `RandomState` is seeded by the OS: every one hashes the same input differently.
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u64(nanos);
        hasher.write_u64(COUNT.fetch_add(1, Ordering::Relaxed));
        half.copy_from_slice(&hasher.finish().to_be_bytes());
    }
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// Why a saved Forward would refuse this entry, in words about the Kubeport file. The reasons of
/// the usual mistakes are said here; the validation of a saved Forward has the last word.
fn refusal(candidate: &TunnelSpec) -> Option<String> {
    if candidate.k8s.context.is_empty() {
        return Some("the context is empty".into());
    }
    if !valid_namespace(&candidate.k8s.namespace) {
        return Some(format!(
            "{:?} is not a valid Kubernetes namespace",
            candidate.k8s.namespace
        ));
    }
    candidate.validate().err().map(|e| e.to_string())
}

/// The entries to save for `parsed` next to the `existing` ones, and the report of doing it.
/// An entry the saved Forwards already have, or an earlier entry of the file, is skipped. One the
/// validation of a saved Forward refuses is reported.
pub fn plan(
    existing: &[TunnelSpec],
    parsed: Parsed,
    path: PathBuf,
) -> (Vec<TunnelSpec>, ImportReport) {
    let mut report = ImportReport {
        found: true,
        kubeconfig: parsed.kubeconfig,
        ..ImportReport::absent(path)
    };
    let mut names: HashSet<String> = existing.iter().map(|t| t.name.to_lowercase()).collect();
    let ids: HashSet<&str> = existing.iter().map(|t| t.id.as_str()).collect();
    let mut new: Vec<TunnelSpec> = Vec::new();
    for entry in parsed.entries {
        let forward = match entry {
            Ok(forward) => forward,
            Err(invalid) => {
                report.invalid.push(invalid);
                continue;
            }
        };
        let kubeport_name = forward.name.clone();
        let candidate = entry_spec(forward, String::new(), kubeport_name.clone());
        if let Some(reason) = refusal(&candidate) {
            report.invalid.push(Invalid {
                name: kubeport_name,
                reason,
            });
            continue;
        }
        let known = existing
            .iter()
            .filter(|t| t.kind == Kind::Forward)
            .chain(&new)
            .any(|t| same_forward(t) == same_forward(&candidate));
        if known {
            report.already_present.push(kubeport_name);
            continue;
        }
        let name = free_name(&candidate.name, &names);
        names.insert(name.to_lowercase());
        let id = std::iter::repeat_with(new_id)
            .find(|id| !ids.contains(id.as_str()) && new.iter().all(|t| t.id != *id))
            .expect("a random identifier is free");
        report.added.push(name.clone());
        new.push(TunnelSpec {
            id,
            name,
            ..candidate
        });
    }
    (new, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_is_kubeports_folder_or_the_older_one_while_it_is_the_only_one() {
        let home = std::env::temp_dir().join(format!("tunnelbar-kp-path-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let current = home.join("Library/Application Support/Kubeport/config.toml");
        let legacy = home.join("Library/Application Support/k8s_forwarder/config.toml");
        assert_eq!(default_path(&home), current, "nothing there yet");

        std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        std::fs::write(&legacy, "").unwrap();
        assert_eq!(default_path(&home), legacy);
        assert!(legacy.exists(), "looking never moves the older folder");
        assert!(!current.exists());

        std::fs::create_dir_all(current.parent().unwrap()).unwrap();
        assert_eq!(default_path(&home), current);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn identifiers_look_like_uuids_and_differ() {
        let ids: HashSet<String> = (0..64).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 64);
        for id in ids {
            assert_eq!(id.len(), 36, "{id}");
            assert_eq!(id.as_bytes()[14], b'4', "{id}");
        }
    }

    #[test]
    fn a_table_that_is_not_a_forward_is_reported_and_the_rest_is_kept() {
        let parsed = parse(
            r#"
[[forward]]
name = "both"
context = "c"
namespace = "n"
service = "s"
pod = "p"
remote_port = 80

[[forward]]
context = "c"

[[forward]]
name = "fine"
context = "c"
namespace = "n"
service = "s"
remote_port = 80
"#,
        )
        .unwrap();
        let names: Vec<_> = parsed
            .entries
            .iter()
            .map(|e| match e {
                Ok(f) => (f.name.clone(), None),
                Err(i) => (i.name.clone(), Some(i.reason.clone())),
            })
            .collect();
        assert_eq!(names[0].0, "both");
        assert!(
            names[0].1.as_ref().unwrap().contains("service"),
            "{names:?}"
        );
        assert_eq!(names[1].0, "entry 2");
        assert_eq!(names[2], ("fine".to_owned(), None));
    }
}
