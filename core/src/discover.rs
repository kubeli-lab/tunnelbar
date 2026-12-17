//! Finds what is listening for the user to expose: Docker (Compose) containers that publish a
//! port on this Mac, and Kubernetes Services. Each find comes with a suggested tunnel name and
//! subdomain. Read-only: it only lists.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use crate::exec;
use crate::k8s::Kubectl;
use crate::spec::{Resource, TunnelSpec, valid_hostname};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Compose,
    Docker,
    Kubernetes,
}

/// Something that can be put behind a tunnel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub source: Source,
    /// Compose project or Kubernetes namespace; empty for a plain container.
    pub group: String,
    /// Compose service, container name or Kubernetes Service.
    pub service: String,
    /// Port on this Mac (Docker) or the Service's port (Kubernetes).
    pub port: u16,
    /// What the tunnel points at: `http://localhost:13000`, or `http://service:80` in a cluster.
    pub target: String,
    /// Kubernetes only: the kubeconfig context and the Service's namespace.
    pub context: String,
    pub namespace: String,
    /// Suggested tunnel name and hostname (empty when no domain is known).
    pub name: String,
    pub hostname: String,
    /// A saved tunnel already points here.
    pub taken: bool,
}

/// Ports that carry a database, a queue or another protocol that is not HTTP.
const NOT_HTTP: &[u16] = &[
    22, 25, 53, 110, 143, 389, 465, 587, 993, 995, 1025, 1433, 1521, 2181, 3306, 3900, 4222, 5432,
    5672, 6379, 9092, 9200, 11211, 27017,
];
/// Port names that say the same.
const NOT_HTTP_NAMES: &[&str] = &[
    "postgres",
    "mysql",
    "redis",
    "tcp-redis",
    "mongo",
    "amqp",
    "kafka",
    "dns",
    "dns-tcp",
    "s3",
    "ssh",
    "smtp",
    "grpc",
];
const SYSTEM_NAMESPACES: &[&str] = &["kube-system", "kube-public", "kube-node-lease"];

fn looks_http(port: u16, name: &str) -> bool {
    !NOT_HTTP.contains(&port) && !NOT_HTTP_NAMES.contains(&name)
}

#[derive(Deserialize)]
struct DockerRow {
    #[serde(rename = "Names", default)]
    names: String,
    #[serde(rename = "Ports", default)]
    ports: String,
    #[serde(rename = "Labels", default)]
    labels: String,
}

/// `docker ps --format '{{json .}}'`: one JSON object per line.
pub fn parse_docker(lines: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for line in lines.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(row) = serde_json::from_str::<DockerRow>(line) else {
            continue;
        };
        // Kubernetes pods also show up as containers: the Service is the thing to expose.
        if row.names.starts_with("k8s_") {
            continue;
        }
        let label = |key: &str| {
            row.labels
                .split(',')
                .find_map(|kv| kv.strip_prefix(key).and_then(|v| v.strip_prefix('=')))
                .unwrap_or("")
                .to_owned()
        };
        let (project, service) = (
            label("com.docker.compose.project"),
            label("com.docker.compose.service"),
        );
        for segment in row.ports.split(',').map(str::trim) {
            let Some((host, container)) = segment.split_once("->") else {
                continue;
            };
            if container.split_once('/').map(|(_, proto)| proto) != Some("tcp") {
                continue;
            }
            let Some((ip, port)) = host.rsplit_once(':') else {
                continue;
            };
            // `:::80` repeats `0.0.0.0:80` on IPv6; a range (`8000-8010`) fails the parse.
            if ip.contains(':') {
                continue;
            }
            let Ok(port) = port.parse::<u16>() else {
                continue;
            };
            let container_port = container
                .split_once('/')
                .and_then(|(p, _)| p.parse::<u16>().ok())
                .unwrap_or(0);
            if !looks_http(container_port, "") || !seen.insert(port) {
                continue;
            }
            let compose = !project.is_empty() && !service.is_empty();
            found.push(Found {
                source: if compose {
                    Source::Compose
                } else {
                    Source::Docker
                },
                group: project.clone(),
                service: if compose {
                    service.clone()
                } else {
                    row.names.clone()
                },
                port,
                target: format!("http://localhost:{port}"),
                context: String::new(),
                namespace: String::new(),
                name: String::new(),
                hostname: String::new(),
                taken: false,
            });
        }
    }
    found
}

#[derive(Deserialize)]
struct ServiceList {
    #[serde(default)]
    items: Vec<RawService>,
}

#[derive(Deserialize)]
struct RawService {
    metadata: Meta,
    #[serde(default)]
    spec: RawSpec,
}

#[derive(Deserialize)]
struct Meta {
    name: String,
    #[serde(default)]
    namespace: String,
}

