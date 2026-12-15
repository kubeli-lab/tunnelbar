---
layout: guide
title: "User guide"
lang: en
home: /
guide: /guide.html
alt: /guide.fr.html
alt_label: Français
alt_lang: fr
---

# TunnelBar user guide

TunnelBar runs and manages Cloudflare Tunnels from the macOS menu bar and a desktop window. A tunnel
publishes a service of this Mac (or of a Kubernetes cluster) on a public hostname, without opening a port.
This guide covers installation, the one-time Cloudflare setup, everyday use and troubleshooting.
A [French version](guide.fr.md) is available.

## Contents

1. [Concepts](#concepts)
2. [Install](#install)
3. [First start](#first-start)
4. [Create the API token](#create-the-api-token)
5. [Create and protect a tunnel](#create-and-protect-a-tunnel)
6. [Everyday use](#everyday-use)
7. [Idle timeout](#idle-timeout)
8. [Kubernetes](#kubernetes)
9. [Where things are stored](#where-things-are-stored)
10. [Troubleshooting](#troubleshooting)
11. [Build from source](#build-from-source)

## Concepts

- **Domain tunnel.** The tunnel is created in your Cloudflare account through the API, with a DNS record for
  a hostname you choose (`app.example.com`) and an Access application in front of it. This is the kind to use
  for anything that stays online. TunnelBar refuses to start a domain tunnel that has no Access protection,
  unless you explicitly make it public.
- **Quick tunnel.** A throwaway `trycloudflare.com` address from `cloudflared tunnel --url`. No account needed.
  Anyone who has the address can use it unless you give an allowed email.
- **Cloudflare Access.** Cloudflare asks visitors to sign in with a one-time code sent to an allowed email
  before the request reaches your service. It needs Zero Trust enabled on the account (the free plan is enough).
- **cloudflared.** The program that carries the traffic. TunnelBar can download it for you.
- **The cloud icon.** In the list, the cloud shows the health that Cloudflare reports: green connected, orange
  degraded, red offline (no `cloudflared` connected), grey never connected. A stopped tunnel is red: that is
  normal.

## Install

With Homebrew (Apple silicon, macOS 14 or later):

```sh
brew tap kubeli-lab/tap
brew trust kubeli-lab/tap   # Homebrew 7 and later: third-party taps must be trusted
brew install --cask kubeli-lab/tap/tunnelbar
```

TunnelBar is signed ad hoc and not notarized by Apple. If macOS refuses to open it, run
`xattr -dr com.apple.quarantine /Applications/TunnelBar.app` once. To update, run `brew upgrade --cask tunnelbar`.
To remove it with its data, run `brew uninstall --zap --cask tunnelbar`: that also deletes the settings and the
API token file. You can also [build it from source](#build-from-source).

## First start

1. Open TunnelBar (from Applications, or `dist/TunnelBar.app` when built from source). A shaker icon appears in the
   menu bar, and a window opens.
2. If `cloudflared` is not installed, the window offers to download it. TunnelBar fetches the official release
   from GitHub, checks it against the published checksums, runs it once with `--version`, then keeps it in
   `~/Library/Application Support/Tunnelbar/bin/`. A copy installed with Homebrew is used first if it exists.
3. Open the settings (gear button, or ⌘,) and add your API token, described next.

## Create the API token

TunnelBar needs one Cloudflare API token. `cloudflared` itself needs no login: each tunnel runs with its own
run token, which TunnelBar fetches and never shows or stores.

In the settings, click **Create the token in Cloudflare…**. It opens Cloudflare's token page with a name and
some permissions filled in. The page cannot choose the scope, so check it by hand. Create the token with two
rules.

| Scope | Permission | Level |
| --- | --- | --- |
| Entire account | Access | Edit |
| Entire account | Cloudflare One Connector: cloudflared | Edit |
| Entire account | Account Settings | Read |
| Your domain only | DNS | Edit |
| Your domain only | Zone | Read |

In the Cloudflare form the permissions are grouped by category: Access and the connector are under
*Cloudflare One / Zero Trust*, Account Settings under *Account & Billing*, DNS and Zone under *DNS & Zones*.
Each entry has a *Read* and an *Edit* box. If the form accepts only one rule, put all five under *Entire
account*. That works, but the token can then edit DNS on every zone of the account.

The name of the connector permission differs between Cloudflare's documentation and the dashboard. Cloudflare's
API accepts any one of *Cloudflare One Connectors*, *Cloudflare One Connector: cloudflared* and *Cloudflare
Tunnel* (shown as *Argo Tunnel (Legacy)*) at the Edit level to create a tunnel. Use the narrowest one you see.

Copy the token once (Cloudflare does not show it again) and paste it in the settings. TunnelBar then checks it
and shows "Token valid" or the reason it is unusable. If you have several accounts, choose the one to use.

Editing the permissions of an existing token keeps its value, so there is nothing to paste again.

### Enable Zero Trust once

Access applications only exist after Zero Trust is enabled on the account. If you see "Access is not enabled
on this Cloudflare account", open **Zero Trust** in the Cloudflare dashboard, choose a team name and the Free
plan (Cloudflare may ask for a payment card without charging for up to 50 users), then try again. The token is
not the problem in that case.

A *seat* is one distinct email that signs in through Access. You use one seat per allowed person, however many
applications they open.

## Create and protect a tunnel

1. In the window, click **+** (⌘N) and choose **Domain**.
2. Give it a name, the hostname (for example `app.example.com`, on a zone of your account) and the local service
   it points to (for example `http://localhost:3000`).
3. Under access, enter the email addresses allowed to sign in. Leave the list empty only if the service must be
   public, and then tick *Public: no Cloudflare Access in front*.
4. Save. TunnelBar creates the tunnel, the DNS record and the Access application in Cloudflare.
5. Turn it on with its switch in the menu bar panel, or with Start in the window.
6. Check the protection from a terminal: `curl -sI https://app.example.com/` must answer a `302` to
   `cloudflareaccess.com`, never a `200` with your service.

TunnelBar can detect services to expose: Docker Compose services and Kubernetes services are suggested with a
name and a subdomain.

A **Quick** tunnel only needs the local address. Its public address is read from the output of `cloudflared`
and can be copied or opened.

### Protecting the service itself

Access only guards the public door. If the service has its own sign-in (for example an allowed-email list), keep
both lists consistent, otherwise you pass Access and are then refused by the service.

## Everyday use

### The menu bar panel

Click the shaker icon. The panel lists **every saved tunnel**, each with a switch to turn it on or off. The ones
that run or have failed come first. A button copies the address of a running tunnel. The panel scrolls when it
holds more than about nine tunnels. A number next to the icon shows how many tunnels run, and the icon dims when
none does. A red dot means a tunnel failed.

Tunnels that exist only in your Cloudflare account, without a configuration here, appear in the window only.

### The window

A sidebar groups the tunnels in *Running*, *Stopped* and *In Cloudflare only*, with a search field. Select one to
see its state, its address, the routes Cloudflare publishes, the health seen by Cloudflare, and the last log
lines. From there you can edit, change who may sign in, start, stop or delete it. Deleting a domain tunnel also
removes its DNS record and its Access application, and asks you to confirm.

Shortcuts: ⌘N new tunnel, ⌘R refresh from Cloudflare, ⌘, settings. The settings close with *Done* or Esc.

### Quitting

Quitting the app stops every tunnel it started on this Mac. Tunnels that run in a cluster keep running. The
panel button reads *Quit and stop tunnels* when something would be stopped. Use that, or ⌘Q, rather than killing the app: a
killed app leaves its `cloudflared` running without anyone tracking it.

## Idle timeout

A tunnel with no traffic stops by itself after a delay: 30 minutes by default. Set another delay in the
settings (0 never stops a tunnel), or per tunnel in its form, which then replaces the default for that tunnel.

TunnelBar reads the `cloudflared` metrics (requests and open connections). If they cannot be read, the tunnel
is never stopped. A tunnel stopped for lack of traffic leaves a message explaining why. Idle stopping only works
while TunnelBar is running, including for tunnels in a cluster.

## Kubernetes

A domain tunnel can run in a cluster instead of on this Mac. TunnelBar then creates, through `kubectl`, a
`cloudflared` Deployment named `tunnelbar-<id>` and a Secret named `tunnelbar-<id>-token` in the namespace you choose. The run token goes
through standard input into the Secret and is never on a command line. Stopping scales the tunnel down. `kubectl`
must be installed and its context reachable.

## Where things are stored

| What | Where |
| --- | --- |
| Tunnels and settings | `~/Library/Application Support/Tunnelbar/config.toml` (override with `TUNNELBAR_CONFIG`) |
| API token | `~/.config/tunnelbar/token`, mode 0600 in a 0700 folder |
| Downloaded `cloudflared` | `~/Library/Application Support/Tunnelbar/bin/cloudflared` |

The token is in a file because the macOS Keychain asked for the login password at every read of an app signed
ad hoc. The cost is that any process running as your user can read the file. Do not put `~/.config` in a
repository or a shared backup. If the token leaks, revoke it in the Cloudflare dashboard. The core receives the
token per call and never stores it, logs it or puts it in an error message.

## Troubleshooting

| You see | Cause and fix |
| --- | --- |
| "Token rejected (HTTP 403). It needs the permission …" | The step named in the message lacks that permission, or it is set on a scope that is too narrow. Edit the token and check the level (Edit) and the scope (Entire account for account permissions). The message ends with what Cloudflare answered. |
| "Access is not enabled on this Cloudflare account" | Enable Zero Trust once, as described above. |
| "Give at least one email to let in, or choose a public tunnel", or "This tunnel has nothing in front of it" | A domain tunnel without Access protection is not started. Add an allowed email, or make it public on purpose. |
| Red cloud while the tunnel runs | The list is refreshed 6 and 14 seconds after a start or stop. Press ⌘R. If it stays red, read the last log lines of the tunnel. |
| `multica.example.com` answers 404 | The tunnel has only its catch-all rule (`* → http_status:404`, which Cloudflare always adds last). The hostname rule is missing: edit the tunnel and save. |
| "Please wait before requesting another code" | A sign-in service limits itself to one code per minute per address. Wait 60 seconds and ask once. |
| The Dock shows a blank icon | macOS cached an old icon after a rebuild. Run `lsregister -f` on the app and `killall Dock`. |
| macOS asks for the password at every launch | Only the old Keychain version did. This version no longer uses the Keychain. |

## Build from source

```sh
scripts/build-app.sh          # dist/TunnelBar.app, ad hoc signed
cargo test --workspace        # core tests, no network
```

The ad hoc signature changes at each build, so macOS may ask again to allow network or notifications after you
rebuild. See the [architecture decision](https://github.com/kubeli-lab/tunnelbar/blob/main/docs/adr/0001-reuse-kubeport-architecture.md) for how the code is organised.
