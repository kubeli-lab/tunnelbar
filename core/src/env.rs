//! Where things are on this Mac, and the outside world the core talks to: the Cloudflare API
//! root, `kubectl`, the home directory. One value built once; tests build another that points at
//! a loopback server, a temp directory and fake scripts.

use std::path::{Path, PathBuf};

use crate::api::Client;
use crate::cli::Cli;
use crate::config::locate_cloudflared;
use crate::k8s::locate_kubectl;

pub struct Env {
    /// The saved Tunnels and settings. The downloaded `cloudflared` and the per-tunnel config
    /// files of Named Tunnels live next to it.
    pub config_path: PathBuf,
    /// Where `~/.cloudflared` (the login certificate) is looked for.
    pub home: PathBuf,
    pub client: Client,
    /// A `kubectl` to use instead of the usual install locations.
    pub kubectl_override: Option<PathBuf>,
}

impl Env {
    /// This Mac. `config_path`: `None` = `~/Library/Application Support/Tunnelbar/config.toml`.
    pub fn system(config_path: Option<PathBuf>) -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        Self {
            config_path: config_path
                .unwrap_or_else(|| home.join("Library/Application Support/Tunnelbar/config.toml")),
            home,
            client: Client::new(),
            kubectl_override: None,
        }
    }

    fn app_dir(&self) -> Option<&Path> {
        self.config_path.parent()
    }

    /// Where the `cloudflared` this app downloads lives.
    pub fn bin_dir(&self) -> PathBuf {
        self.app_dir()
            .map_or_else(|| PathBuf::from("bin"), |dir| dir.join("bin"))
    }

    /// `~/.cloudflared`: where `cloudflared` itself keeps `cert.pem` and the credentials files.
    pub fn dot_dir(&self) -> PathBuf {
        self.home.join(".cloudflared")
    }

    pub fn cert_path(&self) -> PathBuf {
        self.dot_dir().join("cert.pem")
    }

    /// The `cloudflared` to run: `configured` (the settings), else the usual places, else the
    /// downloaded copy.
    pub fn cloudflared(&self, configured: &str) -> Option<PathBuf> {
        locate_cloudflared(configured, &self.bin_dir())
    }

    pub fn kubectl(&self) -> Option<PathBuf> {
        self.kubectl_override.clone().or_else(locate_kubectl)
    }

    /// The `cloudflared` driver. Per-tunnel config files go next to this app's own config.
    pub fn cli(&self, configured: &str) -> Cli {
        let config_dir = self
            .app_dir()
            .map(|dir| dir.join("tunnels"))
            .unwrap_or_default();
        Cli::new(
            self.cloudflared(configured).unwrap_or_default(),
            self.dot_dir(),
            config_dir,
        )
    }
}
