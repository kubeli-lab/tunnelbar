//! Tunnels that serve a cluster Service, through `Workspace`: the engine's in-memory cluster in
//! place of a real one, and a script in place of `cloudflared` that records how it was started
//! and what it saw when it was stopped.

use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use super::forward_tests::{Lab, scratch, served_by, web};
use super::*;
use crate::forward::cluster::Fault;
use crate::forward::cluster::memory::{MemoryCluster, pod};
use crate::forward::{RealState, Reason, test_port};
use crate::spec::{ClusterOrigin, Resource};
use crate::testkit::{fake_bin, ok};

/// A Quick tunnel that prints its address and answers SIGTERM like `cloudflared` does: it looks
/// at the Forward's port, takes a moment to finish, and only then is gone. `events` shows what the
/// port was doing when the signal came.
const QUICK: &str = r#"
P=$(echo "$@" | sed -n 's/.*--url http:\/\/127.0.0.1:\([0-9]*\).*/\1/p')
sleep 30 & S=$!
trap 'if nc -z 127.0.0.1 "$P" 2>/dev/null; then echo up >> "$0.events"; else echo down >> "$0.events"; fi; sleep 0.3; echo exited >> "$0.events"; kill $S; exit 0' TERM
echo 'INF |  https://a-b-c.trycloudflare.com  |' >&2
wait $S
"#;

/// A Managed tunnel: registered at once, and it says whether it was given its token.
const MANAGED: &str = r#"
sleep 30 & S=$!
trap 'echo term >> "$0.events"; kill $S; exit 0' TERM
if [ -n "$TUNNEL_TOKEN" ]; then echo 'token-present' >&2; fi
echo 'INF Registered tunnel connection' >&2
wait $S
"#;

fn origin(context: &str, local_port: u16) -> ClusterOrigin {
    ClusterOrigin {
        context: context.into(),
        namespace: "n".into(),
        resource: Resource::Service("web".into()),
        port: 80,
        local_port,
    }
}

fn quick(id: &str) -> TunnelSpec {
    TunnelSpec {
        id: id.into(),
        name: format!("site {id}"),
        kind: Kind::Quick,
        origin: Some(origin("c", 0)),
        ..TunnelSpec::default()
    }
}

/// The saved form of a Managed tunnel that serves the Service, with the port it was given.
fn managed_config(port: u16) -> String {
    format!(
        r#"
account_id = "abc123"

[[tunnel]]
id = "m"
name = "site"
kind = "managed"
hostname = "site.example.com"
public = true
[tunnel.remote]
account_id = "abc123"
tunnel_id = "1a2b3c4d"
zone_id = "beef01"
dns_record_id = "fe01"
[tunnel.origin]
context = "c"
namespace = "n"
port = 80
local_port = {port}
[tunnel.origin.resource]
service = "web"
"#
    )
}

/// A fake Cloudflare that hands out a run token.
fn token_api(_method: &str, _path: &str) -> (u16, String) {
    ok("\"run-token\"")
}

impl Lab {
    /// Installs `script` as the `cloudflared` this workspace runs.
    fn install(&self, script: &str) -> PathBuf {
        let bin = fake_bin(&self.dir.join("bin"), "cloudflared", script);
        self.ws
            .set_cloudflared_path(&bin.display().to_string())
            .unwrap();
        bin
    }

    fn lines(&self, name: &str) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("bin").join(name))
            .map(|text| text.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    /// One line for each start of `cloudflared`: its arguments.
    fn starts(&self) -> Vec<String> {
        self.lines("calls")
    }

    /// What the fake `cloudflared` wrote when it was stopped.
    fn events(&self) -> Vec<String> {
        self.lines("cloudflared.events")
    }

    fn origin_forward(&self, id: &str) -> ForwardStatus {
        self.status(id).origin_forward.expect("a chained tunnel")
    }

    fn real(&self, id: &str) -> Option<RealState> {
        self.origin_forward(id).real
    }

    fn local_port(&self, id: &str) -> u16 {
        self.status(id).spec.origin.unwrap().local_port
    }

    /// Waits for the coordinator thread of the last start to be gone: it holds a reference to
    /// the engine, so nothing it was going to do is still to come.
    fn coordinator_gone(&self) {
        self.wait_for("the coordinator to end", |lab| {
            Arc::strong_count(&lab.ws.forwards) == 1
        });
    }

    fn port_closed(&self, port: u16) {
        self.wait_for("the port to close", |_| forward_gone(port));
    }
}

