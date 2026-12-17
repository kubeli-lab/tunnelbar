//! Importing a Kubeport configuration, through `Workspace`, on files in a temporary home.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::forward_tests::scratch;
use super::*;
use crate::forward::cluster::memory::MemoryCluster;
use crate::spec::{ForwardTarget, K8s, Resource};
use crate::testkit::{Seen, fake_api, ok};

const KUBEPORT: &str = include_str!("../testdata/kubeport-config.toml");

struct Lab {
    dir: PathBuf,
    ws: Workspace,
    api: Arc<Mutex<Vec<Seen>>>,
    notified: Arc<AtomicUsize>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn open(dir: &std::path::Path) -> (Workspace, Arc<Mutex<Vec<Seen>>>, Arc<AtomicUsize>) {
    let (client, api) = fake_api(|_, _| ok("[]"));
    let env = Env {
        config_path: dir.join("app/config.toml"),
        home: dir.join("home"),
        client,
        kubectl_override: None,
    };
    let notified = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&notified);
    let ws = Workspace::open_in_memory(
        env,
        Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        }),
        [("staging".to_owned(), MemoryCluster::new())].into(),
        Duration::from_millis(300),
    )
    .unwrap();
    (ws, api, notified)
}

impl Lab {
    fn new() -> Self {
        let dir = scratch();
        let (ws, api, notified) = open(&dir);
        Self {
            dir,
            ws,
            api,
            notified,
        }
    }

    /// The app is closed and opened again on the same files.
    fn restart(&mut self) {
        let (ws, api, notified) = open(&self.dir);
        self.ws = ws;
        self.api = api;
        self.notified = notified;
    }

    /// Where Kubeport keeps its file, in this Lab's home.
    fn kubeport_file(&self) -> PathBuf {
        self.dir
            .join("home/Library/Application Support/Kubeport/config.toml")
    }

    fn put_kubeport(&self, text: &str) -> PathBuf {
        let path = self.kubeport_file();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn config_text(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.join("app/config.toml")).ok()
    }

    fn forwards(&self) -> Vec<TunnelSpec> {
        self.ws
            .tunnels()
            .into_iter()
            .map(|t| t.spec)
            .filter(|s| s.kind == Kind::Forward)
            .collect()
    }

    fn named(&self, name: &str) -> TunnelSpec {
        self.ws
            .tunnels()
            .into_iter()
            .map(|t| t.spec)
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no entry named {name}"))
    }
}

/// An entry TunnelBar already has under the name `api`.
fn quick(name: &str) -> TunnelSpec {
    TunnelSpec {
        id: format!("q-{name}"),
        name: name.into(),
        kind: Kind::Quick,
        target: "http://localhost:3000".into(),
        allowed_mail: vec!["me@x.fr".into()],
        ..TunnelSpec::default()
    }
}

#[test]
fn a_representative_file_comes_in_with_what_it_says_and_what_is_wrong_reported() {
    let lab = Lab::new();
    lab.ws.save(None, quick("api")).unwrap();
    lab.put_kubeport(KUBEPORT);

    let report = lab.ws.import_kubeport(None).unwrap();

    assert!(report.found);
    assert_eq!(report.path, lab.kubeport_file());
    assert_eq!(
        report.added,
        ["pg-staging", "pg-prod", "redis-0", "api (Kubeport)"]
    );
    assert!(report.already_present.is_empty());
    let invalid: Vec<_> = report
        .invalid
        .iter()
        .map(|i| (i.name.as_str(), i.reason.as_str()))
        .collect();
    assert_eq!(invalid.len(), 4, "{invalid:?}");
    assert_eq!(invalid[0].0, "no-context");
    assert_eq!(invalid[0].1, "the context is empty");
    assert_eq!(invalid[1].0, "both");
    assert!(invalid[1].1.contains("`service` or `pod`"), "{invalid:?}");
    assert_eq!(invalid[2].0, "bad-namespace");
    assert!(
        invalid[2].1.contains("not a valid Kubernetes namespace"),
        "{invalid:?}"
    );
    assert_eq!(invalid[3], ("zero-port", "port 0 is not allowed"));
    assert_eq!(
        report.kubeconfig,
        Some("/Users/someone/.kube/work-config".into())
    );

    let staging = lab.named("pg-staging");
    assert_eq!(staging.kind, Kind::Forward);
    assert_eq!(
        staging.k8s,
        K8s {
            context: "staging".into(),
            namespace: "db".into()
        }
    );
    assert_eq!(
        staging.forward,
        ForwardTarget {
            resource: Resource::Service("postgres".into()),
            remote_port: 5432,
            local_port: 5432
        }
    );
    // The three idle settings: inherit, never, a number of minutes.
    assert_eq!(staging.idle_minutes, None);
    assert_eq!(lab.named("pg-prod").idle_minutes, Some(0));
    let redis = lab.named("redis-0");
    assert_eq!(redis.idle_minutes, Some(90));
    assert_eq!(redis.forward.resource, Resource::Pod("redis-0".into()));
    assert_eq!(redis.forward.local_port, 16379);

    // The name `api` was taken: the entry that was there is untouched and the new one is apart.
    assert_eq!(lab.named("api").kind, Kind::Quick);
    let renamed = lab.named("api (Kubeport)");
    assert_eq!(renamed.forward.resource, Resource::Service("api".into()));
    assert_ne!(renamed.id, lab.named("api").id);

    // Two entries on one local port are both saved: the engine runs one at a time.
    assert_eq!(
        staging.forward.local_port,
        lab.named("pg-prod").forward.local_port
    );
    assert_eq!(lab.forwards().len(), 4);
}

