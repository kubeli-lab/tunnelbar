//! What the cluster offers to the creation form: namespaces, Services, Pods.
//! One-off `list` calls, made only when the form needs them.

use k8s_openapi::api::core::v1::{Namespace, Pod, Service};
use kube::api::ListParams;
use kube::{Api, Client};

use crate::forward::config::Target;
use crate::forward::resolve::service_backend;

/// Port offered for a Target: number and optional name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortChoice {
    pub port: u16,
    pub name: Option<String>,
}

/// Offered Target: a forwardable Service or a running Pod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetChoice {
    pub target: Target,
    pub ports: Vec<PortChoice>,
}

pub async fn namespaces(client: Client) -> Result<Vec<String>, String> {
    let list = Api::<Namespace>::all(client)
        .list(&ListParams::default())
        .await
        .map_err(|e| e.to_string())?;
    let mut names: Vec<String> = list
        .items
        .into_iter()
        .filter_map(|n| n.metadata.name)
        .collect();
    names.sort();
    Ok(names)
}

/// Forwardable Services (neither `ExternalName` nor selector-less), then `Running` Pods.
pub async fn targets(client: Client, namespace: &str) -> Result<Vec<TargetChoice>, String> {
    let services = Api::<Service>::namespaced(client.clone(), namespace)
        .list(&ListParams::default())
        .await
        .map_err(|e| e.to_string())?;
    let pods = Api::<Pod>::namespaced(client, namespace)
        .list(&ListParams::default().fields("status.phase=Running"))
        .await
        .map_err(|e| e.to_string())?;

    Ok(choices(&services.items, &pods.items))
}

/// What the lists offer: forwardable Services by name, then the Pods by name. Pure, so an
/// adapter that is not kube-rs offers the same order.
pub(crate) fn choices(services: &[Service], pods: &[Pod]) -> Vec<TargetChoice> {
    let mut choices: Vec<TargetChoice> = services.iter().filter_map(service_choice).collect();
    choices.sort_by(|a, b| target_name(a).cmp(target_name(b)));
    let mut pod_choices: Vec<TargetChoice> = pods.iter().filter_map(pod_choice).collect();
    pod_choices.sort_by(|a, b| target_name(a).cmp(target_name(b)));
    choices.extend(pod_choices);
    choices
}

fn target_name(choice: &TargetChoice) -> &str {
    match &choice.target {
        Target::Service(n) | Target::Pod(n) => n,
    }
}

pub(crate) fn service_choice(service: &Service) -> Option<TargetChoice> {
    let name = service.metadata.name.clone()?;
    let ports: Vec<PortChoice> = service
        .spec
        .as_ref()?
        .ports
        .iter()
        .flatten()
        .filter_map(|p| {
            Some(PortChoice {
                port: u16::try_from(p.port).ok()?,
                name: p.name.clone(),
            })
        })
        .collect();
    // Same rule as on activation: a Service with no pods behind it is not offered.
    let first = ports.first()?;
    service_backend(service, first.port).ok()?;
    Some(TargetChoice {
        target: Target::Service(name),
        ports,
    })
}

pub(crate) fn pod_choice(pod: &Pod) -> Option<TargetChoice> {
    let name = pod.metadata.name.clone()?;
    let ports = pod
        .spec
        .as_ref()?
        .containers
        .iter()
        .flat_map(|c| c.ports.iter().flatten())
        .filter_map(|p| {
            Some(PortChoice {
                port: u16::try_from(p.container_port).ok()?,
                name: p.name.clone(),
            })
        })
        .collect();
    Some(TargetChoice {
        target: Target::Pod(name),
        ports,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use k8s_openapi::api::core::v1::{ServicePort, ServiceSpec};
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;

    fn service(name: &str, type_: Option<&str>, selector: bool) -> Service {
        Service {
            metadata: ObjectMeta {
                name: Some(name.into()),
                ..Default::default()
            },
            spec: Some(ServiceSpec {
                type_: type_.map(Into::into),
                selector: selector.then(|| [("app".to_string(), "x".to_string())].into()),
                ports: Some(vec![ServicePort {
                    port: 80,
                    name: Some("http".into()),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn offers_only_forwardable_services() {
        assert!(service_choice(&service("web", None, true)).is_some());
        assert!(service_choice(&service("ext", Some("ExternalName"), true)).is_none());
        assert!(service_choice(&service("manual", None, false)).is_none());
        let web = service_choice(&service("web", None, true)).unwrap();
        assert_eq!(
            web.ports,
            [PortChoice {
                port: 80,
                name: Some("http".into())
            }]
        );
    }
}