/// The Service `web` with no pod behind it yet.
fn service_only(lab: &Lab) {
    lab.cluster
        .set_service("n", crate::forward::cluster::memory::service("web", "web"));
}

/// The pod that makes it Ready.
fn first_pod(lab: &Lab) {
    lab.cluster.apply_pod("n", pod("web-1", "web", 100, true));
}

/// Nothing of this test's cluster answers on `port` any more. Something else may: the system gives
/// a port that was just released to whoever asks next, a test running beside this one included.
fn forward_gone(port: u16) -> bool {
    !matches!(served_by(port), Ok(pod) if pod.starts_with("web-"))
}

fn managed_lab(port: u16, cluster: MemoryCluster) -> Lab {
    let dir = scratch();
    std::fs::write(dir.join("app/config.toml"), managed_config(port)).unwrap();
    Lab::on_api(dir, cluster, token_api)
}

#[test]
fn cloudflared_starts_once_the_forward_is_connected_and_is_pointed_at_it() {
    let lab = Lab::new();
    lab.install(QUICK);
    lab.save(quick("q")).unwrap();
    service_only(&lab);

    // No pod yet: the Forward waits, so the tunnel does too, and nothing runs `cloudflared`.
    lab.ws.start("q", None).unwrap();
    assert_eq!(lab.state("q"), RunState::Starting, "returns at once");
    lab.wait_for("the Forward to wait for a pod", |lab| {
        matches!(lab.real("q"), Some(RealState::Reconnecting(_)))
    });
    assert_eq!(lab.state("q"), RunState::Starting);
    assert_eq!(lab.status("q").url, None);
    assert!(lab.starts().is_empty(), "cloudflared waits for the Forward");

    first_pod(&lab);
    lab.running("q");
    let status = lab.status("q");
    let port = status.spec.origin.as_ref().unwrap().local_port;
    assert_ne!(port, 0, "the port of this run is shown");
    assert_eq!(
        status.url.as_deref(),
        Some("https://a-b-c.trycloudflare.com")
    );
    assert_eq!(
        lab.real("q"),
        Some(RealState::Connected {
            pod: "web-1".into()
        })
    );
    let starts = lab.starts();
    assert_eq!(starts.len(), 1);
    assert!(
        starts[0].ends_with(&format!("--url http://127.0.0.1:{port}")),
        "{starts:?}"
    );
    // What cloudflared proxies to reaches the pod.
    assert_eq!(served_by(port).unwrap(), "web-1");
    // The saved tunnel keeps no port: it is picked at each start.
    assert_eq!(lab.ws.find("q").unwrap().origin.unwrap().local_port, 0);
}

#[test]
fn a_stop_ends_cloudflared_first_and_the_forward_after_it() {
    let lab = Lab::new();
    web(&lab);
    lab.install(QUICK);
    lab.save(quick("q")).unwrap();
    lab.ws.start("q", None).unwrap();
    lab.running("q");
    let port = lab.local_port("q");

    lab.ws.stop("q").unwrap();
    // `stop` returns when both are off. The script looked at the port when the signal came, and
    // took another moment to end: the Forward was still there, and went only afterwards.
    assert_eq!(lab.events(), ["up", "exited"]);
    assert_eq!(lab.state("q"), RunState::Idle);
    assert!(!lab.origin_forward("q").active);
    assert!(forward_gone(port));
    assert_eq!(lab.status("q").url, None);
}

#[test]
fn shutdown_ends_cloudflared_first_and_the_forward_after_it() {
    let lab = Lab::new();
    web(&lab);
    lab.install(QUICK);
    lab.save(quick("q")).unwrap();
    lab.ws.start("q", None).unwrap();
    lab.running("q");
    let port = lab.local_port("q");

    lab.ws.shutdown();
    assert_eq!(lab.events(), ["up", "exited"]);
    lab.port_closed(port);
    lab.wait_state("q", "idle", |s| *s == RunState::Idle);
}

