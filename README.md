# Nyx — navigateur léger en Rust

Navigateur de bureau minimaliste : un exécutable d'environ 1 Mo qui s'appuie sur le moteur
Chromium déjà présent dans Windows (WebView2). Barre latérale, lecteur de musique, vidéos en
pop-up, thèmes et tous les réglages dans des fichiers JSON.

## Fonctionnalités

**Navigation**
- Onglets : ouverture, fermeture, clic molette, glisser-déposer, Ctrl+Maj+T pour rouvrir
- **Les onglets sont gardés** : la session est sauvegardée toutes les 5 secondes, donc vos onglets
  reviennent même après un plantage ou une coupure. Seul l'onglet actif se recharge, les autres
  restent en veille jusqu'au clic.
- **Mise en veille automatique** des onglets inactifs, dans toutes les fenêtres (délai réglable) :
  cache réduit dès qu'on quitte l'onglet, page gelée au tiers du délai (Windows), puis détruite à la
  fin. Un onglet qui joue du son ou une vidéo flottante n'est pas mis en veille (Windows)
- Onglets privés, barre d'adresse intelligente (adresse ou recherche), favoris
- Historique avec recherche ; une croix sur chaque ligne pour effacer une seule visite
- Zoom par onglet, F12

**Gestionnaire de téléchargements (comme Opera)**
- Bouton dans la barre d'outils avec **anneau de progression**, pastille quand un fichier est fini
- Clic ou **Ctrl+J** : fenêtre déroulante avec la liste, groupée par jour
- Pour chaque fichier : progression, taille, vitesse, temps restant ; **pause / reprise / annulation**
- Fichier terminé : clic = l'ouvrir, bouton = **l'afficher dans le dossier**, retirer de la liste
- Échec ou annulation : bouton Réessayer ; « Effacer la liste » ; historique gardé entre les lancements
- Les fichiers vont dans votre dossier Téléchargements, sans jamais écraser un fichier existant

**Plusieurs fenêtres**
- **Glisser un onglet hors de la barre d'onglets** (sur la page, sur un autre écran) : il part
  dans une nouvelle fenêtre, à l'endroit où il est lâché. Sous Windows la page est déplacée
  telle quelle (une vidéo continue de jouer)
- Aussi : clic droit sur un onglet → « Déplacer dans une nouvelle fenêtre », ou **Ctrl+N**
- Chaque fenêtre a ses onglets, ses panneaux, ses outils de développement ; la croix ne ferme
  que sa fenêtre ; toutes les fenêtres sont rouvertes au lancement suivant

**Diagnostic mémoire** (Réglages → Diagnostic mémoire, Windows)
- Mémoire et processeur de chaque processus, avec les pages qu'il contient et leur état réel
- PC à deux cartes graphiques : Réglages → **Utiliser la carte graphique dédiée** met les images des
  pages dans la mémoire de la carte au lieu de la RAM (la batterie se vide plus vite)
- `tools/record-ram.cmd` enregistre les mêmes chiffres dans `target/mesures`, plus la mémoire vidéo

**Fermer n'est pas quitter**
- Croix de la **dernière** fenêtre : Nyx reste en arrière-plan, la musique continue, les pages des
  onglets et des panneaux sont détruites. Relancer Nyx rouvre la fenêtre avec ses onglets
- Bouton **Quitter** (tout en bas de la barre latérale) : arrête la musique et tout le processus

**Mots de passe et saisie automatique**
- Nyx propose d'enregistrer le mot de passe après une connexion et le remplit ensuite tout seul
  (gestionnaire intégré au moteur Chromium : mots de passe **chiffrés** dans votre profil,
  jamais en navigation privée ; désactivable dans les réglages)
- Les champs des sites (recherches, adresses…) proposent ce que vous avez déjà tapé
- **Barre d'adresse** : suggestions tirées des favoris et de l'historique, et complétion directe
  (« you » → « youtube.com », Entrée pour y aller)

