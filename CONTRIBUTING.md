# Contributing to TunnelBar

Thanks for taking the time. Bug reports, fixes, translations and ideas are all welcome. By taking part you
agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md). A vulnerability is not an issue: see the
[security policy](SECURITY.md).

## Before you start

- **A bug:** open an issue with the steps, your macOS version and the TunnelBar version. Remove tokens, account
  ids and hostnames you do not want public.
- **A feature or a larger change:** open an issue first so we agree on the shape before you write code. A small
  fix can go straight to a pull request.
- **A question about using it:** read the [user guide](docs/guide.md) ([en français](docs/guide.fr.md)).

## Set up

You need a Mac (macOS 14 or later), the stable Rust toolchain with `rustfmt` and `clippy`, and Xcode 16 or later
(Swift 6 tools). `cloudflared` and `kubectl` are not needed to build or to run the tests. Only the
[live tests](#tests), which are ignored by default, need them.

```sh
git clone https://github.com/kubeli-lab/tunnelbar.git && cd tunnelbar

cargo test --locked                             # the core and the bridge, no network
PROFILE=dev scripts/build-ffi.sh                # UniFFI bindings and the xcframework (git-ignored)
swift build --package-path app                  # the SwiftUI app
TUNNELBAR_CONFIG=/tmp/tunnelbar.toml app/.build/debug/Tunnelbar   # run it with a throwaway config
scripts/build-app.sh                            # dist/TunnelBar.app, as released
```

Run `scripts/build-ffi.sh` again whenever you change the exported interface in `ffi/`: the Swift bindings are
generated, not committed.

## How the code is organised

| Where | What it holds |
| --- | --- |
| `core/` | The logic, in Rust. `workspace::Workspace` is the interface the app uses: save, start, stop, delete, idle timeout, the Cloudflare account, the Forwards, the import. The other modules are its parts (`api`, `cli`, `k8s`, `process`, `manage`, `idle`, `spec`, `config`, `kubeport`, …). |
| `core/src/workspace/` | The parts of `Workspace`, one file each: `save`, `lifecycle`, `idle_watch`, `account`, `cluster` (`kubectl`), `forwards` (runs the Forward engine on its own thread), `chain` (a tunnel that serves a cluster Service: a hidden Forward, then `cloudflared`) and `import`. Their tests are the `*_tests.rs` files beside them. |
| `core/src/forward/` | The Forward engine, kept from Kubeport's: the config shape of a Forward, the typed states and `Reason`s, the `Manager` that keeps Forwards on and finds the pod behind a Service, the `Cluster` seam (the real Kubernetes API client, and an in-memory one for tests), the lists the form reads, the check that a connection comes from your own account, and the login shell's `PATH` and `KUBECONFIG`. It is async; the rest of the core is not. Its session persistence and the parts TunnelBar never calls are gone. |
| `core/src/kubeport.rs` | Reads a Kubeport configuration and plans which of its Forwards become saved entries. It only reads. |
| `ffi/` | The UniFFI bridge. It only translates: records for Swift, errors for the UI, a listener for process threads. No logic. |
| `app/` | The SwiftUI app. It shows what the core decides and never copies a rule: use `specFacts`, `specProblem`, `mergeEntries`, `snapshot()`. |
| `docs/` | The GitHub Pages site and the user guides (English and French). |

Two rules come from that split:

- **A rule belongs in the core.** If Swift needs to know whether a tunnel is protected, in a cluster or valid,
  the core answers and the record carries the answer.
- **The outside world comes in through `Env`** (API root, `kubectl`, home directory), so a test runs the real
  code against fakes. A Forward reaches a cluster only through the `Cluster` seam, so the engine tests run
  against an in-memory cluster.

## Tests

- Every change in `core/` comes with a test that fails without it. Look at `core/src/workspace/tests.rs`: a fake
  Cloudflare API on a loopback port, a fake `kubectl` script and a temporary directory stand in for the outside
  world (`core/src/testkit.rs`). `cargo test` never uses the network, a cluster or a real `cloudflared`.
- Two live tests run against a real cluster and are `#[ignore]`d, so `cargo test` skips them:
  `core/tests/forward_live.rs` (a Forward, and the lists the form reads) and `core/tests/chain_live.rs` (a Quick
  tunnel that serves a Service, through a real `cloudflared`). Set `TUNNELBAR_TEST_CONTEXT` to a kubeconfig
  context in which you may create a throwaway namespace, which the test deletes at the end, then run, for
  example:

  ```sh
  TUNNELBAR_TEST_CONTEXT=<context> cargo test --locked -p tunnelbar-core --test forward_live -- --ignored --nocapture
  ```

  Both need `kubectl`, and a cluster that can run the `caddy:2.10-alpine` image. `chain_live` also needs
  `cloudflared` where TunnelBar looks for it (Homebrew, or the copy the app downloaded), `curl` and network access
  to Cloudflare. Without the variable the tests return at once.
- There are no Swift tests yet. Keep the SwiftUI code thin so the logic stays testable in Rust, and say in the
  pull request how you checked the screen you changed.

## Before you push

CI runs the same commands; running them first saves a round trip.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
python3 scripts/check-l10n.py                   # every key exists in every language
PROFILE=dev scripts/build-ffi.sh && swift build --package-path app
```

## Translations

User-visible text is in `app/Resources/en.lproj/Localizable.strings` and `app/Resources/fr.lproj/Localizable.strings`.
Add every key to both files; `scripts/check-l10n.py` fails on a missing or unused key. To add a language, copy
`en.lproj` to `<code>.lproj` and translate it. The site and the guides in `docs/` exist in English and French:
keep them in step.

## Commits, branches and pull requests

- **Branch:** `type/short-slug`, for example `fix/idle-stop-retry` or `docs/open-source-files`.
- **Commit and pull request title:** [Conventional Commits](https://www.conventionalcommits.org/):
  `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`, `style` or `revert`, an optional
  scope, a `!` for a breaking change, then a short imperative summary (`fix: keep the token out of the logs`).
  A check refuses a pull request whose title does not follow it. release-please builds the version and the
  changelog from these titles.
- **Pull request:** one change per pull request, explain the why, link the issue, and list how you checked it.
  Pull requests are squash-merged, so the title becomes the commit on `main`. `CODEOWNERS` asks the maintainers
  for a review; resolve the review threads before merging.
- **Never commit** a token, a `cert.pem`, a run token or a real hostname you want to keep private.

## Releases

Maintainers only. Merging the release pull request that release-please keeps open tags `vX.Y.Z`, builds
`TunnelBar-X.Y.Z.zip` and updates the Homebrew cask. See the README.

## License

By contributing you agree that your work is released under the [PolyForm Noncommercial License 1.0.0](LICENSE), and that the maintainers may also license it for
commercial use.
