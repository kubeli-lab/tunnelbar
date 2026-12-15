//! Downloads `cloudflared` from Cloudflare's GitHub release, so that nobody has to install it.
//!
//! Two digests are checked. GitHub gives one for the downloaded archive; Cloudflare's release notes
//! give one for the `cloudflared` program inside it. The archive is downloaded, unpacked, the
//! program is run once (`--version`) and only then put in place. The old binary stays untouched
//! whenever one step fails. Both digests come from the release itself: they catch a corrupt or
//! truncated download and a swapped file, not a release that was compromised at its source.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use crate::exec;

const RELEASE_API: &str = "https://api.github.com/repos/cloudflare/cloudflared/releases/latest";
/// Where the archive of a release is served from; anything else in the release data is refused.
const DOWNLOAD_PREFIX: &str = "https://github.com/cloudflare/cloudflared/releases/download/";
const MAX_ARCHIVE: u64 = 100 * 1024 * 1024;
const SHASUM: &str = "/usr/bin/shasum";
const TAR: &str = "/usr/bin/tar";

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("this Mac's processor ({0}) has no cloudflared build")]
    Platform(String),
    #[error("network: {0}")]
    Network(String),
    #[error("{0}")]
    Release(String),
    #[error(
        "the download does not match the release: its SHA-256 is {actual}, the release says {expected}"
    )]
    Checksum { expected: String, actual: String },
    #[error("the download cannot be used: {0}")]
    Unpack(String),
    #[error("cannot write in {path}: {detail}")]
    Io { path: PathBuf, detail: String },
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    /// `sha256:<hex>` of the archive, as GitHub computed it when the file was uploaded.
    #[serde(default)]
    digest: Option<String>,
}

pub struct Installer {
    api: String,
    allowed_prefix: String,
    /// `arm64` or `amd64`, as in the release file names.
    arch: String,
}

impl Installer {
    /// Cloudflare's official release, for this Mac's processor.
    pub fn official() -> Result<Self, InstallError> {
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            "x86_64" => "amd64",
            other => return Err(InstallError::Platform(other.to_owned())),
        };
        Ok(Self {
            api: RELEASE_API.to_owned(),
            allowed_prefix: DOWNLOAD_PREFIX.to_owned(),
            arch: arch.to_owned(),
        })
    }

    /// Downloads, checks and installs `cloudflared` as `<dir>/cloudflared`. Returns the version line
    /// the new binary prints. Network and disk: call off the main thread.
    pub fn install(&self, dir: &Path) -> Result<String, InstallError> {
        let io = |path: &Path| {
            let path = path.to_owned();
            move |e: std::io::Error| InstallError::Io {
                path: path.clone(),
                detail: e.to_string(),
            }
        };
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(180)))
            .build()
            .into();

        let release: Release = agent
            .get(&self.api)
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(|e| InstallError::Network(e.to_string()))?
            .body_mut()
            .read_json()
            .map_err(|e| InstallError::Release(format!("unreadable release data: {e}")))?;
        let name = format!("cloudflared-darwin-{}.tgz", self.arch);
        let asset = release
            .assets
            .iter()
            .find(|a| a.name == name)
            .ok_or_else(|| {
                InstallError::Release(format!("release {} has no {name}", release.tag_name))
            })?;
        let expected = checksum_for(&release.body, &name).ok_or_else(|| {
            InstallError::Release(format!(
                "release {} does not list a checksum for {name}",
                release.tag_name
            ))
        })?;
        if !asset.browser_download_url.starts_with(&self.allowed_prefix) {
            return Err(InstallError::Release(format!(
                "the release points to an unexpected address: {}",
                asset.browser_download_url
            )));
        }

        let archive = agent
            .get(&asset.browser_download_url)
            .call()
            .map_err(|e| InstallError::Network(e.to_string()))?
            .body_mut()
            .with_config()
            .limit(MAX_ARCHIVE)
            .read_to_vec()
            .map_err(|e| InstallError::Network(e.to_string()))?;

        fs::create_dir_all(dir).map_err(io(dir))?;
        let work = Scratch::new(dir).map_err(io(dir))?;
        let tgz = work.path.join(&name);
        fs::write(&tgz, &archive).map_err(io(&tgz))?;

        if let Some(listed) = asset
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
        {
            let actual = sha256(&tgz)?;
            if actual != listed.to_ascii_lowercase() {
                return Err(InstallError::Checksum {
                    expected: listed.to_ascii_lowercase(),
                    actual,
                });
            }
        }

        // Only the one member is asked for: nothing else in the archive is written to disk.
        exec::run(
            Path::new(TAR),
            &[
                "-xzf".into(),
                tgz.display().to_string(),
                "-C".into(),
                work.path.display().to_string(),
                "cloudflared".into(),
            ],
            None,
            Duration::from_secs(60),
        )
        .map_err(|f| InstallError::Unpack(format!("{f:?}")))?;
        let unpacked = work.path.join("cloudflared");
        // The notes' digest is the program's own, not the archive's.
        let actual = sha256(&unpacked)?;
        if actual != expected {
            return Err(InstallError::Checksum { expected, actual });
        }
        fs::set_permissions(&unpacked, fs::Permissions::from_mode(0o755)).map_err(io(&unpacked))?;

        // It has to run before it replaces anything.
        let said = exec::run(
            &unpacked,
            &["--version".into()],
            None,
            Duration::from_secs(15),
        )
        .map_err(|f| InstallError::Unpack(format!("it does not start: {f:?}")))?;
        let version = said.lines().next().unwrap_or("").trim().to_owned();
        if !version.contains("cloudflared") {
            return Err(InstallError::Unpack(format!(
                "unexpected --version output: {version}"
            )));
        }

        let target = managed_cloudflared(dir);
        fs::rename(&unpacked, &target).map_err(io(&target))?;
        Ok(version)
    }
}