**Personnalisation au clic droit**
- **Page d'accueil** : clic droit sur une tuile → Ouvrir, Nouvel onglet, Modifier, Supprimer ;
  tuile « + Ajouter » ; glisser-déposer pour réorganiser
- **Barre latérale** : clic droit sur un raccourci ou un panneau web → Modifier, Supprimer ;
  bouton « + » pour ajouter un site comme **raccourci** ou comme **panneau web**
- Il suffit de taper l'adresse : le **logo du site et son nom sont trouvés automatiquement**
- Clic droit aussi sur les favoris de la barre et sur les onglets (Recharger, Dupliquer,
  Fermer les autres…)

**Outils de développement ancrés (F12)**
- Comme dans Chrome : les DevTools s'ouvrent **à droite de la page**, largeur réglable à la souris
- Suivent l'onglet actif ; bouton pour les détacher dans une fenêtre séparée
- Réglage « Outils de développement ancrés » (Windows) : ouvre un port de débogage local
  (127.0.0.1, invisible depuis le réseau) ; désactivable, prend effet au redémarrage

**Interface vivante**
- Page d'accueil avec fond « aurore » animé aux couleurs du thème, salutation selon l'heure,
  tuiles qui apparaissent en cascade
- Barre de chargement animée, onglets qui apparaissent en douceur, effets au survol et au clic,
  panneaux qui glissent ; tout se coupe si Windows demande de réduire les animations

**Barre de favoris**
- Sous la barre d'adresse : clic = ouvrir, clic molette = nouvel onglet, clic droit = menu (supprimer…)
- Ctrl+D ou ☆ pour ajouter la page, Ctrl+Maj+B pour afficher/masquer la barre