#[test]
fn a_forward_that_cannot_connect_fails_the_tunnel_with_its_typed_reason() {
    let lab = Lab::new();
    lab.install(QUICK);
    // No Service `web` in the namespace, and another tunnel on a context that is not there.
    lab.save(quick("a")).unwrap();
    let mut elsewhere = quick("b");
    elsewhere.origin = Some(origin("nowhere", 0));
    lab.save(elsewhere).unwrap();
    lab.ws.start("a", None).unwrap();
    lab.ws.start("b", None).unwrap();
    for id in ["a", "b"] {
        lab.wait_state(id, "failed", |s| matches!(s, RunState::Failed(_)));
    }
    assert_eq!(
        lab.state("a"),
        RunState::Failed("Service n/web not found".into())
    );
    assert_eq!(
        lab.real("a"),
        Some(RealState::Error(Reason::ServiceNotFound {
            namespace: "n".into(),
            service: "web".into()
        }))
    );
    assert_eq!(
        lab.state("b"),
        RunState::Failed("context nowhere not in the kubeconfig".into())
    );
    assert_eq!(
        lab.real("b"),
        Some(RealState::Error(Reason::ContextMissing {
            context: "nowhere".into()
        }))
    );
    lab.coordinator_gone();
    assert!(lab.starts().is_empty(), "cloudflared never started");
    assert_eq!(Summary::of(&lab.ws.tunnels()).global, GlobalState::Error);
    // The Forward is off, and the failure stays on show until the next start or a stop.
    assert!(!lab.ws.forwards.status("a").active);
    assert!(matches!(lab.state("a"), RunState::Failed(_)));
    lab.ws.stop("a").unwrap();
    assert_eq!(lab.state("a"), RunState::Idle);
}

#[test]
fn a_forward_that_does_not_connect_in_time_fails_the_tunnel_and_is_switched_off() {
    let lab = Lab::new();
    lab.install(QUICK);
    lab.ws
        .chains
        .set_connect_timeout(Duration::from_millis(300));
    lab.save(quick("q")).unwrap();
    // The Service is there but no pod: the Forward keeps trying, and the tunnel gives up.
    lab.cluster
        .set_service("n", crate::forward::cluster::memory::service("web", "web"));
    lab.ws.start("q", None).unwrap();
    lab.wait_state("q", "failed", |s| matches!(s, RunState::Failed(_)));
    let RunState::Failed(text) = lab.state("q") else {
        unreachable!()
    };
    assert!(
        text.starts_with("the Forward did not connect within"),
        "{text}"
    );
    assert!(text.contains("no Ready pod"), "{text}");
    // The typed state the Forward was in is kept, though the Forward is off.
    assert_eq!(
        lab.real("q"),
        Some(RealState::Reconnecting(Reason::NoReadyPod))
    );
    lab.coordinator_gone();
    let port = lab.local_port("q");
    assert!(lab.starts().is_empty());
    assert!(!lab.ws.forwards.status("q").active, "no leaked Forward");
    lab.port_closed(port);

    // It starts again, and this time the pod is there.
    web(&lab);
    lab.ws.chains.set_connect_timeout(Duration::from_secs(10));
    lab.ws.start("q", None).unwrap();
    lab.running("q");
}

#[test]
fn a_stop_in_the_middle_of_a_start_cancels_it() {
    let lab = Lab::new();
    lab.install(QUICK);
    lab.save(quick("q")).unwrap();
    service_only(&lab);
    lab.ws.start("q", None).unwrap();
    lab.wait_for("the Forward to wait for a pod", |lab| {
        matches!(lab.real("q"), Some(RealState::Reconnecting(_)))
    });
    let port = lab.local_port("q");

    lab.ws.stop("q").unwrap();
    assert_eq!(lab.state("q"), RunState::Idle);
    lab.coordinator_gone();
    // A pod that comes now would have connected the Forward, and started cloudflared.
    first_pod(&lab);
    assert!(!lab.ws.forwards.status("q").active, "no leaked Forward");
    lab.port_closed(port);
    assert!(lab.starts().is_empty(), "cloudflared was never started");
    assert_eq!(lab.state("q"), RunState::Idle);

    // The tunnel starts again as if nothing happened.
    lab.ws.start("q", None).unwrap();
    lab.running("q");
}

#[test]
fn a_stop_while_cloudflared_starts_leaves_nothing_behind() {
    // Stops at every moment of a start that connects at once: the run ends, whichever side of
    // the start of cloudflared the stop fell on, and nothing is left running.
    for _ in 0..20 {
        let lab = Lab::new();
        web(&lab);
        lab.install(QUICK);
        lab.save(quick("q")).unwrap();
        lab.ws.start("q", None).unwrap();
        lab.ws.stop("q").unwrap();
        lab.coordinator_gone();
        let port = lab.local_port("q");
        assert!(!lab.ws.forwards.status("q").active);
        lab.port_closed(port);
        assert!(
            lock(&lab.ws.supervisor)
                .status("q")
                .is_none_or(|s| !s.state.is_active()),
            "cloudflared still runs"
        );
        assert_eq!(lab.state("q"), RunState::Idle);
    }
}

