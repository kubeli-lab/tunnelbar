//! Drives `cloudflared` to create and delete a Named Tunnel: the steps one would type by hand
//! (`tunnel login`, `create`, a config file, `route dns`, `delete`).
//!
//! Each tunnel gets its own config file in the app's directory, so the user's own
//! `~/.cloudflared/config.yml` is never read or changed. The Cloudflare API token is not
//! involved: `cloudflared` authenticates with the `cert.pem` that `tunnel login` stores.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
const STEP_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CliError {
    #[error("cloudflared not found")]
    NotInstalled,
    #[error("not logged in: run the login first")]
    NotLoggedIn,
    #[error("timed out")]
    Timeout,
    #[error("{0}")]
    Failed(String),
    #[error("could not read the new tunnel's id from cloudflared's output")]
    NoTunnelId,
    #[error("file error: {0}")]
    Io(String),
}

pub struct Cli {
    bin: PathBuf,
    /// `~/.cloudflared`: `cert.pem` and the credentials files.
    dot_dir: PathBuf,
    /// Where the per-tunnel config files are written.
    config_dir: PathBuf,
}

/// What the login certificate says about the account it was issued for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginInfo {
    pub account_id: String,
    pub zone_id: String,
    /// When `tunnel login` completed (the file's modification time), seconds since the epoch.
    pub since_unix: u64,
}

/// A Tunnel as `cloudflared tunnel list` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedTunnel {
    pub id: String,
    pub name: String,
    pub created_at: String,
    /// Live connections to Cloudflare's edge: 0 = no connector running anywhere.
    pub connections: u32,
}

/// What `cert.pem` holds, decoded.
struct RawCert {
    account_id: String,
    zone_id: String,
    api_token: String,
}

fn decode_cert(pem: &str) -> Option<RawCert> {
    use base64::Engine;
    #[derive(serde::Deserialize)]
    struct Cert {
        #[serde(rename = "accountID")]
        account_id: String,
        #[serde(rename = "zoneID")]
        zone_id: String,
        #[serde(rename = "apiToken", default)]
        api_token: String,
    }
    let body: String = pem
        .lines()
        .skip_while(|l| !l.starts_with("-----BEGIN ARGO TUNNEL TOKEN"))
        .skip(1)
        .take_while(|l| !l.starts_with("-----END"))
        .collect();
    let raw = base64::engine::general_purpose::STANDARD
        .decode(body.trim())
        .ok()?;
    let cert: Cert = serde_json::from_slice(&raw).ok()?;
    Some(RawCert {
        account_id: cert.account_id,
        zone_id: cert.zone_id,
        api_token: cert.api_token,
    })
}

/// The two ids only: the token in the certificate is dropped here, never returned.
fn parse_cert(pem: &str) -> Option<(String, String)> {
    decode_cert(pem).map(|c| (c.account_id, c.zone_id))
}

/// The login certificate's API token with the account and zone it was issued for.
/// Holds a secret: `Debug` hides it, and callers pass it on without keeping it.
pub struct CertCredentials {
    pub account_id: String,
    pub zone_id: String,
    api_token: String,
}

impl CertCredentials {
    pub fn api_token(&self) -> &str {
        &self.api_token
    }
}

impl std::fmt::Debug for CertCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CertCredentials")
            .field("account_id", &self.account_id)
            .field("zone_id", &self.zone_id)
            .field("api_token", &"<hidden>")
            .finish()
    }
}

/// `cloudflared tunnel list -o json`: `null` when the account has none.
pub fn parse_listed(json: &str) -> Result<Vec<ListedTunnel>, CliError> {
    #[derive(serde::Deserialize)]
    struct Raw {
        id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        created_at: String,
        #[serde(default)]
        connections: Option<Vec<serde_json::Value>>,
    }
    let raws: Option<Vec<Raw>> =
        serde_json::from_str(json.trim()).map_err(|e| CliError::Failed(e.to_string()))?;
    Ok(raws
        .unwrap_or_default()
        .into_iter()
        .map(|r| ListedTunnel {
            id: r.id,
            name: r.name,
            created_at: r.created_at,
            connections: r.connections.map_or(0, |c| c.len() as u32),
        })
        .collect())
}

/// The first `8-4-4-4-12` hex id in `output`.
pub fn parse_tunnel_id(output: &str) -> Option<String> {
    output
        .split(|c: char| !(c.is_ascii_hexdigit() || c == '-'))
        .find(|word| {
            let parts: Vec<&str> = word.split('-').collect();
            parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12])
        })
        .map(str::to_owned)
}

