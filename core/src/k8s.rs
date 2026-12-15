//! Runs a Managed Tunnel's `cloudflared` as a Deployment in a Kubernetes namespace, next to the
//! service it exposes, by driving `kubectl`. The run token only ever travels on `kubectl`'s
//! standard input (into a Secret), never on a command line, in a file or in a log.
//!
//! `kubectl` is used rather than a Kubernetes client library: it brings the user's kubeconfig,
//! contexts and login plugins for free, and keeps this crate small and free of an async runtime.

use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::exec::{self, Failure};
use crate::spec::K8s;

/// Official image. `cloudflared`'s own docs run the Tunnel from it in Kubernetes.
pub const IMAGE: &str = "cloudflare/cloudflared:latest";
const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KubeError {
    #[error("kubectl is not installed")]
    NotInstalled,
    #[error("kubectl: {0}")]
    Failed(String),
    #[error("kubectl took too long: is the cluster running?")]
    Timeout,
    #[error("kubectl: {0}")]
    Io(String),
    #[error("unexpected kubectl output: {0}")]
    BadOutput(String),
    #[error("malformed tunnel id")]
    BadId,
}

/// What the Deployment is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClusterState {
    /// No Deployment: never started, or removed.
    NotDeployed,
    /// Deployed with zero replicas: stopped by the user.
    Stopped,
    Starting,
    Running,
    /// The pod cannot run (`ImagePullBackOff`, `CrashLoopBackOff`…).
    Failed(String),
}