#[test]
fn an_import_starts_nothing_and_calls_nothing() {
    let lab = Lab::new();
    lab.put_kubeport(KUBEPORT);
    lab.ws.import_kubeport(None).unwrap();

    assert!(lab.ws.tunnels().iter().all(|t| t.state == RunState::Idle));
    assert!(
        !lab.ws.forwards.running(),
        "the engine thread never started"
    );
    assert!(lab.api.lock().unwrap().is_empty(), "no Cloudflare call");
}

#[test]
fn importing_twice_adds_nothing_the_second_time() {
    let lab = Lab::new();
    lab.put_kubeport(KUBEPORT);
    let first = lab.ws.import_kubeport(None).unwrap();
    let saved = lab.config_text().unwrap();
    let ids: Vec<_> = lab.forwards().into_iter().map(|s| s.id).collect();

    let second = lab.ws.import_kubeport(None).unwrap();

    assert!(second.added.is_empty());
    assert_eq!(second.already_present.len(), first.added.len());
    assert_eq!(
        second.invalid, first.invalid,
        "still reported, still not imported"
    );
    assert_eq!(lab.config_text().unwrap(), saved, "not even rewritten");
    let again: Vec<_> = lab.forwards().into_iter().map(|s| s.id).collect();
    assert_eq!(again, ids);
}

#[test]
fn an_entry_whose_target_is_already_a_forward_here_is_skipped_whatever_its_name() {
    let lab = Lab::new();
    lab.ws
        .save(
            None,
            TunnelSpec {
                id: "mine".into(),
                name: "my database".into(),
                kind: Kind::Forward,
                k8s: K8s {
                    context: "staging".into(),
                    namespace: "db".into(),
                },
                forward: ForwardTarget {
                    resource: Resource::Service("postgres".into()),
                    remote_port: 5432,
                    local_port: 5432,
                },
                ..TunnelSpec::default()
            },
        )
        .unwrap();
    lab.put_kubeport(KUBEPORT);

    let report = lab.ws.import_kubeport(None).unwrap();

    assert_eq!(report.already_present, ["pg-staging"]);
    assert_eq!(report.added, ["pg-prod", "redis-0", "api"]);
}

#[test]
fn the_same_entry_twice_in_one_file_is_added_once() {
    let lab = Lab::new();
    let path = lab.put_kubeport(
        r#"
[[forward]]
name = "a"
context = "staging"
namespace = "db"
service = "postgres"
remote_port = 5432

[[forward]]
name = "b"
context = "staging"
namespace = "db"
service = "postgres"
remote_port = 5432
"#,
    );
    let report = lab.ws.import_kubeport(Some(&path)).unwrap();
    assert_eq!(report.added, ["a"]);
    assert_eq!(report.already_present, ["b"]);
}