/// The last few non-empty lines: enough to tell the user what `cloudflared` complained about.
fn tail(output: &str) -> String {
    let lines: Vec<&str> = output.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(3)..].join("\n")
}

impl Cli {
    pub fn new(bin: PathBuf, dot_dir: PathBuf, config_dir: PathBuf) -> Self {
        Self {
            bin,
            dot_dir,
            config_dir,
        }
    }

    pub fn logged_in(&self) -> bool {
        self.dot_dir.join("cert.pem").is_file()
    }

    /// Who the login certificate was issued for, if there is a readable one.
    pub fn login_info(&self) -> Option<LoginInfo> {
        let path = self.dot_dir.join("cert.pem");
        let (account_id, zone_id) = parse_cert(&std::fs::read_to_string(&path).ok()?)?;
        let since_unix = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        Some(LoginInfo {
            account_id,
            zone_id,
            since_unix,
        })
    }

    /// The certificate's API token, read from the file at each call. `None` if there is no
    /// certificate, or it holds no token.
    pub fn cert_credentials(&self) -> Option<CertCredentials> {
        let pem = std::fs::read_to_string(self.dot_dir.join("cert.pem")).ok()?;
        let cert = decode_cert(&pem).filter(|c| !c.api_token.is_empty())?;
        Some(CertCredentials {
            account_id: cert.account_id,
            zone_id: cert.zone_id,
            api_token: cert.api_token,
        })
    }

    /// The account's Tunnels, read through the login certificate: no API token needed.
    pub fn list_tunnels(&self) -> Result<Vec<ListedTunnel>, CliError> {
        if !self.logged_in() {
            return Err(CliError::NotLoggedIn);
        }
        parse_listed(&self.run(&["tunnel", "list", "--output", "json"], STEP_TIMEOUT)?)
    }

    /// Removes `cert.pem`: it can manage every tunnel of the account, so it should not stay
    /// around longer than needed. Tunnels already created keep running.
    pub fn logout(&self) -> Result<(), CliError> {
        match std::fs::remove_file(self.dot_dir.join("cert.pem")) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(CliError::Io(e.to_string())),
        }
    }

    /// Opens the browser; returns once the user has authorized a domain (up to 5 minutes).
    pub fn login(&self) -> Result<(), CliError> {
        self.run(&["tunnel", "login"], LOGIN_TIMEOUT)?;
        if self.logged_in() {
            Ok(())
        } else {
            Err(CliError::NotLoggedIn)
        }
    }

    /// Creates the tunnel in the account and returns its id.
    pub fn create(&self, name: &str) -> Result<String, CliError> {
        if !self.logged_in() {
            return Err(CliError::NotLoggedIn);
        }
        let output = self.run(&["tunnel", "create", name], STEP_TIMEOUT)?;
        parse_tunnel_id(&output).ok_or(CliError::NoTunnelId)
    }

    pub fn route_dns(&self, tunnel: &str, hostname: &str) -> Result<(), CliError> {
        self.run(&["tunnel", "route", "dns", tunnel, hostname], STEP_TIMEOUT)
            .map(|_| ())
    }

    /// `-f` also drops connections Cloudflare still holds.
    pub fn delete_tunnel(&self, tunnel: &str) -> Result<(), CliError> {
        self.run(&["tunnel", "delete", "-f", tunnel], STEP_TIMEOUT)
            .map(|_| ())
    }

    pub fn credentials_file(&self, tunnel: &str) -> PathBuf {
        self.dot_dir.join(format!("{tunnel}.json"))
    }

    pub fn config_file(&self, tunnel: &str) -> PathBuf {
        self.config_dir.join(format!("{tunnel}.yml"))
    }

    /// Writes (or rewrites) the tunnel's config: `hostname` → `service`, anything else 404.
    pub fn write_config(
        &self,
        tunnel: &str,
        hostname: &str,
        service: &str,
    ) -> Result<PathBuf, CliError> {
        let io = |e: std::io::Error| CliError::Io(e.to_string());
        std::fs::create_dir_all(&self.config_dir).map_err(io)?;
        let path = self.config_file(tunnel);
        let yaml = format!(
            "tunnel: {tunnel}\ncredentials-file: {}\ningress:\n  - hostname: {hostname}\n    service: {service}\n  - service: http_status:404\n",
            self.credentials_file(tunnel).display()
        );
        std::fs::write(&path, yaml).map_err(io)?;
        Ok(path)
    }

    /// Deletes the config file and the credentials file of a deleted tunnel.
    pub fn remove_files(&self, tunnel: &str) {
        let _ = std::fs::remove_file(self.config_file(tunnel));
        let _ = std::fs::remove_file(self.credentials_file(tunnel));
    }

    fn run(&self, args: &[&str], timeout: Duration) -> Result<String, CliError> {
        if !self.bin.is_file() {
            return Err(CliError::NotInstalled);
        }
        let mut child = Command::new(&self.bin)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| CliError::Io(e.to_string()))?;
        // Drain both pipes while waiting, or a chatty process fills one and blocks.
        let drain = |pipe: Option<Box<dyn Read + Send>>| {
            std::thread::spawn(move || {
                let mut text = String::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_string(&mut text);
                }
                text
            })
        };
        let out = drain(child.stdout.take().map(|p| Box::new(p) as _));
        let err = drain(child.stderr.take().map(|p| Box::new(p) as _));
        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait().map_err(|e| CliError::Io(e.to_string()))? {
                Some(status) => break status,
                None if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(CliError::Timeout);
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        let text = format!(
            "{}\n{}",
            out.join().unwrap_or_default(),
            err.join().unwrap_or_default()
        );
        if status.success() {
            Ok(text)
        } else {
            Err(CliError::Failed(tail(&text)))
        }
    }
}