pub fn locate_kubectl() -> Option<PathBuf> {
    [
        "/usr/local/bin/kubectl",
        "/opt/homebrew/bin/kubectl",
        "/usr/bin/kubectl",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
}

/// Name of the Deployment for a Cloudflare tunnel id: `tunnelbar-<first 8 hex digits>`.
/// The Secret is `<name>-token`. Derived from the id, so it is stable and a valid DNS label.
pub fn resource_name(tunnel_id: &str) -> Result<String, KubeError> {
    let hex: String = tunnel_id
        .chars()
        .filter(|c| *c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if hex.len() < 8 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(KubeError::BadId);
    }
    Ok(format!("tunnelbar-{}", &hex[..8]))
}

/// The Secret and the Deployment. `replicas` 0 keeps them but stops the pod.
pub fn manifest(name: &str, run_token: &str, replicas: u32) -> Value {
    let labels = json!({
        "app.kubernetes.io/name": "cloudflared",
        "app.kubernetes.io/instance": name,
        "app.kubernetes.io/managed-by": "tunnelbar",
    });
    let secret = format!("{name}-token");
    json!({
        "apiVersion": "v1",
        "kind": "List",
        "items": [
            {
                "apiVersion": "v1", "kind": "Secret",
                "metadata": { "name": secret, "labels": labels },
                "type": "Opaque",
                "stringData": { "token": run_token },
            },
            {
                "apiVersion": "apps/v1", "kind": "Deployment",
                "metadata": { "name": name, "labels": labels },
                "spec": {
                    "replicas": replicas,
                    "selector": { "matchLabels": { "app.kubernetes.io/instance": name } },
                    "template": {
                        "metadata": { "labels": labels },
                        "spec": {
                            // The pod needs no Kubernetes API access.
                            "automountServiceAccountToken": false,
                            "securityContext": {
                                "runAsNonRoot": true,
                                "runAsUser": 65532,
                                "seccompProfile": { "type": "RuntimeDefault" },
                            },
                            "containers": [{
                                "name": "cloudflared",
                                "image": IMAGE,
                                // The metrics are read through the API server's pod proxy, to see
                                // whether the Tunnel carries any traffic.
                                "command": ["cloudflared", "tunnel", "--no-autoupdate", "--metrics", "0.0.0.0:2000", "run"],
                                "env": [{
                                    "name": "TUNNEL_TOKEN",
                                    "valueFrom": { "secretKeyRef": { "name": secret, "key": "token" } },
                                }],
                                "securityContext": {
                                    "allowPrivilegeEscalation": false,
                                    "capabilities": { "drop": ["ALL"] },
                                },
                                "resources": {
                                    "requests": { "cpu": "10m", "memory": "32Mi" },
                                    "limits": { "memory": "128Mi" },
                                },
                            }],
                        },
                    },
                },
            },
        ],
    })
}

#[derive(Deserialize)]
struct Deployment {
    #[serde(default)]
    spec: DeploymentSpec,
    #[serde(default)]
    status: DeploymentStatus,
}

#[derive(Deserialize, Default)]
struct DeploymentSpec {
    replicas: Option<u32>,
}

#[derive(Deserialize, Default)]
struct DeploymentStatus {
    #[serde(rename = "readyReplicas", default)]
    ready: u32,
}

#[derive(Deserialize)]
struct PodList {
    #[serde(default)]
    items: Vec<Pod>,
}

#[derive(Deserialize)]
struct Pod {
    #[serde(default)]
    status: PodStatus,
}

#[derive(Deserialize, Default)]
struct PodStatus {
    #[serde(rename = "containerStatuses", default)]
    containers: Vec<ContainerStatus>,
}

#[derive(Deserialize)]
struct ContainerStatus {
    #[serde(default)]
    state: ContainerState,
}

#[derive(Deserialize, Default)]
struct ContainerState {
    waiting: Option<Waiting>,
    terminated: Option<Terminated>,
}

/// Between two restarts a crashing container is `terminated`, not `waiting`.
#[derive(Deserialize)]
struct Terminated {
    #[serde(rename = "exitCode", default)]
    exit_code: i32,
}

#[derive(Deserialize)]
struct Waiting {
    #[serde(default)]
    reason: String,
}

/// Waiting reasons that are just progress, not a problem.
fn is_progress(reason: &str) -> bool {
    matches!(reason, "" | "ContainerCreating" | "PodInitializing")
}

/// State from `kubectl get deployment -o json` and `kubectl get pods -o json`.
pub fn parse_state(deployment: &str, pods: &str) -> Result<ClusterState, KubeError> {
    let bad = |e: serde_json::Error| KubeError::BadOutput(e.to_string());
    let d: Deployment = serde_json::from_str(deployment).map_err(bad)?;
    if d.spec.replicas == Some(0) {
        return Ok(ClusterState::Stopped);
    }
    if d.status.ready >= 1 {
        return Ok(ClusterState::Running);
    }
    let pods: PodList = serde_json::from_str(pods).map_err(bad)?;
    let problem = pods
        .items
        .iter()
        .flat_map(|p| &p.status.containers)
        .find_map(|c| match (&c.state.waiting, &c.state.terminated) {
            (Some(w), _) if !is_progress(&w.reason) => Some(w.reason.clone()),
            (_, Some(t)) if t.exit_code != 0 => Some(format!("crashed (exit {})", t.exit_code)),
            _ => None,
        });
    Ok(match problem {
        Some(reason) => ClusterState::Failed(reason),
        None => ClusterState::Starting,
    })
}

/// Names out of `kubectl get <kind> -o json`.
pub fn parse_names(list: &str) -> Result<Vec<String>, KubeError> {
    #[derive(Deserialize)]
    struct List {
        #[serde(default)]
        items: Vec<Item>,
    }
    #[derive(Deserialize)]
    struct Item {
        metadata: Meta,
    }
    #[derive(Deserialize)]
    struct Meta {
        name: String,
    }
    let list: List = serde_json::from_str(list).map_err(|e| KubeError::BadOutput(e.to_string()))?;
    Ok(list.items.into_iter().map(|i| i.metadata.name).collect())
}

fn tail(output: &str) -> String {
    let lines: Vec<&str> = output.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(3)..].join("\n")
}

pub struct Kubectl {
    bin: PathBuf,
    timeout: Duration,
}