#[derive(Deserialize, Default)]
struct RawSpec {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(rename = "clusterIP", default)]
    cluster_ip: String,
    #[serde(default)]
    ports: Vec<RawPort>,
}

#[derive(Deserialize)]
struct RawPort {
    #[serde(default)]
    name: String,
    port: u16,
    #[serde(default)]
    protocol: String,
}

/// `kubectl get services -A -o json`. Skips system namespaces, headless and ExternalName
/// Services, UDP ports and ports that obviously are not HTTP. One entry per Service: its first
/// HTTP-looking port.
pub fn parse_services(json: &str, context: &str) -> Vec<Found> {
    let Ok(list) = serde_json::from_str::<ServiceList>(json) else {
        return Vec::new();
    };
    list.items
        .into_iter()
        .filter(|s| {
            !SYSTEM_NAMESPACES.contains(&s.metadata.namespace.as_str())
                && s.spec.cluster_ip != "None"
                && s.spec.kind != "ExternalName"
                && !(s.metadata.namespace == "default" && s.metadata.name == "kubernetes")
        })
        .filter_map(|s| {
            let port = s
                .spec
                .ports
                .iter()
                .filter(|p| p.protocol.is_empty() || p.protocol == "TCP")
                .find(|p| looks_http(p.port, &p.name))?
                .port;
            Some(Found {
                source: Source::Kubernetes,
                group: s.metadata.namespace.clone(),
                // Same namespace as the cloudflared pod: the bare Service name resolves.
                target: format!("http://{}:{port}", s.metadata.name),
                service: s.metadata.name,
                port,
                context: context.to_owned(),
                namespace: s.metadata.namespace,
                name: String::new(),
                hostname: String::new(),
                taken: false,
            })
        })
        .collect()
}

/// Lowercase letters and digits joined by single dashes: fit for a tunnel name and a DNS label.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().map(|c| c.to_ascii_lowercase()) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-')
        .chars()
        .take(40)
        .collect::<String>()
        .trim_matches('-')
        .to_owned()
}

/// First free `base`, `base-2`, `base-3`…
fn unique(base: &str, taken: &HashSet<String>) -> String {
    if !taken.contains(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|c| !taken.contains(c))
        .expect("an unbounded range has a free value")
}

/// Fills `name`, `hostname` and `taken`. A project with one exposed port is named after the
/// project (`multica`), otherwise `project-service`. A Service keeps its own name unless two
/// namespaces share it. No name or subdomain repeats, nor reuses one of `existing`.
pub fn suggest(found: &mut [Found], existing: &[TunnelSpec], base_domain: &str) {
    let mut names: HashSet<String> = existing.iter().map(|s| slug(&s.name)).collect();
    let mut hosts: HashSet<String> = existing.iter().map(|s| s.hostname.clone()).collect();
    let per_group = |f: &[Found], source: Source, group: &str| {
        f.iter()
            .filter(|o| o.source == source && o.group == group)
            .count()
    };
    let per_service =
        |f: &[Found], service: &str| f.iter().filter(|o| o.service == service).count();
    let same_service = |f: &[Found], x: &Found| {
        f.iter()
            .filter(|o| o.source == x.source && o.group == x.group && o.service == x.service)
            .count()
    };
    let base: Vec<String> = found
        .iter()
        .map(|f| {
            let name = match f.source {
                Source::Compose if per_group(found, f.source, &f.group) == 1 => slug(&f.group),
                Source::Compose if slug(&f.service) == slug(&f.group) => slug(&f.group),
                Source::Compose => slug(&format!("{}-{}", f.group, f.service)),
                Source::Docker => slug(&f.service),
                Source::Kubernetes
                    if per_service(found, &f.service) > 1 && slug(&f.service) != slug(&f.group) =>
                {
                    slug(&format!("{}-{}", f.group, f.service))
                }
                Source::Kubernetes => slug(&f.service),
            };
            // One service publishing several ports: the port tells the tunnels apart.
            if same_service(found, f) > 1 {
                format!("{name}-{}", f.port)
            } else {
                name
            }
        })
        .collect();
    let domain = base_domain.trim().trim_start_matches('.').to_lowercase();
    for (f, base) in found.iter_mut().zip(base) {
        f.taken = existing.iter().any(|s| {
            let by_target = s.target.trim() == f.target
                && (f.namespace.is_empty() || s.k8s.namespace == f.namespace);
            // A tunnel that serves the Service through a Forward points at it too.
            let by_origin = s.origin.as_ref().is_some_and(|o| {
                f.source == Source::Kubernetes
                    && o.context == f.context
                    && o.namespace == f.namespace
                    && o.resource == Resource::Service(f.service.clone())
                    && o.port == f.port
            });
            by_target || by_origin
        });
        let base = if base.is_empty() {
            "tunnel".to_owned()
        } else {
            base
        };
        f.name = unique(&base, &names);
        names.insert(f.name.clone());
        if !domain.is_empty() {
            let label = unique(
                &f.name,
                &hosts
                    .iter()
                    .map(|h| h.split('.').next().unwrap_or("").to_owned())
                    .collect(),
            );
            let host = format!("{label}.{domain}");
            if valid_hostname(&host) {
                hosts.insert(host.clone());
                f.hostname = host;
            }
        }
    }
}

