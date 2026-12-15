---
layout: default
title: TunnelBar
---

<img src="assets/icon.png" alt="TunnelBar icon" width="96" height="96">

**English** · [Français](#français)

TunnelBar is a macOS menu bar app and desktop window to run and manage Cloudflare Tunnels. A tunnel publishes a
service of your Mac, or of a Kubernetes cluster, on a public hostname without opening a port. Each tunnel can sit
behind Cloudflare Access, so only the emails you allow reach it.

## What it does

- **Domain tunnels.** Creates the tunnel, its DNS record and a Cloudflare Access application through the
  Cloudflare API. A tunnel without Access protection is not started unless you mark it public.
- **Quick tunnels.** A temporary `trycloudflare.com` address.
- **Menu bar panel.** Every saved tunnel with an on/off switch, running ones first, and a count next to the icon.
- **Idle timeout.** A tunnel with no traffic stops by itself, with a delay you set globally or per tunnel.
- **Kubernetes.** A domain tunnel can run as a `cloudflared` Deployment in a namespace, through `kubectl`.
- **cloudflared included on demand.** Downloaded from the official release and checked against its checksums.

## Get started

1. Build the app: `scripts/build-app.sh` (macOS 14 or later), then open `dist/TunnelBar.app`.
2. Create one Cloudflare API token from the settings.
3. Create a domain tunnel, give it the emails allowed in, and turn it on.

Read the full [user guide](guide.html), which covers the token permissions, Zero Trust, the idle timeout,
Kubernetes and troubleshooting.

## Français

TunnelBar est une app de barre de menus et une fenêtre pour macOS qui lance et gère des tunnels Cloudflare. Un
tunnel publie un service de votre Mac, ou d'un cluster Kubernetes, sur un nom de domaine public sans ouvrir de
port. Chaque tunnel peut être placé derrière Cloudflare Access : seuls les emails autorisés y accèdent.

- **Tunnels Domaine** : création du tunnel, de son DNS et de l'application Access par l'API Cloudflare, sans
  démarrage possible sans protection Access (sauf tunnel public volontaire).
- **Tunnels Rapides** : une adresse `trycloudflare.com` temporaire.
- **Panneau de la barre de menus** : tous les tunnels enregistrés avec un interrupteur, ceux qui tournent en premier.
- **Arrêt sans trafic** : délai réglable globalement et par tunnel.
- **Kubernetes** : un déploiement `cloudflared` dans un espace de noms, par `kubectl`.

Lisez le [guide d'utilisation](guide.fr.html) : permissions du jeton, Zero Trust, arrêt sans trafic, Kubernetes et
dépannage.
