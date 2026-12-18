//! Forwards through `Workspace`, against the engine's in-memory clusters: no cluster, no network
//! beyond 127.0.0.1.

use std::io::{BufRead, BufReader};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::*;
use crate::forward::catalog::{PortChoice, TargetChoice};
use crate::forward::cluster::memory::{MemoryCluster, pod, service};
use crate::forward::{IdleTimeout, RealState, Reason, Target, test_port};
use crate::spec::{ForwardTarget, K8s, Resource};
use crate::testkit::{Seen, fake_api, ok};

/// One namespace `n` of one cluster `c`, a Workspace on a config file of its own.
pub(super) struct Lab {
    pub(super) dir: PathBuf,
    pub(super) ws: Workspace,
    pub(super) cluster: MemoryCluster,
    pub(super) notified: Arc<AtomicUsize>,
    api: Arc<Mutex<Vec<Seen>>>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn open_in(
    dir: &std::path::Path,
    cluster: &MemoryCluster,
    notified: &Arc<AtomicUsize>,
) -> (Workspace, Arc<Mutex<Vec<Seen>>>) {
    open_with_api(dir, cluster, notified, |_, _| ok("[]"))
}

fn open_with_api(
    dir: &std::path::Path,
    cluster: &MemoryCluster,
    notified: &Arc<AtomicUsize>,
    reply: impl Fn(&str, &str) -> (u16, String) + Send + 'static,
) -> (Workspace, Arc<Mutex<Vec<Seen>>>) {
    let (client, api) = fake_api(reply);
    let env = Env {
        config_path: dir.join("app/config.toml"),
        home: dir.join("home"),
        client,
        kubectl_override: None,
    };
    let count = Arc::clone(notified);
    let ws = Workspace::open_in_memory(
        env,
        Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        }),
        [("c".to_owned(), cluster.clone())].into(),
        // One idle "minute" is a third of a second.
        Duration::from_millis(300),
    )
    .unwrap();
    (ws, api)
}

pub(super) fn scratch() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tunnelbar-fw-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("app")).unwrap();
    dir
}

impl Lab {
    pub(super) fn new() -> Self {
        Self::on(scratch(), MemoryCluster::new())
    }

    pub(super) fn on(dir: PathBuf, cluster: MemoryCluster) -> Self {
        Self::on_api(dir, cluster, |_, _| ok("[]"))
    }

    /// With a fake Cloudflare that answers as `reply` says.
    pub(super) fn on_api(
        dir: PathBuf,
        cluster: MemoryCluster,
        reply: impl Fn(&str, &str) -> (u16, String) + Send + 'static,
    ) -> Self {
        let notified = Arc::new(AtomicUsize::new(0));
        let (ws, api) = open_with_api(&dir, &cluster, &notified, reply);
        Self {
            dir,
            ws,
            cluster,
            notified,
            api,
        }
    }

    /// The app is closed and opened again on the same files and cluster.
    fn restart(&mut self) {
        let (ws, api) = open_in(&self.dir, &self.cluster, &self.notified);
        self.ws = ws;
        self.api = api;
    }

    pub(super) fn save(&self, spec: TunnelSpec) -> Result<Saved> {
        self.ws.save(None, spec)
    }

    pub(super) fn status(&self, id: &str) -> TunnelStatus {
        self.ws
            .tunnels()
            .into_iter()
            .find(|t| t.spec.id == id)
            .unwrap()
    }

    pub(super) fn state(&self, id: &str) -> RunState {
        self.status(id).state
    }