/// What `create_named` produced.
#[derive(Debug, PartialEq, Eq)]
pub struct Created {
    pub tunnel_id: String,
    pub config_path: PathBuf,
}

/// Creates the tunnel, writes its config, routes the hostname. Undoes what it did if a step fails.
pub fn create_named(
    cli: &Cli,
    name: &str,
    hostname: &str,
    service: &str,
) -> Result<Created, CliError> {
    let tunnel_id = cli.create(name)?;
    let rest = cli
        .write_config(&tunnel_id, hostname, service)
        .and_then(|config_path| cli.route_dns(&tunnel_id, hostname).map(|()| config_path));
    match rest {
        Ok(config_path) => Ok(Created {
            tunnel_id,
            config_path,
        }),
        Err(error) => {
            let _ = cli.delete_tunnel(&tunnel_id);
            cli.remove_files(&tunnel_id);
            Err(error)
        }
    }
}

/// Path helper for callers that only need to know whether a file is still there.
pub fn exists(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const ID: &str = "11111111-2222-3333-4444-555555555555";

    struct Sandbox {
        root: PathBuf,
    }

    impl Sandbox {
        fn new(tag: &str, script: &str) -> (Self, Cli) {
            let root =
                std::env::temp_dir().join(format!("tunnelbar-cli-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let (dot, cfg) = (root.join("dot"), root.join("cfg"));
            std::fs::create_dir_all(&dot).unwrap();
            let bin = root.join("cloudflared");
            // The fake logs every call to `calls`, so tests can check the exact command lines.
            std::fs::write(
                &bin,
                format!(
                    "#!/bin/sh\necho \"$@\" >> '{}/calls'\n{script}\n",
                    root.display()
                ),
            )
            .unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            (Self { root: root.clone() }, Cli::new(bin, dot, cfg))
        }

        fn calls(&self) -> Vec<String> {
            std::fs::read_to_string(self.root.join("calls"))
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect()
        }
    }

    fn login_ok(cli: &Cli) {
        std::fs::write(cli.dot_dir.join("cert.pem"), "pem").unwrap();
    }

    const FAKE: &str = r#"case "$2" in
  create) echo "Created tunnel $3 with id 11111111-2222-3333-4444-555555555555" ;;
  route) [ -n "$FAIL_ROUTE" ] && { echo "ERR record exists" >&2; exit 1; }; echo "Added CNAME $5" ;;
  delete) echo "Deleted tunnel" ;;
  login) echo "visit https://dash.cloudflare.com/argotunnel?callback=x" ;;