/// Where the `docker` binary is, if anywhere.
pub fn locate_docker() -> Option<PathBuf> {
    [
        "/usr/local/bin/docker",
        "/opt/homebrew/bin/docker",
        "/usr/bin/docker",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
}

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(6);

/// Containers publishing a TCP port on this Mac. Empty when Docker is absent or not running.
pub fn detect_docker(bin: &Path) -> Vec<Found> {
    let args = ["ps", "--format", "{{json .}}"].map(String::from);
    exec::run(bin, &args, None, LOOKUP_TIMEOUT)
        .map(|out| parse_docker(&out.stdout))
        .unwrap_or_default()
}

/// Services of the current Kubernetes context. Empty when `kubectl` is absent or the cluster
/// does not answer within a few seconds.
pub fn detect_kubernetes(kubectl: Kubectl) -> Vec<Found> {
    let kubectl = kubectl.with_timeout(LOOKUP_TIMEOUT);
    let Ok(context) = kubectl.current_context() else {
        return Vec::new();
    };
    kubectl
        .all_services(&context)
        .map(|json| parse_services(&json, &context))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{K8s, Kind};

    fn row(names: &str, ports: &str, project: &str, service: &str) -> String {
        let labels = if project.is_empty() {
            String::new()
        } else {
            format!(
                "com.docker.compose.depends_on=a:b:false,com.docker.compose.project={project},com.docker.compose.service={service}"
            )
        };
        serde_json::json!({ "Names": names, "Ports": ports, "Labels": labels }).to_string()
    }

    #[test]
    fn docker_published_ports_become_local_targets() {
        let text = [
            row(
                "multica-frontend-1",
                "127.0.0.1:13000->3000/tcp",
                "multica",
                "frontend",
            ),
            row(
                "multica-backend-1",
                "127.0.0.1:18080->8080/tcp",
                "multica",
                "backend",
            ),
            row("multica-postgres-1", "5432/tcp", "multica", "postgres"),
            row("web", "0.0.0.0:8080->80/tcp, :::8080->80/tcp", "", ""),
            row("k8s_redis_pod_1", "0.0.0.0:6379->6379/tcp", "", ""),
            row("udp", "0.0.0.0:5353->5353/udp", "", ""),
            row("range", "0.0.0.0:8000-8010->8000-8010/tcp", "", ""),
        ]
        .join("\n");
        let found = parse_docker(&text);
        let targets: Vec<&str> = found.iter().map(|f| f.target.as_str()).collect();
        assert_eq!(
            targets,
            [
                "http://localhost:13000",
                "http://localhost:18080",
                "http://localhost:8080"
            ]
        );
        assert_eq!(found[0].source, Source::Compose);
        assert_eq!(
            (found[0].group.as_str(), found[0].service.as_str()),
            ("multica", "frontend")
        );
        assert_eq!(found[2].source, Source::Docker);
        assert_eq!(found[2].service, "web");
    }

    const SERVICES: &str = r#"{"items":[
      {"metadata":{"name":"kubernetes","namespace":"default"},"spec":{"type":"ClusterIP","clusterIP":"10.0.0.1","ports":[{"name":"https","port":443,"protocol":"TCP"}]}},
      {"metadata":{"name":"kube-dns","namespace":"kube-system"},"spec":{"clusterIP":"10.0.0.2","ports":[{"name":"dns","port":53,"protocol":"UDP"}]}},
      {"metadata":{"name":"maat-db","namespace":"maat"},"spec":{"clusterIP":"None","ports":[{"name":"postgres","port":5432,"protocol":"TCP"}]}},
      {"metadata":{"name":"maat-garage","namespace":"maat"},"spec":{"clusterIP":"10.0.0.3","ports":[{"name":"s3","port":3900,"protocol":"TCP"}]}},
      {"metadata":{"name":"maat-mcp","namespace":"maat"},"spec":{"clusterIP":"10.0.0.4","ports":[{"name":"http","port":80,"protocol":"TCP"}]}},
      {"metadata":{"name":"web","namespace":"a"},"spec":{"clusterIP":"10.0.0.5","ports":[{"port":8080}]}},
      {"metadata":{"name":"web","namespace":"b"},"spec":{"clusterIP":"10.0.0.6","ports":[{"port":8080}]}},
      {"metadata":{"name":"ext","namespace":"a"},"spec":{"type":"ExternalName","clusterIP":"","ports":[{"port":80}]}}
    ]}"#;

    #[test]
    fn kubernetes_services_keep_only_what_looks_exposable() {
        let found = parse_services(SERVICES, "orbstack");
        let ids: Vec<String> = found
            .iter()
            .map(|f| format!("{}/{}:{}", f.namespace, f.service, f.port))
            .collect();
        assert_eq!(ids, ["maat/maat-mcp:80", "a/web:8080", "b/web:8080"]);
        assert_eq!(found[0].target, "http://maat-mcp:80");
        assert_eq!(found[0].context, "orbstack");
    }

    #[test]
    fn slugs_are_fit_for_a_dns_label() {
        assert_eq!(slug("Multica_Front End!"), "multica-front-end");
        assert_eq!(slug("--x--"), "x");
        assert_eq!(slug("é"), "");
    }

    fn saved(name: &str, hostname: &str, target: &str) -> TunnelSpec {
        TunnelSpec {
            id: name.into(),
            name: name.into(),
            kind: Kind::Managed,
            target: target.into(),
            hostname: hostname.into(),
            ..TunnelSpec::default()
        }
    }

    #[test]
    fn names_and_subdomains_are_suggested_and_never_repeat() {
        let mut found = parse_docker(
            &[
                row("a", "127.0.0.1:13000->3000/tcp", "multica", "frontend"),
                row("b", "127.0.0.1:18080->8080/tcp", "multica", "backend"),
                row("c", "127.0.0.1:9000->9000/tcp", "solo", "app"),
            ]
            .join("\n"),
        );
        suggest(
            &mut found,
            &[saved("solo", "solo.example.com", "http://localhost:1")],
            "example.com",
        );
        let got: Vec<(&str, &str)> = found
            .iter()
            .map(|f| (f.name.as_str(), f.hostname.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("multica-frontend", "multica-frontend.example.com"),
                ("multica-backend", "multica-backend.example.com"),
                ("solo-2", "solo-2.example.com"),
            ]
        );
    }

    #[test]
    fn several_ports_of_one_service_are_told_apart_by_port() {
        let mut found = parse_docker(
            &[
                row("a", "127.0.0.1:5173->5173/tcp", "intranet", "app"),
                row("b", "127.0.0.1:8080->80/tcp", "intranet", "app"),
                row("c", "127.0.0.1:1025->1025/tcp", "intranet", "mailpit"),
            ]
            .join("\n"),
        );
        suggest(&mut found, &[], "");
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        // 1025 is SMTP, not offered.
        assert_eq!(names, ["intranet-app-5173", "intranet-app-8080"]);
    }

    #[test]
    fn a_service_named_in_two_namespaces_gets_its_namespace_in_the_name() {
        let mut found = parse_services(SERVICES, "orbstack");
        suggest(&mut found, &[], "");
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["maat-mcp", "a-web", "b-web"]);
        assert!(found.iter().all(|f| f.hostname.is_empty()));
    }

    #[test]
    fn an_already_exposed_target_is_flagged() {
        let mut found = parse_docker(&row(
            "a",
            "127.0.0.1:13000->3000/tcp",
            "multica",
            "frontend",
        ));
        let mut existing = saved("multica", "multica.example.com", "http://localhost:13000");
        existing.k8s = K8s::default();
        suggest(&mut found, &[existing], "example.com");
        assert!(found[0].taken);
        // Its name and subdomain are not offered again.
        assert_eq!(found[0].name, "multica-2");
    }

    #[test]
    fn a_service_served_through_a_forward_is_flagged() {
        let mut found = parse_services(SERVICES, "orbstack");
        let chained = TunnelSpec {
            origin: Some(crate::spec::ClusterOrigin {
                context: "orbstack".into(),
                namespace: "a".into(),
                resource: Resource::Service("web".into()),
                port: 8080,
                local_port: 4000,
            }),
            ..saved("web", "web.example.com", "")
        };
        suggest(&mut found, &[chained], "example.com");
        let taken: Vec<_> = found
            .iter()
            .map(|f| format!("{}/{}:{}", f.namespace, f.service, f.port))
            .zip(found.iter().map(|f| f.taken))
            .collect();
        assert_eq!(
            taken,
            [
                ("maat/maat-mcp:80".to_owned(), false),
                ("a/web:8080".to_owned(), true),
                ("b/web:8080".to_owned(), false),
            ]
        );
    }
}
