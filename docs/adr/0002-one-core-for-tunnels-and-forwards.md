# One core for tunnels and forwards

TunnelBar publishes a service of this Mac on a public hostname through Cloudflare. Kubeport keeps
Kubernetes port-forwards switched on from the menu bar. A port-forward is a tunnel too: it opens a
local port that reaches a service in a cluster. Both apps are a Rust core behind UniFFI and a SwiftUI menu
bar (see ADR 0001), so TunnelBar takes the forwards in as one more kind of saved entry, with one core.

## Decision

- **One core, `tunnelbar-core`.** The forward engine of Kubeport moves in as the module
  `tunnelbar_core::forward`. Its source is copied, not depended on, so the two can change together.
- **A new kind of saved entry, `Forward`.** It names a kubeconfig context, a namespace, a target (a Service,
  or a Pod as a fallback), a remote port and a local port. It lives in `config.toml` next to the Tunnels and
  goes through the same `Workspace`: start, stop, status, idle stop.
- **The async runtime stays inside the forward module.** The engine uses `tokio` and `kube`, as Kubeport does.
  It runs on one thread with a current-thread runtime, behind a command channel. The rest of the core stays
  synchronous and keeps its process threads. This replaces the line "No async runtime" of ADR 0001: the core
  has one, and only the forward module sees it.
- **One idle setting.** A Forward is idle when it has no open connection, a Tunnel when `cloudflared` reports
  no traffic. Each kind keeps its own source of that fact. The setting, the per-entry override and the
  "never" value are shared.
- **A Tunnel can reach a cluster Service through a Forward.** A Managed or Quick Tunnel whose origin is a
  Service starts a Forward on a free local port, then `cloudflared` pointed at it, and stops them in the
  opposite order. The Deployment mode (`cloudflared` inside the cluster) stays until this is proven.

## Measured before deciding

A copy of TunnelBar with the Kubeport bridge linked in compiled, signed and ran (arm64, release):

- The executable grew from 6.2 MB to 15.3 MB. Kubeport alone is 12.2 MB.
- The dependency tree grew from 163 to 309 crates (`kube`, `k8s-openapi`, `tokio`, `rustls`).
- The memory footprint of the idle app did not change beyond the noise: 41 and 55 MB for TunnelBar alone,
  45 MB twice for the combination. Nothing was running, so the cost of `tokio` and `kube` under load is not
  measured. Kubeport reports 17 MB for five active forwards in its own app.
- Only one Swift name collided between the two bridges (`Notice`). Each bridge needs its own clang module in
  the module map.

## Consequences

- The app is about 9 MB larger. It stays small for a SwiftUI app, and the binary no longer needs `kubectl` for
  the forward side.
- Kubeport's configuration and session code (`config`, `session`) is replaced by `TunnelSpec` and
  `Workspace`. The engine, the discovery and the pod resolution are kept as they are.
- The Swift side merges two models and two sets of strings. The English and French files are checked by
  `scripts/check-l10n.py`.
- Existing Kubeport users need an import of their forwards on first launch. That import copies, and never
  deletes, the Kubeport configuration.

## Not decided here

The product name, and what happens to the Kubeport repository and its Homebrew cask, are the operator's
calls. The plan in `docs/plans/forwards-in-core.md` leaves them for its last step.
