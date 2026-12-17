//! A Quick tunnel that serves a Service of a real cluster, through a real `cloudflared` and
//! Cloudflare's quick-tunnel service (no account, no token). `curl` must be there. It creates a namespace, so it runs
//! only when `TUNNELBAR_TEST_CONTEXT` names the kubeconfig context to use:
//!
//! ```sh
//! TUNNELBAR_TEST_CONTEXT=orbstack cargo test --locked -p tunnelbar-core \
//!     --test chain_live -- --ignored --nocapture
//! ```
//!
//! Every `kubectl` call carries `--context` and the test namespace, and the namespace is deleted
//! at the end, even when the test fails. Nothing else in the cluster is touched.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Cluster, MANIFEST, wait_for};
use tunnelbar_core::workspace::RunState;
use tunnelbar_core::{ClusterOrigin, Env, Kind, Resource, TunnelSpec, Workspace};

/// An address of Cloudflare's edge. The edge picks the tunnel from the host name of the request,
/// so any of its addresses serves every quick tunnel. The test pins the tunnel's name to one,
/// because the name of a new quick tunnel does not resolve on every network (some resolvers
/// answer NXDOMAIN for minutes), and that is a matter of the network, not of this crate.
fn edge() -> String {
    use std::net::ToSocketAddrs;
    ("trycloudflare.com", 443)
        .to_socket_addrs()
        .expect("trycloudflare.com resolves")
        .find(|a| a.is_ipv4())
        .expect("an IPv4 address of the edge")
        .ip()
        .to_string()
}

/// `GET` on the public URL with `curl`: the status and the body, or why it failed.
fn get(url: &str, edge: &str) -> Result<(u16, String), String> {
    let host = url.trim_start_matches("https://");
    let out = std::process::Command::new("curl")
        .args(["--silent", "--max-time", "8", "--resolve"])
        .arg(format!("{host}:443:{edge}"))
        .args(["--write-out", "\n%{http_code}", url])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("curl exit {:?}", out.status.code()));
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (body, status) = text.rsplit_once('\n').ok_or("no status")?;
    let status = status
        .trim()
        .parse()
        .map_err(|_| format!("status {status:?}"))?;
    Ok((status, body.trim().to_owned()))
}

fn pod_of(body: &str) -> Option<String> {
    body.strip_prefix("pod=").map(str::to_owned)
}

#[test]
#[ignore = "needs a cluster and the internet: set TUNNELBAR_TEST_CONTEXT"]
fn a_quick_tunnel_serves_a_service_and_follows_its_pod() {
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

    let dir = std::env::temp_dir().join(format!("tunnelbar-live-chain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ws = Workspace::open(Env::system(Some(dir.join("config.toml"))), Arc::new(|| {})).unwrap();
    ws.save(
        None,
        TunnelSpec {
            id: "live".into(),
            name: "live".into(),
            kind: Kind::Quick,
            origin: Some(ClusterOrigin {
                context: cluster.context.clone(),
                namespace: cluster.namespace.clone(),
                resource: Resource::Service("web".into()),
                port: 80,
                local_port: 0,
            }),
            ..TunnelSpec::default()
        },
    )
    .unwrap();

    let state = || {
        let tunnels = ws.tunnels();
        assert_eq!(tunnels.len(), 1, "the hidden Forward is not an entry");
        let t = tunnels.into_iter().next().unwrap();
        (t.state, t.url, t.spec.origin.map(|o| o.local_port))
    };
    let started = Instant::now();
    ws.start("live", None).unwrap();
    let returned = started.elapsed();
    let url = wait_for("a public URL", Duration::from_secs(60), || match state() {
        (RunState::Failed(why), ..) => panic!("the tunnel failed: {why}"),
        (RunState::Running, Some(url), _) => Some(url),
        _ => None,
    });
    let has_url = started.elapsed();
    let local_port = state().2.expect("the origin");
    assert_ne!(local_port, 0, "this run has a local port");
    eprintln!("start returned: {returned:?}; public URL after {has_url:?}: {url}");

    // The name takes a moment to resolve at the edge.
    let edge = edge();
    let (status, body) = wait_for("a 200 on the public URL", Duration::from_secs(60), || {
        get(&url, &edge).ok().filter(|(status, _)| *status == 200)
    });
    let first_answer = started.elapsed();
    assert_eq!(status, 200);
    let old_pod = pod_of(&body).unwrap_or_else(|| panic!("a pod name in {body:?}"));
    eprintln!("first 200 after {first_answer:?}, from {old_pod}");

    // The pod dies: the Deployment makes another, and the Forward must reach it by itself.
    cluster.in_namespace(&["delete", "pod", &old_pod, "--wait=false"]);
    let deleted = Instant::now();
    let new_pod = wait_for("a 200 from a new pod", Duration::from_secs(30), || {
        get(&url, &edge)
            .ok()
            .filter(|(status, _)| *status == 200)
            .and_then(|(_, body)| pod_of(&body))
            .filter(|pod| *pod != old_pod)
    });
    eprintln!("pod deleted to 200 from {new_pod}: {:?}", deleted.elapsed());
    assert_eq!(state().0, RunState::Running);

    // Stopped: both are gone, `cloudflared` first and the Forward after it.
    let stopping = Instant::now();
    ws.stop("live").unwrap();
    eprintln!("stop returned after {:?}", stopping.elapsed());
    wait_for("the local port to close", Duration::from_secs(10), || {
        std::net::TcpStream::connect(("127.0.0.1", local_port))
            .is_err()
            .then_some(())
    });
    assert_eq!(state().0, RunState::Idle);
    // The edge may keep answering for a few seconds from its own state: what counts is that it
    // stops, since nothing is left behind it.
    wait_for(
        "the public URL to stop answering 200",
        Duration::from_secs(60),
        || (!matches!(get(&url, &edge), Ok((200, _)))).then_some(()),
    );
    let _ = std::fs::remove_dir_all(dir);
}