#[test]
fn a_forward_that_fails_after_cloudflared_started_stops_the_tunnel_with_the_reason() {
    let lab = Lab::new();
    web(&lab);
    lab.install(QUICK);
    lab.save(quick("q")).unwrap();
    lab.ws.start("q", None).unwrap();
    lab.running("q");
    let port = lab.local_port("q");

    lab.cluster
        .fail_next_connect(Fault::Fatal(Reason::AccessDenied {
            detail: "pods/portforward".into(),
        }));
    let _request = TcpStream::connect(("127.0.0.1", port)).unwrap();
    lab.wait_state("q", "failed", |s| matches!(s, RunState::Failed(_)));
    assert_eq!(
        lab.state("q"),
        RunState::Failed("access denied: pods/portforward".into())
    );
    assert_eq!(
        lab.real("q"),
        Some(RealState::Error(Reason::AccessDenied {
            detail: "pods/portforward".into()
        }))
    );
    lab.coordinator_gone();
    // cloudflared was stopped before the Forward, and both are off.
    assert_eq!(lab.events(), ["up", "exited"]);
    assert!(!lab.ws.forwards.status("q").active);
    assert_eq!(lab.status("q").url, None);
    assert_eq!(Summary::of(&lab.ws.tunnels()).running, 0);
}

#[test]
fn a_forward_that_reconnects_does_not_stop_the_tunnel() {
    let lab = Lab::new();
    web(&lab);
    lab.install(QUICK);
    lab.save(quick("q")).unwrap();
    lab.ws.start("q", None).unwrap();
    lab.running("q");

    lab.cluster.delete_pod("n", "web-1");
    lab.wait_for("the Forward to wait for a pod", |lab| {
        matches!(lab.real("q"), Some(RealState::Reconnecting(_)))
    });
    assert_eq!(lab.state("q"), RunState::Running);
    lab.cluster.apply_pod("n", pod("web-2", "web", 200, true));
    lab.wait_for("the new pod", |lab| {
        lab.real("q")
            == Some(RealState::Connected {
                pod: "web-2".into(),
            })
    });
    assert_eq!(lab.state("q"), RunState::Running);
    assert_eq!(lab.starts().len(), 1, "cloudflared was started once");
    assert!(lab.events().is_empty(), "and never stopped");
}

#[test]
fn a_cloudflared_that_ends_takes_its_forward_down_with_it() {
    let lab = Lab::new();
    web(&lab);
    lab.install("echo 'ERR no credentials' >&2\nexit 3");
    lab.save(quick("q")).unwrap();
    lab.ws.start("q", None).unwrap();
    lab.wait_state("q", "failed", |s| matches!(s, RunState::Failed(_)));
    let RunState::Failed(text) = lab.state("q") else {
        unreachable!()
    };
    assert!(text.contains("no credentials"), "{text}");
    lab.coordinator_gone();
    assert!(
        !lab.ws.forwards.status("q").active,
        "the Forward is off too"
    );
    assert!(
        !lab.status("q").logs.is_empty(),
        "what cloudflared said is kept"
    );
}

#[test]
fn a_chained_tunnel_does_not_start_without_cloudflared_nor_twice() {
    let lab = Lab::new();
    web(&lab);
    lab.save(quick("q")).unwrap();
    // Not where the usual places of this Mac would find one either.
    lab.ws
        .set_cloudflared_path("/nonexistent/cloudflared")
        .unwrap();
    assert!(matches!(
        lab.ws.start("q", None),
        Err(Error::Process(ProcessError::NotInstalled))
    ));
    assert!(!lab.ws.forwards.running(), "nothing was switched on");
    assert_eq!(lab.state("q"), RunState::Idle);

    lab.install(QUICK);
    lab.ws.start("q", None).unwrap();
    assert!(matches!(
        lab.ws.start("q", None),
        Err(Error::Process(ProcessError::AlreadyRunning))
    ));
    lab.running("q");
}