/// Where the downloaded copy lives.
pub fn managed_cloudflared(dir: &Path) -> PathBuf {
    dir.join("cloudflared")
}

/// The digest the release notes give for a file: a line `<name>: <64 hex digits>`.
fn checksum_for(notes: &str, name: &str) -> Option<String> {
    notes.lines().find_map(|line| {
        let digest = line.trim().strip_prefix(name)?.strip_prefix(':')?.trim();
        (digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| digest.to_ascii_lowercase())
    })
}

fn sha256(file: &Path) -> Result<String, InstallError> {
    let out = exec::run(
        Path::new(SHASUM),
        &["-a".into(), "256".into(), file.display().to_string()],
        None,
        Duration::from_secs(60),
    )
    .map_err(|f| InstallError::Unpack(format!("cannot compute the checksum: {f:?}")))?;
    out.split_whitespace()
        .next()
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| InstallError::Unpack("empty checksum output".into()))
}

/// A work folder inside the install folder (same disk: the final move is a rename), removed
/// whatever happens.
struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new(dir: &Path) -> std::io::Result<Self> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = dir.join(format!(".download-{}-{nanos}", std::process::id()));
        fs::create_dir(&path)?;
        Ok(Self { path })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    fn scratch_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tunnelbar-install-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A `.tgz` holding a `cloudflared` that runs `script`: the archive, the SHA-256 of the archive
    /// and the SHA-256 of the program (what the release notes list).
    fn archive(dir: &Path, script: &str) -> (Vec<u8>, String, String) {
        let src = dir.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("cloudflared"), format!("#!/bin/sh\n{script}\n")).unwrap();
        let tgz = dir.join("fake.tgz");
        let status = std::process::Command::new(TAR)
            .args(["-czf"])
            .arg(&tgz)
            .arg("-C")
            .arg(&src)
            .arg("cloudflared")
            .status()
            .unwrap();
        assert!(status.success());
        let (archive_sum, program_sum) = (
            sha256(&tgz).unwrap(),
            sha256(&src.join("cloudflared")).unwrap(),
        );
        (fs::read(tgz).unwrap(), archive_sum, program_sum)
    }

    /// Serves the release data at `/api` and the archive at `/dl/…`, until the test ends. `notes`
    /// is the digest the release notes list; `listed` the one GitHub lists for the archive.
    fn serve(
        archive: Vec<u8>,
        notes: String,
        listed: Option<String>,
        download_path: &'static str,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let archive = Arc::new(archive);
        let notes = format!(
            "SHA256 Checksums:\n```\nother.pkg: {}\ncloudflared-darwin-arm64.tgz: {notes}\n```",
            "0".repeat(64)
        );
        let release = serde_json::json!({
            "tag_name": "9.9.9",
            "body": notes,
            "assets": [{
                "name": "cloudflared-darwin-arm64.tgz",
                "browser_download_url": format!("{base}{download_path}"),
                "digest": listed.map(|d| format!("sha256:{d}")),
            }],
        })
        .to_string();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let (kind, body): (&str, Vec<u8>) = if request.starts_with("GET /api") {
                    ("application/json", release.clone().into_bytes())
                } else {
                    ("application/gzip", archive.to_vec())
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            }
        });
        base
    }

    fn installer(base: &str) -> Installer {
        Installer {
            api: format!("{base}/api"),
            allowed_prefix: format!("{base}/dl/"),
            arch: "arm64".into(),
        }
    }

    #[test]
    fn the_checksum_is_read_from_the_release_notes() {
        let notes = format!(
            "x\ncloudflared-darwin-arm64.tgz.sig: {}\ncloudflared-darwin-arm64.tgz: {}\n",
            "a".repeat(64),
            "B".repeat(64)
        );
        assert_eq!(
            checksum_for(&notes, "cloudflared-darwin-arm64.tgz"),
            Some("b".repeat(64))
        );
        assert_eq!(checksum_for(&notes, "cloudflared-darwin-amd64.tgz"), None);
        assert_eq!(
            checksum_for(
                "cloudflared-darwin-arm64.tgz: short",
                "cloudflared-darwin-arm64.tgz"
            ),
            None
        );
    }

    #[test]
    fn a_good_download_is_checked_unpacked_run_and_put_in_place() {
        let dir = scratch_dir("ok");
        let (data, archive_sum, program_sum) =
            archive(&dir, "echo 'cloudflared version 9.9.9 (built test)'");
        let base = serve(
            data,
            program_sum,
            Some(archive_sum),
            "/dl/cloudflared-darwin-arm64.tgz",
        );
        let target_dir = dir.join("bin");
        let version = installer(&base).install(&target_dir).unwrap();
        assert_eq!(version, "cloudflared version 9.9.9 (built test)");
        let bin = managed_cloudflared(&target_dir);
        assert_eq!(
            fs::metadata(&bin).unwrap().permissions().mode() & 0o777,
            0o755
        );
        // Nothing but the binary is left behind.
        let left: Vec<_> = fs::read_dir(&target_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, vec![std::ffi::OsString::from("cloudflared")]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_digest_that_does_not_match_installs_nothing_and_keeps_the_old_binary() {
        // The program differs from what the notes list / the archive from what GitHub lists.
        for (tag, wrong_notes, wrong_archive) in
            [("bad-notes", true, false), ("bad-archive", false, true)]
        {
            let dir = scratch_dir(tag);
            let (data, archive_sum, program_sum) =
                archive(&dir, "echo 'cloudflared version 9.9.9'");
            let notes = if wrong_notes {
                "f".repeat(64)
            } else {
                program_sum
            };
            let listed = if wrong_archive {
                "e".repeat(64)
            } else {
                archive_sum
            };
            let base = serve(
                data,
                notes,
                Some(listed),
                "/dl/cloudflared-darwin-arm64.tgz",
            );
            let target_dir = dir.join("bin");
            fs::create_dir_all(&target_dir).unwrap();
            fs::write(managed_cloudflared(&target_dir), "old").unwrap();
            let result = installer(&base).install(&target_dir);
            assert!(
                matches!(result, Err(InstallError::Checksum { .. })),
                "{tag}: {result:?}"
            );
            assert_eq!(
                fs::read_to_string(managed_cloudflared(&target_dir)).unwrap(),
                "old",
                "{tag}"
            );
            assert_eq!(
                fs::read_dir(&target_dir).unwrap().count(),
                1,
                "{tag}: no work folder left"
            );
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_binary_that_does_not_run_does_not_replace_the_old_one() {
        let dir = scratch_dir("broken");
        let (data, archive_sum, program_sum) = archive(&dir, "exit 3");
        let base = serve(
            data,
            program_sum,
            Some(archive_sum),
            "/dl/cloudflared-darwin-arm64.tgz",
        );
        let target_dir = dir.join("bin");
        fs::create_dir_all(&target_dir).unwrap();
        fs::write(managed_cloudflared(&target_dir), "old").unwrap();
        let result = installer(&base).install(&target_dir);
        assert!(matches!(result, Err(InstallError::Unpack(_))), "{result:?}");
        assert_eq!(
            fs::read_to_string(managed_cloudflared(&target_dir)).unwrap(),
            "old"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_release_pointing_outside_the_official_place_is_refused() {
        let dir = scratch_dir("elsewhere");
        let (data, archive_sum, program_sum) = archive(&dir, "echo 'cloudflared version 9.9.9'");
        let base = serve(
            data,
            program_sum,
            Some(archive_sum),
            "/evil/cloudflared-darwin-arm64.tgz",
        );
        let result = installer(&base).install(&dir.join("bin"));
        assert!(
            matches!(result, Err(InstallError::Release(_))),
            "{result:?}"
        );
        assert!(!dir.join("bin").exists(), "nothing was created");
        let _ = fs::remove_dir_all(dir);
    }

    /// Against the real release: `cargo test -p tunnelbar-core -- --ignored real_release`.
    #[test]
    #[ignore = "downloads about 20 MB from GitHub"]
    fn real_release_installs_and_runs() {
        let dir = scratch_dir("real");
        let version = Installer::official().unwrap().install(&dir).unwrap();
        println!("installed: {version}");
        assert!(version.starts_with("cloudflared version"));
        let _ = fs::remove_dir_all(dir);
    }
}
