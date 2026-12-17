//! Tunnelbar core: saved Tunnels, local `cloudflared` supervision, Cloudflare account listing.
//! `Workspace` is the interface the app uses; the other modules are what it is made of.
//! No UI and no async runtime: the SwiftUI app drives it through `tunnelbar-ffi`.

pub mod api;
pub mod cli;
pub mod config;
pub mod discover;
pub mod entries;
pub mod env;
mod exec;
pub mod forward;
mod http;
pub mod idle;
pub mod install;
pub mod k8s;
pub mod kubeport;
pub mod manage;
pub mod process;
pub mod spec;
pub mod token;
pub mod workspace;

#[cfg(test)]
mod testkit;

pub use api::{Account, ApiError, Client, Health, RemoteTunnel, Route};
pub use cli::{CertCredentials, Cli, CliError, ListedTunnel, LoginInfo};
pub use config::{Config, ConfigError, DEFAULT_IDLE_MINUTES, locate_cloudflared};
pub use discover::{Found, Source};
pub use env::Env;
pub use idle::{IdleTracker, Reading};
pub use install::{InstallError, Installer, managed_cloudflared};
pub use k8s::{ClusterState, KubeError, Kubectl, locate_kubectl};
pub use kubeport::{ImportError, ImportReport, Invalid};
pub use process::{Notify, ProcessError, State, Status, Supervisor};
pub use spec::{
    ClusterOrigin, ForwardTarget, K8s, Kind, Problem, Remote, Resource, SpecError, TunnelSpec,
};
pub use workspace::{Error as WorkspaceError, Workspace};
