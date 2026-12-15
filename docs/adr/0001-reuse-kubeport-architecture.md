# Reuse Kubeport's architecture: Rust core, UniFFI, SwiftUI menu bar

A menu bar tool opened many times a day must open instantly and stay small, so the UI is a SwiftUI
`MenuBarExtra` and all logic is in a Rust core exposed through UniFFI, as in Kubeport.

Differences from Kubeport:

- **No async runtime.** The core only supervises child processes and makes occasional HTTPS calls.
  One thread per `cloudflared` reads its stderr; `ureq` (blocking) calls the Cloudflare API, and Swift
  runs those calls off the main thread.
- **No polling.** A process thread calls `TunnelListener.changed` when a state or URL changes.
- **Token stays in Swift.** The API token lives in `~/.config/tunnelbar/token` (mode 0600) and is handed to the
  core per call. It was first in the Keychain, but an app signed ad hoc gets a new identity at every build, so
  macOS asked for the login password at every read.
- **`cloudflared` is a subprocess, not a library**: it is the supported way to run Quick and named
  Tunnels and keeps connection handling out of this project.