**Bloqueur de pubs (toujours actif, partout)**
- Impossible à couper par erreur : actif à chaque ouverture, rechargement et redémarrage
- Actif dans les onglets, leurs cadres intégrés, le panneau musique, les panneaux web et le mini-lecteur
- Sous Windows, les requêtes publicitaires sont coupées **au niveau réseau** avant de partir
- Pubs YouTube retirées des données du lecteur (et sautées si l'une passe quand même)
- Le message YouTube « bloqueurs de pub non autorisés » est masqué et la vidéo relancée
- Bouclier vert dans la barre d'outils = bloqueur actif

**Vidéos en pop-up (comme Opera)**
- Bouton **Pop-up** au survol de n'importe quelle vidéo (YouTube, Twitch…), touche **Alt+P**,
  ou bouton dans la barre d'outils
- D'abord le mode « image dans l'image » de Chromium (comme Opera) : une fenêtre qui ne contient
  que la vidéo, sans rechargement. Si WebView2 ne le permet pas, mini-lecteur de Nyx à la place :
- Fenêtre **sans bordure, toujours au premier plan**, qui n'affiche **que la vidéo**
- Au survol : lecture/pause, son, barre de progression, ⤶ revenir dans l'onglet, ✕ fermer
- Glisser la vidéo pour déplacer la fenêtre, tirer les bords pour la redimensionner
- Clavier : Espace pause, ←/→ ±5 s, M muet, Échap ferme
- Option : pop-up automatique quand on change d'onglet pendant une vidéo (elle revient seule
  quand on retourne sur l'onglet)

**Musique**
- Panneau **Musique** dans la barre latérale (Ctrl+Maj+M) : Spotify, Deezer, YouTube Music,
  SoundCloud, Apple Music, Amazon Music, Tidal, Radio France
- La musique **continue quand le panneau est fermé, et même sans aucune fenêtre** ; le titre en cours s'affiche au survol de l'icône
- Un seul lecteur pour toutes les fenêtres : l'ouvrir dans l'une le ferme dans l'autre
- Les touches multimédia du clavier fonctionnent (pause, suivant…)

**Panneaux web : Google Finance, Claude, ChatGPT**
- Une icône chacun dans la barre latérale : le site s'ouvre à gauche, à côté de votre page
- Fermer un panneau détruit sa page (RAM libérée) ; il se rouvre à la même adresse. Une réponse de
  Claude/ChatGPT en cours d'écriture s'affiche donc seulement si on laisse le panneau ouvert
- Largeur réglable en tirant le bord droit du panneau ; boutons accueil, recharger, ouvrir en onglet
- Ajoutez les vôtres dans Réglages > Panneaux web (WhatsApp Web, Discord, Notion…)
- Vous restez connecté : les cookies sont partagés avec les onglets

**Thèmes**
- 10 thèmes : Nuit, Noir OLED, Néon, Lave, Océan, Forêt, Sakura, Synthwave, Clair, Sable
- Couleur d'accent au choix, **fond d'écran** de la page d'accueil (image du PC ou adresse web)
- Ajoutez les vôtres dans `src/ui/themes.js`

**Fenêtre intégrée (sans barre de titre Windows)**
- Les onglets montent tout en haut ; boutons réduire / agrandir / fermer intégrés à droite
- Glisser l'espace vide de la barre d'onglets (ou le logo) pour déplacer la fenêtre,
  double-clic pour agrandir/restaurer, ancrage Windows (glisser contre un bord de l'écran) conservé
- Bords de la fenêtre pour la redimensionner, ombre et coins arrondis de Windows 11

**Application Windows**
- Installation avec raccourcis Bureau + menu Démarrer, icône intégrée à l'exe
- **Une seule fenêtre** : relancer Nyx ou cliquer un lien dans une autre appli ouvre un onglet
  dans la fenêtre existante
- Peut devenir le **navigateur par défaut** (liens, fichiers .html, .pdf, .svg)
- Taille et position de la fenêtre mémorisées, désinstallation propre

## Installer (Windows)

1. Installez **Visual Studio Build Tools** avec la charge de travail « Développement Desktop en C++ ».
2. Installez Rust : https://rustup.rs
3. Dans le dossier du projet, ouvrez PowerShell et lancez :

```powershell
powershell -ExecutionPolicy Bypass -File .\install.ps1
```

Le script compile Nyx, l'installe dans `%LOCALAPPDATA%\Programs\Nyx\Nyx.exe`, crée les raccourcis,
le déclare comme navigateur, puis propose d'ouvrir les Paramètres Windows pour le choisir par défaut.
Pas besoin de droits administrateur.

Pour simplement l'essayer sans l'installer : `cargo run --release`.

### Mises à jour automatiques (GitHub)

Nyx se met à jour tout seul depuis https://github.com/Tim-over/Nyx :

1. **À chaque push sur `main`**, la GitHub Action `.github/workflows/release.yml` compile Nyx
   sous Windows et publie une **Release** `vX.Y.Z` avec `Nyx.exe`, l'installateur et leurs
   empreintes SHA-256 (onglet *Actions* du dépôt pour suivre la compilation, ~5 min).
2. **Au lancement**, Nyx demande seulement à GitHub quelle est la dernière version. Si elle
   est plus récente, il affiche « Installer la mise à jour ». **Rien n'est téléchargé sans
   votre clic** : l'installateur est alors téléchargé, son **empreinte SHA-256 vérifiée**
   (fichier corrompu = refusé), puis lancé ; Nyx se ferme et vos onglets sont conservés.

**Pour publier une mise à jour** : augmenter `version` dans `Cargo.toml` (ex. 0.7.0 → 0.7.1),
puis commit + push. Une version déjà publiée n'est pas republiée (un push sans changement
de version ne déclenche donc pas de mise à jour).

Réglages > Mises à jour : désactiver la vérification, changer de dépôt, « Vérifier maintenant ».
Le dépôt doit être **public** (sinon GitHub ne montre pas les Releases sans connexion).
Une version lancée avec `cargo run` ne se remplace jamais elle-même.

### Créer un installateur à partager (Nyx-Setup.exe)

```powershell
powershell -ExecutionPolicy Bypass -File .\build-installer.ps1
```

Le script installe Inno Setup si besoin (outil gratuit, via winget), compile Nyx et crée
`dist\Nyx-Setup-<version>.exe` : un assistant d'installation classique à envoyer à n'importe qui,
sans Rust ni PowerShell. Il propose l'installation pour soi ou pour tous les utilisateurs, les
raccourcis, la déclaration comme navigateur, et apparaît dans Paramètres > Applications pour la
désinstallation. Une nouvelle version s'installe par-dessus l'ancienne (réglages conservés).

> Si vous aviez installé Nyx avec `install.ps1`, désinstallez d'abord cette version
> (Paramètres > Applications > Nyx) pour ne pas l'avoir en double.

**Désinstaller** : Paramètres > Applications > Nyx > Désinstaller, ou
`powershell -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\Programs\Nyx\uninstall.ps1"`.

## Raccourcis clavier

| Raccourci | Action |
|---|---|
| Ctrl+T / Ctrl+W | Nouvel onglet / fermer l'onglet |
| Ctrl+N | Nouvelle fenêtre |
| Ctrl+Maj+T | Rouvrir le dernier onglet fermé |
| Ctrl+Maj+N | Onglet privé |
| Ctrl+Tab / Ctrl+Maj+Tab | Onglet suivant / précédent |
| Ctrl+1…9 | Aller à l'onglet n (9 = dernier) |
| Ctrl+L ou Ctrl+K | Barre d'adresse |
| Ctrl+D | Ajouter/retirer des favoris |
| Ctrl+J | Téléchargements |
| Ctrl+Maj+B | Afficher/masquer la barre de favoris |
| Ctrl+Maj+O / Ctrl+H | Panneau Favoris / Historique |
| Ctrl+Maj+M | Panneau Musique |
| Alt+P | Vidéo en pop-up |
| Ctrl + / Ctrl - / Ctrl+0 | Zoom |
| Alt+← / Alt+→ / Alt+Début | Précédent / suivant / accueil |
| F5, F12 | Actualiser, outils de développement |

## Personnaliser

Tout se règle depuis le panneau **Réglages** (engrenage), ou à la main dans :

`C:\Users\<vous>\AppData\Roaming\Nyx\`

- `config.json` : moteur de recherche, thème, accent, fond d'écran, bloqueur, vidéo, musique,
  veille des onglets, barre latérale, page d'accueil
- `bookmarks.json`, `history.json`, `session.json` (onglets + fenêtre)
- `profile\` : cookies et cache du moteur (vous restez connecté à vos sites)

## Structure du code

```
build.rs           Intègre l'icône dans Nyx.exe
install.ps1        Installation Windows (raccourcis, navigateur par défaut)
uninstall.ps1      Désinstallation
assets/nyx.ico     Icône
src/
├── main.rs        Fenêtre, onglets, mini-lecteur, panneaux, commandes
├── lifecycle.rs   Arrière-plan, réouverture, Quitter, mise en veille
├── music.rs       Lecteur musical unique, indépendant des fenêtres
├── engine.rs      Moteur WebView2 partagé par toutes les pages
├── power.rs       Économie de mémoire des pages cachées (Windows)
├── diagnostics.rs Page « Diagnostic mémoire »
├── config.rs      Fichiers JSON : réglages, session, favoris, historique
├── instance.rs    Instance unique + ouverture des liens venant d'autres applis
├── adblock.rs     Bloqueur de pubs
├── netblock.rs    Blocage réseau des pubs (Windows)
├── downloads.rs   Liste et historique des téléchargements
├── wintrack.rs    Progression / pause / annulation des téléchargements (Windows)
├── menus.rs       Menus clic droit et fenêtre « Ajouter / Modifier »
├── devtools.rs    Outils de développement ancrés à droite
├── updater.rs     Mises à jour automatiques depuis les Releases GitHub
├── multiwin.rs    Plusieurs fenêtres, onglets détachés
└── ui/
    ├── ui.html    Interface : onglets, barre d'outils, barre latérale, panneaux
    ├── home.html  Page d'accueil
    ├── memory.html Page « Diagnostic mémoire »
    ├── themes.js  Thèmes (partagés par l'interface et l'accueil)
    ├── tab.js     Injecté dans les pages : raccourcis, bouton Pop-up
    ├── player.js  Injecté dans le mini-lecteur : isole la vidéo
    ├── downloads.html Fenêtre déroulante des téléchargements
    └── popup.html Menus clic droit et fenêtre « Ajouter / Modifier »
```

L'interface est une page HTML qui envoie des commandes JSON au Rust (`window.ipc.postMessage`).
Le Rust lui renvoie l'état avec `evaluate_script("nyx.update(...)")`. Pour ajouter un bouton :
le placer dans `ui.html` avec `data-cmd="ma_commande"`, puis gérer `"ma_commande"` dans
`Browser::handle_command` (`main.rs`).

## Sécurité et antivirus

Les versions 0.7 et 0.8 ont été mises en quarantaine par Windows Defender (« Cheval de Troie,
exécute des commandes d'une personne malveillante »). C'était un **faux positif**, mais trois
fonctions ressemblaient réellement à des techniques de logiciels malveillants. Elles ont été
retirées ou remplacées en 0.8.1 :

| Avant (≤ 0.8) | Pourquoi c'était suspect | Maintenant (0.8.1) |
|---|---|---|
| Port de débogage Chromium ouvert (DevTools ancrés) | Technique des voleurs de cookies et de mots de passe ; bloque aussi la connexion Google | Désactivé par défaut (et coupé automatiquement sur les anciennes installations) |
| Instance unique sur une prise réseau 127.0.0.1:47613 | Programme qui écoute un port et exécute ce qu'il reçoit = porte dérobée | Tube nommé Windows, jamais joignable par le réseau, n'accepte que des adresses web |
| Mise à jour qui remplaçait son propre .exe | Comportement d'un virus « dropper » | Installateur officiel, téléchargé seulement après votre clic, empreinte vérifiée |

L'exécutable contient aussi un manifeste Windows (aucun droit administrateur demandé) et des
informations de version complètes. Comme Nyx n'est pas **signé numériquement**, un antivirus
peut encore se méfier d'une nouvelle version : la soumettre à Microsoft comme faux positif
(https://www.microsoft.com/en-us/wdsi/filesubmission) règle le problème en quelques jours.

## Limites connues

- **Connexion à un compte Google** : si les « outils de développement ancrés » sont activés,
  Google refuse la connexion (port de débogage = navigateur piloté à distance). Laissez cette
  option désactivée. Google peut aussi bloquer certains navigateurs intégrés aux applications
  (message « Ce navigateur ou cette application ne sont peut-être pas sécurisés »). Google Finance affiche les cours sans compte ; c'est la liste de suivi
  personnelle qui demande la connexion. Claude et ChatGPT acceptent aussi la connexion par e-mail.
- Pubs Twitch et pubs audio de Spotify gratuit : en partie seulement (elles passent par les
  mêmes serveurs que le contenu).
- Si la compilation échoue dans `src/netblock.rs` ou `src/wintrack.rs` :
  `cargo build --release --no-default-features` (le bloqueur reste actif via le script de page ;
  les téléchargements marchent mais sans pause/reprise ni taille totale).

- Le mini-lecteur recharge la page de la vidéo dans sa fenêtre : sur un live Twitch, il y a
  quelques secondes de chargement. Une pub YouTube peut se relancer.
- Le bloqueur est plus léger qu'uBlock Origin. Ses nouveaux réglages s'appliquent aux nouveaux onglets.
- Certains services de musique demandent un compte (Spotify gratuit fonctionne avec pubs).
- Pas d'extensions Chrome ni de synchronisation entre appareils.

## Licence

Copyright 2026 tim_over — distribué sous licence **Apache 2.0** (voir le fichier `LICENSE`).
Vous pouvez utiliser, modifier et redistribuer Nyx, y compris commercialement, à condition de
garder la mention de copyright et la licence, et de signaler les fichiers que vous modifiez.