#[test]
fn a_quick_tunnel_takes_a_free_port_at_each_start() {
    let lab = Lab::new();
    web(&lab);
    lab.install(QUICK);
    lab.save(quick("q")).unwrap();
    lab.ws.start("q", None).unwrap();
    lab.running("q");
    let first = lab.local_port("q");
    lab.ws.stop("q").unwrap();

    // The first port is taken by someone else: the next start cannot be given it.
    let _held = TcpListener::bind(("127.0.0.1", first)).unwrap();
    lab.ws.start("q", None).unwrap();
    lab.running("q");
    let second = lab.local_port("q");
    assert_ne!(first, second);
    assert_ne!(second, 0);
    let starts = lab.starts();
    assert_eq!(starts.len(), 2);
    assert!(starts[0].ends_with(&format!("--url http://127.0.0.1:{first}")));
    assert!(starts[1].ends_with(&format!("--url http://127.0.0.1:{second}")));
    assert_eq!(served_by(second).unwrap(), "web-1");
    // Another saved tunnel's change does not move the run's Forward.
    lab.save(TunnelSpec {
        name: "other".into(),
        ..quick("o")
    })
    .unwrap();
    assert_eq!(lab.state("q"), RunState::Running);
    assert_eq!(served_by(second).unwrap(), "web-1");
}

#[test]
fn a_managed_tunnel_keeps_its_stored_port_and_fails_with_port_in_use_when_it_is_taken() {
    let port = test_port(1);
    let lab = managed_lab(port, MemoryCluster::new());
    web(&lab);
    lab.install(MANAGED);

    let held = TcpListener::bind(("127.0.0.1", port)).unwrap();
    lab.ws.start("m", Some("api-token")).unwrap();
    lab.wait_state("m", "failed", |s| matches!(s, RunState::Failed(_)));
    assert_eq!(
        lab.state("m"),
        RunState::Failed(format!("port {port} already in use"))
    );
    assert_eq!(
        lab.real("m"),
        Some(RealState::Error(Reason::PortInUse { port }))
    );
    lab.coordinator_gone();
    assert!(lab.starts().is_empty(), "cloudflared never started");
    assert_eq!(
        lab.ws.find("m").unwrap().origin.unwrap().local_port,
        port,
        "the port is not changed behind the user's back"
    );

    // Free again: the same port, and the token reached cloudflared through its environment.
    drop(held);
    // A test running beside this one may be given the port in the moment it was free: then it
    // is taken again, as it should be, and the start is tried again.
    for _ in 0..5 {
        lab.ws.start("m", Some("api-token")).unwrap();
        lab.wait_state("m", "up or refused", |s| *s != RunState::Starting);
        if lab.state("m") == RunState::Running {
            break;
        }
        lab.ws.stop("m").unwrap();
    }
    lab.running("m");
    assert_eq!(lab.local_port("m"), port);
    assert_eq!(served_by(port).unwrap(), "web-1");
    let status = lab.status("m");
    assert_eq!(status.url.as_deref(), Some("https://site.example.com"));
    assert!(status.logs.iter().any(|l| l == "token-present"));
    assert!(!status.logs.iter().any(|l| l.contains("run-token")));
    // The token is nowhere on the command line.
    let starts = lab.starts();
    assert_eq!(starts.len(), 1);
    assert!(
        starts[0].ends_with(" run") && !starts[0].contains("run-token"),
        "{starts:?}"
    );
}

#[test]
fn a_tunnel_does_not_take_the_port_of_a_forward_that_runs() {
    let port = test_port(1);
    let lab = managed_lab(port, MemoryCluster::new());
    web(&lab);
    lab.install(MANAGED);
    // A saved Forward listens on the tunnel's port, and runs.
    lab.save(super::forward_tests::forward("f", 1)).unwrap();
    lab.ws.start("f", None).unwrap();
    lab.running("f");

    lab.ws.start("m", Some("api-token")).unwrap();
    assert_eq!(
        lab.state("m"),
        RunState::Failed(format!("port {port} already in use"))
    );
    assert_eq!(
        lab.real("m"),
        Some(RealState::Error(Reason::PortInUse { port }))
    );
    // The Forward was not switched off to make room.
    assert_eq!(lab.state("f"), RunState::Running);
    assert!(lab.ws.take_displaced().is_empty());
    assert_eq!(served_by(port).unwrap(), "web-1");
    assert!(lab.starts().is_empty());
}

