---
layout: guide
title: "User guide"
description: "The TunnelBar user guide: install, create the API token, publish a tunnel and fix problems."
lang: en
home: /
guide: /guide.html
alt: /guide.fr.html
alt_label: Français
alt_lang: fr
---

# TunnelBar user guide

Something runs on `localhost:3000` and someone else needs to see it. TunnelBar gives it a public address on
your own domain, puts a sign-in in front of it, and stops the tunnel when nobody uses it any more. You do it
from the macOS menu bar, without opening a port on your router. It can also open a port on your Mac that leads to a
Service of a Kubernetes cluster, and publish nothing at all: that is a [Forward](#forwards).

> **In a hurry?** [Five minutes to a first tunnel](#five-minutes-to-a-first-tunnel) is the short path. The rest
> of the guide explains each screen, and [Troubleshooting](#troubleshooting) lists the messages you may meet.

The words in **bold** are the labels you see in the app. A [French version](guide.fr.md) is available.

## Contents

1. [Five minutes to a first tunnel](#five-minutes-to-a-first-tunnel)
2. [Concepts](#concepts)
3. [Install](#install)
4. [First start](#first-start)
5. [Create the API token](#create-the-api-token)
6. [Create and protect a tunnel](#create-and-protect-a-tunnel)
7. [Everyday use](#everyday-use)
8. [Idle timeout](#idle-timeout)
9. [Kubernetes](#kubernetes)
10. [Forwards](#forwards)
11. [Where things are stored](#where-things-are-stored)
12. [Troubleshooting](#troubleshooting)
13. [Build from source](#build-from-source)

## Five minutes to a first tunnel

You need a Cloudflare account with a domain on it, and a service that answers on this Mac.

1. Install TunnelBar: `brew install --cask kubeli-lab/tap/tunnelbar` (details in [Install](#install)).
2. Open it. The window starts on the **Settings**. If `cloudflared` is missing, click **Download cloudflared**.
3. Click **Create the token in Cloudflare…**, set the [five permissions](#create-the-api-token), paste the token
   and click **Save**. Wait for *Token valid, stored on this Mac*.
4. Press ⌘N. Keep **Domain**, then fill **Name**, **Public hostname** (`app.example.com`), **Local service**
   (`http://localhost:3000`) and **Allowed emails** (yours).
5. Click **Create tunnel**, then **Start**.
6. Open `https://app.example.com`. Cloudflare asks for your email and sends you a one-time code. Only the
   addresses you listed get in.

No account at hand? Choose **Quick** in step 4. You get a temporary `trycloudflare.com` address with nothing
else to set up. Without allowed emails, anyone who has that address can open your service.

## Concepts

TunnelBar saves three kinds of entry. You choose the kind when you create one: **Domain**, **Quick** or **Forward**.

- **Domain tunnel.** A tunnel created in your Cloudflare account, with a DNS record for the hostname you choose
  and a Cloudflare Access application in front of it. Use it for anything that stays online. TunnelBar refuses
  to start a Domain tunnel that has no Access protection, unless you make it public on purpose.
- **Quick tunnel.** A throwaway `trycloudflare.com` address. No account needed, and no Cloudflare Access. Anyone
  who has the address can open the service, unless you give allowed emails: then each visitor needs a one-time
  code sent to one of them. TunnelBar warns you, in the form and in the window, while no email is set.
- **Cloudflare Access.** Before a request reaches your service, Cloudflare asks the visitor to sign in with a
  one-time code sent to an allowed email. It needs Zero Trust enabled on the account. The free plan is enough.
- **cloudflared.** The program that carries the traffic. TunnelBar can download it for you.

Domain and Quick are tunnels. The third kind, the Forward, is not: see the glossary below.

### Glossary

These words mean the same thing everywhere in the app and in this guide.

- **Tunnel.** A public address, served by Cloudflare, that leads to something of yours. Domain and Quick tunnels
  are tunnels. The app lists Forwards next to them, and a few labels, such as **Add a tunnel**, name both.
- **Forward.** Local-only access to a Service or a Pod of a Kubernetes cluster: a port on `127.0.0.1` of this
  Mac. Nothing is published, nothing goes through Cloudflare, and no account is needed. See
  [Forwards](#forwards).
- **Target.** What a Forward or a tunnel points to. For a Forward it is the Service or the Pod. For a tunnel it
  is the local address, such as `http://localhost:3000` (the field **Local service**), or a cluster Service.
- **Context.** An entry of your kubeconfig that names a cluster and how to reach it. A Forward, or a tunnel that
  serves a cluster Service, names the context it uses. The form calls it **Cluster (kubeconfig context)**.
- **Origin.** What a tunnel serves: a local address, or a Service or Pod of a cluster. The form of a Domain or
  Quick tunnel calls it **Origin**, with the choices **Local address** and **Kubernetes Service**. A Forward has
  no origin: it has a target.

## Install

With Homebrew (Apple silicon, macOS 14 or later):

```sh
brew tap kubeli-lab/tap
brew trust kubeli-lab/tap   # Homebrew 7 and later: third-party taps must be trusted
brew install --cask kubeli-lab/tap/tunnelbar
```

You can also download `TunnelBar-X.Y.Z.zip` from the
[latest release](https://github.com/kubeli-lab/tunnelbar/releases/latest) and move `TunnelBar.app` to Applications.

TunnelBar is signed ad hoc and not notarized by Apple. If macOS refuses to open it, run this. Run it again after each update, because the new copy is quarantined
again:

```sh
xattr -dr com.apple.quarantine /Applications/TunnelBar.app
```

| To | Run |
| --- | --- |
| Update | `brew upgrade --cask tunnelbar` |
| Remove the app, its saved tunnels and Forwards, the downloaded `cloudflared` and the API token file | `brew uninstall --zap --cask tunnelbar` |

That removes `~/Library/Application Support/Tunnelbar` and `~/.config/tunnelbar`. It does not touch your Cloudflare
account, the `cloudflared` login in `~/.cloudflared`, your kubeconfig or the Kubeport file. Delete a tunnel in
TunnelBar first if you also want its DNS record and Access application gone.

You can also [build it from source](#build-from-source).

## First start

Open TunnelBar from Applications. A shaker icon appears in the menu bar and a window opens. Nothing is set up
yet, so the window shows the **Settings** directly. Later, reach them with the gear button or ⌘,.

The settings hold these things, from top to bottom:

| Section | What it does |
| --- | --- |
| **Cloudflare API token** | The one key TunnelBar needs. See [Create the API token](#create-the-api-token). |
| **Account** | Appears once a token is saved. Choose the Cloudflare account to use if the token sees several. |
| **cloudflared** | Leave the field empty to use the copy Homebrew installed, or type another path. The line below reads *Found: …* or *Not found.* |
| **Stop idle tunnels** | The delay of the [idle timeout](#idle-timeout), for tunnels and Forwards. |
| **Kubeport** | The button **Import from Kubeport…**. See [Import Forwards from Kubeport](#import-forwards-from-kubeport). |
| **Existing cloudflared login** | Only when this Mac is already logged in with `cloudflared tunnel login`. See the note below. |
| **Open at login** | Starts TunnelBar with your session. |

If `cloudflared` is not found, click **Download cloudflared**, then **Download** to confirm. TunnelBar fetches
the official release from GitHub (about 20 MB), checks it against the published checksum, runs it once with
`--version`, then keeps it in `~/Library/Application Support/Tunnelbar/bin/`. A copy installed with Homebrew is
used first if it exists. For a copy TunnelBar downloaded, the settings show **Update cloudflared**. Until
`cloudflared` is found, the same offer also shows as a banner at the top of the window.

Close the settings with **Done**, Esc or the gear button. **Remove** (the token) and **Log out** ask you to
confirm first: Cloudflare does not show a token again, and TunnelBar cannot log in again for you.

> **Already logged in with `cloudflared tunnel login`?** The settings then show a section **Existing cloudflared
> login**. TunnelBar uses that certificate only while no API token is saved. The certificate can manage every
> tunnel of the account, so once your token works, click **Log out**. Running tunnels keep running.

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

Three things in the Cloudflare form are easy to miss:

- **The categories.** Access and the connector are under *Cloudflare One / Zero Trust*, Account Settings under
  *Account & Billing*, DNS and Zone under *DNS & Zones*. Each entry has a *Read* and an *Edit* box.
- **The scope.** With *All domains*, the account permissions do not appear. If the form accepts only one rule,
  put all five under *Entire account*. That works, but the token can then edit DNS on every zone of the account.
- **The connector name.** It differs between Cloudflare's documentation and the dashboard. To create a tunnel,
  the API accepts any one of *Cloudflare One Connectors*, *Cloudflare One Connector: cloudflared* and
  *Cloudflare Tunnel* (shown as *Argo Tunnel (Legacy)*) at the Edit level. Use the narrowest one you see.

Copy the token once, because Cloudflare does not show it again. Paste it in the field **Paste the token** and
click **Save**. TunnelBar checks it and shows one of two answers:

- *Token valid, stored on this Mac*: you are done.
- *Saved, but unusable: …*, followed by the reason. Fix the permission the message names in Cloudflare. Editing
  a token keeps its value, so there is nothing to paste again.

**Remove** deletes the token from this Mac. While no token is saved, the settings repeat the list of
permissions under **Required permissions**.

### Enable Zero Trust once

Access applications only exist after Zero Trust is enabled on the account. If you see *Access is not enabled
on this Cloudflare account*, open **Zero Trust** in the Cloudflare dashboard, choose a team name and the Free
plan, then try again. Cloudflare may ask for a payment card. It does not charge for up to 50 users. The token
is not the problem in that case.

A *seat* is one distinct email that signs in through Access. You use one seat per allowed person, however many
applications they open.

## Create and protect a tunnel

Click **+** in the toolbar, or press ⌘N. The form **New tunnel** opens with **Domain** selected.

### Let TunnelBar fill the form

For a Domain or a Quick tunnel, **Found on this Mac** lists the Docker containers that publish a port, the Docker
Compose services and the Kubernetes Services of your current context. Click a line to fill the name, the
subdomain and the address. You can still change them. A line marked *already exposed* has a tunnel. The arrow
button looks again.

A click always fills a Domain tunnel. A Kubernetes line also sets **Where cloudflared runs** to **In Kubernetes**
(see [Run cloudflared in a cluster](#run-cloudflared-in-a-cluster)); looking for Kubernetes Services needs `kubectl`.
The list is not shown for a Forward.

### Fill a Domain tunnel

| Field | What to enter |
| --- | --- |
| **Name** | What you call it, for example `my-app`. |
| **Public hostname** | `app.example.com`, on a zone of your account. No `http://`, no spaces. |
| **Origin** | **Local address** (the default), or **Kubernetes Service** to serve a Service of a cluster: see [Publish a cluster Service](#publish-a-cluster-service). |
| **Where cloudflared runs** | With a **Local address**: **On this Mac**, or **In Kubernetes** (see [Run cloudflared in a cluster](#run-cloudflared-in-a-cluster)). |
| **Local service** | With a **Local address**: the address the tunnel points to, for example `http://localhost:3000`. |
| **Allowed emails** | Who may sign in, separated by commas. `*@example.com` allows a whole domain. |
| **Public: no Cloudflare Access in front** | Tick it only for a service meant to be open to everyone. |
| **Stop when idle** | Keep the default, or give this tunnel its own [idle timeout](#idle-timeout). |

The button **Create tunnel** stays grey until the form is complete. A line above it tells you what is missing.
Click it: TunnelBar creates the tunnel, the Access application and the DNS record in Cloudflare, then shows
the new tunnel.

Turn it on with **Start** in the window, or with its switch in the menu bar panel. Then check the protection
from a terminal:

```sh
curl -sI https://app.example.com/
```

The answer must be a `302` to `cloudflareaccess.com`, never a `200` with your service.

### Fill a Quick tunnel

Choose **Quick**. It needs a **Name** and the **Local service**, or an **Origin** of **Kubernetes Service**. Its
public address is read from the output of `cloudflared` when it starts. You can copy or open it from the window.

**Allowed emails** is optional here, and there is no Cloudflare Access in front of a Quick tunnel. Be clear about
what that means:

- **Without emails**, anyone who has the address can open your service, from anywhere on the Internet. The form
  says so in red while the field is empty: *No email is set, so anyone who has this address can open your
  service…*. The window says so in orange once the tunnel exists: *Open to anyone who has the address: no email is
  required.* The warning does not block the tunnel. Publish nothing private this way.
- **With emails**, each visitor first enters a one-time code sent to one of them. The window shows *Visitors need
  a one-time code sent to: …* in green.

### Change a tunnel later

Stop the tunnel, then click **Edit**. The buttons are grey while it runs. For a Domain tunnel you can change
the origin, the allowed emails, the public choice and the idle timeout. Its name, its hostname and where
`cloudflared` runs are fixed: they exist in Cloudflare. To change one of them, delete the tunnel and create
another. For a Quick tunnel you can also change the name.

### Protect the service itself

Access only guards the public door. If the service has its own sign-in, for example its own list of allowed
emails, keep both lists consistent. Otherwise you pass Access and the service then refuses you.

## Everyday use

### The menu bar icon

| The shaker is | It means |
| --- | --- |
| Dimmed | Nothing runs. |
| Solid, with a number | That many tunnels and Forwards are on, running or starting. |
| Solid, with a red dot | A tunnel or a Forward failed. A number next to it still counts the ones that run. |

### The menu bar panel

Click the shaker. The panel lists **every saved tunnel and Forward**. The ones that run or failed come first.

- The **switch** starts or stops the entry.
- The **copy button** appears while a tunnel runs and copies its address. A Forward always has one: it copies
  `127.0.0.1:<port>`.
- A click on the **name** opens that tunnel in the window.
- At the bottom: **Open the window**, the gear for the settings, and **Quit**.

Tunnels that exist only in your Cloudflare account, without a configuration here, appear in the window only.

### The window

The sidebar groups the tunnels and Forwards in three sections, with a **Filter tunnels** field on top that
searches names, hostnames, addresses and the names of Services and Pods.

| Section | Holds |
| --- | --- |
| **Running** | Saved tunnels and Forwards that run here, or tunnels that Cloudflare sees connected from somewhere else. |
| **Stopped** | The other saved tunnels and Forwards. |
| **In Cloudflare only** | Tunnels of the account that this Mac does not know. They run elsewhere, or come from another tool. You can read their health and routes, not start them. |

Each line carries icons. The shape tells the state, so you never depend on color alone.

| Icon | Meaning |
| --- | --- |
| Hollow circle | Stopped. |
| Spinner | Starting. A Forward that is reconnecting shows it too. |
| Green disc | Running. |
| Red triangle | Failed. The line below says why. A Forward in *Error* shows it. |
| Laptop | Saved on this Mac. Its color follows the process: grey stopped, yellow starting, green running, red failed. |
| Box | `cloudflared` runs as a pod in a Kubernetes cluster. |
| Cloud | Exists in your Cloudflare account. Its color is the health Cloudflare reports: green *healthy*, orange *degraded*, red *down*, grey *never connected*. |
| Timer | A Quick tunnel: it exists only while it runs. |
| Plug and **Local only** | A Forward: it answers on this Mac only and publishes nothing. Its color follows its state, like the laptop. |

The legend at the bottom of the sidebar repeats the four place icons: **On this Mac**, **In Cloudflare**,
**In a cluster** and **Temporary**. Point at an icon, or use VoiceOver, to read its meaning.

A stopped Domain tunnel shows a grey cloud: *down* only means no `cloudflared` is connected, which is normal.
The cloud turns red when a tunnel that runs is reported *down*.

Select a tunnel to see its detail:

- its state and address, with buttons to **copy the address** or **open it in the browser**;
- who gets in. For a Domain tunnel: *Protected by Cloudflare Access: …* with the emails, *Public: no Cloudflare
  Access in front*, or *No Access protection: this tunnel will not start* with a **Protect…** button. For a Quick
  tunnel: *Open to anyone who has the address: no email is required.* or *Visitors need a one-time code sent to: …*;
- for a tunnel that serves a cluster Service, *via context/namespace/Service:port*;
- when it will stop for lack of traffic;
- the health and the routes that Cloudflare publishes;
- the **Logs**, with **Copy log** to paste them in a bug report.

A Forward shows its state, the Service or Pod it reaches, its namespace and cluster, its address, *Answers on this
Mac only: nothing is published and no one else can reach it.* and the idle countdown. It has no log of its own.

**Start** and **Stop** are at the top right. **Edit** and **Delete…** are under the details, and work on a
stopped tunnel or Forward only.

### Delete a tunnel

**Delete…** on a Domain tunnel asks which one you mean:

- **Delete in Cloudflare** removes the DNS record, the Access application and the tunnel. For a tunnel in a
  cluster, it also removes the Deployment and the Secret. This cannot be undone.
- **Remove from the list only** forgets the tunnel on this Mac and leaves Cloudflare untouched. The tunnel then
  shows under **In Cloudflare only**.

A Quick tunnel has nothing in Cloudflare, so it has no **Delete…**: a button **Remove** takes
its place. It asks you to confirm, because the name, the address and the allowed emails are lost. While a Domain
tunnel starts or is deleted, its line shows *Starting…* or *Deleting…* and its buttons stay grey. A Forward asks once, with **Delete**, and changes nothing in the cluster.

### Shortcuts

| Keys | Action |
| --- | --- |
| ⌘N | Add a tunnel |
| ⌘R | Refresh from Cloudflare |
| ⌘, | Open or close the settings |
| Esc | Close the settings, or cancel the form (TunnelBar asks first if you typed something) |
| ↩ | Create or save the tunnel in the form |

### Quit

Quitting stops every tunnel and every Forward the app started on this Mac. A tunnel that serves a cluster Service
stops `cloudflared` first, then its Forward. Tunnels that run in a cluster (**In Kubernetes**) keep running. The
panel button reads **Quit and stop tunnels** when something would be stopped. Use it, or ⌘Q, rather than killing
the app: a killed app leaves its `cloudflared` running with nobody tracking it.

Closing the window does not quit. TunnelBar stays in the menu bar.

## Idle timeout

A running tunnel or Forward that nobody uses stops by itself: after 30 minutes by default. A forgotten tunnel is
an open door, so TunnelBar closes it for you.

- **For everything:** in the settings, **Stop idle tunnels** offers *Never* and 5, 15, 30, 60 or 120 minutes.
- **For one tunnel or Forward:** in its form, **Stop when idle** replaces the global delay for that entry only.

The detail of a running entry says which delay applies. An entry stopped this way leaves the message *Stopped for
lack of traffic: …* with its name. The message stays until you dismiss it. What counts as "unused" depends on the
kind:

| Kind | Stops when | Looked at |
| --- | --- | --- |
| Domain or Quick tunnel | `cloudflared` carries no request for the whole delay. A long-lived connection, such as a WebSocket, counts as traffic. | The `cloudflared` metrics, every 30 seconds. If they cannot be read, the tunnel is never stopped. |
| Tunnel that serves a cluster Service | The same rule, on the traffic of `cloudflared`. The Forward inside has no delay of its own: both stop together. | The same. |
| Domain tunnel **In Kubernetes** | The same rule, on the pod. | The pod's metrics, through `kubectl`. |
| Forward | No connection is open to its local port for the whole delay. The delay starts again each time the last connection closes, and an open connection, such as a database session, keeps the Forward on. | TunnelBar itself. The detail counts the minutes left: *Switches off in N min unless a connection opens*. |

Idle stopping only works while TunnelBar is running, including for tunnels in a cluster.

## Kubernetes

TunnelBar uses a cluster in three ways. Pick the one that matches what you want.

| You want | Use | Needs |
| --- | --- | --- |
| A public address for a Service, with `cloudflared` running as a pod in the cluster | [Run cloudflared in a cluster](#run-cloudflared-in-a-cluster) | A Domain tunnel, so a Cloudflare token, and `kubectl` |
| A public address for a Service, with `cloudflared` running on this Mac | [Publish a cluster Service](#publish-a-cluster-service) | A Domain tunnel (a token) or a Quick tunnel (nothing). No `kubectl` |
| A port on this Mac, for you only, that reaches a Service or a Pod | [Forwards](#forwards) | Nothing from Cloudflare. No `kubectl` |

Forwards and published Services read your kubeconfig themselves, so they do not need `kubectl`. They use the
`KUBECONFIG` and the `PATH` of your login shell, which TunnelBar reads once when it starts. That is where a login
plugin such as `aws` or `gke-gcloud-auth-plugin` is found, because an app opened from Finder or at login does not
inherit your shell. After you change `KUBECONFIG` in your shell profile, restart TunnelBar.

### Run cloudflared in a cluster

A Domain tunnel can run in a cluster instead of on this Mac. The pod keeps running when the Mac is off, and
nothing is exposed on the Mac.

In the form, keep **Origin** on **Local address**, set **Where cloudflared runs** to **In Kubernetes**, then
choose:

- **Cluster (kubeconfig context)**: *Current context*, or one of your contexts;
- **Namespace**: the one where the service lives;
- **Service in the cluster**: its address inside the cluster, for example `http://service:80`.

TunnelBar then creates, through `kubectl`, a `cloudflared` Deployment named `tunnelbar-<id>` and a Secret named
`tunnelbar-<id>-token` in that namespace. The run token goes through standard input into the Secret and is
never on a command line. **Stop** scales the Deployment down to zero. The **Logs** show the pod's own output.

`kubectl` must be installed and its context reachable. Without it the form says *kubectl is not installed:
TunnelBar drives the cluster through it.*

### Publish a cluster Service

A Domain or a Quick tunnel can serve a Service of a cluster, or one of its Pods, instead of a local address. In
the form, set **Origin** to **Kubernetes Service**. The address field goes away and the cluster fields of a
Forward take its place: **Cluster (kubeconfig context)**, **Namespace**, **Service or Pod** and **Port in the
cluster**. They are read from the cluster and behave as they do for a [Forward](#forwards). Set **Origin** back to
**Local address** to remove the Service from the tunnel.

When you start the tunnel, TunnelBar first opens a Forward to the Service, then starts `cloudflared` on its port.
This Forward is internal: it is not in the list, and it stops when the tunnel stops. While the tunnel starts, its
line says **Step 1 of 2** while it connects to the cluster and **Step 2 of 2** while `cloudflared` starts. The
Forward has 20 seconds to connect. If the cluster cannot be reached in time, or the Forward fails, the tunnel
stops with *Failed:* and the reason, for example *no connection to the cluster: …* or *the cluster did not answer
in time: …*. See [Troubleshooting](#troubleshooting) for the reasons. The public address, the Access protection,
the idle timeout, **Edit** and **Delete…** work as for any tunnel. A Forward that reconnects while the tunnel runs
does not stop it, and the window says so: *Connection to the cluster lost, reconnecting: …*.

`cloudflared` runs on this Mac for such a tunnel, so a Domain tunnel cannot also run **In Kubernetes**: the form
hides that choice once a Service is chosen.

A Quick tunnel takes a free port on this Mac at each start. A Domain tunnel keeps one port, because the address
that points to it is stored in Cloudflare. TunnelBar chooses it when the tunnel is saved and never asks for it
when you create the tunnel. When you edit the tunnel, the form shows it as **Port on this Mac** with a **Change**
button. If another program uses the port when the tunnel starts, the tunnel fails with *port … is already in use
on this Mac. Edit the tunnel and choose another port on this Mac.* For a Quick tunnel, the same failure reads *port
… was taken just as the tunnel started. Start it again.*

## Forwards

A Forward opens a port on this Mac that leads to a Service or a Pod of a Kubernetes cluster, for example to
reach a database from a tool on your Mac. It is not a tunnel: nothing goes through Cloudflare and nothing is
published. The port listens on `127.0.0.1`, and only programs run by your own account can connect to it: another
account on the Mac is refused. A Forward needs no API token, no Access emails, no hostname and no `kubectl`, and
it works without a Cloudflare account.

To create one, press ⌘N and choose **Forward**. The form is called **New Forward**. Then choose:

- **Cluster (kubeconfig context)**, then **Namespace**: both lists come from your kubeconfig and the cluster.
  When you have several contexts, you choose one; with a single context it is chosen for you. The namespace
  starts on `default`, or on the first one the cluster lists;
- **Service or Pod**: Services come first, then Pods. Choosing a Service fills **Port in the cluster**, and the
  list button next to it offers the other ports of that Service;
- **Port on this Mac**: optional. When it is empty, the port of the cluster is used.

**Name** starts as the name of the Service and can be changed. The form warns when another saved Forward, or
another program on this Mac, already uses the local port. If the cluster cannot be reached, the form says why
and the fields become text fields: you can still type or edit a Forward. **Try again** reads the cluster again.
**Stop when idle** works as for a tunnel: see [Idle timeout](#idle-timeout).

A Forward has a **switch** in the panel, like a tunnel, and the same **Start** and **Stop** in the window. Its
line says what it does: *Connected to* the pod, *Reconnecting:* with the reason (TunnelBar tries again by
itself), or *Error:* with the reason (fix it, then switch the Forward off and on again: an Error Forward still
counts as switched on, and the menu bar icon shows the red dot). The copy button gives `127.0.0.1:<port>`. The
window also shows the cluster, the namespace and the target.

**It reconnects by itself.** A Forward follows its target, so you do not switch it off and on when the cluster
changes under it:

- When the pod it uses is deleted, restarts or stops being Ready (a rollout, a crash, a drained node), the
  Forward moves to another Ready pod of the Service. It keeps its pod while that pod stays Ready, and otherwise
  takes the oldest Ready pod. Connections already open to the old pod end; new connections go to the new pod.
- When no pod is Ready, it shows *Reconnecting: no Ready pod* and connects again as soon as one is.
- When the cluster cannot be reached (VPN down, cluster stopped, network change), it shows *Reconnecting* with the
  reason and keeps trying. Reading the Service when it starts is retried after 1 s, then 2 s, doubling up to 30 s.
- Its local port stays reserved while it reconnects and after an error, so no other program on this Mac takes it.
- An error that waiting cannot fix is not retried: Service not found, port not exposed, ExternalName Service or
  Service without selector, access denied, authentication refused. The Forward shows *Error* with the reason:
  fix it, then switch the Forward off and on.
- A Forward does not start by itself when TunnelBar opens, and it is not remembered as switched on: after you
  quit the app, switch it on again.

A Forward stops by itself when no connection has been open for the whole idle delay: its detail counts the minutes
left. Starting a Forward switches off another one that uses the same local port. In both cases TunnelBar leaves a
message that names the Forward. Quitting the app stops every Forward.

**Edit** and **Delete…** work on a stopped Forward only. Deleting a Forward removes it from TunnelBar and changes
nothing in the cluster.

### Import Forwards from Kubeport

If you use Kubeport, which keeps Kubernetes port-forwards in a configuration file, TunnelBar can import its
Forwards instead of you creating them again.

- **Where it looks.** `~/Library/Application Support/Kubeport/config.toml`. When only the folder of an earlier
  Kubeport (`k8s_forwarder`) exists, it reads the file there.
- **Read only.** TunnelBar never changes, moves or deletes the Kubeport file. It reads each `[[forward]]` table.
- **When.** Once, the first time TunnelBar starts, and each time you click **Import from Kubeport…** in the
  **Settings**. The first start records, in `config.toml`, that it ran, even when it found no file. A Forward you
  delete later does not come back, and installing Kubeport later changes nothing until you click the button.
- **What you get.** One stopped Forward for each entry, with its context, namespace, Service or Pod, ports and
  idle delay. Nothing starts and nothing goes to Cloudflare. The first start shows a notice (*Imported 3 Forwards
  from Kubeport*). The button shows what it did, as *Forwards added: N*, *Already in TunnelBar: N* and *Not
  imported: …*, or *No Kubeport configuration found at … Nothing to import.*
- **Duplicates.** An entry with the same context, namespace, target and ports as a Forward you already have is
  skipped, so importing twice adds nothing the second time. A name already in use gets a suffix, as in
  `db (Kubeport)`. Two Forwards that share a local port are both imported. Only one of them can run at a time.
- **Entries that cannot be imported.** An entry TunnelBar cannot save, for example one with an empty context, is
  listed with the reason, and the others still come in. A file that is not valid TOML stops the import with an
  error that names the file.
- **Idle delay.** A Forward with its own `idle_timeout` keeps it, `"never"` included. One without follows the
  idle timeout of TunnelBar (30 minutes unless you changed it). A Kubeport file with no setting never stops a
  Forward, so an imported Forward can now switch off after 30 idle minutes. Set **Stop when idle** to *Never* on
  it, or in the settings, if you do not want that.
- **kubeconfig.** TunnelBar reads the kubeconfig of your login shell and does not follow a `kubeconfig` key of the
  Kubeport file. When the file has one, the notice says so: check that the contexts exist in yours.

## Where things are stored

| What | Where |
| --- | --- |
| Tunnels, Forwards and settings | `~/Library/Application Support/Tunnelbar/config.toml` (override with `TUNNELBAR_CONFIG`) |
| API token | `~/.config/tunnelbar/token`, mode 0600 in a 0700 folder |
| Downloaded `cloudflared` | `~/Library/Application Support/Tunnelbar/bin/cloudflared` |
| Kubeport configuration, read by the [import](#import-forwards-from-kubeport) and never written | `~/Library/Application Support/Kubeport/config.toml` |
| Kubeconfig, read for Forwards and published Services and never written | The `KUBECONFIG` of your login shell, else `~/.kube/config` |

The token is in a file because the macOS Keychain asked for the login password at every read of an app signed
ad hoc. The cost is that any process running as your user can read the file. Do not put `~/.config` in a
repository or a shared backup. If the token leaks, revoke it in the Cloudflare dashboard. The core receives the
token per call and never stores it, logs it or puts it in an error message.

## Troubleshooting

| You see | Cause and fix |
| --- | --- |
| *Token rejected (HTTP 403). It needs the permission …* | The permission named in the message is missing, or its scope is too narrow. Edit the token in Cloudflare and check the level (Edit) and the scope (Entire account for account permissions). The message ends with what Cloudflare answered. |
| *Saved, but unusable: …* in the settings | The token is stored but Cloudflare refuses it. The text after the colon is the reason. |
| *Several accounts: choose one in Settings.* | The token sees more than one account. Pick one under **Account** in the settings. |
| *Access is not enabled on this Cloudflare account* | [Enable Zero Trust once](#enable-zero-trust-once). |
| *Needs a Cloudflare API token (with an account chosen)* in the form | A Domain tunnel cannot be created yet. Click **Open the settings**, save a token and choose the account. |
| *Enter at least one email, or tick Public.* | The form will not create a Domain tunnel that nothing protects. Do one or the other. |
| *No Access protection: this tunnel will not start*, or *This tunnel has nothing in front of it* | Click **Protect…** and give the allowed emails, or make the tunnel public on purpose. |
| *cloudflared not found* | Open the settings and click **Download cloudflared**, or type the path of your own copy. |
| **Edit** and **Delete…** are grey | *Stop the tunnel first.* or *Switch the Forward off first.* Both work on a stopped tunnel or Forward only. |
| *Saved. Restart the tunnel to apply it.* | The change is stored. Stop the tunnel and start it again. |
| Red cloud while the tunnel runs | Cloudflare reports health a few seconds late. TunnelBar reads it again 6 and 14 seconds after a start or a stop. Press ⌘R. If it stays red, read the tunnel's **Logs**. |
| The hostname answers 404 | The tunnel only has its catch-all rule (`* → http_status:404`, which Cloudflare always adds last). The hostname rule is missing: edit the tunnel and save it. |
| *Nothing found* under **Found on this Mac** | No Docker container publishes a port and no Kubernetes Service answers. Fill the form by hand. |
| *The Kubeport configuration cannot be imported* | The file is not valid TOML, or cannot be read. The message names it and says where. Fix it, then click **Import from Kubeport…** in the settings. |
| *kubectl is not installed* | Only a Domain tunnel **In Kubernetes**, and the Kubernetes lines of **Found on this Mac**, use `kubectl`. Install it, then reopen the form. Forwards and published Services do not need it. |
| *No email is set, so anyone who has this address can open your service…* in a Quick tunnel form | A Quick tunnel has no Cloudflare Access. Add allowed emails to require a one-time code, or publish nothing private through it. The warning does not stop you from creating the tunnel. |
| *Stopped for lack of traffic: …* | The idle timeout stopped that tunnel or Forward. Start it again. Change the delay in the settings or in its form. |
| *“A” was switched off: “B” uses the same local port.* | Two Forwards listen on the same port, and only one can run. Starting B stopped A. Give one of them another **Port on this Mac**. |
| *Cannot reach the cluster: …*, *API unreachable: …*, *no connection to the cluster: …* or *the cluster did not answer in time: …* | The cluster does not answer: VPN down, cluster stopped, wrong endpoint or an expired login. A Forward shows *Reconnecting:* and tries again by itself. A tunnel gives up after 20 seconds. Check that `kubectl --context <name> get ns` works in your terminal, then start again. |
| *context … is not in the kubeconfig* | The Forward or tunnel names a context that TunnelBar does not find. It reads the kubeconfig of your login shell, once at start: check the name, and restart TunnelBar after you change `KUBECONFIG`. Edit the entry and pick an existing context. |
| *kubeconfig: …* | The kubeconfig cannot be read or its login plugin failed. The text after the colon says why. Check that the plugin (`aws`, `gke-gcloud-auth-plugin`…) is on the `PATH` of your login shell. |
| *Service … not found* | The Service does not exist in that namespace. Edit the Forward and choose it from the list again. |
| *pod … not found or not Ready*, *no Ready pod* or *looking for a Ready pod* | The Service or Pod has no pod that is Ready yet. The Forward waits and connects by itself when one is. |
| *ExternalName Service: no pods behind it* or *Service without selector: no pods behind it* | A Forward goes to a pod, and this Service has none. Choose the Pod directly, or another Service. |
| *the Service does not expose port …* or *invalid targetPort …* | **Port in the cluster** is not a port of that Service. Use the list button next to it. |
| *port … already in use* | Another program already listens on that port of this Mac. Edit the Forward and choose another **Port on this Mac**. For a tunnel that serves a cluster Service, see [Publish a cluster Service](#publish-a-cluster-service). |
| *access denied: …* or *authentication failed: …* | The cluster refused your user (HTTP 403 or 401): it may not read Services and Pods or open a port-forward in that namespace, or its login expired. Fix the rights or log in again with your usual tool, then switch the Forward off and on. TunnelBar does not retry these. |
| The Dock shows a blank icon | macOS cached an old icon after a rebuild. Run `lsregister -f` on the app and `killall Dock`. |
| macOS asks for the password at every launch | Only the old Keychain version did. This version no longer uses the Keychain. |

Still stuck? Click **Copy log** in the tunnel's detail and
[open an issue](https://github.com/kubeli-lab/tunnelbar/issues) with it.

## Build from source

```sh
scripts/build-app.sh          # dist/TunnelBar.app, ad hoc signed
cargo test --workspace        # core tests, no network
```

The ad hoc signature changes at each build, so macOS may ask again to allow network or notifications after you
rebuild.
