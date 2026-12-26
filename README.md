<p align="center">
  <img src="docs/assets/icon.png" alt="TunnelBar icon: a cocktail shaker with a tunnel mouth" width="128" height="128">
</p>

<h1 align="center">TunnelBar</h1>

<p align="center">
  Cloudflare Tunnels and Kubernetes port-forwards, from the macOS menu bar.<br>
  Open a local port on any Kubernetes Service that survives rollouts, or publish a service of your Mac or of a
  cluster on a public hostname without opening a port.
</p>

<p align="center">
  <a href="https://github.com/kubeli-lab/tunnelbar/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/kubeli-lab/tunnelbar/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/kubeli-lab/tunnelbar/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/kubeli-lab/tunnelbar"></a>
  <a href="LICENSE"><img alt="Apache 2.0 license" src="https://img.shields.io/github/license/kubeli-lab/tunnelbar"></a>
  <img alt="macOS 14 or later" src="https://img.shields.io/badge/macOS-14%2B-informational">
</p>

<p align="center">
  <a href="https://kubeli-lab.github.io/tunnelbar/">Website</a> ·
  <a href="docs/guide.md">User guide</a> ·
  <a href="docs/guide.fr.md">Guide d'utilisation (français)</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

---

TunnelBar puts every port-forward and every tunnel you use behind one switch in the menu bar. A Forward opens a
port on your Mac that reaches a Kubernetes Service and follows its pods through rollouts, without publishing
anything. A tunnel is created in your Cloudflare account with its DNS record and Cloudflare Access in front of it,
run through `cloudflared`, and stopped when nobody uses it any more.

## Features

- **Forwards.** A port on this Mac, on `127.0.0.1` only and for your account only, that reaches a Service or a
  Pod of a Kubernetes cluster. It follows the Service: when a pod stops, new connections go to another Ready pod.
  Nothing is published, and neither a Cloudflare token nor `kubectl` is needed.
- **Import from Kubeport.** TunnelBar can import the Forwards of an existing Kubeport configuration, once at
  first launch and on demand from the settings. The Kubeport file is only read.
- **Domain tunnels.** Created in your Cloudflare account through the API, with a DNS record for the hostname
  you choose and a Cloudflare Access application in front of it. A tunnel without Access protection does not
  start unless you mark it public on purpose.
- **Quick tunnels.** A throwaway `trycloudflare.com` address, no account needed. Without allowed e-mails,
  anyone who has the address can open the service, and the app warns you; with e-mails, visitors need a
  one-time code.
- **Existing `cloudflared` login.** If this Mac is already logged in with `cloudflared tunnel login`, TunnelBar
  uses that certificate while no API token is saved. The settings show it and can log it out.
- **Menu bar panel and window.** Every saved tunnel with an on/off switch, the running ones first, and a count
  next to the icon. The window shows the health Cloudflare reports, the routes and the logs.
- **Idle timeout.** A tunnel with no traffic, or a Forward with no open connection, stops after 30 minutes by
  default; set it globally or per entry.
- **Kubernetes.** A domain tunnel can run as a `cloudflared` Deployment in a namespace, through `kubectl`.
- **Publish a cluster Service.** A Domain or Quick tunnel can serve a Service or a Pod of a Kubernetes cluster:
  TunnelBar starts a Forward to it, then `cloudflared` on this Mac, and stops them together.
- **Discovery.** The form of a Domain or Quick tunnel lists the Docker containers, Compose services and
  Kubernetes Services it finds. One click fills the name, the subdomain and the address.
- **`cloudflared` included on demand.** Downloaded from the official release and verified against its checksum
  when it is not installed.
- **English and French.**

## Install

```sh
brew tap kubeli-lab/tap
brew trust kubeli-lab/tap     # Homebrew 7 and later
brew install --cask kubeli-lab/tap/tunnelbar
```