#[test]
fn a_managed_tunnel_without_protection_does_not_start_anything() {
    let dir = scratch();
    let config = managed_config(test_port(1)).replace("public = true", "public = false");
    std::fs::write(dir.join("app/config.toml"), config).unwrap();
    let lab = Lab::on_api(dir, MemoryCluster::new(), |_, _| panic!("no call expected"));
    web(&lab);
    lab.install(MANAGED);
    let result = lab.ws.start("m", Some("api-token"));
    assert!(matches!(result, Err(Error::NotProtected)), "{result:?}");
    assert!(!lab.ws.forwards.running());
    assert!(lab.starts().is_empty());
}

#[test]
fn the_hidden_forward_is_not_an_entry_and_cannot_be_driven_alone() {
    let lab = Lab::new();
    web(&lab);
    lab.install(QUICK);
    lab.save(quick("q")).unwrap();
    lab.save(super::forward_tests::forward("f", 2)).unwrap();
    lab.ws.start("q", None).unwrap();
    lab.running("q");

    let tunnels = lab.ws.tunnels();
    let ids: Vec<&str> = tunnels.iter().map(|t| t.spec.id.as_str()).collect();
    assert_eq!(
        ids,
        ["q", "f"],
        "one entry for the tunnel, none for its Forward"
    );
    assert_eq!(lab.ws.snapshot().tunnels.len(), 2);
    // Only a saved Forward has a `forward`; the tunnel's is its `origin_forward`.
    assert!(tunnels[0].forward.is_none() && tunnels[0].origin_forward.is_some());
    assert!(tunnels[1].forward.is_some() && tunnels[1].origin_forward.is_none());
    assert_eq!(lab.ws.forward_status("q"), None, "not a Forward to the app");
    // One tunnel running, not two.
    assert_eq!(Summary::of(&tunnels).running, 1);
    // Starting the Forward that is saved does not touch the other.
    lab.ws.start("f", None).unwrap();
    lab.running("f");
    lab.ws.stop("f").unwrap();
    assert_eq!(lab.state("q"), RunState::Running);
}

#[test]
fn the_engine_is_given_one_hidden_forward_per_chained_tunnel_that_never_idles_out() {
    let mut managed = quick("m");
    managed.kind = Kind::Managed;
    managed.public = true;
    managed.hostname = "site.example.com".into();
    managed.origin = Some(origin("c", 43210));
    managed.idle_minutes = Some(5);
    let unstarted_quick = quick("q");
    let saved_forward = super::forward_tests::forward("f", 1);
    let config = super::forwards::engine_config(&[managed, unstarted_quick, saved_forward], 30);
    let names: Vec<&str> = config.forwards.iter().map(|f| f.name.as_str()).collect();
    // A Quick tunnel has no port until it starts: nothing to listen on yet.
    assert_eq!(names, ["m", "f"]);
    let hidden = &config.forwards[0];
    assert_eq!(hidden.local_port, 43210);
    assert_eq!(hidden.remote_port, 80);
    assert_eq!(hidden.idle_timeout, crate::forward::IdleTimeout::Never);
    assert_eq!(config.idle_timeout(hidden), None);
}

#[test]
fn editing_or_deleting_a_chained_tunnel_stops_it_first() {
    let lab = Lab::new();
    web(&lab);
    lab.install(QUICK);
    lab.save(quick("q")).unwrap();
    lab.ws.start("q", None).unwrap();
    lab.running("q");
    let port = lab.local_port("q");

    // Any edit: it stops, cloudflared before the Forward, and starts again when asked.
    lab.save(TunnelSpec {
        name: "renamed".into(),
        ..quick("q")
    })
    .unwrap();
    assert_eq!(lab.events(), ["up", "exited"]);
    assert_eq!(lab.state("q"), RunState::Idle);
    lab.port_closed(port);
    lab.ws.start("q", None).unwrap();
    lab.running("q");
    let port = lab.local_port("q");

    lab.ws.forget("q").unwrap();
    assert_eq!(lab.events(), ["up", "exited", "up", "exited"]);
    assert!(lab.ws.tunnels().is_empty());
    lab.port_closed(port);
    assert!(!lab.ws.forwards.status("q").active);
}

#[test]
fn a_notified_app_hears_of_each_step() {
    let lab = Lab::new();
    web(&lab);
    lab.install(QUICK);
    lab.save(quick("q")).unwrap();
    let before = lab.notified.load(Ordering::Relaxed);
    lab.ws.start("q", None).unwrap();
    lab.running("q");
    assert!(lab.notified.load(Ordering::Relaxed) > before);
}