impl Kubectl {
    pub fn new(bin: PathBuf) -> Self {
        Self {
            bin,
            timeout: TIMEOUT,
        }
    }

    /// A shorter limit, for lookups that must not make the UI wait on an unreachable cluster.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// `--context` and `--namespace` as one `=` argument each, so a value can never be read as an
    /// option of its own.
    fn scope(k8s: &K8s) -> Vec<String> {
        let mut args = Vec::new();
        if !k8s.context.is_empty() {
            args.push(format!("--context={}", k8s.context));
        }
        args.push(format!("--namespace={}", k8s.namespace));
        args
    }

    /// Runs `kubectl`, feeding `stdin` if given. `hide` values are cut out of any text returned.
    fn run(
        &self,
        args: &[String],
        stdin: Option<&str>,
        hide: &[&str],
    ) -> Result<String, KubeError> {
        if !self.bin.is_file() {
            return Err(KubeError::NotInstalled);
        }
        let redact = |mut text: String| {
            for secret in hide.iter().filter(|s| !s.is_empty()) {
                text = text.replace(secret, "<hidden>");
            }
            text
        };
        match exec::run(&self.bin, args, stdin, self.timeout) {
            Ok(out) => Ok(redact(out.stdout)),
            Err(Failure::Spawn(e)) => Err(KubeError::Io(e)),
            Err(Failure::Timeout) => Err(KubeError::Timeout),
            Err(Failure::Exit { stdout, stderr }) => Err(KubeError::Failed(redact(tail(
                &format!("{stdout}\n{stderr}"),
            )))),
        }
    }

    fn scoped(&self, k8s: &K8s, rest: &[&str]) -> Vec<String> {
        let mut args = Self::scope(k8s);
        args.extend(rest.iter().map(|a| (*a).to_owned()));
        args
    }

    /// Creates or updates the Secret and the Deployment.
    pub fn apply(
        &self,
        k8s: &K8s,
        name: &str,
        run_token: &str,
        replicas: u32,
    ) -> Result<(), KubeError> {
        let body = manifest(name, run_token, replicas).to_string();
        self.run(
            &self.scoped(k8s, &["apply", "-f", "-"]),
            Some(&body),
            &[run_token],
        )
        .map(|_| ())
    }

    pub fn scale(&self, k8s: &K8s, name: &str, replicas: u32) -> Result<(), KubeError> {
        let target = format!("deployment/{name}");
        let count = format!("--replicas={replicas}");
        self.run(&self.scoped(k8s, &["scale", &target, &count]), None, &[])
            .map(|_| ())
    }

    pub fn state(&self, k8s: &K8s, name: &str) -> Result<ClusterState, KubeError> {
        let deployment = match self.run(
            &self.scoped(k8s, &["get", "deployment", name, "-o", "json"]),
            None,
            &[],
        ) {
            Ok(json) => json,
            Err(KubeError::Failed(m)) if m.contains("NotFound") || m.contains("not found") => {
                return Ok(ClusterState::NotDeployed);
            }
            Err(e) => return Err(e),
        };
        let selector = format!("app.kubernetes.io/instance={name}");
        let pods = self.run(
            &self.scoped(k8s, &["get", "pods", "-l", &selector, "-o", "json"]),
            None,
            &[],
        )?;
        parse_state(&deployment, &pods)
    }

    /// The last lines the pod wrote.
    pub fn logs(&self, k8s: &K8s, name: &str, lines: u32) -> Result<Vec<String>, KubeError> {
        let target = format!("deployment/{name}");
        let tail = format!("--tail={lines}");
        let text = self.run(&self.scoped(k8s, &["logs", &target, &tail]), None, &[])?;
        Ok(text.lines().map(str::to_owned).collect())
    }

