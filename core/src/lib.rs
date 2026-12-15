//! Tunnelbar core: saved Tunnels, local `cloudflared` supervision, Cloudflare account listing.
//! No UI and no async runtime: the SwiftUI app drives it through `tunnelbar-ffi`.

pub mod api;
pub mod cli;
pub mod config;
pub mod discover;
mod exec;
pub mod idle;
pub mod install;
pub mod k8s;
pub mod manage;
pub mod process;
pub mod spec;
pub mod token;

pub use api::{Account, ApiError, Client, Health, RemoteTunnel, Route};
pub use cli::{CertCredentials, Cli, CliError, ListedTunnel, LoginInfo};
pub use config::{Config, ConfigError, DEFAULT_IDLE_MINUTES, locate_cloudflared};
pub use discover::{Found, Source};
pub use idle::{IdleTracker, Reading};
pub use install::{InstallError, Installer, managed_cloudflared};
pub use k8s::{ClusterState, KubeError, Kubectl, locate_kubectl};
pub use process::{Notify, ProcessError, State, Status, Supervisor};
pub use spec::{K8s, Kind, Remote, SpecError, TunnelSpec};
