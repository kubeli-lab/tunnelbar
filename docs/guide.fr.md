---
layout: guide
title: "Guide d'utilisation"
lang: fr
home: /fr.html
guide: /guide.fr.html
alt: /guide.html
alt_label: English
alt_lang: en
---

# Guide d'utilisation de TunnelBar

TunnelBar lance et gère des tunnels Cloudflare depuis la barre de menus de macOS et une fenêtre. Un tunnel
publie un service de ce Mac (ou d'un cluster Kubernetes) sur un nom de domaine public, sans ouvrir de port.
Ce guide couvre l'installation, la configuration Cloudflare à faire une fois, l'usage courant et le dépannage.
La [version anglaise](guide.md) est disponible.

## Sommaire

1. [Notions](#notions)
2. [Installation](#installation)
3. [Premier démarrage](#premier-démarrage)
4. [Créer le jeton d'API](#créer-le-jeton-dapi)
5. [Créer et protéger un tunnel](#créer-et-protéger-un-tunnel)
6. [Usage courant](#usage-courant)
7. [Arrêt automatique sans trafic](#arrêt-automatique-sans-trafic)
8. [Kubernetes](#kubernetes)
9. [Où sont rangées les données](#où-sont-rangées-les-données)
10. [Dépannage](#dépannage)
11. [Compiler depuis les sources](#compiler-depuis-les-sources)

## Notions

- **Tunnel Domaine.** Le tunnel est créé dans votre compte Cloudflare par l'API, avec un enregistrement DNS pour
  un nom de domaine de votre choix (`app.exemple.fr`) et une application Access devant lui. C'est le type à
  utiliser pour tout ce qui reste en ligne. TunnelBar refuse de démarrer un tunnel Domaine sans protection
  Access, sauf si vous le rendez public volontairement.
- **Tunnel Rapide.** Une adresse `trycloudflare.com` jetable, créée par `cloudflared tunnel --url`. Aucun compte
  n'est nécessaire. Quiconque a l'adresse peut l'utiliser, sauf si vous donnez un email autorisé.
- **Cloudflare Access.** Cloudflare demande au visiteur de se connecter avec un code à usage unique envoyé à un
  email autorisé, avant que la requête n'atteigne votre service. Il faut que Zero Trust soit activé sur le
  compte (le plan gratuit suffit).
- **cloudflared.** Le programme qui transporte le trafic. TunnelBar peut le télécharger pour vous.
- **Le nuage.** Dans la liste, le nuage montre la santé annoncée par Cloudflare : vert connecté, orange
  dégradé, rouge hors ligne (aucun `cloudflared` connecté), gris jamais connecté. Un tunnel arrêté est rouge :
  c'est normal.

## Installation

Avec Homebrew (Apple silicon, macOS 14 ou plus récent) :

```sh
brew tap kubeli-lab/tap
brew trust kubeli-lab/tap   # Homebrew 7 et suivants : les dépôts tiers doivent être approuvés
brew install --cask kubeli-lab/tap/tunnelbar
```

TunnelBar est signé « ad hoc » et n'est pas notarisé par Apple. Si macOS refuse de l'ouvrir, lancez une fois
`xattr -dr com.apple.quarantine /Applications/TunnelBar.app`. Pour mettre à jour : `brew upgrade --cask tunnelbar`.
Pour le retirer avec ses données : `brew uninstall --zap --cask tunnelbar`, ce qui supprime aussi les réglages et
le fichier du jeton d'API. Vous pouvez aussi [le compiler depuis les sources](#compiler-depuis-les-sources).

## Premier démarrage

1. Ouvrez TunnelBar (depuis Applications, ou `dist/TunnelBar.app` si vous l'avez compilé). Une icône de shaker
   apparaît dans la barre de menus et une fenêtre s'ouvre.
2. Si `cloudflared` n'est pas installé, la fenêtre propose de le télécharger. TunnelBar récupère la version
   officielle sur GitHub, la compare aux sommes de contrôle publiées, la lance une fois avec `--version`, puis
   la garde dans `~/Library/Application Support/Tunnelbar/bin/`. Une copie installée avec Homebrew passe en
   premier si elle existe.
3. Ouvrez les réglages (bouton engrenage, ou ⌘,) et ajoutez votre jeton d'API, décrit ci-dessous.

## Créer le jeton d'API

TunnelBar a besoin d'un seul jeton d'API Cloudflare. `cloudflared` n'a besoin d'aucune connexion : chaque tunnel
tourne avec son propre jeton d'exécution, que TunnelBar récupère sans jamais l'afficher ni le conserver.

Dans les réglages, cliquez sur **Créer le jeton dans Cloudflare…**. Cela ouvre la page de création de jeton de
Cloudflare avec un nom et certaines permissions déjà remplis. La page ne peut pas choisir le périmètre : vérifiez-le
à la main. Créez le jeton avec deux règles.

| Périmètre | Permission | Niveau |
| --- | --- | --- |
| Entire account | Access | Edit |
| Entire account | Cloudflare One Connector: cloudflared | Edit |
| Entire account | Account Settings | Read |
| Votre domaine seulement | DNS | Edit |
| Votre domaine seulement | Zone | Read |

Dans le formulaire de Cloudflare, les permissions sont rangées par catégorie : Access et le connecteur sont sous
*Cloudflare One / Zero Trust*, Account Settings sous *Account & Billing*, DNS et Zone sous *DNS & Zones*. Chaque
entrée a une case *Read* et une case *Edit*. Si le formulaire n'accepte qu'une règle, mettez les cinq sous
*Entire account*. Cela fonctionne, mais le jeton peut alors modifier le DNS de toutes les zones du compte.

Le nom de la permission du connecteur diffère entre la documentation de Cloudflare et le tableau de bord. L'API
de Cloudflare accepte, pour créer un tunnel, l'une de *Cloudflare One Connectors*, *Cloudflare One Connector:
cloudflared* ou *Cloudflare Tunnel* (affichée *Argo Tunnel (Legacy)*) au niveau Edit. Prenez la plus étroite que
vous voyez.

Copiez le jeton une seule fois (Cloudflare ne le réaffiche pas) et collez-le dans les réglages. TunnelBar le
vérifie alors et affiche « Jeton valide » ou la raison pour laquelle il est inutilisable. Avec plusieurs comptes,
choisissez celui à utiliser.

Modifier les permissions d'un jeton existant garde sa valeur : il n'y a rien à recoller.

### Activer Zero Trust une fois

Les applications Access n'existent qu'après l'activation de Zero Trust sur le compte. Si vous voyez « Access
n'est pas activé sur ce compte Cloudflare », ouvrez **Zero Trust** dans le tableau de bord Cloudflare, choisissez
un nom d'équipe et le plan Free (Cloudflare peut demander une carte bancaire, sans facturation jusqu'à 50
utilisateurs), puis réessayez. Le jeton n'est pas en cause dans ce cas.

Un *siège* est un email distinct qui se connecte par Access. Vous utilisez un siège par personne autorisée,
quel que soit le nombre d'applications qu'elle ouvre.

## Créer et protéger un tunnel

1. Dans la fenêtre, cliquez sur **+** (⌘N) et choisissez **Domaine**.
2. Donnez un nom, le nom de domaine (par exemple `app.exemple.fr`, sur une zone de votre compte) et le service
   local visé (par exemple `http://localhost:3000`).
3. Dans l'accès, saisissez les emails autorisés à se connecter. Ne laissez la liste vide que si le service doit
   être public, et cochez alors *Public : pas de Cloudflare Access devant*.
4. Enregistrez. TunnelBar crée le tunnel, l'enregistrement DNS et l'application Access dans Cloudflare.
5. Activez-le avec son interrupteur dans le panneau de la barre de menus, ou avec Démarrer dans la fenêtre.
6. Vérifiez la protection depuis un terminal : `curl -sI https://app.exemple.fr/` doit répondre un `302` vers
   `cloudflareaccess.com`, jamais un `200` avec votre service.

TunnelBar peut détecter les services à exposer : les services Docker Compose et Kubernetes sont proposés avec un
nom et un sous-domaine.

Un tunnel **Rapide** n'a besoin que de l'adresse locale. Son adresse publique est lue dans la sortie de
`cloudflared` et peut être copiée ou ouverte.

### Protéger le service lui-même

Access ne garde que la porte publique. Si le service a sa propre connexion (par exemple une liste d'emails
autorisés), gardez les deux listes cohérentes, sinon vous passez Access et le service vous refuse ensuite.

## Usage courant

### Le panneau de la barre de menus

Cliquez sur l'icône du shaker. Le panneau liste **tous les tunnels enregistrés**, chacun avec un interrupteur
pour l'activer ou le désactiver. Ceux qui tournent ou ont échoué viennent en premier. Un bouton copie l'adresse
d'un tunnel en marche. Le panneau défile au-delà d'environ neuf tunnels. Un nombre à côté de l'icône indique
combien de tunnels tournent, et l'icône s'estompe quand aucun ne tourne. Un point rouge signale un tunnel en échec.

Les tunnels qui n'existent que dans votre compte Cloudflare, sans configuration ici, n'apparaissent que dans la
fenêtre.

### La fenêtre

Une barre latérale range les tunnels en *Actifs*, *Arrêtés* et *Chez Cloudflare seulement*, avec un champ de
recherche. Sélectionnez-en un pour voir son état, son adresse, les routes publiées par Cloudflare, la santé vue
par Cloudflare et les dernières lignes du journal. Vous pouvez de là le modifier, changer qui peut se connecter,
le démarrer, l'arrêter ou le supprimer. Supprimer un tunnel Domaine retire aussi son enregistrement DNS et son
application Access, et demande une confirmation.

Raccourcis : ⌘N nouveau tunnel, ⌘R actualiser depuis Cloudflare, ⌘, réglages. Les réglages se ferment avec
*Terminé* ou Échap.

### Quitter

Quitter l'app arrête tous les tunnels qu'elle a démarrés sur ce Mac. Les tunnels qui tournent dans un cluster
continuent. Le bouton du panneau affiche *Quitter et arrêter les tunnels* quand quelque chose serait arrêté.
Utilisez-le, ou ⌘Q, plutôt que de tuer l'app : une app tuée laisse son `cloudflared` tourner sans que personne
le suive.

## Arrêt automatique sans trafic

Un tunnel sans trafic s'arrête seul après un délai : 30 minutes par défaut. Réglez un autre délai dans les
réglages (0 n'arrête jamais un tunnel), ou par tunnel dans son formulaire, qui remplace alors le défaut pour ce
tunnel.

TunnelBar lit les métriques de `cloudflared` (requêtes et connexions ouvertes). Si elles sont illisibles, le
tunnel n'est jamais arrêté. Un tunnel arrêté faute de trafic laisse un message qui explique pourquoi. L'arrêt
automatique ne fonctionne que tant que TunnelBar tourne, y compris pour les tunnels d'un cluster.

## Kubernetes

Un tunnel Domaine peut tourner dans un cluster plutôt que sur ce Mac. TunnelBar crée alors, par `kubectl`, un
Deployment `cloudflared` nommé `tunnelbar-<id>` et un Secret nommé `tunnelbar-<id>-token` dans l'espace de noms
choisi. Le jeton d'exécution passe par l'entrée standard dans le Secret et n'apparaît jamais sur une ligne de
commande. Arrêter le tunnel réduit le Deployment à zéro réplique. `kubectl` doit être installé et son contexte
joignable.

## Où sont rangées les données

| Quoi | Où |
| --- | --- |
| Tunnels et réglages | `~/Library/Application Support/Tunnelbar/config.toml` (modifiable avec `TUNNELBAR_CONFIG`) |
| Jeton d'API | `~/.config/tunnelbar/token`, mode 0600 dans un dossier 0700 |
| `cloudflared` téléchargé | `~/Library/Application Support/Tunnelbar/bin/cloudflared` |

Le jeton est dans un fichier parce que le Trousseau macOS demandait le mot de passe de session à chaque lecture
d'une app signée « ad hoc ». Le prix à payer : tout processus lancé sous votre compte peut lire ce fichier. Ne
mettez pas `~/.config` dans un dépôt ni dans une sauvegarde partagée. Si le jeton fuit, révoquez-le dans le
tableau de bord Cloudflare. Le cœur de l'app reçoit le jeton à chaque appel et ne le conserve, ne le journalise
et ne le met dans aucun message d'erreur.

## Dépannage

| Vous voyez | Cause et solution |
| --- | --- |
| « Jeton refusé (HTTP 403). Il lui faut la permission … » | L'étape nommée dans le message n'a pas cette permission, ou elle est sur un périmètre trop étroit. Modifiez le jeton et vérifiez le niveau (Edit) et le périmètre (Entire account pour les permissions de compte). Le message se termine par la réponse de Cloudflare. |
| « Access n'est pas activé sur ce compte Cloudflare » | Activez Zero Trust une fois, comme décrit plus haut. |
| « Give at least one email to let in, or choose a public tunnel », ou « Ce tunnel n'a rien devant lui » | Un tunnel Domaine sans protection Access ne démarre pas. Ajoutez un email autorisé, ou rendez-le public volontairement. |
| Nuage rouge alors que le tunnel tourne | La liste est actualisée 6 puis 14 secondes après un démarrage ou un arrêt. Appuyez sur ⌘R. S'il reste rouge, lisez les dernières lignes du journal du tunnel. |
| Le domaine répond 404 | Le tunnel n'a que sa règle de repli (`* → http_status:404`, que Cloudflare ajoute toujours en dernier). La règle du nom de domaine manque : modifiez le tunnel et enregistrez. |
| « Please wait before requesting another code » | Un service de connexion se limite à un code par minute et par adresse. Attendez 60 secondes et ne demandez qu'une fois. |
| Le Dock affiche une icône vide | macOS a gardé une ancienne icône en cache après une recompilation. Lancez `lsregister -f` sur l'app puis `killall Dock`. |
| macOS demande le mot de passe à chaque lancement | Seule l'ancienne version, qui utilisait le Trousseau, le faisait. Cette version ne l'utilise plus. |

## Compiler depuis les sources

```sh
scripts/build-app.sh          # dist/TunnelBar.app, signée « ad hoc »
cargo test --workspace        # tests du cœur, sans réseau
```

La signature « ad hoc » change à chaque compilation : macOS peut donc redemander d'autoriser le réseau ou les
notifications après une recompilation. La [décision d'architecture](https://github.com/kubeli-lab/tunnelbar/blob/main/docs/adr/0001-reuse-kubeport-architecture.md)
explique l'organisation du code.