esac"#;

    #[test]
    fn reads_the_tunnel_id_from_the_output() {
        assert_eq!(
            parse_tunnel_id(&format!(
                "Tunnel credentials written to /x/{ID}.json.\nCreated tunnel multica with id {ID}"
            ))
            .as_deref(),
            Some(ID)
        );
        assert_eq!(parse_tunnel_id("no id here 1234-5678"), None);
    }

    #[test]
    fn reads_only_the_ids_from_the_certificate() {
        use base64::Engine;
        let json = r#"{"zoneID":"z0ne","accountID":"acc0unt","apiToken":"TOP-SECRET"}"#;
        let pem = format!(
            "-----BEGIN ARGO TUNNEL TOKEN-----\n{}\n-----END ARGO TUNNEL TOKEN-----\n",
            base64::engine::general_purpose::STANDARD.encode(json)
        );
        assert_eq!(parse_cert(&pem), Some(("acc0unt".into(), "z0ne".into())));
        assert_eq!(parse_cert("not a certificate"), None);
        let (_sb, cli) = Sandbox::new("info", FAKE);
        assert_eq!(cli.login_info(), None);
        std::fs::write(cli.dot_dir.join("cert.pem"), &pem).unwrap();
        let info = cli.login_info().unwrap();
        assert_eq!(
            (info.account_id.as_str(), info.zone_id.as_str()),
            ("acc0unt", "z0ne")
        );
        assert!(info.since_unix > 1_700_000_000);
        assert!(!format!("{info:?}").contains("TOP-SECRET"));
        let creds = cli.cert_credentials().unwrap();
        assert_eq!(creds.api_token(), "TOP-SECRET");
        assert_eq!(
            (creds.account_id.as_str(), creds.zone_id.as_str()),
            ("acc0unt", "z0ne")
        );
        assert!(!format!("{creds:?}").contains("TOP-SECRET"));
    }

    #[test]
    fn lists_tunnels_with_their_connection_count() {
        let json = r#"[{"id":"a","name":"multica","created_at":"2026-12-15T14:00:00Z","connections":[{"id":"c1"},{"id":"c2"}]},
                       {"id":"b","name":"old","created_at":"2026-01-01T00:00:00Z","connections":[]},
                       {"id":"c","name":"fresh"}]"#;
        let listed = parse_listed(json).unwrap();
        assert_eq!(
            listed.iter().map(|t| t.connections).collect::<Vec<_>>(),
            [2, 0, 0]
        );
        assert_eq!(parse_listed("null").unwrap(), []);
        assert!(parse_listed("garbage").is_err());
    }

    #[test]
    fn create_needs_the_login() {
        let (_sb, cli) = Sandbox::new("nologin", FAKE);
        assert_eq!(cli.create("multica"), Err(CliError::NotLoggedIn));
    }

    #[test]
    fn creates_a_tunnel_writes_its_config_and_routes_dns() {
        let (sb, cli) = Sandbox::new("create", FAKE);
        login_ok(&cli);
        let created = create_named(
            &cli,
            "multica",
            "multica.example.com",
            "http://localhost:13000",
        )
        .unwrap();
        assert_eq!(created.tunnel_id, ID);
        let yaml = std::fs::read_to_string(&created.config_path).unwrap();
        assert!(yaml.contains(&format!("tunnel: {ID}")));
        assert!(yaml.contains(&format!(
            "credentials-file: {}/{ID}.json",
            cli.dot_dir.display()
        )));
        assert!(
            yaml.contains("hostname: multica.example.com\n    service: http://localhost:13000")
        );
        assert!(yaml.ends_with("  - service: http_status:404\n"));
        assert_eq!(
            sb.calls(),
            [
                "tunnel create multica".to_owned(),
                format!("tunnel route dns {ID} multica.example.com")
            ]
        );
    }

    #[test]
    fn a_failed_dns_route_deletes_the_tunnel_and_its_files() {
        let script = format!("FAIL_ROUTE=1\n{FAKE}");
        let (sb, cli) = Sandbox::new("rollback", &script);
        login_ok(&cli);
        std::fs::write(cli.credentials_file(ID), "{}").unwrap();
        let error =
            create_named(&cli, "multica", "multica.example.com", "http://localhost:1").unwrap_err();
        assert_eq!(error, CliError::Failed("ERR record exists".into()));
        assert_eq!(
            sb.calls().last().unwrap(),
            &format!("tunnel delete -f {ID}")
        );
        assert!(!cli.config_file(ID).exists());
        assert!(!cli.credentials_file(ID).exists());
    }

    #[test]
    fn login_waits_for_the_certificate() {
        let (_sb, cli) = Sandbox::new(
            "login",
            &format!("{FAKE}\ntouch \"{}/dot/cert.pem\"", "$(dirname \"$0\")"),
        );
        assert!(!cli.logged_in());
        assert_eq!(cli.login(), Ok(()));
        assert!(cli.logged_in());
        cli.logout().unwrap();
        assert!(!cli.logged_in());
        cli.logout().unwrap();
    }

    #[test]
    fn a_missing_binary_is_reported() {
        let cli = Cli::new(
            "/nonexistent/cloudflared".into(),
            "/tmp".into(),
            "/tmp".into(),
        );
        assert_eq!(cli.delete_tunnel("x"), Err(CliError::NotInstalled));
    }

    #[test]
    fn a_hung_command_times_out() {
        let (_sb, cli) = Sandbox::new("hang", "sleep 30");
        let started = Instant::now();
        assert_eq!(
            cli.run(&["tunnel", "login"], Duration::from_millis(300)),
            Err(CliError::Timeout)
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
