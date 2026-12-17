//! A Forward, and the lists the creation form reads, against a real cluster. Each test creates a
//! namespace, so they run only when `TUNNELBAR_TEST_CONTEXT` names the kubeconfig context to use:
//!
//! ```sh
//! TUNNELBAR_TEST_CONTEXT=orbstack cargo test --locked -p tunnelbar-core \
//!     --test forward_live -- --ignored --nocapture
//! ```
//!
//! Every `kubectl` call carries `--context` and the test namespace, and the namespace is deleted
//! at the end, even when the test fails. Nothing else in the cluster is touched.

use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod common;

use common::{Cluster, MANIFEST, free_port, get, wait_for};
use tunnelbar_core::forward::{Reason, Target};
use tunnelbar_core::workspace::{DiscoveryError, RunState};
use tunnelbar_core::{
    Env, ForwardTarget, K8s, Kind, Resource, TunnelSpec, Workspace, WorkspaceError,
};

#[test]
#[ignore = "needs a cluster: set TUNNELBAR_TEST_CONTEXT"]
fn a_forward_reaches_a_deployment_and_follows_its_pod() {
    let Some(cluster) = Cluster::create() else {
        return;
    };
    cluster.kubectl(
        &[
            "apply",
            "--namespace",
            &cluster.namespace,
            "--filename",
            "-",
        ],
        Some(&MANIFEST.replace("NAMESPACE", &cluster.namespace)),
    );
    cluster.in_namespace(&["rollout", "status", "deployment/web", "--timeout=120s"]);

    let dir = std::env::temp_dir().join(format!("tunnelbar-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let local_port = free_port();
    let ws = Workspace::open(Env::system(Some(dir.join("config.toml"))), Arc::new(|| {})).unwrap();
    ws.save(
        None,
        TunnelSpec {
            id: "live".into(),
            name: "live".into(),
            kind: Kind::Forward,
            k8s: K8s {
                context: cluster.context.clone(),
                namespace: cluster.namespace.clone(),
            },
            forward: ForwardTarget {
                resource: Resource::Service("web".into()),
                remote_port: 80,
                local_port,
            },
            ..TunnelSpec::default()
        },
    )
    .unwrap();

    let state = || {
        ws.tunnels()
            .into_iter()
            .next()
            .map(|t| (t.state, t.url))
            .unwrap()
    };
    let started = Instant::now();
    ws.start("live", None).unwrap();
    wait_for("Connected", Duration::from_secs(30), || match state() {
        (RunState::Running, _) => Some(()),
        (RunState::Failed(why), _) => panic!("the Forward failed: {why}"),
        _ => None,
    });
    let connected = started.elapsed();
    assert_eq!(state().1, Some(format!("127.0.0.1:{local_port}")));
    let (first_status, first_body) = wait_for("first answer", Duration::from_secs(15), || {
        get(local_port).ok().filter(|(status, _)| *status == 200)
    });
    let first_answer = started.elapsed();
    assert_eq!(first_status, 200);
    let old_pod = first_body
        .strip_prefix("pod=")
        .expect("a pod name")
        .to_owned();
    let again = Instant::now();
    assert_eq!(get(local_port).unwrap().0, 200);
    eprintln!(
        "start to Connected: {connected:?}; start to first 200: {first_answer:?}; \
         a second request: {:?}; pod {old_pod}",
        again.elapsed()
    );

    // The pod dies: the Deployment makes another, and the Forward must reach it by itself.
    cluster.in_namespace(&["delete", "pod", &old_pod, "--wait=false"]);
    let deleted = Instant::now();
    let new_pod = wait_for("an answer from a new pod", Duration::from_secs(15), || {
        get(local_port)
            .ok()
            .filter(|(status, _)| *status == 200)
            .and_then(|(_, body)| body.strip_prefix("pod=").map(str::to_owned))
            .filter(|pod| *pod != old_pod)
    });
    eprintln!("pod deleted to 200 from {new_pod}: {:?}", deleted.elapsed());
    assert_eq!(state().0, RunState::Running);

    ws.stop("live").unwrap();
    wait_for("the port is free", Duration::from_secs(5), || {
        TcpStream::connect(("127.0.0.1", local_port)).err()
    });
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
#[ignore = "needs a cluster: set TUNNELBAR_TEST_CONTEXT"]
fn the_form_lists_the_real_contexts_namespaces_and_services() {
    let Some(cluster) = Cluster::create() else {
        return;
    };
    // A Service with a selector and no pod behind it is still offered: its pods come and go.
    cluster.in_namespace(&["create", "service", "clusterip", "web", "--tcp=80:8080"]);

    let dir = std::env::temp_dir().join(format!("tunnelbar-live-form-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ws = Workspace::open(Env::system(Some(dir.join("config.toml"))), Arc::new(|| {})).unwrap();

    // The first question starts the engine thread, which asks the login shell for its environment.
    let started = Instant::now();
    let contexts = ws.forward_contexts().unwrap();
    let first = started.elapsed();
    assert!(
        contexts.contains(&cluster.context),
        "{contexts:?} lacks {}",
        cluster.context
    );
    let started = Instant::now();
    let namespaces = ws.forward_namespaces(&cluster.context).unwrap();
    let namespaces_took = started.elapsed();
    assert!(
        namespaces.contains(&cluster.namespace),
        "{namespaces:?} lacks {}",
        cluster.namespace
    );
    let started = Instant::now();
    let targets = ws
        .forward_targets(&cluster.context, &cluster.namespace)
        .unwrap();
    let targets_took = started.elapsed();
    let web = targets
        .iter()
        .find(|t| t.target == Target::Service("web".into()))
        .unwrap_or_else(|| panic!("no Service web in {targets:?}"));
    assert!(
        web.ports.iter().any(|p| p.port == 80),
        "no port 80 in {web:?}"
    );
    eprintln!(
        "first question (contexts, starts the engine): {first:?}; namespaces: {namespaces_took:?}; \
         targets: {targets_took:?}"
    );

    match ws.forward_namespaces("tunnelbar-no-such-context") {
        Err(WorkspaceError::Discovery(DiscoveryError::Cluster(Reason::ContextMissing {
            ..
        }))) => {}
        other => panic!("an unknown context must be refused, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(dir);
}
