# TunnelBar

macOS menu bar app and desktop window to run and manage Cloudflare Tunnels. Same architecture as Kubeport:
a Rust core (`core/`), a UniFFI bridge (`ffi/`) and a SwiftUI app (`app/`).

Documentation: <https://kubeli-lab.github.io/tunnelbar/>, or in the repository the [user guide](docs/guide.md)
(English) and the [guide d'utilisation](docs/guide.fr.md) (français).

## What it does

- **Domain tunnels.** Creates a tunnel in your Cloudflare account through the API, with its DNS record and a
  Cloudflare Access application in front of it. A tunnel without Access protection is not started unless you
  mark it public.
- **Quick tunnels.** A temporary `trycloudflare.com` address, optionally limited to one email.
- **Menu bar panel.** Every saved tunnel with an on/off switch, the running ones first, and a count next to the
  icon. The window lists the tunnels, their health as seen by Cloudflare, their routes and their logs.
- **Idle timeout.** A tunnel with no traffic stops after 30 minutes by default; configurable globally and per
  tunnel.
- **Kubernetes.** A domain tunnel can run as a `cloudflared` Deployment in a namespace, through `kubectl`.
- **cloudflared.** Downloaded from the official release, verified against its checksums, when it is not installed.

## Security

- The Cloudflare API token is stored in `~/.config/tunnelbar/token` (mode 0600 in a 0700 folder). The core
  receives it per call and never stores, logs or puts it in an error message. Each tunnel runs with its own run
  token, passed through the `TUNNEL_TOKEN` environment variable or, in a cluster, through standard input into a
  Secret, never on a command line.
- Saved tunnels are validated before they reach the `cloudflared` command line (no value starting with `-`,
  Quick tunnel targets must be `http(s)://`).
- A Quick tunnel without an allowed email is open to anyone who has the address.

## Build

```sh
scripts/build-app.sh          # dist/TunnelBar.app, ad hoc signed
cargo test --workspace        # core tests (fake cloudflared scripts, fake HTTP servers, no network)
```

Config: `~/Library/Application Support/Tunnelbar/config.toml` (override with `TUNNELBAR_CONFIG`).

## Not done

- Release packaging, a stable signing identity, Swift tests.
- A way to run `cloudflared` as a Docker Compose container.
- Reading the real `cloudflared` metric names from a connected tunnel was never checked against a live one;
  the idle timeout relies on the names in Cloudflare's documentation.