#[test]
fn the_kubeport_file_and_its_folder_are_left_exactly_as_they_were() {
    let lab = Lab::new();
    let path = lab.put_kubeport(KUBEPORT);
    let listing = |dir: &std::path::Path| {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let before = (
        std::fs::read(&path).unwrap(),
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        listing(path.parent().unwrap()),
    );

    lab.ws.import_kubeport(None).unwrap();
    lab.ws.import_kubeport(None).unwrap();
    lab.ws.import_kubeport_on_first_launch().unwrap();

    assert_eq!(
        before,
        (
            std::fs::read(&path).unwrap(),
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            listing(path.parent().unwrap())
        )
    );
}

#[test]
fn the_folder_of_an_earlier_kubeport_is_read_where_it_is_and_not_moved() {
    let lab = Lab::new();
    let legacy = lab
        .dir
        .join("home/Library/Application Support/k8s_forwarder");
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::write(legacy.join("config.toml"), KUBEPORT).unwrap();

    let report = lab.ws.import_kubeport(None).unwrap();

    assert_eq!(report.path, legacy.join("config.toml"));
    assert_eq!(report.added.len(), 4);
    assert_eq!(
        std::fs::read_to_string(legacy.join("config.toml")).unwrap(),
        KUBEPORT
    );
    assert!(
        !lab.dir
            .join("home/Library/Application Support/Kubeport")
            .exists()
    );
}

#[test]
fn a_path_can_be_given() {
    let lab = Lab::new();
    let elsewhere = lab.dir.join("copy.toml");
    std::fs::write(&elsewhere, KUBEPORT).unwrap();
    let report = lab.ws.import_kubeport(Some(&elsewhere)).unwrap();
    assert_eq!(report.path, elsewhere);
    assert_eq!(report.added.len(), 4);
}

#[test]
fn no_file_is_nothing_to_import_not_an_error() {
    let lab = Lab::new();
    let report = lab.ws.import_kubeport(None).unwrap();
    assert!(!report.found);
    assert!(
        report.added.is_empty() && report.already_present.is_empty() && report.invalid.is_empty()
    );
    assert_eq!(lab.config_text(), None, "nothing was written");
}

#[test]
fn a_file_that_is_not_toml_is_an_error_that_names_the_file_and_adds_nothing() {
    let lab = Lab::new();
    let path = lab.put_kubeport("[[forward]\nname = ");
    let error = lab.ws.import_kubeport(None).unwrap_err();
    assert!(matches!(error, Error::Import(ImportError::Parse { .. })));
    let text = error.to_string();
    assert!(text.contains(&path.display().to_string()), "{text}");
    assert!(lab.forwards().is_empty());
}

#[test]
fn a_file_whose_forward_is_not_a_list_of_tables_is_an_error() {
    let lab = Lab::new();
    lab.put_kubeport("forward = 3\n");
    assert!(matches!(
        lab.ws.import_kubeport(None),
        Err(Error::Import(ImportError::Parse { .. }))
    ));
}

#[test]
fn a_file_with_no_forward_is_an_import_of_nothing() {
    let lab = Lab::new();
    lab.put_kubeport("idle_timeout = 60\n");
    let report = lab.ws.import_kubeport(None).unwrap();
    assert!(report.found);
    assert!(report.added.is_empty());
}

#[test]
fn the_first_launch_runs_once_and_what_the_user_deletes_stays_deleted() {
    let mut lab = Lab::new();
    lab.put_kubeport(KUBEPORT);

    let report = lab.ws.import_kubeport_on_first_launch().unwrap().unwrap();
    assert_eq!(report.added.len(), 4);
    assert!(
        lab.config_text()
            .unwrap()
            .contains("imported_kubeport = true")
    );
    assert!(lab.ws.import_kubeport_on_first_launch().unwrap().is_none());

    let doomed = lab.named("pg-staging").id;
    lab.ws.forget(&doomed).unwrap();
    lab.restart();
    assert!(lab.ws.import_kubeport_on_first_launch().unwrap().is_none());
    assert_eq!(lab.forwards().len(), 3);

    // By hand, it is the user asking: the deleted one comes back.
    let again = lab.ws.import_kubeport(None).unwrap();
    assert_eq!(again.added, ["pg-staging"]);
}

#[test]
fn the_first_launch_with_no_file_is_recorded_and_a_kubeport_installed_later_changes_nothing() {
    let mut lab = Lab::new();
    let report = lab.ws.import_kubeport_on_first_launch().unwrap().unwrap();
    assert!(!report.found);
    assert!(
        lab.config_text()
            .unwrap()
            .contains("imported_kubeport = true")
    );

    lab.put_kubeport(KUBEPORT);
    lab.restart();
    assert!(lab.ws.import_kubeport_on_first_launch().unwrap().is_none());
    assert!(lab.forwards().is_empty());
    assert_eq!(
        lab.ws.import_kubeport(None).unwrap().added.len(),
        4,
        "on demand it does"
    );
}

#[test]
fn the_first_launch_with_a_broken_file_says_so_once() {
    let mut lab = Lab::new();
    lab.put_kubeport("not = [toml");
    assert!(lab.ws.import_kubeport_on_first_launch().is_err());
    lab.restart();
    assert!(lab.ws.import_kubeport_on_first_launch().unwrap().is_none());
}

#[test]
fn an_import_by_hand_leaves_the_first_launch_flag_alone() {
    let lab = Lab::new();
    lab.put_kubeport(KUBEPORT);
    lab.ws.import_kubeport(None).unwrap();
    assert!(!lab.config_text().unwrap().contains("imported_kubeport"));
}

#[test]
fn an_old_configuration_with_nothing_to_import_is_not_rewritten() {
    let lab = Lab::new();
    lab.ws.save(None, quick("one")).unwrap();
    let before = lab.config_text().unwrap();
    lab.ws.import_kubeport(None).unwrap();
    lab.put_kubeport("idle_timeout = 60\n");
    lab.ws.import_kubeport(None).unwrap();
    assert_eq!(lab.config_text().unwrap(), before);
    assert_eq!(lab.notified.load(Ordering::Relaxed), 0);
}