    /// Waits for the engine thread, which answers when it can.
    pub(super) fn wait_for(&self, what: &str, ok: impl Fn(&Lab) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ok(self) {
            assert!(Instant::now() < deadline, "{what}: {:?}", self.ws.tunnels());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub(super) fn wait_state(&self, id: &str, what: &str, ok: impl Fn(&RunState) -> bool) {
        self.wait_for(what, |lab| ok(&lab.state(id)));
    }

    pub(super) fn running(&self, id: &str) {
        self.wait_state(id, "running", |s| *s == RunState::Running);
    }
}

/// A Forward of Service `web` in namespace `n`, listening on this test's port number `n`.
pub(super) fn forward(id: &str, local: u16) -> TunnelSpec {
    TunnelSpec {
        id: id.into(),
        name: format!("forward {id}"),
        kind: Kind::Forward,
        k8s: K8s {
            context: "c".into(),
            namespace: "n".into(),
        },
        forward: ForwardTarget {
            resource: Resource::Service("web".into()),
            remote_port: 80,
            local_port: test_port(local),
        },
        ..TunnelSpec::default()
    }
}

pub(super) fn web(lab: &Lab) {
    lab.cluster.set_service("n", service("web", "web"));
    lab.cluster.apply_pod("n", pod("web-1", "web", 100, true));
}

/// Connects to the local port and reads the name of the pod that served it.
pub(super) fn served_by(port: u16) -> std::io::Result<String> {
    let stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

fn port_of(spec: &TunnelSpec) -> u16 {
    spec.forward.local_port
}

#[test]
fn starting_a_forward_opens_its_local_port_and_stopping_it_closes_it() {
    let lab = Lab::new();
    web(&lab);
    let spec = lab.save(forward("a", 1)).unwrap().spec;
    assert_eq!(lab.state("a"), RunState::Idle);
    assert_eq!(lab.status("a").url, None);

    // No API token, and the engine thread has been asked for nothing yet.
    lab.ws.start("a", None).unwrap();
    lab.running("a");
    let status = lab.status("a");
    assert_eq!(status.url, Some(format!("127.0.0.1:{}", port_of(&spec))));
    assert!(status.logs.is_empty());
    assert_eq!(served_by(port_of(&spec)).unwrap(), "web-1");
    assert!(lab.notified.load(Ordering::Relaxed) > 0, "the app is told");

    let summary = Summary::of(&lab.ws.tunnels());
    assert_eq!(summary.global, GlobalState::Active);
    assert_eq!(summary.running, 1);
    assert!(summary.quit_stops_tunnels, "a Forward dies with the app");
    assert!(
        summary.needs_idle_watch,
        "the engine stops it, the app hears of it through the idle watch"
    );

    lab.ws.stop("a").unwrap();
    lab.wait_state("a", "idle again", |s| *s == RunState::Idle);
    assert_eq!(lab.status("a").url, None);
    lab.wait_for("port released", |_| {
        TcpStream::connect(("127.0.0.1", port_of(&spec))).is_err()
    });

    // Saving and starting a Forward never touched Cloudflare.
    assert!(lab.api.lock().unwrap().is_empty());
}

#[test]
fn a_forward_follows_the_pod_behind_its_service() {
    let lab = Lab::new();
    web(&lab);
    let spec = lab.save(forward("a", 1)).unwrap().spec;
    lab.ws.start("a", None).unwrap();
    lab.running("a");
    assert_eq!(served_by(port_of(&spec)).unwrap(), "web-1");

    // The pod is replaced: the next connection reaches the new one, with no action here.
    lab.cluster.apply_pod("n", pod("web-2", "web", 200, true));
    lab.cluster.delete_pod("n", "web-1");
    lab.wait_for("the new pod", |_| {
        served_by(port_of(&spec)).is_ok_and(|pod| pod == "web-2")
    });
    assert_eq!(lab.state("a"), RunState::Running);

    // No pod at all: Starting, not Failed. It heals when one is Ready.
    lab.cluster.delete_pod("n", "web-2");
    lab.wait_state("a", "waiting for a pod", |s| *s == RunState::Starting);
    lab.cluster.apply_pod("n", pod("web-3", "web", 300, true));
    lab.running("a");
}

#[test]
fn a_pod_is_forwarded_by_name() {
    let lab = Lab::new();
    lab.cluster.apply_pod("n", pod("db-0", "db", 100, true));
    let mut spec = forward("p", 1);
    spec.forward.resource = Resource::Pod("db-0".into());
    let spec = lab.save(spec).unwrap().spec;
    lab.ws.start("p", None).unwrap();
    lab.running("p");
    assert_eq!(served_by(port_of(&spec)).unwrap(), "db-0");
}

#[test]
fn a_forward_the_cluster_refuses_is_failed_with_its_reason() {
    let lab = Lab::new();
    // No Service `web` in the namespace.
    lab.save(forward("a", 1)).unwrap();
    lab.ws.start("a", None).unwrap();
    lab.wait_state("a", "failed", |s| matches!(s, RunState::Failed(_)));
    assert_eq!(
        lab.state("a"),
        RunState::Failed("Service n/web not found".into())
    );
    assert_eq!(Summary::of(&lab.ws.tunnels()).global, GlobalState::Error);

    let mut elsewhere = forward("b", 2);
    elsewhere.k8s.context = "nowhere".into();
    lab.save(elsewhere).unwrap();
    lab.ws.start("b", None).unwrap();
    lab.wait_state("b", "failed", |s| matches!(s, RunState::Failed(_)));
    assert_eq!(
        lab.state("b"),
        RunState::Failed("context nowhere not in the kubeconfig".into())
    );
}

#[test]
fn an_idle_forward_is_stopped_by_the_engine_and_reported_once() {
    let lab = Lab::new();
    web(&lab);
    let mut quiet = forward("quiet", 1);
    quiet.idle_minutes = Some(1);
    let mut never = forward("never", 2);
    never.idle_minutes = Some(0);
    lab.save(quiet.clone()).unwrap();
    lab.save(never).unwrap();
    lab.ws.start("quiet", None).unwrap();
    lab.ws.start("never", None).unwrap();
    lab.running("quiet");
    lab.running("never");

    lab.wait_state("quiet", "stopped by idle", |s| *s == RunState::Idle);
    assert_eq!(lab.ws.enforce_idle_timeout(), [quiet.name]);
    assert!(lab.ws.enforce_idle_timeout().is_empty(), "reported once");
    assert_eq!(lab.state("never"), RunState::Running);
    // It starts again, with a whole timeout.
    lab.ws.start("quiet", None).unwrap();
    lab.running("quiet");
}

#[test]
fn a_connection_keeps_a_forward_from_idling() {
    let lab = Lab::new();
    web(&lab);
    let mut spec = forward("a", 1);
    spec.idle_minutes = Some(1);
    let spec = lab.save(spec).unwrap().spec;
    lab.ws.start("a", None).unwrap();
    lab.running("a");
    let _open = TcpStream::connect(("127.0.0.1", port_of(&spec))).unwrap();
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(lab.state("a"), RunState::Running);
    assert!(lab.ws.enforce_idle_timeout().is_empty());
}

#[test]
fn the_form_asks_which_saved_entry_already_claims_a_local_port() {
    let lab = Lab::new();
    web(&lab);
    let a = forward("a", 1);
    let port = a.forward.local_port;
    lab.save(a).unwrap();
    lab.save(forward("b", 2)).unwrap();
    assert_eq!(
        lab.ws.port_conflict(port, None).as_deref(),
        Some("forward a")
    );
    // The entry being edited does not conflict with itself.
    assert_eq!(lab.ws.port_conflict(port, Some("a")), None);
    // Another one does.
    assert_eq!(
        lab.ws.port_conflict(port, Some("b")).as_deref(),
        Some("forward a")
    );
    assert_eq!(lab.ws.port_conflict(test_port(9), None), None);
    assert_eq!(lab.ws.port_conflict(0, None), None);
}

#[test]
fn two_forwards_on_one_local_port_cannot_both_run() {
    let lab = Lab::new();
    web(&lab);
    let first = lab.save(forward("a", 1)).unwrap().spec;
    lab.save(forward("b", 1)).unwrap();
    lab.ws.start("a", None).unwrap();
    lab.running("a");

    lab.ws.start("b", None).unwrap();
    lab.running("b");
    lab.wait_state("a", "displaced", |s| *s == RunState::Idle);
    assert_eq!(
        lab.ws.take_displaced(),
        [("forward a".to_owned(), "forward b".to_owned())]
    );
    assert!(lab.ws.take_displaced().is_empty(), "reported once");
    assert_eq!(served_by(port_of(&first)).unwrap(), "web-1");
}

#[test]
fn deleting_or_editing_a_forward_stops_it() {
    let lab = Lab::new();
    web(&lab);
    let spec = lab.save(forward("a", 1)).unwrap().spec;
    lab.save(forward("b", 2)).unwrap();
    lab.ws.start("a", None).unwrap();
    lab.ws.start("b", None).unwrap();
    lab.running("a");
    lab.running("b");

    // Edited: stopped, and it runs with its new port when started again.
    let mut edited = spec.clone();
    edited.forward.local_port = test_port(3);
    lab.save(edited.clone()).unwrap();
    lab.wait_state("a", "stopped by the edit", |s| *s == RunState::Idle);
    assert_eq!(lab.state("b"), RunState::Running, "the other one runs on");
    lab.ws.start("a", None).unwrap();
    lab.running("a");
    assert_eq!(served_by(port_of(&edited)).unwrap(), "web-1");

    // Renamed only: nothing that the cluster sees changed.
    let mut renamed = edited.clone();
    renamed.name = "other name".into();
    lab.save(renamed).unwrap();
    assert_eq!(lab.state("a"), RunState::Running);

    // Deleted: stopped, gone, and its port is free.
    lab.ws.forget("b").unwrap();
    assert!(lab.ws.tunnels().iter().all(|t| t.spec.id != "b"));
    lab.wait_for("port released", |_| {
        TcpStream::connect(("127.0.0.1", test_port(2))).is_err()
    });
}

#[test]
fn shutdown_stops_every_forward() {
    let lab = Lab::new();
    web(&lab);
    lab.save(forward("a", 1)).unwrap();
    lab.save(forward("b", 2)).unwrap();
    lab.ws.start("a", None).unwrap();
    lab.ws.start("b", None).unwrap();
    lab.running("a");
    lab.running("b");
    lab.ws.shutdown();
    lab.wait_state("a", "stopped", |s| *s == RunState::Idle);
    lab.wait_state("b", "stopped", |s| *s == RunState::Idle);
}

#[test]
fn a_saved_forward_is_read_back_after_a_restart() {
    let lab = Lab::new();
    let mut spec = forward("a", 1);
    spec.idle_minutes = Some(15);
    let saved = lab.save(spec).unwrap().spec;
    let pod_forward = TunnelSpec {
        forward: ForwardTarget {
            resource: Resource::Pod("db-0".into()),
            ..saved.forward.clone()
        },
        ..forward("p", 2)
    };
    lab.save(pod_forward.clone()).unwrap();

    let text = std::fs::read_to_string(lab.dir.join("app/config.toml")).unwrap();
    assert_eq!(text.matches("kind = \"forward\"").count(), 2, "{text}");

    let mut lab = lab;
    lab.restart();
    let specs: Vec<TunnelSpec> = lab.ws.tunnels().into_iter().map(|t| t.spec).collect();
    assert_eq!(specs, [saved, pod_forward]);
    assert!(lab.ws.tunnels().iter().all(|t| t.state == RunState::Idle));
}

#[test]
fn an_invalid_forward_is_refused_and_nothing_is_saved() {
    let lab = Lab::new();
    let mut bad = forward("a", 1);
    bad.forward.local_port = 0;
    assert!(matches!(
        lab.save(bad),
        Err(Error::Config(ConfigError::Spec(SpecError::ZeroPort)))
    ));
    let mut stray = forward("a", 1);
    stray.hostname = "x.example.com".into();
    assert!(matches!(
        lab.save(stray),
        Err(Error::Config(ConfigError::Spec(
            SpecError::ForwardWithTunnelField(_)
        )))
    ));
    assert!(lab.ws.tunnels().is_empty());
}

#[test]
fn a_forward_edited_by_hand_into_an_invalid_one_does_not_start() {
    let dir = scratch();
    std::fs::write(
        dir.join("app/config.toml"),
        r#"
[[tunnel]]
id = "a"
name = "db"
kind = "forward"
[tunnel.k8s]
context = "c"
namespace = "n"
[tunnel.forward]
resource = { service = "web" }
remote_port = 80
local_port = 0
"#,
    )
    .unwrap();
    let lab = Lab::on(dir, MemoryCluster::new());
    assert!(matches!(
        lab.ws.start("a", None),
        Err(Error::Spec(SpecError::ZeroPort))
    ));
    assert!(!lab.ws.forwards.running());
}

#[test]
fn no_engine_thread_exists_until_a_forward_starts() {
    let dir = scratch();
    std::fs::write(
        dir.join("app/config.toml"),
        r#"
[[tunnel]]
id = "q"
name = "web"
kind = "quick"
target = "http://localhost:3000"
"#,
    )
    .unwrap();
    let lab = Lab::on(dir, MemoryCluster::new());
    web(&lab);
    assert!(!lab.ws.forwards.running(), "open");

    // Everything the app does with Tunnels that are not Forwards.
    let _ = lab.ws.snapshot();
    let _ = lab.ws.start("q", None);
    lab.ws.stop("q").unwrap();
    lab.save(TunnelSpec {
        name: "renamed".into(),
        ..lab.ws.find("q").unwrap()
    })
    .unwrap();
    lab.ws.set_idle_timeout_minutes(5).unwrap();
    assert!(lab.ws.enforce_idle_timeout().is_empty());
    lab.ws.shutdown();
    assert!(!lab.ws.forwards.running(), "no Forward started");

    // Saving a Forward is not starting it.
    lab.save(forward("a", 1)).unwrap();
    lab.ws.forget("a").unwrap();
    assert!(!lab.ws.forwards.running(), "a saved Forward");

    lab.save(forward("a", 1)).unwrap();
    lab.ws.start("a", None).unwrap();
    assert!(lab.ws.forwards.running(), "the first start launches it");
    lab.running("a");
}

#[test]
fn a_forwards_idle_timeout_is_the_tunnels_own_else_the_app_wide_one() {
    let mut own = forward("own", 1);
    own.idle_minutes = Some(7);
    let mut never = forward("never", 2);
    never.idle_minutes = Some(0);
    let inherit = forward("inherit", 3);
    let config = super::forwards::engine_config(&[own, never, inherit], 45);
    let idle: Vec<IdleTimeout> = config.forwards.iter().map(|f| f.idle_timeout).collect();
    assert_eq!(
        idle,
        [
            IdleTimeout::After(Duration::from_secs(7 * 60)),
            IdleTimeout::Never,
            IdleTimeout::Inherit
        ]
    );
    // What Inherit means is the app-wide setting, and 0 there is never.
    assert_eq!(
        config.idle_timeout(&config.forwards[2]),
        Some(Duration::from_secs(45 * 60))
    );
    let off = super::forwards::engine_config(&[forward("a", 1)], 0);
    assert_eq!(off.idle_timeout(&off.forwards[0]), None);
    // The engine's name is the saved id; the target keeps its kind.
    assert_eq!(config.forwards[0].name, "own");
    assert_eq!(config.forwards[0].target, Target::Service("web".into()));
}

/// A pod that declares a container port, as the pod fallback lists it.
fn db_pod() -> k8s_openapi::api::core::v1::Pod {
    use k8s_openapi::api::core::v1::{Container, ContainerPort, PodSpec};
    k8s_openapi::api::core::v1::Pod {
        spec: Some(PodSpec {
            containers: vec![Container {
                name: "db".into(),
                ports: Some(vec![ContainerPort {
                    container_port: 5432,
                    name: Some("pg".into()),
                    ..Default::default()
                }]),
                ..Default::default()
            }],
            ..Default::default()
        }),
        ..pod("db-0", "db", 100, true)
    }
}

#[test]
fn the_status_of_a_forward_is_typed_and_only_a_forward_has_one() {
    let lab = Lab::new();
    web(&lab);
    let mut spec = forward("a", 1);
    spec.idle_minutes = Some(1);
    lab.save(spec).unwrap();
    lab.save(TunnelSpec {
        id: "q".into(),
        name: "quick".into(),
        target: "http://localhost:3000".into(),
        ..TunnelSpec::default()
    })
    .unwrap();
    assert_eq!(lab.ws.forward_status("q"), None, "a Quick Tunnel");
    assert_eq!(lab.ws.forward_status("nope"), None, "unsaved");
    assert_eq!(lab.status("q").forward, None);

    let inactive = lab.ws.forward_status("a").unwrap();
    assert!(!inactive.active && inactive.real.is_none());

    lab.ws.start("a", None).unwrap();
    lab.running("a");
    let status = lab.ws.forward_status("a").unwrap();
    assert!(status.active);
    assert_eq!(
        status.real,
        Some(RealState::Connected {
            pod: "web-1".into()
        })
    );
    assert_eq!(
        lab.status("a").forward.as_ref().map(|f| &f.real),
        Some(&status.real)
    );
    // Nothing connected: the idle timeout is counting, and says when it runs out.
    lab.wait_for("an idle deadline", |lab| {
        lab.ws
            .forward_status("a")
            .is_some_and(|s| s.idle_deadline.is_some())
    });

    // The pod goes: the engine retries on its own, and says why.
    lab.cluster.delete_pod("n", "web-1");
    lab.wait_for("reconnecting", |lab| {
        matches!(
            lab.ws.forward_status("a").and_then(|s| s.real),
            Some(RealState::Reconnecting(_))
        )
    });
    lab.cluster.apply_pod("n", pod("web-2", "web", 200, true));
    lab.running("a");
}

#[test]
fn the_status_of_a_refused_forward_carries_the_typed_reason() {
    let lab = Lab::new();
    lab.save(forward("a", 1)).unwrap();
    let mut elsewhere = forward("b", 2);
    elsewhere.k8s.context = "nowhere".into();
    lab.save(elsewhere).unwrap();
    lab.ws.start("a", None).unwrap();
    lab.ws.start("b", None).unwrap();
    lab.wait_state("a", "failed", |s| matches!(s, RunState::Failed(_)));
    lab.wait_state("b", "failed", |s| matches!(s, RunState::Failed(_)));
    assert_eq!(
        lab.ws.forward_status("a").unwrap().real,
        Some(RealState::Error(Reason::ServiceNotFound {
            namespace: "n".into(),
            service: "web".into()
        }))
    );
    assert_eq!(
        lab.ws.forward_status("b").unwrap().real,
        Some(RealState::Error(Reason::ContextMissing {
            context: "nowhere".into()
        }))
    );
}

#[test]
fn the_form_reads_contexts_namespaces_and_targets_from_the_cluster() {
    let lab = Lab::new();
    web(&lab);
    lab.cluster.apply_pod("n", db_pod());
    lab.cluster.set_namespace("empty");
    assert!(!lab.ws.forwards.running(), "nothing asked yet");

    assert_eq!(lab.ws.forward_contexts().unwrap(), ["c"]);
    assert!(
        lab.ws.forwards.running(),
        "the first question starts the engine"
    );
    assert_eq!(lab.ws.forward_namespaces("c").unwrap(), ["empty", "n"]);
    // Services first, then the pods that declare ports, as the engine's catalog offers them.
    assert_eq!(
        lab.ws.forward_targets("c", "n").unwrap(),
        [
            TargetChoice {
                target: Target::Service("web".into()),
                ports: vec![PortChoice {
                    port: 80,
                    name: None
                }],
            },
            TargetChoice {
                target: Target::Pod("db-0".into()),
                ports: vec![PortChoice {
                    port: 5432,
                    name: Some("pg".into())
                }],
            },
        ]
    );
}

#[test]
fn an_empty_namespace_offers_nothing_and_an_unknown_context_is_an_error() {
    let lab = Lab::new();
    lab.cluster.set_namespace("empty");
    assert_eq!(lab.ws.forward_targets("c", "empty").unwrap(), []);
    assert_eq!(lab.ws.forward_targets("c", "absent").unwrap(), []);

    fn missing<T: std::fmt::Debug>(result: Result<T>) -> String {
        match result {
            Err(Error::Discovery(DiscoveryError::Cluster(Reason::ContextMissing { context }))) => {
                context
            }
            other => panic!("expected an unknown context, got {other:?}"),
        }
    }
    assert_eq!(missing(lab.ws.forward_namespaces("nowhere")), "nowhere");
    assert_eq!(missing(lab.ws.forward_targets("nowhere", "n")), "nowhere");
}

#[test]
fn a_question_does_not_hold_up_a_start() {
    let lab = Lab::new();
    web(&lab);
    let spec = lab.save(forward("a", 1)).unwrap().spec;
    // Asked first: the thread begins with the saved Forwards, so the start finds it.
    assert_eq!(lab.ws.forward_contexts().unwrap(), ["c"]);
    lab.ws.start("a", None).unwrap();
    lab.running("a");
    assert_eq!(served_by(port_of(&spec)).unwrap(), "web-1");
    assert_eq!(lab.ws.forward_namespaces("c").unwrap(), ["n"]);
}