Or download `TunnelBar-X.Y.Z.zip` from the [latest release](https://github.com/kubeli-lab/tunnelbar/releases/latest).

Requires Apple silicon and macOS 14 or later. The app is signed ad hoc and not notarized: if macOS refuses to
open it, run `xattr -dr com.apple.quarantine /Applications/TunnelBar.app`. Run it again after each update: the
cask installs a new copy, which macOS quarantines again.

## Get started

1. Open TunnelBar. A shaker icon appears in the menu bar and a window opens. If `cloudflared` is missing, click
   **Download cloudflared**.
2. The window starts on the **Settings**. Click **Create the token in Cloudflare…**, paste the API token and
   click **Save**.
3. Click **+** (⌘N), keep **Domain**, then fill **Name**, **Public hostname**, **Local service** and
   **Allowed e-mails**. Click **Create tunnel**.
4. Turn the tunnel on with **Start**, or with its switch in the menu bar panel.

The [user guide](docs/guide.md) walks through the Cloudflare setup, Access, Kubernetes and troubleshooting.

## How it works

```mermaid
flowchart LR
  app["SwiftUI app<br/><code>app/</code>"] -- UniFFI --> ffi["Bridge<br/><code>ffi/</code>"]
  ffi --> core["Rust core<br/><code>core/</code><br/>Workspace"]
  core --> cf["cloudflared<br/>(subprocess)"]
  core --> api["Cloudflare API"]
  core --> kube["kubectl"]
  core --> k8s["Kubernetes API<br/>(Forwards)"]
```

A menu bar tool opened many times a day has to open instantly and stay small, so the interface is SwiftUI and
all the logic is in a Rust core. The core is synchronous, except the Forward engine: it runs on one thread with its
own async runtime, started with the first Forward. The app asks the core `Workspace` to save, start, stop or
delete a tunnel or a Forward and shows what it answers; the bridge only translates. `cloudflared` runs as a
subprocess, the supported way to run tunnels. `kubectl` manages the `cloudflared` Deployment of a tunnel that runs in a cluster; a Forward
reaches the cluster through the Kubernetes API, with no `kubectl`.

## Security

- The Cloudflare API token is stored in `~/.config/tunnelbar/token` (mode 0600 in a 0700 folder). The core
  receives it per call and never stores it, logs it or puts it in an error message.
- Each tunnel runs with its own run token, passed through the `TUNNEL_TOKEN` environment variable or, in a
  cluster, through standard input into a Secret. Never on a command line.
- Saved tunnels are validated before they reach the `cloudflared` command line: no value starting with `-`,
  `http(s)://` targets for Quick and Domain tunnels.
- A Forward listens on `127.0.0.1` and accepts only connections from processes of your own account.
- A Quick tunnel without an allowed e-mail is open to anyone who has the address, and has no Cloudflare Access.
  The app warns you in the form and in the window. With e-mails, visitors need a one-time code.

Found a vulnerability? Please report it privately, as described in [SECURITY.md](SECURITY.md).

## Build from source

You need a Mac, the stable Rust toolchain and Xcode 16 or later.

```sh
scripts/build-app.sh          # dist/TunnelBar.app, ad hoc signed
cargo test --locked           # the core: fake cloudflared and kubectl scripts, fake HTTP servers, no network
```

The configuration is `~/Library/Application Support/Tunnelbar/config.toml`; set `TUNNELBAR_CONFIG` to use
another file. [CONTRIBUTING.md](CONTRIBUTING.md) has the development loop, the layout of the code and the checks
CI runs.

## Contributing

Issues and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first, and follow the
[Code of Conduct](CODE_OF_CONDUCT.md). Commits and pull request titles follow
[Conventional Commits](https://www.conventionalcommits.org/).

## Releases

release-please keeps a release pull request open with the next version and the changelog, built from the
Conventional Commits on `main`. Merging it tags `vX.Y.Z`, builds the app on a macOS runner, uploads
`TunnelBar-X.Y.Z.zip` to the GitHub release and, when the repository variable `HOMEBREW_TAP_ENABLED` is `true`,
updates the cask in `kubeli-lab/homebrew-tap` as the `kubeli-lab-homebrew-tap` GitHub App (variable
`HOMEBREW_TAP_CLIENT_ID`, secret `HOMEBREW_TAP_APP_KEY`). The repository setting "Allow GitHub Actions to create
and approve pull requests" must be on.

## Known gaps

- No Swift tests, and no stable signing identity (hence no notarization).
- No Docker Compose container for `cloudflared`.
- The idle timeout relies on the `cloudflared` metric names in Cloudflare's documentation; they were never
  checked against a live tunnel.

## License

[Apache License 2.0](LICENSE).

Versions up to 0.2.1 were released under the MIT License and stay available under it.
