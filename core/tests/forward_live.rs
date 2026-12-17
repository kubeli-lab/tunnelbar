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

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tunnelbar_core::forward::{Reason, Target};
use tunnelbar_core::workspace::{DiscoveryError, RunState};
use tunnelbar_core::{
    Env, ForwardTarget, K8s, Kind, Resource, TunnelSpec, Workspace, WorkspaceError,
};

/// Serves its own pod name on port 8080: `hostname` is the pod's name in Kubernetes.
const MANIFEST: &str = r#"
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
  namespace: NAMESPACE
spec:
  replicas: 1
  selector:
    matchLabels: {app: web}
  template:
    metadata:
      labels: {app: web}
    spec:
      terminationGracePeriodSeconds: 1
      containers:
        - name: web
          image: caddy:2.10-alpine
          imagePullPolicy: IfNotPresent
          command: ["sh", "-c", "caddy respond --listen :8080 --body \"pod=$(hostname)\""]
          readinessProbe:
            tcpSocket: {port: 8080}
            periodSeconds: 1
---
apiVersion: v1
kind: Service
metadata:
  name: web
  namespace: NAMESPACE
spec:
  selector: {app: web}
  ports:
    - port: 80
      targetPort: 8080
"#;

struct Cluster {
    context: String,
    namespace: String,
}

impl Cluster {
    /// The context named by `TUNNELBAR_TEST_CONTEXT` and a namespace of its own, which exists
    /// only for as long as this value does. `None` when the variable is not set.
    fn create() -> Option<Self> {
        let Ok(context) = std::env::var("TUNNELBAR_TEST_CONTEXT") else {
            eprintln!("TUNNELBAR_TEST_CONTEXT is not set: nothing to do");
            return None;
        };
        // Built before the namespace exists: a failure half way still deletes it.
        let cluster = Cluster {
            namespace: namespace_name(),
            context,
        };
        cluster.kubectl(&["create", "namespace", &cluster.namespace], None);
        Some(cluster)
    }

    /// `kubectl` on this context only, with the arguments given and nothing implicit.
    fn kubectl(&self, args: &[&str], input: Option<&str>) -> String {
        let mut child = Command::new("kubectl")
            .args(["--context", &self.context])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("kubectl runs");
        if let Some(input) = input {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
        }
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "kubectl {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn in_namespace(&self, args: &[&str]) -> String {
        let mut all = vec!["--namespace", &self.namespace];
        all.extend_from_slice(args);
        self.kubectl(&all, None)
    }
}

impl Drop for Cluster {
    /// The namespace goes even when an assertion failed: it is the only thing this test made.
    fn drop(&mut self) {
        let _ = Command::new("kubectl")
            .args(["--context", &self.context, "delete", "namespace"])
            .arg(&self.namespace)
            .args(["--ignore-not-found", "--wait=true", "--timeout=120s"])
            .status();
    }
}

/// `tunnelbar-test-` and six lowercase letters from the clock and the process id.
fn namespace_name() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    let mut seed = nanos ^ (u64::from(std::process::id()) << 32) | 1;
    let letters: String = (0..6)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            char::from(b'a' + (seed % 26) as u8)
        })
        .collect();
    format!("tunnelbar-test-{letters}")
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// `GET /` on the local port: the status and the body, or why it failed. It stops reading at the
/// end of the body (`Content-Length`), not when the server closes the connection, which can take
/// half a second and says nothing about the Forward.
fn get(port: u16) -> Result<(u16, String), String> {
    let fail = |e: std::io::Error| e.to_string();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(fail)?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(fail)?;
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .map_err(fail)?;
    let mut reply = Vec::new();
    let mut chunk = [0u8; 512];
    loop {
        let text = String::from_utf8_lossy(&reply).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")?
                        .trim()
                        .parse()
                        .ok()
                })
                .unwrap_or(0);
            if body.len() >= length {
                let status = head
                    .split_whitespace()
                    .nth(1)
                    .and_then(|code| code.parse().ok())
                    .ok_or_else(|| format!("no HTTP status in {head:?}"))?;
                return Ok((status, body.trim().to_owned()));
            }
        }
        match stream.read(&mut chunk).map_err(fail)? {
            0 => return Err(format!("closed before the end of the answer: {text:?}")),
            n => reply.extend_from_slice(&chunk[..n]),
        }
    }
}

fn wait_for<T>(what: &str, limit: Duration, mut probe: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = probe() {
            return found;
        }
        assert!(started.elapsed() < limit, "{what}: not after {limit:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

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