    /// The `cloudflared` metrics text of the pod, through the API server's pod proxy
    /// (`kubectl get --raw`): no port-forward, nothing exposed.
    pub fn metrics(&self, k8s: &K8s, name: &str) -> Result<String, KubeError> {
        let selector = format!("app.kubernetes.io/instance={name}");
        let pod = self.run(
            &self.scoped(
                k8s,
                &[
                    "get",
                    "pods",
                    "-l",
                    &selector,
                    "-o",
                    "jsonpath={.items[0].metadata.name}",
                ],
            ),
            None,
            &[],
        )?;
        let pod = pod.trim();
        // A pod name is a DNS name: refuse anything that could reshape the request path.
        if pod.is_empty()
            || !pod
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
        {
            return Err(KubeError::BadOutput("no pod".into()));
        }
        let path = format!(
            "/api/v1/namespaces/{}/pods/{pod}:2000/proxy/metrics",
            k8s.namespace
        );
        let mut args = Vec::new();
        if !k8s.context.is_empty() {
            args.push(format!("--context={}", k8s.context));
        }
        args.extend(["get".to_owned(), "--raw".to_owned(), path]);
        self.run(&args, None, &[])
    }

    /// Removes the Deployment and the Secret. Already gone is fine.
    pub fn delete(&self, k8s: &K8s, name: &str) -> Result<(), KubeError> {
        let deployment = format!("deployment/{name}");
        let secret = format!("secret/{name}-token");
        self.run(
            &self.scoped(
                k8s,
                &[
                    "delete",
                    &deployment,
                    &secret,
                    "--ignore-not-found",
                    "--wait=false",
                ],
            ),
            None,
            &[],
        )
        .map(|_| ())
    }

    /// Name of the context `kubectl` uses when none is given.
    pub fn current_context(&self) -> Result<String, KubeError> {
        let text = self.run(&["config".into(), "current-context".into()], None, &[])?;
        Ok(text.trim().to_owned())
    }

    /// Every Service of the cluster, as raw JSON (parsed by `discover`).
    pub fn all_services(&self, context: &str) -> Result<String, KubeError> {
        let mut args = Vec::new();
        if !context.is_empty() {
            args.push(format!("--context={context}"));
        }
        args.extend(["get", "services", "-A", "-o", "json"].map(String::from));
        self.run(&args, None, &[])
    }

    pub fn contexts(&self) -> Result<Vec<String>, KubeError> {
        let text = self.run(
            &[
                "config".into(),
                "get-contexts".into(),
                "-o".into(),
                "name".into(),
            ],
            None,
            &[],
        )?;
        Ok(text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect())
    }

