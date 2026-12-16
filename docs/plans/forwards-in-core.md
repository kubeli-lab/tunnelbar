# Forwards in the TunnelBar core: plan

What changes: Kubeport's port-forwards become a kind of saved entry of TunnelBar, with one core (ADR 0002).
Each PR is one change with its own evidence. A PR is verified when its unit, live and perf boxes are all
checked. Review-gated PRs change what a person sees or does and wait for the operator before merge.

Landing order and dependencies:

| PR | Title | Depends on | Review-gated |
|---|---|---|---|
| 1 | docs: record the decision and the plan | none | no |
| 2 | chore(core): import the Kubeport forward engine | none | no |
| 3 | feat(core): a Forward is a saved entry | 2 | no |
| 4 | feat(app): forwards in the panel and the window | 3 | yes |
| 5 | feat: publish a cluster Service through a Tunnel | 4 | yes |
| 6 | feat: import Kubeport forwards, docs and glossary | 4 | no |
| 7 | the Kubeport repository and cask | 6 | operator decision |

PR 1 and PR 2 start from trunk and are independent. PR 5 and PR 6 both wait for PR 4 and touch different files.

## PR 1: the decision and the plan
- [ ] Files: `docs/adr/0002-*.md`, `docs/plans/forwards-in-core.md`, `docs/_config.yml` (exclude `plans`).
- [ ] Change: this record.
- [ ] Result: the site build stays green and does not publish the plan.

## PR 2: import the engine
- [ ] Files: `core/Cargo.toml`, `Cargo.lock`, `core/src/lib.rs`, `core/src/forward/**`.
- [ ] Change: all of kubeport-core under `tunnelbar_core::forward`, tests included, nothing wired.
- [ ] Unit: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`
  with the imported tests passing.
- [ ] Live: not applicable, nothing calls the engine yet. Say so in the PR.
- [ ] Perf: the executable from `scripts/build-app.sh` keeps its size on trunk (the bridge does not use the
  engine, so the linker drops it). A larger number needs an explanation.

## PR 3: a Forward is a saved entry
- [ ] Files: `core/src/spec.rs`, `core/src/config.rs`, `core/src/workspace/**`, `core/src/forward/engine.rs`
  (new), `core/src/forward/{session,config}.rs` (removed).
- [ ] Change: `Kind::Forward` with context, namespace, target, remote and local port, saved as
  `[[tunnel]] kind = "forward"`. The engine thread owns the runtime and the Manager. `Workspace::start`
  and `stop` drive it. Connected, Reconnecting and Error map to `RunState`. Idle stop uses the shared setting.
- [ ] Unit: with the engine's in-memory connector: start, stop, the pod behind a Service changes and the
  forward follows, idle stop, two forwards on one local port, an invalid spec refused.
- [ ] Live: a test marked `#[ignore]` creates a Deployment and a Service in a throwaway namespace of the
  `orbstack` context, starts a Forward, and expects HTTP 200 on the local port. It deletes the pod and
  expects 200 again within 15 seconds. It deletes the namespace at the end.
- [ ] Perf: start to Connected under 2 seconds on the local cluster; footprint of `Workspace::open` with no
  forward within 2 MB of trunk.

## PR 4: forwards in the panel and the window (review-gated)
- [ ] Files: `ffi/src/lib.rs`, `app/Sources/Tunnelbar/**`, `app/Resources/{en,fr}.lproj/Localizable.strings`.
- [ ] Change: Forward entries in the snapshot, the discovery calls (contexts, namespaces, services and
  ports), a creation form, a switch per Forward in the panel, strings in English and French. The app's own
  `Notice` type is renamed because the Forward bridge generates one.
- [ ] Unit: `cargo test --workspace`, `scripts/check-l10n.py`, `scripts/build-app.sh` with the signature check.
- [ ] Live: drive the built app. Create a Forward to a Service of the `orbstack` cluster in the form, flip its
  switch in the menu bar panel, request the local port, flip it off. Pass: the form lists the real contexts,
  namespaces and services, the row shows Connected, the request answers 200, the row shows Stopped.
- [ ] Perf: footprint with five active Forwards no more than 10 MB above five Forwards in Kubeport 0.4.0 on
  the same cluster, measured the same way (`footprint`, after one request through each).

## PR 5: publish a cluster Service through a Tunnel (review-gated)
- [ ] Files: `core/src/spec.rs`, `core/src/workspace/lifecycle.rs`, `ffi/src/lib.rs`, the form in `app/`.
- [ ] Change: an origin that is a Service. Start order is Forward then `cloudflared`; stop order is the
  reverse; a failed Forward stops the Tunnel with a reason.
- [ ] Unit: start and stop order, a Forward that fails to connect, a stop in the middle of a start.
- [ ] Live: a Managed Tunnel on a test hostname whose origin is the test Service; the public address, behind
  Access, answers through the Forward.
- [ ] Perf: no number of its own; the footprint box of PR 4 holds.

## PR 6: import, docs and glossary
- [ ] Files: `core/src/forward/import.rs`, `GLOSSARY.md`, `README.md`, `docs/guide*.md`, `docs/*.html`.
- [ ] Change: on first launch, copy the forwards of the Kubeport configuration into the TunnelBar one. Never
  delete the Kubeport file. A glossary with the words Forward, Target, Context and Tunnel. Guides and site in
  both languages describe Forwards.
- [ ] Unit: an import of a real Kubeport file, run twice, adds nothing the second time.
- [ ] Live: first launch of the app with a copy of a Kubeport configuration in place.
- [ ] Perf: not applicable.

## PR 7: the Kubeport repository and its cask
The operator decides the product name, whether the Kubeport repository is archived with a last release that
points to TunnelBar, and what the `kubeport` cask in the tap does. Nothing here is done without that call.

## What stays unproven
Behaviour under a real rollout and under load, the Intel build, and the memory of the whole app with active
Forwards. The first two are covered by the live boxes of PR 3 and PR 4.
