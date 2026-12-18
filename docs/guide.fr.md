---
layout: guide
title: "Guide d'utilisation"
description: "Le guide d'utilisation de TunnelBar : installation, jeton d'API, publication d'un tunnel et dépannage."
lang: fr
home: /fr.html
guide: /guide.fr.html
alt: /guide.html
alt_label: English
alt_lang: en
---

# Guide d'utilisation de TunnelBar

Un service tourne sur `localhost:3000` et quelqu'un d'autre doit le voir. TunnelBar lui donne une adresse
publique sur votre propre domaine, place une connexion devant, et arrête le tunnel quand plus personne ne s'en
sert. Tout se fait depuis la barre de menus de macOS, sans ouvrir de port sur votre box. Il peut aussi ouvrir sur
votre Mac un port qui mène à un Service d'un cluster Kubernetes, sans rien publier : c'est un
[Forward](#forwards).

> **Pressé ?** [Un premier tunnel en cinq minutes](#un-premier-tunnel-en-cinq-minutes) est le chemin court. Le
> reste du guide explique chaque écran, et le [Dépannage](#dépannage) liste les messages que vous pouvez croiser.

Les mots en **gras** sont les libellés affichés dans l'app. La [version anglaise](guide.md) est disponible.

## Sommaire

1. [Un premier tunnel en cinq minutes](#un-premier-tunnel-en-cinq-minutes)
2. [Notions](#notions)
3. [Installation](#installation)
4. [Premier démarrage](#premier-démarrage)
5. [Créer le jeton d'API](#créer-le-jeton-dapi)
6. [Créer et protéger un tunnel](#créer-et-protéger-un-tunnel)
7. [Usage courant](#usage-courant)
8. [Arrêt automatique sans trafic](#arrêt-automatique-sans-trafic)
9. [Kubernetes](#kubernetes)
10. [Forwards](#forwards)
11. [Où sont rangées les données](#où-sont-rangées-les-données)
12. [Dépannage](#dépannage)
13. [Compiler depuis les sources](#compiler-depuis-les-sources)

## Un premier tunnel en cinq minutes

Il vous faut un compte Cloudflare avec un domaine, et un service qui répond sur ce Mac.

1. Installez TunnelBar : `brew install --cask kubeli-lab/tap/tunnelbar` (détails dans
   [Installation](#installation)).
2. Ouvrez-le. La fenêtre s'ouvre sur les **Réglages**. Si `cloudflared` manque, cliquez sur
   **Télécharger cloudflared**.
3. Cliquez sur **Créer le jeton dans Cloudflare…**, réglez les [cinq permissions](#créer-le-jeton-dapi), collez
   le jeton et cliquez sur **Enregistrer**. Attendez *Jeton valide, enregistré sur ce Mac*.
4. Appuyez sur ⌘N. Gardez **Domaine**, puis remplissez **Nom**, **Nom d'hôte public** (`app.exemple.fr`),
   **Service local** (`http://localhost:3000`) et **E-mails autorisés** (le vôtre).
5. Cliquez sur **Créer le tunnel**, puis sur **Démarrer**.
6. Ouvrez `https://app.exemple.fr`. Cloudflare demande votre e-mail et vous envoie un code à usage unique.
   Seules les adresses que vous avez listées entrent.

Pas de compte sous la main ? Choisissez **Rapide** à l'étape 4. Vous obtenez une adresse `trycloudflare.com`
temporaire, sans rien d'autre à configurer. Sans e-mails autorisés, quiconque a cette adresse peut ouvrir votre
service.

## Notions

TunnelBar enregistre trois types d'entrée. Vous choisissez le type à la création : **Domaine**, **Rapide** ou
**Forward**.

- **Tunnel Domaine.** Un tunnel créé dans votre compte Cloudflare, avec un enregistrement DNS pour le nom d'hôte
  de votre choix et une application Cloudflare Access devant lui. C'est le type à utiliser pour tout ce qui
  reste en ligne. TunnelBar refuse de démarrer un tunnel Domaine sans protection Access, sauf si vous le rendez
  public volontairement.
- **Tunnel rapide.** Une adresse `trycloudflare.com` jetable. Aucun compte n'est nécessaire, et aucun Cloudflare
  Access. Quiconque a l'adresse peut ouvrir le service, sauf si vous donnez des e-mails autorisés : chaque
  visiteur a alors besoin d'un code à usage unique envoyé à l'un d'eux. TunnelBar vous prévient, dans le
  formulaire et dans la fenêtre, tant qu'aucun e-mail n'est indiqué.
- **Cloudflare Access.** Avant qu'une requête n'atteigne votre service, Cloudflare demande au visiteur de se
  connecter avec un code à usage unique envoyé à un e-mail autorisé. Il faut que Zero Trust soit activé sur le
  compte. Le plan gratuit suffit.
- **cloudflared.** Le programme qui transporte le trafic. TunnelBar peut le télécharger pour vous.

Domaine et Rapide sont des tunnels. Le troisième type, le Forward, n'en est pas un : voir le glossaire ci-dessous.

### Glossaire

Ces mots ont le même sens partout dans l'app et dans ce guide.

- **Tunnel.** Une adresse publique, servie par Cloudflare, qui mène à quelque chose de chez vous. Les tunnels
  Domaine et Rapide sont des tunnels. L'app liste les Forwards à côté d'eux, et quelques libellés, comme
  **Ajouter un tunnel**, désignent les deux.
- **Forward.** Un accès local seulement à un Service ou à un Pod d'un cluster Kubernetes : un port sur
  `127.0.0.1` de ce Mac. Rien n'est publié, rien ne passe par Cloudflare et aucun compte n'est nécessaire. Voir
  [Forwards](#forwards).
- **Cible.** Ce vers quoi un Forward ou un tunnel pointe. Pour un Forward, c'est le Service ou le Pod. Pour un
  tunnel, c'est l'adresse locale, comme `http://localhost:3000` (le champ **Service local**), ou un Service du
  cluster.
- **Contexte.** Une entrée de votre kubeconfig qui désigne un cluster et la manière de le joindre. Un Forward,
  ou un tunnel qui sert un Service du cluster, nomme le contexte qu'il utilise. Le formulaire l'appelle
  **Cluster (contexte kubeconfig)**.
- **Origine.** Ce qu'un tunnel sert : une adresse locale, ou un Service ou un Pod d'un cluster. Le formulaire
  d'un tunnel Domaine ou Rapide l'appelle **Origine**, avec les choix **Adresse locale** et **Service
  Kubernetes**. Un Forward n'a pas d'origine : il a une cible.

## Installation

Avec Homebrew (Apple silicon, macOS 14 ou plus récent) :

```sh
brew tap kubeli-lab/tap
brew trust kubeli-lab/tap   # Homebrew 7 et suivants : les dépôts tiers doivent être approuvés
brew install --cask kubeli-lab/tap/tunnelbar
```

Vous pouvez aussi télécharger `TunnelBar-X.Y.Z.zip` depuis la
[dernière version](https://github.com/kubeli-lab/tunnelbar/releases/latest) et déplacer `TunnelBar.app` dans
Applications.

TunnelBar est signé « ad hoc » et n'est pas notarisé par Apple. Si macOS refuse de l'ouvrir, lancez ceci.
Relancez-le après chaque mise à jour, car la nouvelle copie est de nouveau mise en quarantaine :

```sh
xattr -dr com.apple.quarantine /Applications/TunnelBar.app
```

| Pour | Lancez |
| --- | --- |
| Mettre à jour | `brew upgrade --cask tunnelbar` |
| Retirer l'app, ses tunnels et Forwards enregistrés, le `cloudflared` téléchargé et le fichier du jeton d'API | `brew uninstall --zap --cask tunnelbar` |

Cela supprime `~/Library/Application Support/Tunnelbar` et `~/.config/tunnelbar`. Votre compte Cloudflare, la
connexion `cloudflared` de `~/.cloudflared`, votre kubeconfig et le fichier de Kubeport ne sont pas touchés.
Supprimez d'abord un tunnel dans TunnelBar si vous voulez aussi retirer son enregistrement DNS et son application
Access.

Vous pouvez aussi [le compiler depuis les sources](#compiler-depuis-les-sources).

## Premier démarrage

Ouvrez TunnelBar depuis Applications. Une icône de shaker apparaît dans la barre de menus et une fenêtre
s'ouvre. Rien n'est encore configuré : la fenêtre affiche donc directement les **Réglages**. Plus tard, vous les
retrouvez avec le bouton engrenage ou ⌘,.

Les réglages contiennent ces éléments, de haut en bas :

| Section | Rôle |
| --- | --- |
| **Jeton d'API Cloudflare** | La seule clé dont TunnelBar a besoin. Voir [Créer le jeton d'API](#créer-le-jeton-dapi). |
| **Compte** | Apparaît une fois le jeton enregistré. Choisissez le compte Cloudflare à utiliser si le jeton en voit plusieurs. |
| **cloudflared** | Laissez le champ vide pour utiliser la copie installée par Homebrew, ou saisissez un autre chemin. La ligne du dessous indique *Trouvé : …* ou *Introuvable.* |
| **Arrêter les tunnels inactifs** | Le délai de l'[arrêt automatique](#arrêt-automatique-sans-trafic), pour les tunnels et les Forwards. |
| **Kubeport** | Le bouton **Importer depuis Kubeport…**. Voir [Importer les Forwards de Kubeport](#importer-les-forwards-de-kubeport). |
| **Connexion cloudflared existante** | Seulement si ce Mac est déjà connecté avec `cloudflared tunnel login`. Voir la note ci-dessous. |
| **Ouvrir à la connexion** | Lance TunnelBar avec votre session. |

Si `cloudflared` est introuvable, cliquez sur **Télécharger cloudflared**, puis sur **Télécharger** pour
confirmer. TunnelBar récupère la version officielle sur GitHub (environ 20 Mo), la compare à la somme de contrôle
publiée, la lance une fois avec `--version`, puis la garde dans `~/Library/Application Support/Tunnelbar/bin/`.
Une copie installée avec Homebrew passe en premier si elle existe. Pour une copie téléchargée par TunnelBar, les
réglages affichent **Mettre à jour cloudflared**. Tant que `cloudflared` reste introuvable, la même offre
apparaît aussi dans un bandeau en haut de la fenêtre.

Fermez les réglages avec **Terminé**, Échap ou le bouton engrenage. **Retirer** (le jeton) et **Se déconnecter**
demandent d'abord une confirmation : Cloudflare ne réaffiche pas un jeton, et TunnelBar ne peut pas se reconnecter
pour vous.

> **Déjà connecté avec `cloudflared tunnel login` ?** Les réglages affichent alors une section **Connexion
> cloudflared existante**. TunnelBar ne se sert de ce certificat que tant qu'aucun jeton d'API n'est
> enregistré. Ce certificat peut gérer tous les tunnels du compte : dès que votre jeton fonctionne, cliquez sur
> **Se déconnecter**. Les tunnels en cours continuent de tourner.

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

Trois points du formulaire de Cloudflare se ratent facilement :

- **Les catégories.** Access et le connecteur sont sous *Cloudflare One / Zero Trust*, Account Settings sous
  *Account & Billing*, DNS et Zone sous *DNS & Zones*. Chaque entrée a une case *Read* et une case *Edit*.
- **Le périmètre.** Avec *All domains*, les permissions de compte n'apparaissent pas. Si le formulaire n'accepte
  qu'une règle, mettez les cinq sous *Entire account*. Cela fonctionne, mais le jeton peut alors modifier le DNS
  de toutes les zones du compte.
- **Le nom du connecteur.** Il diffère entre la documentation de Cloudflare et le tableau de bord. Pour créer un
  tunnel, l'API accepte l'une de *Cloudflare One Connectors*, *Cloudflare One Connector: cloudflared* ou
  *Cloudflare Tunnel* (affichée *Argo Tunnel (Legacy)*) au niveau Edit. Prenez la plus étroite que vous voyez.

Copiez le jeton une seule fois, car Cloudflare ne le réaffiche pas. Collez-le dans le champ **Collez le jeton**
et cliquez sur **Enregistrer**. TunnelBar le vérifie et affiche l'une de ces deux réponses :

- *Jeton valide, enregistré sur ce Mac* : c'est terminé.
- *Enregistré, mais inutilisable : …*, suivi de la raison. Corrigez dans Cloudflare la permission que le message
  nomme. Modifier un jeton garde sa valeur : il n'y a rien à recoller.

**Retirer** supprime le jeton de ce Mac. Tant qu'aucun jeton n'est enregistré, les réglages rappellent la liste
des permissions sous **Permissions nécessaires**.

### Activer Zero Trust une fois

Les applications Access n'existent qu'après l'activation de Zero Trust sur le compte. Si vous voyez *Access
n'est pas activé sur ce compte Cloudflare*, ouvrez **Zero Trust** dans le tableau de bord Cloudflare, choisissez
un nom d'équipe et le plan Free, puis réessayez. Cloudflare peut demander une carte bancaire. Il ne facture rien
jusqu'à 50 utilisateurs. Le jeton n'est pas en cause dans ce cas.

Un *siège* est un e-mail distinct qui se connecte par Access. Vous utilisez un siège par personne autorisée,
quel que soit le nombre d'applications qu'elle ouvre.

## Créer et protéger un tunnel

Cliquez sur **+** dans la barre d'outils, ou appuyez sur ⌘N. Le formulaire **Nouveau tunnel** s'ouvre avec
**Domaine** sélectionné.

### Laisser TunnelBar remplir le formulaire

Pour un tunnel Domaine ou Rapide, **Détecté sur ce Mac** liste les conteneurs Docker qui publient un port, les
services Docker Compose et les Services Kubernetes de votre contexte courant. Cliquez sur une ligne pour remplir
le nom, le sous-domaine et l'adresse. Vous pouvez encore les modifier. Une ligne marquée *déjà exposé* a déjà un
tunnel. Le bouton flèche relance la détection.

Un clic remplit toujours un tunnel Domaine. Une ligne Kubernetes règle aussi **Où tourne cloudflared** sur **Dans
Kubernetes** (voir [Faire tourner cloudflared dans un cluster](#faire-tourner-cloudflared-dans-un-cluster)) ;
chercher les Services Kubernetes demande `kubectl`. La liste n'apparaît pas pour un Forward.

### Remplir un tunnel Domaine

| Champ | Quoi saisir |
| --- | --- |
| **Nom** | Le nom que vous lui donnez, par exemple `mon-application`. |
| **Nom d'hôte public** | `app.exemple.fr`, sur une zone de votre compte. Sans `http://`, sans espace. |
| **Origine** | **Adresse locale** (par défaut), ou **Service Kubernetes** pour servir un Service d'un cluster : voir [Publier un Service du cluster](#publier-un-service-du-cluster). |
| **Où tourne cloudflared** | Avec une **Adresse locale** : **Sur ce Mac**, ou **Dans Kubernetes** (voir [Faire tourner cloudflared dans un cluster](#faire-tourner-cloudflared-dans-un-cluster)). |
| **Service local** | Avec une **Adresse locale** : l'adresse visée par le tunnel, par exemple `http://localhost:3000`. |
| **E-mails autorisés** | Qui peut se connecter, séparés par des virgules. `*@exemple.fr` autorise tout un domaine. |
| **Public : pas de Cloudflare Access devant** | À cocher seulement pour un service prévu pour être ouvert à tous. |
| **Arrêt si inactif** | Gardez le défaut, ou donnez à ce tunnel son propre [délai](#arrêt-automatique-sans-trafic). |

Le bouton **Créer le tunnel** reste grisé tant que le formulaire est incomplet. Une ligne au-dessus indique ce
qui manque. Cliquez dessus : TunnelBar crée le tunnel, l'application Access et l'enregistrement DNS dans
Cloudflare, puis affiche le nouveau tunnel.

Activez-le avec **Démarrer** dans la fenêtre, ou avec son interrupteur dans le panneau de la barre de menus.
Vérifiez ensuite la protection depuis un terminal :

```sh
curl -sI https://app.exemple.fr/
```

La réponse doit être un `302` vers `cloudflareaccess.com`, jamais un `200` avec votre service.

### Remplir un tunnel rapide

Choisissez **Rapide**. Il lui faut un **Nom** et le **Service local**, ou une **Origine** de type **Service
Kubernetes**. Son adresse publique est lue dans la sortie de `cloudflared` au démarrage. Vous pouvez la copier ou
l'ouvrir depuis la fenêtre.

**E-mails autorisés** est ici facultatif, et aucun Cloudflare Access ne protège un tunnel rapide. Voici ce que
cela implique :

- **Sans e-mail**, quiconque a l'adresse peut ouvrir votre service, depuis n'importe où sur Internet. Le
  formulaire le dit en rouge tant que le champ est vide : *Aucun e-mail n'est indiqué : toute personne qui connaît
  cette adresse peut ouvrir votre service…*. La fenêtre le dit en orange une fois le tunnel créé : *Ouvert à
  toute personne qui a l'adresse : aucun e-mail n'est demandé.* L'avertissement n'empêche pas le tunnel de
  démarrer. Ne publiez rien de privé ainsi.
- **Avec des e-mails**, chaque visiteur saisit d'abord un code à usage unique envoyé à l'un d'eux. La fenêtre
  affiche *Les visiteurs ont besoin d'un code à usage unique envoyé à : …* en vert.

### Modifier un tunnel plus tard

Arrêtez le tunnel, puis cliquez sur **Modifier**. Les boutons sont grisés tant qu'il tourne. Pour un tunnel
Domaine, vous pouvez changer l'origine, les e-mails autorisés, le choix public et le délai d'arrêt. Son nom, son
nom d'hôte et l'endroit où tourne `cloudflared` sont fixes : ils existent chez Cloudflare. Pour en changer un,
supprimez le tunnel et créez-en un autre. Pour un tunnel rapide, vous pouvez aussi changer le nom.

### Protéger le service lui-même

Access ne garde que la porte publique. Si le service a sa propre connexion, par exemple sa propre liste
d'e-mails autorisés, gardez les deux listes cohérentes. Sinon vous passez Access et le service vous refuse
ensuite.

## Usage courant

### L'icône de la barre de menus

| Le shaker est | Cela veut dire |
| --- | --- |
| Estompé | Rien ne tourne. |
| Plein, avec un nombre | Ce nombre de tunnels et de Forwards sont actifs, en cours ou en démarrage. |
| Plein, avec un point rouge | Un tunnel ou un Forward a échoué. Un nombre à côté compte toujours ceux qui tournent. |

### Le panneau de la barre de menus

Cliquez sur le shaker. Le panneau liste **tous les tunnels et Forwards enregistrés**. Ceux qui tournent ou ont
échoué viennent en premier.

- L'**interrupteur** démarre ou arrête l'entrée.
- Le **bouton de copie** apparaît quand un tunnel tourne et copie son adresse. Un Forward en a toujours un : il
  copie `127.0.0.1:<port>`.
- Un clic sur le **nom** ouvre ce tunnel dans la fenêtre.
- En bas : **Ouvrir la fenêtre**, l'engrenage des réglages, et **Quitter**.

Les tunnels qui n'existent que dans votre compte Cloudflare, sans configuration ici, n'apparaissent que dans la
fenêtre.

### La fenêtre

La barre latérale range les tunnels et les Forwards en trois sections, sous un champ **Filtrer les tunnels** qui
cherche dans les noms, les noms d'hôte, les adresses et les noms des Services et des Pods.

| Section | Contient |
| --- | --- |
| **En cours** | Les tunnels et Forwards enregistrés qui tournent ici, ou les tunnels que Cloudflare voit connectés depuis ailleurs. |
| **Arrêtés** | Les autres tunnels et Forwards enregistrés. |
| **Chez Cloudflare seulement** | Les tunnels du compte que ce Mac ne connaît pas. Ils tournent ailleurs, ou viennent d'un autre outil. Vous pouvez lire leur santé et leurs routes, pas les démarrer. |

Chaque ligne porte des icônes. La forme indique l'état : vous ne dépendez jamais de la couleur seule.

| Icône | Signification |
| --- | --- |
| Cercle vide | Arrêté. |
| Indicateur d'activité | Démarrage. Un Forward en reconnexion l'affiche aussi. |
| Disque vert | En cours. |
| Triangle rouge | Échec. La ligne du dessous dit pourquoi. Un Forward en *Erreur* l'affiche. |
| Ordinateur portable | Enregistré sur ce Mac. Sa couleur suit le processus : gris arrêté, jaune démarrage, vert en cours, rouge échec. |
| Carton | `cloudflared` tourne comme pod dans un cluster Kubernetes. |
| Nuage | Existe dans votre compte Cloudflare. Sa couleur est la santé annoncée par Cloudflare : vert *en bonne santé*, orange *dégradé*, rouge *hors ligne*, gris *jamais connecté*. |
| Minuteur | Un tunnel rapide : il n'existe que pendant qu'il tourne. |
| Prise et **Local uniquement** | Un Forward : il répond sur ce Mac uniquement et ne publie rien. Sa couleur suit son état, comme l'ordinateur portable. |

La légende en bas de la barre latérale rappelle les quatre icônes de lieu : **Sur ce Mac**, **Chez Cloudflare**,
**Dans un cluster** et **Temporaire**. Pointez une icône, ou utilisez VoiceOver, pour lire son sens.

Un tunnel Domaine arrêté a un nuage gris : *hors ligne* veut seulement dire qu'aucun `cloudflared` n'est
connecté, ce qui est normal. Le nuage devient rouge quand un tunnel qui tourne est annoncé *hors ligne*.

Sélectionnez un tunnel pour voir son détail :

- son état et son adresse, avec des boutons pour **copier l'adresse** ou l'**ouvrir dans le navigateur** ;
- qui entre. Pour un tunnel Domaine : *Protégé par Cloudflare Access : …* avec les e-mails, *Public : pas de
  Cloudflare Access devant*, ou *Aucune protection Access : ce tunnel ne démarrera pas* avec un bouton
  **Protéger…**. Pour un tunnel rapide : *Ouvert à toute personne qui a l'adresse : aucun e-mail n'est demandé.*
  ou *Les visiteurs ont besoin d'un code à usage unique envoyé à : …* ;
- pour un tunnel qui sert un Service du cluster, *via contexte/namespace/Service:port* ;
- quand il s'arrêtera faute de trafic ;
- la santé et les routes publiées par Cloudflare ;
- le **Journal**, avec **Copier le journal** pour le coller dans un rapport de bug.

Un Forward montre son état, le Service ou le Pod qu'il atteint, son namespace et son cluster, son adresse,
*Répond sur ce Mac uniquement : rien n'est publié et personne d'autre ne peut y accéder.* et le compte à rebours
d'inactivité. Il n'a pas de journal propre.

**Démarrer** et **Arrêter** sont en haut à droite. **Modifier** et **Supprimer…** sont sous les détails, et ne
fonctionnent que sur un tunnel ou un Forward arrêté.

### Supprimer un tunnel

**Supprimer…** sur un tunnel Domaine demande ce que vous voulez dire :

- **Supprimer chez Cloudflare** retire l'enregistrement DNS, l'application Access et le tunnel. Pour un tunnel
  dans un cluster, il retire aussi le Deployment et le Secret. C'est irréversible.
- **Retirer de la liste seulement** oublie le tunnel sur ce Mac et ne touche pas à Cloudflare. Le tunnel passe
  alors sous **Chez Cloudflare seulement**.

Un tunnel rapide n'a rien chez Cloudflare : il n'a pas de **Supprimer…**, un bouton **Retirer**
prend sa place. Il demande une confirmation, car le nom, l'adresse et les e-mails autorisés sont perdus. Pendant
qu'un tunnel Domaine démarre ou est supprimé, sa ligne affiche *Démarrage…* ou *Suppression…* et ses boutons
restent grisés. Un Forward demande une seule fois, avec **Supprimer**, et ne change
rien dans le cluster.

### Raccourcis

| Touches | Action |
| --- | --- |
| ⌘N | Ajouter un tunnel |
| ⌘R | Actualiser depuis Cloudflare |
| ⌘, | Ouvrir ou fermer les réglages |
| Échap | Fermer les réglages, ou annuler le formulaire (TunnelBar demande d'abord si vous avez saisi quelque chose) |
| ↩ | Créer ou enregistrer le tunnel dans le formulaire |

### Quitter

Quitter arrête tous les tunnels et tous les Forwards que l'app a démarrés sur ce Mac. Un tunnel qui sert un
Service du cluster arrête `cloudflared` d'abord, puis son Forward. Les tunnels qui tournent dans un cluster
(**Dans Kubernetes**) continuent. Le bouton du panneau affiche **Quitter et arrêter les tunnels** quand quelque
chose serait arrêté. Utilisez-le, ou ⌘Q, plutôt que de tuer l'app : une app tuée laisse son `cloudflared`
tourner sans que personne le suive.

Fermer la fenêtre ne quitte pas. TunnelBar reste dans la barre de menus.

## Arrêt automatique sans trafic

Un tunnel ou un Forward actif que personne n'utilise s'arrête seul : après 30 minutes par défaut. Un tunnel
oublié est une porte ouverte, alors TunnelBar la referme pour vous.

- **Pour tout :** dans les réglages, **Arrêter les tunnels inactifs** propose *Jamais* et 5, 15, 30, 60 ou 120
  minutes.
- **Pour un seul tunnel ou Forward :** dans son formulaire, **Arrêt si inactif** remplace le délai global pour
  cette entrée seulement.

Le détail d'une entrée en cours indique quel délai s'applique. Une entrée arrêtée ainsi laisse le message *Arrêté
faute de trafic : …* avec son nom. Le message reste jusqu'à ce que vous le fermiez. Ce qui compte comme « pas
utilisé » dépend du type :

| Type | S'arrête quand | Observé par |
| --- | --- | --- |
| Tunnel Domaine ou Rapide | `cloudflared` ne reçoit aucune requête pendant tout le délai. Une connexion longue, comme un WebSocket, compte comme du trafic. | Les métriques de `cloudflared`, toutes les 30 secondes. Si elles sont illisibles, le tunnel n'est jamais arrêté. |
| Tunnel qui sert un Service du cluster | La même règle, sur le trafic de `cloudflared`. Le Forward interne n'a pas de délai propre : les deux s'arrêtent ensemble. | Idem. |
| Tunnel Domaine **Dans Kubernetes** | La même règle, sur le pod. | Les métriques du pod, par `kubectl`. |
| Forward | Aucune connexion n'est ouverte sur son port local pendant tout le délai. Le délai repart chaque fois que la dernière connexion se ferme, et une connexion ouverte, comme une session de base de données, maintient le Forward. | TunnelBar lui-même. Le détail compte les minutes restantes : *S'arrête dans N min si aucune connexion ne s'ouvre*. |

L'arrêt automatique ne fonctionne que tant que TunnelBar tourne, y compris pour les tunnels d'un cluster.

## Kubernetes

TunnelBar utilise un cluster de trois façons. Choisissez celle qui correspond à votre besoin.

| Vous voulez | Utilisez | Il faut |
| --- | --- | --- |
| Une adresse publique pour un Service, avec `cloudflared` comme pod dans le cluster | [Faire tourner cloudflared dans un cluster](#faire-tourner-cloudflared-dans-un-cluster) | Un tunnel Domaine, donc un jeton Cloudflare, et `kubectl` |
| Une adresse publique pour un Service, avec `cloudflared` sur ce Mac | [Publier un Service du cluster](#publier-un-service-du-cluster) | Un tunnel Domaine (un jeton) ou Rapide (rien). Pas de `kubectl` |
| Un port sur ce Mac, pour vous seul, qui mène à un Service ou à un Pod | [Forwards](#forwards) | Rien de Cloudflare. Pas de `kubectl` |

Les Forwards et les Services publiés lisent eux-mêmes votre kubeconfig : ils n'ont pas besoin de `kubectl`. Ils
utilisent le `KUBECONFIG` et le `PATH` de votre shell de connexion, que TunnelBar lit une fois à son démarrage.
C'est là que se trouve un plugin de connexion comme `aws` ou `gke-gcloud-auth-plugin`, car une app ouverte depuis
le Finder ou à l'ouverture de session n'hérite pas de votre shell. Après avoir changé `KUBECONFIG` dans le profil
de votre shell, relancez TunnelBar.

### Faire tourner cloudflared dans un cluster

Un tunnel Domaine peut tourner dans un cluster plutôt que sur ce Mac. Le pod continue de tourner Mac éteint, et
rien n'est exposé sur le Mac.

Dans le formulaire, gardez **Origine** sur **Adresse locale**, réglez **Où tourne cloudflared** sur **Dans
Kubernetes**, puis choisissez :

- **Cluster (contexte kubeconfig)** : *Contexte courant*, ou l'un de vos contextes ;
- **Namespace** : celui où se trouve le service ;
- **Service dans le cluster** : son adresse à l'intérieur du cluster, par exemple `http://service:80`.

TunnelBar crée alors, par `kubectl`, un Deployment `cloudflared` nommé `tunnelbar-<id>` et un Secret nommé
`tunnelbar-<id>-token` dans ce namespace. Le jeton d'exécution passe par l'entrée standard dans le Secret et
n'apparaît jamais sur une ligne de commande. **Arrêter** réduit le Deployment à zéro réplique. Le **Journal**
affiche la sortie du pod.

`kubectl` doit être installé et son contexte joignable. Sans lui, le formulaire dit *kubectl n'est pas installé :
TunnelBar pilote le cluster avec lui.*

### Publier un Service du cluster

Un tunnel Domaine ou Rapide peut servir un Service d'un cluster, ou l'un de ses Pods, au lieu d'une adresse
locale. Dans le formulaire, réglez **Origine** sur **Service Kubernetes**. Le champ d'adresse disparaît et les
champs de cluster d'un Forward prennent sa place : **Cluster (contexte kubeconfig)**, **Namespace**, **Service ou
Pod** et **Port dans le cluster**. Ils sont lus dans le cluster et se comportent comme ceux d'un
[Forward](#forwards). Remettez **Origine** sur **Adresse locale** pour retirer le Service du tunnel.

Au démarrage du tunnel, TunnelBar ouvre d'abord un Forward vers le Service, puis lance `cloudflared` sur son port.
Ce Forward est interne : il n'apparaît pas dans la liste et il s'arrête avec le tunnel. Pendant le démarrage, la
ligne du tunnel dit **Étape 1 sur 2** pendant la connexion au cluster, puis **Étape 2 sur 2** pendant le
lancement de `cloudflared`. Le Forward a 20 secondes pour se connecter. Si le cluster est injoignable dans ce
délai, ou si le Forward échoue, le tunnel s'arrête avec *Échec :* suivi de la cause, par exemple *pas de connexion
au cluster : …* ou *le cluster n'a pas répondu à temps : …*. Les causes sont dans le
[Dépannage](#dépannage). L'adresse publique, la protection Access, le délai d'inactivité, **Modifier** et
**Supprimer…** fonctionnent comme pour tout tunnel. Un Forward qui se reconnecte pendant que le tunnel tourne ne
l'arrête pas, et la fenêtre le signale : *Connexion au cluster perdue, reconnexion : …*.

Pour un tel tunnel, `cloudflared` tourne sur ce Mac : un tunnel Domaine ne peut donc pas aussi tourner **Dans
Kubernetes**, et le formulaire masque ce choix dès qu'un Service est choisi.

Un tunnel rapide prend un port libre de ce Mac à chaque démarrage. Un tunnel Domaine garde un seul port, car
l'adresse qui y mène est enregistrée dans Cloudflare. TunnelBar le choisit à l'enregistrement du tunnel et ne le
demande jamais à la création. Quand vous modifiez le tunnel, le formulaire l'affiche sous **Port sur ce Mac** avec
un bouton **Modifier**. Si un autre programme utilise le port au démarrage, le tunnel échoue avec *le port … est
déjà utilisé sur ce Mac. Modifiez le tunnel et choisissez un autre port sur ce Mac.* Pour un tunnel rapide, le
même échec dit *le port … a été pris au moment du démarrage. Démarrez le tunnel à nouveau.*

## Forwards

Un Forward ouvre sur ce Mac un port qui mène à un Service ou à un Pod d'un cluster Kubernetes, par exemple pour
joindre une base de données depuis un outil de votre Mac. Ce n'est pas un tunnel : rien ne passe par Cloudflare
et rien n'est publié. Le port écoute sur `127.0.0.1`, et seuls les programmes lancés par votre propre compte
peuvent s'y connecter : un autre compte du Mac est refusé. Un Forward ne demande ni jeton d'API, ni e-mails
Access, ni nom d'hôte, ni `kubectl`, et fonctionne sans compte Cloudflare.

Pour en créer un, tapez ⌘N et choisissez **Forward**. Le formulaire s'appelle **Nouveau Forward**. Choisissez
ensuite :

- **Cluster (contexte kubeconfig)**, puis **Namespace** : les deux listes viennent de votre kubeconfig et du
  cluster. Si vous avez plusieurs contextes, c'est à vous d'en choisir un ; avec un seul, il est choisi pour
  vous. Le namespace commence sur `default`, ou sur le premier que le cluster liste ;
- **Service ou Pod** : les Services d'abord, puis les Pods. Choisir un Service remplit **Port dans le cluster**,
  et le bouton de liste à côté propose les autres ports de ce Service ;
- **Port sur ce Mac** : facultatif. Laissé vide, il reprend le port du cluster.

Le **Nom** commence par celui du Service et peut être changé. Le formulaire prévient quand un autre Forward
enregistré, ou un autre programme de ce Mac, utilise déjà le port local. Si le cluster est injoignable, le
formulaire dit pourquoi et les champs deviennent des champs de saisie : vous pouvez encore saisir ou modifier un
Forward. **Réessayer** relit le cluster. **Arrêt si inactif** fonctionne comme pour un tunnel : voir
[Arrêt automatique sans trafic](#arrêt-automatique-sans-trafic).

Un Forward a un **interrupteur** dans le panneau, comme un tunnel, et les mêmes boutons **Démarrer** et
**Arrêter** dans la fenêtre. Sa ligne dit ce qu'il fait : *Connecté à* tel pod, *Reconnexion :* suivie de la
cause (TunnelBar réessaie tout seul), ou *Erreur :* suivie de la cause (corrigez, puis éteignez et rallumez le
Forward : un Forward en Erreur compte toujours comme allumé, et l'icône de la barre de menus affiche le point
rouge). Le bouton de copie donne `127.0.0.1:<port>`. La fenêtre montre aussi le cluster, le namespace et la
cible.

**Il se reconnecte tout seul.** Un Forward suit sa cible : vous n'avez pas à l'éteindre puis le rallumer quand le
cluster change sous lui :

- Quand le pod qu'il utilise est supprimé, redémarre ou cesse d'être Ready (déploiement, plantage, nœud vidé), le
  Forward passe sur un autre pod Ready du Service. Il garde son pod tant que celui-ci reste Ready, sinon il prend
  le plus ancien pod Ready. Les connexions déjà ouvertes vers l'ancien pod se terminent ; les nouvelles vont vers
  le nouveau.
- Quand aucun pod n'est Ready, il affiche *Reconnexion : aucun pod Ready* et se reconnecte dès qu'il y en a un.
- Quand le cluster est injoignable (VPN coupé, cluster arrêté, changement de réseau), il affiche *Reconnexion*
  avec la cause et continue d'essayer. La lecture du Service au démarrage est retentée après 1 s, puis 2 s, en
  doublant jusqu'à 30 s.
- Son port local reste réservé pendant la reconnexion et après une erreur : aucun autre programme de ce Mac ne le
  prend.
- Une erreur que l'attente ne règle pas n'est pas retentée : Service introuvable, port non exposé, Service
  ExternalName ou sans sélecteur, accès refusé, authentification refusée. Le Forward affiche *Erreur* avec la
  cause : corrigez, puis éteignez et rallumez le Forward.
- Un Forward ne démarre pas tout seul à l'ouverture de TunnelBar et n'est pas mémorisé comme allumé : après avoir
  quitté l'app, rallumez-le.

Un Forward s'arrête de lui-même quand aucune connexion n'est restée ouverte pendant tout le délai d'inactivité :
son détail compte les minutes restantes. Démarrer un Forward éteint un autre qui utilise le même port local. Dans
les deux cas, TunnelBar laisse un message qui nomme le Forward. Quitter l'app arrête tous les Forwards.

**Modifier** et **Supprimer…** ne marchent que sur un Forward arrêté. Supprimer un Forward le retire de TunnelBar
et ne change rien dans le cluster.

### Importer les Forwards de Kubeport

Si vous utilisez Kubeport, qui range des port-forwards Kubernetes dans un fichier de configuration, TunnelBar
peut en importer les Forwards au lieu de vous les faire recréer.

- **Où il cherche.** `~/Library/Application Support/Kubeport/config.toml`. Quand seul le dossier d'un Kubeport
  plus ancien (`k8s_forwarder`) existe, il lit le fichier qui s'y trouve.
- **Lecture seule.** TunnelBar ne modifie, ne déplace et ne supprime jamais le fichier de Kubeport. Il lit chaque
  table `[[forward]]`.
- **Quand.** Une fois, au premier démarrage de TunnelBar, puis à chaque clic sur **Importer depuis Kubeport…**
  dans les **Réglages**. Le premier démarrage note dans `config.toml` qu'il a eu lieu, même s'il n'a trouvé aucun
  fichier. Un Forward que vous supprimez ensuite ne revient pas, et installer Kubeport plus tard ne change rien
  tant que vous ne cliquez pas sur le bouton.
- **Ce que vous obtenez.** Un Forward arrêté pour chaque entrée, avec son contexte, son namespace, son Service ou
  son Pod, ses ports et son délai d'inactivité. Rien ne démarre et rien ne part vers Cloudflare. Le premier
  démarrage affiche un message (*3 Forwards importés depuis Kubeport*). Le bouton affiche ce qu'il a fait, sous la
  forme *Forwards ajoutés : N*, *Déjà dans TunnelBar : N* et *Non importés : …*, ou *Aucune configuration Kubeport
  trouvée à … Rien à importer.*
- **Doublons.** Une entrée qui a le même contexte, le même namespace, la même cible et les mêmes ports qu'un
  Forward que vous avez déjà est ignorée : importer deux fois n'ajoute rien la seconde fois. Un nom déjà pris
  reçoit un suffixe, comme dans `db (Kubeport)`. Deux Forwards qui partagent un port local sont importés tous
  les deux. Un seul des deux peut tourner à la fois.
- **Entrées qui ne peuvent pas être importées.** Une entrée que TunnelBar ne peut pas enregistrer, par exemple
  avec un contexte vide, est listée avec sa cause, et les autres entrent quand même. Un fichier qui n'est pas du
  TOML valide arrête l'import avec une erreur qui nomme le fichier.
- **Délai d'inactivité.** Un Forward qui a son propre `idle_timeout` le garde, `"never"` compris. Un Forward sans
  délai suit celui de TunnelBar (30 minutes sauf si vous l'avez changé). Un fichier Kubeport sans réglage n'arrête
  jamais un Forward : un Forward importé peut donc maintenant s'éteindre après 30 minutes d'inactivité. Réglez
  **Arrêt si inactif** sur *Jamais* pour lui, ou dans les réglages, si vous ne le voulez pas.
- **kubeconfig.** TunnelBar lit le kubeconfig de votre shell de connexion et ne suit pas une clé `kubeconfig` du
  fichier de Kubeport. Quand le fichier en a une, le message le dit : vérifiez que les contextes existent dans le
  vôtre.

## Où sont rangées les données

| Quoi | Où |
| --- | --- |
| Tunnels, Forwards et réglages | `~/Library/Application Support/Tunnelbar/config.toml` (modifiable avec `TUNNELBAR_CONFIG`) |
| Jeton d'API | `~/.config/tunnelbar/token`, mode 0600 dans un dossier 0700 |
| `cloudflared` téléchargé | `~/Library/Application Support/Tunnelbar/bin/cloudflared` |
| Configuration de Kubeport, lue par l'[import](#importer-les-forwards-de-kubeport) et jamais écrite | `~/Library/Application Support/Kubeport/config.toml` |
| Kubeconfig, lu pour les Forwards et les Services publiés et jamais écrit | Le `KUBECONFIG` de votre shell de connexion, sinon `~/.kube/config` |

Le jeton est dans un fichier parce que le Trousseau macOS demandait le mot de passe de session à chaque lecture
d'une app signée « ad hoc ». Le prix à payer : tout processus lancé sous votre compte peut lire ce fichier. Ne
mettez pas `~/.config` dans un dépôt ni dans une sauvegarde partagée. Si le jeton fuit, révoquez-le dans le
tableau de bord Cloudflare. Le cœur de l'app reçoit le jeton à chaque appel et ne le conserve, ne le journalise
et ne le met dans aucun message d'erreur.

## Dépannage

| Vous voyez | Cause et solution |
| --- | --- |
| *Jeton refusé (HTTP 403). Il lui faut la permission …* | La permission nommée dans le message manque, ou son périmètre est trop étroit. Modifiez le jeton dans Cloudflare et vérifiez le niveau (Edit) et le périmètre (Entire account pour les permissions de compte). Le message se termine par la réponse de Cloudflare. |
| *Enregistré, mais inutilisable : …* dans les réglages | Le jeton est enregistré mais Cloudflare le refuse. Le texte après les deux-points donne la raison. |
| *Plusieurs comptes : choisissez-en un dans les Réglages.* | Le jeton voit plusieurs comptes. Choisissez-en un sous **Compte** dans les réglages. |
| *Access n'est pas activé sur ce compte Cloudflare* | [Activez Zero Trust une fois](#activer-zero-trust-une-fois). |
| *Demande un jeton d'API Cloudflare (avec un compte choisi)* dans le formulaire | Un tunnel Domaine ne peut pas encore être créé. Cliquez sur **Ouvrir les réglages**, enregistrez un jeton et choisissez le compte. |
| *Indiquez au moins un e-mail, ou cochez Public.* | Le formulaire ne crée pas un tunnel Domaine que rien ne protège. Faites l'un ou l'autre. |
| *Aucune protection Access : ce tunnel ne démarrera pas*, ou *Ce tunnel n'a rien devant lui* | Cliquez sur **Protéger…** et indiquez les e-mails autorisés, ou rendez le tunnel public volontairement. |
| *cloudflared est introuvable* | Ouvrez les réglages et cliquez sur **Télécharger cloudflared**, ou saisissez le chemin de votre propre copie. |
| **Modifier** et **Supprimer…** sont grisés | *Arrêtez le tunnel d'abord.* ou *Désactivez d'abord le Forward.* Les deux ne fonctionnent que sur un tunnel ou un Forward arrêté. |
| *Enregistré. Redémarrez le tunnel pour l'appliquer.* | Le changement est enregistré. Arrêtez le tunnel et redémarrez-le. |
| Nuage rouge alors que le tunnel tourne | Cloudflare annonce la santé avec quelques secondes de retard. TunnelBar la relit 6 puis 14 secondes après un démarrage ou un arrêt. Appuyez sur ⌘R. S'il reste rouge, lisez le **Journal** du tunnel. |
| Le nom d'hôte répond 404 | Le tunnel n'a que sa règle de repli (`* → http_status:404`, que Cloudflare ajoute toujours en dernier). La règle du nom d'hôte manque : modifiez le tunnel et enregistrez. |
| *Rien trouvé* sous **Détecté sur ce Mac** | Aucun conteneur Docker ne publie de port et aucun Service Kubernetes ne répond. Remplissez le formulaire à la main. |
| *La configuration de Kubeport ne peut pas être importée* | Le fichier n'est pas du TOML valide, ou ne peut pas être lu. Le message le nomme et dit où il est. Corrigez-le, puis cliquez sur **Importer depuis Kubeport…** dans les réglages. |
| *kubectl n'est pas installé* | Seuls un tunnel Domaine **Dans Kubernetes** et les lignes Kubernetes de **Détecté sur ce Mac** utilisent `kubectl`. Installez-le, puis rouvrez le formulaire. Les Forwards et les Services publiés n'en ont pas besoin. |
| *Aucun e-mail n'est indiqué : toute personne qui connaît cette adresse peut ouvrir votre service…* dans le formulaire d'un tunnel rapide | Aucun Cloudflare Access ne protège un tunnel rapide. Ajoutez des e-mails autorisés pour exiger un code à usage unique, ou ne publiez rien de privé ainsi. L'avertissement ne vous empêche pas de créer le tunnel. |
| *Arrêté faute de trafic : …* | Le délai d'inactivité a arrêté ce tunnel ou ce Forward. Démarrez-le à nouveau. Changez le délai dans les réglages ou dans son formulaire. |
| *« A » a été arrêté : « B » utilise le même port local.* | Deux Forwards écoutent sur le même port, et un seul peut tourner. Démarrer B a arrêté A. Donnez à l'un des deux un autre **Port sur ce Mac**. |
| *Cluster injoignable : …*, *API injoignable : …*, *pas de connexion au cluster : …* ou *le cluster n'a pas répondu à temps : …* | Le cluster ne répond pas : VPN coupé, cluster arrêté, mauvais point d'accès ou connexion expirée. Un Forward affiche *Reconnexion :* et réessaie tout seul. Un tunnel abandonne après 20 secondes. Vérifiez que `kubectl --context <nom> get ns` fonctionne dans votre terminal, puis démarrez à nouveau. |
| *le contexte … est absent du kubeconfig* | Le Forward ou le tunnel nomme un contexte que TunnelBar ne trouve pas. Il lit le kubeconfig de votre shell de connexion, une fois au démarrage : vérifiez le nom, et relancez TunnelBar après avoir changé `KUBECONFIG`. Modifiez l'entrée et choisissez un contexte existant. |
| *kubeconfig : …* | Le kubeconfig est illisible, ou son plugin de connexion a échoué. Le texte après les deux-points dit pourquoi. Vérifiez que le plugin (`aws`, `gke-gcloud-auth-plugin`…) est dans le `PATH` de votre shell de connexion. |
| *Service … introuvable* | Le Service n'existe pas dans ce namespace. Modifiez le Forward et choisissez-le à nouveau dans la liste. |
| *pod … introuvable ou pas Ready*, *aucun pod Ready* ou *recherche d'un pod Ready* | Le Service ou le Pod n'a pas encore de pod Ready. Le Forward attend et se connecte tout seul dès qu'il y en a un. |
| *Service ExternalName : aucun pod derrière* ou *Service sans selector : aucun pod derrière* | Un Forward va vers un pod, et ce Service n'en a pas. Choisissez directement le Pod, ou un autre Service. |
| *le Service n'expose pas le port …* ou *targetPort … invalide* | **Port dans le cluster** n'est pas un port de ce Service. Utilisez le bouton de liste à côté. |
| *port … déjà utilisé* | Un autre programme écoute déjà sur ce port de ce Mac. Modifiez le Forward et choisissez un autre **Port sur ce Mac**. Pour un tunnel qui sert un Service du cluster, voir [Publier un Service du cluster](#publier-un-service-du-cluster). |
| *accès refusé : …* ou *authentification refusée : …* | Le cluster a refusé votre utilisateur (HTTP 403 ou 401) : il n'a peut-être pas le droit de lire les Services et les Pods ni d'ouvrir un port-forward dans ce namespace, ou sa connexion a expiré. Corrigez les droits ou reconnectez-vous avec votre outil habituel, puis éteignez et rallumez le Forward. TunnelBar ne réessaie pas ces cas. |
| Le Dock affiche une icône vide | macOS a gardé une ancienne icône en cache après une recompilation. Lancez `lsregister -f` sur l'app puis `killall Dock`. |
| macOS demande le mot de passe à chaque lancement | Seule l'ancienne version, qui utilisait le Trousseau, le faisait. Cette version ne l'utilise plus. |

Toujours bloqué ? Cliquez sur **Copier le journal** dans le détail du tunnel et
[ouvrez un ticket](https://github.com/kubeli-lab/tunnelbar/issues) avec.

## Compiler depuis les sources

```sh
scripts/build-app.sh          # dist/TunnelBar.app, signée « ad hoc »
cargo test --workspace        # tests du cœur, sans réseau
```

La signature « ad hoc » change à chaque compilation : macOS peut donc redemander d'autoriser le réseau ou les
notifications après une recompilation.