    pub fn namespaces(&self, context: &str) -> Result<Vec<String>, KubeError> {
        let mut args = Vec::new();
        if !context.is_empty() {
            args.push(format!("--context={context}"));
        }
        args.extend(["get", "namespaces", "-o", "json"].map(String::from));
        parse_names(&self.run(&args, None, &[])?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const TOKEN: &str = "run-token-SECRET";

    fn target() -> K8s {
        K8s {
            context: "orbstack".into(),
            namespace: "multica".into(),
        }
    }

    /// A fake `kubectl` that logs its arguments and its standard input.
    struct Sandbox {
        root: PathBuf,
        kubectl: Kubectl,
    }

    impl Sandbox {
        fn new(tag: &str, script: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("tunnelbar-k8s-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            let bin = root.join("kubectl");
            std::fs::write(
                &bin,
                format!(
                    "#!/bin/sh\necho \"$@\" >> '{r}/calls'\ncase \"$*\" in *' -f -'*) cat > '{r}/stdin' ;; esac\n{script}\n",
                    r = root.display()
                ),
            )
            .unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            Self {
                kubectl: Kubectl::new(bin),
                root,
            }
        }

        fn calls(&self) -> Vec<String> {
            std::fs::read_to_string(self.root.join("calls"))
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn the_resource_name_comes_from_the_tunnel_id() {
        assert_eq!(
            resource_name("E63E6237-c729-4a8d-87ae-893cee42e4e8").unwrap(),
            "tunnelbar-e63e6237"
        );
        assert_eq!(resource_name("../x"), Err(KubeError::BadId));
        assert_eq!(resource_name("abc"), Err(KubeError::BadId));
    }

    #[test]
    fn the_manifest_keeps_the_token_in_the_secret_and_the_pod_locked_down() {
        let m = manifest("tunnelbar-e63e6237", TOKEN, 1);
        let items = &m["items"];
        assert_eq!(items[0]["kind"], "Secret");
        assert_eq!(items[0]["stringData"]["token"], TOKEN);
        let deployment = items[1].to_string();
        assert!(
            !deployment.contains(TOKEN),
            "token must not appear in the Deployment"
        );
        let pod = &items[1]["spec"]["template"]["spec"];
        assert_eq!(pod["automountServiceAccountToken"], false);
        assert_eq!(pod["securityContext"]["runAsNonRoot"], true);
        let c = &pod["containers"][0];
        assert_eq!(
            c["env"][0]["valueFrom"]["secretKeyRef"]["name"],
            "tunnelbar-e63e6237-token"
        );
        assert_eq!(c["securityContext"]["allowPrivilegeEscalation"], false);
        assert_eq!(c["securityContext"]["capabilities"]["drop"][0], "ALL");
        assert_eq!(items[1]["spec"]["replicas"], 1);
        let command = c["command"].to_string();
        assert!(
            command.contains("--metrics") && command.contains("0.0.0.0:2000"),
            "{command}"
        );
    }

    #[test]
    fn apply_sends_the_token_on_stdin_only() {
        let sb = Sandbox::new("apply", "echo applied");
        sb.kubectl
            .apply(&target(), "tunnelbar-e63e6237", TOKEN, 1)
            .unwrap();
        let calls = sb.calls();
        assert_eq!(calls, ["--context=orbstack --namespace=multica apply -f -"]);
        assert!(calls.iter().all(|c| !c.contains(TOKEN)));
        let stdin = std::fs::read_to_string(sb.root.join("stdin")).unwrap();
        assert!(stdin.contains(TOKEN));
    }

    #[test]
    fn an_error_never_echoes_the_token() {
        let sb = Sandbox::new("leak", &format!("echo 'invalid: {TOKEN}' >&2; exit 1"));
        let error = sb.kubectl.apply(&target(), "n", TOKEN, 1).unwrap_err();
        assert!(!error.to_string().contains(TOKEN), "{error}");
        assert!(error.to_string().contains("<hidden>"));
    }

    #[test]
    fn a_context_cannot_be_read_as_an_option() {
        let sb = Sandbox::new("scope", "echo {}");
        let hostile = K8s {
            context: "x --token=evil".into(),
            namespace: "ns".into(),
        };
        let _ = sb.kubectl.scale(&hostile, "n", 0);
        // One argument, glued with `=`: kubectl sees a single `--context=` value.
        assert_eq!(
            sb.calls()[0],
            "--context=x --token=evil --namespace=ns scale deployment/n --replicas=0"
        );
        let args = Kubectl::scope(&hostile);
        assert_eq!(args.len(), 2);
        assert!(args[0].starts_with("--context="));
    }

    #[test]
    fn scale_and_delete_use_the_derived_names() {
        let sb = Sandbox::new("scale", "echo ok");
        sb.kubectl
            .scale(&target(), "tunnelbar-e63e6237", 0)
            .unwrap();
        sb.kubectl.delete(&target(), "tunnelbar-e63e6237").unwrap();
        assert_eq!(
            sb.calls(),
            [
                "--context=orbstack --namespace=multica scale deployment/tunnelbar-e63e6237 --replicas=0",
                "--context=orbstack --namespace=multica delete deployment/tunnelbar-e63e6237 secret/tunnelbar-e63e6237-token --ignore-not-found --wait=false",
            ]
        );
    }

    #[test]
    fn state_reads_replicas_readiness_and_pod_problems() {
        let none = r#"{"items":[]}"#;
        assert_eq!(
            parse_state(r#"{"spec":{"replicas":0}}"#, none),
            Ok(ClusterState::Stopped)
        );
        assert_eq!(
            parse_state(
                r#"{"spec":{"replicas":1},"status":{"readyReplicas":1}}"#,
                none
            ),
            Ok(ClusterState::Running)
        );
        assert_eq!(
            parse_state(r#"{"spec":{"replicas":1}}"#, none),
            Ok(ClusterState::Starting)
        );
        let creating = r#"{"items":[{"status":{"containerStatuses":[{"state":{"waiting":{"reason":"ContainerCreating"}}}]}}]}"#;
        assert_eq!(
            parse_state(r#"{"spec":{"replicas":1}}"#, creating),
            Ok(ClusterState::Starting)
        );
        let crashing = r#"{"items":[{"status":{"containerStatuses":[{"state":{"waiting":{"reason":"CrashLoopBackOff"}}}]}}]}"#;
        assert_eq!(
            parse_state(r#"{"spec":{"replicas":1}}"#, crashing),
            Ok(ClusterState::Failed("CrashLoopBackOff".into()))
        );
    }

    #[test]
    fn a_container_between_two_crashes_is_a_failure_not_a_start() {
        // Shape taken from a real pod whose token was refused.
        let crashed = r#"{"items":[{"status":{"containerStatuses":[{"state":{"terminated":{"exitCode":255,"reason":"Error"}}}]}}]}"#;
        assert_eq!(
            parse_state(r#"{"spec":{"replicas":1}}"#, crashed),
            Ok(ClusterState::Failed("crashed (exit 255)".into()))
        );
    }

    #[test]
    fn a_missing_deployment_is_not_deployed() {
        let sb = Sandbox::new(
            "absent",
            "echo 'Error from server (NotFound): deployments.apps \"x\" not found' >&2; exit 1",
        );
        assert_eq!(
            sb.kubectl.state(&target(), "x"),
            Ok(ClusterState::NotDeployed)
        );
    }

    #[test]
    fn contexts_and_namespaces_are_listed() {
        let sb = Sandbox::new(
            "lists",
            r#"case "$*" in
  *get-contexts*) printf 'orbstack\nkind-dev\n' ;;
  *namespaces*) echo '{"items":[{"metadata":{"name":"default"}},{"metadata":{"name":"multica"}}]}' ;;
esac"#,
        );
        assert_eq!(sb.kubectl.contexts().unwrap(), ["orbstack", "kind-dev"]);
        assert_eq!(
            sb.kubectl.namespaces("orbstack").unwrap(),
            ["default", "multica"]
        );
    }

    #[test]
    fn a_missing_binary_is_reported() {
        let kubectl = Kubectl::new(PathBuf::from("/nonexistent/kubectl"));
        assert_eq!(kubectl.contexts(), Err(KubeError::NotInstalled));
    }

    #[test]
    fn pod_metrics_are_read_through_the_api_server_proxy() {
        let sb = Sandbox::new(
            "metrics",
            r#"case "$*" in
  *jsonpath*) printf 'tunnelbar-e63e6237-6459879446-vdz4j' ;;
  *--raw*) echo 'cloudflared_tunnel_total_requests 7' ;;
esac"#,
        );
        let text = sb.kubectl.metrics(&target(), "tunnelbar-e63e6237").unwrap();
        assert!(text.contains("cloudflared_tunnel_total_requests 7"));
        assert_eq!(
            sb.calls()[1],
            "--context=orbstack get --raw /api/v1/namespaces/multica/pods/tunnelbar-e63e6237-6459879446-vdz4j:2000/proxy/metrics"
        );
    }

    #[test]
    fn a_pod_name_that_could_reshape_the_path_is_refused() {
        let sb = Sandbox::new("hostile-pod", "printf '../../secrets'");
        assert!(matches!(
            sb.kubectl.metrics(&target(), "x"),
            Err(KubeError::BadOutput(_))
        ));
        assert_eq!(sb.calls().len(), 1, "the raw request is never made");
    }
}
