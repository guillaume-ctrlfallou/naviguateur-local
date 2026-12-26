# Architecture

Synthèse du plan technique du 24 décembre 2026. Les protos 1 et 2 sont codés (trois espaces, blocage, bascule) : le reste décrit une cible. Les contraintes ont été relevées à cette date et sont à revérifier avant de s'appuyer dessus.

## Les trois espaces

| Espace | Réseau | Mémoire | Usage |
|---|---|---|---|
| **Tor** (par défaut) | Tor | Effacée à la fermeture | Recherches et sites sans compte |
| **Comptes** | Direct | Conservée | Services connectés depuis le hub : YouTube, Gmail, etc. |
| **Direct sans compte** | Direct | Effacée | Sites qui refusent Tor, seulement à la demande |

- Le hub est la page de nouvel onglet : recherche au centre et tableau de bord de sites (voir « Hub, compte et groupes »). La connexion Google se fait sur la vraie page de Google, dans l'espace Comptes. Le navigateur garde la session, jamais le mot de passe.
- Tor et le direct tournent dans deux instances séparées du moteur, avec des dossiers de données distincts.
- L'interface affiche « Routé par Tor », pas « anonyme ».
- Une seule fenêtre réunit les onglets Comptes, éphémères et Tor (voir « Une fenêtre, deux moteurs »). Le navigateur s'ouvre sur le hub, une page locale.

- **Tor par défaut :** une recherche, une adresse tapée ou un lien venu d'un autre programme part sous Tor. Restent en direct les services Google, les services vidéo de `src/video.rs`, les sites autorisés, les appareils du réseau local (Tor ne peut pas les joindre) et une autre page du site déjà affiché. Pour un site qui refuse Tor, l'utilisateur l'ajoute à sa liste dans la page Réglages, ou ouvre par le menu ☰ un onglet où tout ce qu'on tape reste en direct. Un site du tableau de bord s'ouvre avec la connexion choisie pour lui : Tor par défaut, ou directe.

## Passer de Tor à Comptes

La décision se prend avant l'envoi de la moindre requête.

| Situation | Comportement |
|---|---|
| YouTube ouvert depuis le hub ou la barre d'adresse | Direct, sans question |
| Clic sur un lien YouTube dans une page Tor | Passe en direct sans question ni message, à la même place. Réglable : demander, ou rester sous Tor |
| Clic sous Tor vers un site de la liste de l'utilisateur | Comme YouTube |
| Page Tor qui redirige seule vers YouTube | Toujours une question, même en mode automatique. Sauf si elle le fait juste après un clic : Chromium ne distingue pas les deux |
| Sortie de YouTube vers un autre site | Page Tor à la même place, sans indiquer la page d'origine |
| Vidéo YouTube intégrée dans une page Tor | Reste sous Tor, sans compte. En cas d'échec, un bouton propose de l'ouvrir dans Comptes |
| « Se connecter avec Google » sur un autre site | Le site entier est rouvert dans Comptes, après accord |
| Recherche Google | Reste sous Tor et sans compte |

La règle est dans `src/bascule.rs`, sans dépendance au moteur. L'adresse passe d'une instance à l'autre par le canal décrit ci-dessous. Aucun cookie ni page d'origine ne passe, et l'adresse s'ouvre comme un lien venu d'un autre site, donc sans les cookies `SameSite=Strict`.

- **Services pris sous Tor :** YouTube et les sous-domaines Google à compte (Gmail, Drive, Docs, Agenda, etc.), plus les services vidéo de `src/video.rs`. La recherche Google n'en fait pas partie.
- **Sans question, choix de Guillaume (25 décembre 2026) :** un seul « + », tout part sous Tor, et le direct se limite aux services ci-dessus et à la liste de l'utilisateur. Un site ne peut pas y mener seul : une redirection ou un script sans clic pose toujours la question. Un ancien réglage « demander », écrit d'office, est ignoré.
- **Risque accepté :** une page Tor piégée peut placer son lien sous un clic. Le service voit alors l'adresse IP et, avec un compte, qui vient. Le site d'où vient le lien n'obtient que ce que le service lui montre, comme les statistiques d'une vidéo non répertoriée faite pour un seul visiteur.
- **À la même place :** l'ancienne page reste chargée, muette et cachée sous la nouvelle. « Retour » la remontre et ferme la nouvelle, fermer l'onglet ferme les deux. Chaque page garde son moteur, son réseau et ses cookies : seul l'affichage change.
- **Indication :** les onglets ne disent plus « Tor » ou « direct ». La barre d'adresse, elle, le dit toujours pour la page affichée.
- **Rebond :** un service qui redirige aussitôt vers un site quelconque l'ouvre sous Tor, jamais en direct. Vaut aussi pour les pages de tiers hébergées par Google (`sites`, `script`, `colab`, `storage.cloud`, AMP, `translate`) : `drive.google.com/open` peut y mener, et leur auteur y verrait l'adresse IP. Une liste blanche dit quelles pages de Google restent en direct.
- **« Se connecter avec Google » :** le site accepté est retenu dans `reglages.txt`. C'est la seule trace qu'un passage par Tor laisse sur le disque, avec l'accord de l'utilisateur.
- **Limite :** un formulaire envoyé vers l'autre espace perd son contenu.

**Ce qui peut quand même relier les deux espaces :** une adresse unique fabriquée par un site, l'heure des visites, l'empreinte de la machine, un fichier téléchargé sous Tor puis ouvert dans une autre application. Le mode « sans demander » doit indiquer ce risque dans son réglage.

## Processus

| Processus | Rôle | N'a jamais accès à |
|---|---|---|
| Principal (Rust + CEF) | Fenêtres, contextes, politiques, permissions | La clé maître du coffre |
| Rendu, GPU, réseau (Chromium) | Affichage des sites | Coffre, règles |
| Instance Tor (proto 2) | Navigation routée par Tor | Profils directs |
| Service Tor (proto 2) | Client Tor, mis à jour à part | Contenu du navigateur |
| Mise à jour | Télécharge, vérifie, installe | Données de navigation |
| Coffre (V3, expérimental) | Chiffrement, déverrouillage, contrôle de l'origine | Réseau |
| Passerelle MCP (V3) | Traduit MCP en actions autorisées | Cookies, coffre, protocole de débogage |

Le service Tor est un enfant de l'instance Tor : il dit son état sur sa sortie standard et s'arrête quand son entrée se ferme, donc aussi si le navigateur plante. Le coffre fait de même, avec des messages typés et de taille limitée : ses entrée et sortie standard ne sont reliées qu'au navigateur, donc aucun autre programme ne peut s'y connecter. Un canal nommé aurait demandé de vérifier l'appelant. La passerelle MCP, lancée par une autre application, passe par un canal local (named pipe sous Windows, socket Unix sous Linux) et vérifie l'appelant.

## Une fenêtre, deux moteurs

L'instance Comptes tient la fenêtre et la barre d'onglets. Elle lance l'instance Tor au premier onglet Tor, et affiche sa fenêtre, sans bordure, sous la barre d'onglets commune (`src/moteur/greffe.rs`).

- **Rien ne change pour le réseau :** ce sont toujours deux processus, deux dossiers et deux réseaux. Réunir les deux dans un seul moteur, avec un proxy par contexte, a été écarté : le DNS et le trafic de fond de Chromium sont communs à tout le processus, donc une erreur suffirait à les faire sortir en direct.
- **Canal :** l'entrée et la sortie standard de l'instance Tor, sans port ouvert. Y passent des ordres d'affichage, les titres et les adresses des onglets Tor, et les adresses à ouvrir de l'autre côté, vérifiées à l'arrivée. Titres et adresses restent en mémoire, sauf pour les onglets rangés dans un groupe. L'instance Tor s'arrête quand son entrée se ferme.
- **Windows :** la fenêtre Tor est posée sur la fenêtre commune, qui la possède. En faire une fenêtre enfant a été essayé : la barre d'adresse et le menu n'y répondaient plus aux clics.
- **Linux :** la fenêtre Tor devient une fenêtre enfant X11. Le clavier passe par un relais, car le gestionnaire de fenêtres le redonne à la fenêtre commune à chaque clic, ce qui refermait les menus de la page Tor. Essayé avec Mutter (X11 et Wayland), KWin, Xfwm, Metacity et Openbox.
- **Wayland :** il ne permet pas d'afficher la fenêtre d'un autre processus. Le navigateur passe donc par XWayland, présent par défaut sur GNOME et KDE. Contrepartie : le système n'isole pas les frappes entre les applications X11, comme sous X11. Sans XWayland, Tor s'ouvre dans sa propre fenêtre.

## Hub, compte et groupes

| Élément | Règle | Raison |
|---|---|---|
| Recherche du hub | La saisie est traitée comme dans la barre d'adresse : Tor, sauf service, site autorisé ou réseau local | Une seule règle à connaître et à essayer |
| Tableau de bord | Ajouter, modifier, déplacer, retirer : des formulaires, dans des popovers, avec le jeton. L'étoile de la barre y ajoute la page. Il remplace `naviguateur://favoris/` | Un seul endroit pour les sites gardés, sans qu'aucune action dépende d'un script |
| « + » et Ctrl+T | Ouvrent toujours le hub dans la fenêtre commune, même depuis un onglet Tor. Ce qu'on y tape part sous Tor | Un seul nouvel onglet, Tor par défaut |
| Menu Réglages | Historique, téléchargements, mots de passe, profils, Claude et réglages, en haut à droite | Le hub reste réservé à la recherche et aux sites |
| Boutons | Survol, enfoncement et retour dessinés par nous, en une centaine de millisecondes. Un clic ne prend pas le clavier ; la touche Tab s'arrête sur chaque bouton | Choix de Guillaume. Chromium entoure d'un cadre carré tout bouton qui a le clavier |
| Fond | Uni au repos. Des carrés s'allument autour de la souris puis s'éteignent, rouges, violets sous Tor : hub, accueils Tor et éphémère, réglages et autres pages. Pas sur l'alerte de site dangereux ni l'avis du moteur d'Edge. Sans souris, ou si le système demande moins d'animations, rien ne s'allume | Choix de Guillaume. C'est le seul script des pages internes : voir « Pages internes » |
| Compte | En haut à droite du hub, dans la page : le profil, puis « Se connecter ». Avec un cookie `SID` ou `__Secure-1PSID` sur `.google.com` dans l'espace Comptes : un avatar et un menu en popover (gérer, ajouter un compte, profils, se déconnecter). Rien dans la barre d'onglets | Seule la présence du cookie est regardée. Ni nom ni photo du compte : rien à demander à Google, rien à garder. Le cookie peut être périmé côté Google |
| Groupes | Bouton « groupes », puce de couleur avec nom, clic pour replier, menu par les trois points de la puce, croix pour le fermer en le gardant | CEF Views n'annonce pas le clic droit |
| Glisser-déposer | Un onglet se glisse à sa place, sur un groupe ou en dehors ; une puce emmène son groupe. Lâché sur la puce, l'onglet entre dans le groupe | CEF Views n'annonce pas les mouvements de la souris : `glisser.rs` la suit auprès du système (X11 ou Windows) tant que le bouton reste enfoncé. L'onglet tiré passe au-dessus des autres, qui glissent vers leur nouvelle place : pendant ce temps, `glisser.rs` les place lui-même, sans la disposition de CEF |
| Groupes gardés | Un groupe ouvert revient replié et en veille au démarrage. La croix de la puce le met de côté : le hub le rouvre ou l'oublie. Seuls les liens, les titres et l'espace des onglets sont gardés. Les connexions restent dans les cookies de Comptes ; celles de Tor disparaissent avec sa session. Ses onglets Tor sont **aussi écrits** et rouvrent toujours sous Tor. Les éphémères ne le sont jamais | Choix de Guillaume le 25 décembre 2026 : mettre un onglet dans un groupe est volontaire, comme l'ajouter au tableau de bord. Contrepartie : qui a accès au PC peut lire ces adresses. Rien n'est chargé sans geste, et Tor ne démarre qu'à l'ouverture d'un de ces onglets |
| Couleurs | Toujours sombre : noir violacé, rouge vif pour le direct, violet pour Tor. `force-dark-mode` le dit aussi aux menus, donc aux sites | Choix de Guillaume : un style proche d'Opera GX. Sans ce drapeau, le tour des menus suit le thème du système. Tous les utilisateurs annoncent ainsi le même thème |

## Services vidéo : le moteur d'Edge

Le moteur de CEF n'a ni H.264, ni AAC, ni Widevine signé. Sous Windows, un onglet de Comptes qui va sur un service de `src/video.rs` l'affiche donc avec WebView2, le moteur d'Edge livré avec Windows 11. Choix de Guillaume pour Netflix le 24 décembre 2026, après un essai réussi avec son compte, puis pour les autres services du tableau le 25 décembre.

| Service | Ce qui manque à notre moteur | État |
|---|---|---|
| Netflix | Vidéo protégée | Un film lu par Guillaume avec un programme d'essai |
| Twitch, Kick | H.264 et AAC | Directs lus dans Edge, pas dans notre moteur (Windows Server 2025, 25 décembre 2026) |
| Prime Video, Disney+, Canal+, Spotify, Crunchyroll, TF1+, M6+ | Contenu protégé, d'après leur aide ou des témoignages | Lecture jamais essayée : il faut un compte. Un tiers signale un écran noir de Crunchyroll dans WebView2 |

TikTok, Facebook, franceinfo et Arte échouent aussi faute de H.264. Ils n'y sont pas : ce moteur ne bloque pas les traqueurs, et la liste n'aurait pas de fin. Leur vraie solution est un moteur compilé par nous (voir « Notre moteur, à l'essai »).

- **Accord d'abord :** la première fois pour chaque service, une page prévient que ce moteur envoie des données à Microsoft. Il ne démarre jamais sans cet accord, retenu dans `reglages.txt` et retirable dans les réglages.
- **Un processus par onglet** (`edge/`, `naviguateur-edge.exe`), piloté par `src/moteur/edge.rs`. Sa fenêtre est posée sur la page, comme celle de Tor sous Windows, et il parle par l'entrée et la sortie standard. Il s'arrête avec l'onglet.
- **Ces services seulement :** les deux côtés vérifient l'adresse, et un processus n'affiche que le service pour lequel il a été ouvert, plus sa page de connexion. Un lien vers un autre site s'ouvre dans notre moteur, avec les règles de bascule habituelles.
- **Jamais sous Tor ni en éphémère :** WebView2 ne connaît pas nos contextes. Avec le réglage « Tor » pour un service, la page reste sous Tor et les vidéos n'y passent pas.
- **Données à part :** cookies et stockage sont dans le dossier `edge` du profil, sans rien de commun avec notre moteur ni avec le navigateur Edge. Effacer le profil les efface.
- **Refusés :** outils de développement, téléchargements, permissions, enregistrement des mots de passe, schémas externes. Notre blocage des traqueurs ne s'applique pas à cette page.
- **Ce qui dépend de Microsoft :** les mises à jour et la sandbox de ce moteur. Voir aussi « Connexions de fond ».
- **Limites :** ni recherche dans la page, ni zoom, ni impression. Pas de mise en veille. Rien sous Linux. « Se connecter avec Google » ne marche pas dans cet onglet.

## Extensions

Les extensions du Chrome Web Store s'installent et tournent dans l'espace Comptes, avec le moteur officiel de CEF. Aucune n'est livrée avec le navigateur.

| Où | Extensions |
|---|---|
| Onglets en connexion directe | Oui |
| Onglets Tor | Non : autre processus, autre dossier, profil en mémoire |
| Onglets éphémères et onglets de Claude | Non : contextes en mémoire, où Chromium n'active pas une extension sans accord |
| Services vidéo (moteur d'Edge) | Non |

- **Installer, régler, retirer :** l'écran `chrome://extensions` de Chromium, dans une fenêtre à part de style Chrome, sans barre d'adresse (menu des réglages, Extensions). Elle ne sort pas de cet écran et de la boutique : tout autre site s'ouvre dans un onglet, avec les règles habituelles. C'est Chromium qui affiche les autorisations demandées et qui vérifie la signature du paquet. La boutique conseille Chrome mais installe sans qu'on imite son identité (uBlock Origin Lite, Dark Reader, Bitwarden et SponsorBlock, sous Linux le 25 décembre 2026).
- **Petites fenêtres :** le bouton en forme de pièce de puzzle apparaît avec la première extension qui en a une. `src/extensions.rs` lit la liste dans la préférence `extensions.settings` de Chromium.
- **Fenêtres demandées par une extension :** Chromium ouvrirait les siennes, avec sa barre d'adresse et sans nos règles. `default_client` les ferme aussitôt et ouvre leur adresse dans un onglet. Les raccourcis de Chromium qui ouvriraient autre chose (nouvel onglet, navigation privée, outils de développement) sont refusés dans la fenêtre des extensions.
- **Ce qu'une extension peut lire :** avec l'accès à tous les sites, tout ce qui s'affiche et se tape dans les onglets directs, cookies de connexion compris, et donc un mot de passe rempli par le coffre. C'est la même chose dans Chrome. Elle ne lit ni le hub, ni la page des mots de passe, ni les autres pages internes. Avec l'autorisation `tabs`, elle voit leur adresse et leur titre.
- **Limites :** pour Chromium, nos onglets n'ont pas de fenêtre. `chrome.tabs.query` ne les trouve pas et `tabs.create` échoue. `fenetre_extension.js` y remédie dans les petites fenêtres, en retrouvant l'onglet affiché par son numéro. Rien ne le permet dans un service worker : une extension qui en dépend y perd ces fonctions. Exemple vu : Dark Reader assombrit bien les pages, mais sa petite fenêtre ne reconnaît pas le site affiché, donc pas de réglage par site. Une extension sans petite fenêtre, qui agit au clic sur son icône, n'a pas de bouton. Ni raccourcis clavier, ni pastille sur l'icône, ni panneau latéral, ni entrée dans notre clic droit.
- **Sans Safe Browsing**, la liste des extensions malveillantes de Google n'est pas consultée.
- **Sous Linux**, les écrans de Chromium suivent la langue du système : CEF y ignore notre réglage, d'après son en-tête. Sous Windows, il devrait les mettre en français (pas encore vu).

## Modules

| Module | Responsabilité | Règle |
|---|---|---|
| Interface | Onglets, adresse, hub, réglages | Aucune décision de sécurité |
| Adaptateur moteur | Seul point de contact avec CEF | Le code `unsafe` lié à CEF y est confiné |
| Contextes | Création, étiquette, destruction | Un contexte est immuable |
| Politique réseau | Direct ou Tor | Par contexte, jamais par requête |
| Permissions | Sites, puis IA | Une seule source de vérité, refus par défaut |
| Règles par site | Pop-ups, caméra, cookies, protections | Règle explicite, puis profil, puis défaut |
| Blocage de contenu | Décision par requête | Aucune résolution DNS propre |
| Ressources | Mesure, mise en veille | Ne touche à aucune protection |
| Stockage | Historique, tableau de bord, groupes, réglages | Une base par profil, migrations testées |

## Technologies

| Besoin | Choix proposé | Statut |
|---|---|---|
| Moteur | CEF, canal Extended (156) | Utilisé au proto 1 |
| Bindings | [cef-rs](https://github.com/tauri-apps/cef-rs), version figée | Utilisé au proto 1 |
| Interface | Fenêtre CEF Views sans cadre, style Alloy, commandes natives. Les onglets remplacent la barre de titre. CEF Views n'a pas de coins ronds : ceux des boutons et les icônes sont des images calculées par `dessin.rs`, plutôt qu'une barre en HTML, qui demanderait du script et donnerait à une page l'accès aux commandes. Le hub, l'historique, les téléchargements et les réglages sont des pages locales, sans autre script que leur fond décoratif | Utilisé |
| Stockage | SQLite via rusqlite, pour l'espace Comptes seul | Utilisé en V1. Sa version suit celle d'Arti : les deux lient la même bibliothèque SQLite |
| Blocage | [adblock-rust](https://github.com/brave/adblock-rust) (MPL-2.0), listes EasyList et EasyPrivacy épinglées dans `listes.json` | Utilisé. Listes [au choix en GPL 3 ou CC BY-SA 3.0](https://easylist.to/pages/licence.html), donc livrables avec attribution |
| Client Tor | [Arti](https://arti.torproject.org/FAQs) dans un programme à part, `tor/` | Utilisé au proto 2 |
| Mises à jour | [tough](https://github.com/awslabs/tough) 0.24, client TUF (MIT ou Apache-2.0) | Branché par un programme à part (`maj/`), en attente de l'adresse et de la clé |
| Licence du projet | GPL 3 ou ultérieure : les versions modifiées et distribuées restent libres, et elle va avec les licences de nos bibliothèques (MIT, Apache-2.0, BSD, MPL-2.0) | Proposée, modifiable par Guillaume tant que le dépôt est privé |
| Dépendances | cargo-deny, cargo-audit | Dès le premier code |
| Coffre | Format KeePass (KDBX 4), avec [keepass-rs](https://github.com/sseemayer/keepass-rs), dans un programme à part, `coffre/` | Branché, expérimental |
| IA | [SDK MCP officiel en Rust](https://github.com/modelcontextprotocol/rust-sdk) (`rmcp`), transport stdio, dans `mcp/` | Passerelle écrite, pas encore branchée au navigateur |

## Contraintes vérifiées

**Moteur**
- La branche stable de CEF ne reçoit des correctifs qu'environ 2 semaines sur un cycle de 4. Le canal Extended couvre environ 8 semaines ([CEF](https://chromiumembedded.github.io/cef/branches_and_building)). Certains correctifs complexes [peuvent ne pas y être reportés](https://chromium.googlesource.com/chromium/src/+/lkgr/docs/process/release_cycle.md).
- Sous Windows, la sandbox impose [une DLL chargée par l'exécutable de CEF](https://chromiumembedded.github.io/cef/sandbox_setup) depuis la version 138.
- Ubuntu peut bloquer les espaces de noms utilisateur, d'où [un profil AppArmor à livrer](https://ubuntu.com/blog/ubuntu-23-10-restricted-unprivileged-user-namespaces).
- Deux contextes CEF différents ne partagent pas de processus de rendu ([en-tête CEF](https://github.com/chromiumembedded/cef/blob/master/include/cef_request_context.h)).
- H.264 et AAC sont absents des builds officiels de CEF : mesuré sur la version 156.0.35. VP9, AV1, Opus et MP3 sont présents. Les sites qui ne servent que du H.264 n'afficheront pas leurs vidéos. Quelques services passent par le moteur d'Edge (voir plus haut). Les ajouter demande de compiler CEF nous-mêmes ([option de compilation](https://github.com/chromium/chromium/blob/156.0.8078.149/build/config/features.gni), sans réglage à l'exécution) et de régler la question des brevets : voir « Notre moteur, à l'essai ».
- Le pilote NVIDIA peut limiter les applications en arrière-plan (20 images par seconde dès que l'option est activée). Il compte notre processus graphique parmi elles, car la fenêtre appartient à un autre processus : les vidéos saccadent. Mesuré sur un PC avec une RTX 4060, avec le même défaut dans le `cefclient` officiel. Chrome et Edge y échappent, car le pilote les reconnaît à leur nom. Le réglage `0x1077A11A` à 0 dans une fiche à notre nom lève la limite : `outils/fiche-nvidia.ps1` la crée, une fois, en administrateur. Ce réglage n'est pas documenté par NVIDIA, une mise à jour du pilote peut donc le changer. Mettre le processus graphique dans celui de la fenêtre lève aussi la limite, mais retire sa sandbox : exclu. L'installateur de la V1 créera la fiche et la retirera à la désinstallation.
- Une fenêtre CEF n'accepte qu'une seule vue de style Chrome. Des onglets dans une même fenêtre imposent donc le style Alloy, sans les écrans de Chrome. Les extensions tournent quand même dans ces onglets (mesuré sur la 156.0.35) : seuls leurs écrans manquent, voir « Extensions ».

**Google**
- Google a annoncé [bloquer la connexion dans les applications CEF](https://developers.googleblog.com/en/guidance-to-developers-affected-by-our-effort-to-block-less-secure-browsers-and-applications/) à partir de 2021. La situation actuelle pour CEF est **non confirmée**.
- Avec un autre moteur basé sur Chromium, un développeur rapporte que [l'identité réelle passe et que l'imitation de Chrome est refusée](https://github.com/MasonKimball05/Eclipse/issues/69), avec un blocage ensuite à la passkey.
- Essais de Guillaume sous Windows 11 : la connexion Google passe avec le mot de passe et survit au redémarrage. Elle passe aussi avec la passkey de son téléphone (QR code). Avec Windows Hello et le code PIN, la passkey proposée sous le champ d'adresse échoue, et Google ne la propose plus une fois l'adresse tapée. Le moteur n'est pas en cause en général : dans nos onglets, créer puis utiliser une passkey marche avec un authentificateur simulé, et la fenêtre de Windows s'ouvre sur Windows Server 2025, où Chromium [passe la main à Windows](https://github.com/chromium/chromium/blob/main/device/fido/win/authenticator.cc).
  - Cause très probable : avec cette passkey, Google demande une clé dérivée (extension PRF). Sur certains PC, [Windows Hello accepte alors le PIN puis échoue](https://issues.chromium.org/issues/572750567) (0x8009000B, vu aussi dans Chrome), et la même passkey marche sans l'extension. Sous Windows, `src/moteur/passkey.rs` retire donc l'extension des passkeys suggérées, et d'elles seules. **Pas encore confirmé** sur le PC de Guillaume. À retirer quand Windows sera corrigé.
  - Piste écartée : [Electron](https://github.com/electron/electron/pull/56372) ouvre la fenêtre de Windows dès le chargement de la page. CEF non : mesuré sur Windows Server 2025, sans passkey enregistrée, la demande reste en attente comme dans Chrome.
  - Lire la raison exacte : `chrome://device-log` ne s'ouvre pas depuis notre barre d'adresse. Le journal de Windows `Microsoft-Windows-WebAuthN/Operational` la donne, essais passés compris.
- Safe Browsing est [réservé à un usage non commercial](https://developers.google.com/safe-browsing/reference/Appropriate.Usage), sauf accord.

**Tor**
- Le projet Tor [déconseille](https://support.torproject.org/tbb/tbb-9) tout autre navigateur que Tor Browser.
- Avec SOCKS5, Chromium [résout les noms côté proxy et n'y relaie pas l'UDP](https://chromium.googlesource.com/chromium/src/+/HEAD/net/docs/proxy.md) : QUIC est désactivé, WebRTC bloqué ou limité au proxy.
- Chromium ne gère pas l'authentification SOCKS5 : il faut un port local par contexte pour séparer les circuits.
- Les adresses locales contournent le proxy par défaut : cette exception est à supprimer.
- Le bloqueur de Brave [a fait fuiter des requêtes DNS](https://www.eset.com/blog/en/home-topics/privacy-and-identity-protection/brave-browser-tor-mode-exposed-dark-web-activity/) en 2021 : un module annexe suffit à casser la protection.

- Avec un proxy SOCKS5, Chromium envoie même les adresses IP sous forme de noms. Le service Tor doit donc reconnaître et refuser `127.0.0.1` ou `10.0.0.1` écrits en texte.
- Le contexte global de CEF écrit sur le disque même sans dossier de cache : l'espace Tor utilise un contexte à part, gardé en mémoire.
- Un seul circuit logique pour tous les onglets Tor : deux sites visités ensemble peuvent sortir par le même relais. Les séparer demande un port par onglet, à étudier avant la V1.

**Blocage**
- CEF ne montre pas les WebSockets au filtre (mesuré sur la 156) : un traqueur qui n'utilise que cette voie n'est pas bloqué. Sous Tor, elles restent dans le proxy.
- Seules les requêtes sont filtrées : les cadres vides laissés par les publicités ne sont pas masqués.

**Protections de Brave**
- Son moteur de blocage est réutilisable. Ses protections contre l'empreinte sont en grande partie des modifications de Chromium, donc non reprises avec CEF standard.

**IA**
- Un client du protocole de débogage peut [lire les cookies](https://specterops.io/blog/2026/08/13/chrome-devtools-protocol-cookie-theft/). Playwright sert donc aux tests sur des builds de développement, jamais au pilotage du profil réel.

- La [spécification MCP du 28 juillet 2026](https://modelcontextprotocol.io/specification/2026-07-28/changelog) supprime la poignée de main `initialize`. Le SDK parle l'ancienne et la nouvelle version, et les deux sont essayées.
- Aucun modèle ne résiste à coup sûr aux consignes cachées dans une page : Anthropic mesure encore [environ 1 % d'attaques réussies](https://anthropic.com/research/prompt-injection-defenses) avec ses protections. Nos règles supposent donc que l'assistant peut obéir à la page. Chrome suit [la même idée](https://blog.google/security/architecting-security-for-agentic/) : sites permis un par un et accord avant les actions qui engagent.
- [Kitesurf](https://blog.cloudflare.com/kitesurf/) se pilote par le protocole de débogage, que nous excluons. On en garde les principes : toute page est une entrée non fiable, et chaque session part de zéro.

## Pilotage par un assistant (V3)

L'assistant lance `naviguateur-mcp --donnees=DOSSIER`, qui ne fait que traduire. Les règles sont dans la bibliothèque du même crate et s'exécutent dans le navigateur : un programme qui se ferait passer pour la passerelle n'obtiendrait rien de plus.

| L'assistant veut | Règle |
|---|---|
| Ouvrir une session | Accord. Les onglets sont sans compte, et il ne voit que ceux qu'il a ouverts |
| Aller sur un nouveau site, même par un lien ou une redirection | Accord, avec l'adresse entière. Il vaut pour le site pendant la session |
| Ouvrir sur un site permis une adresse qu'il a écrite lui-même | Accord à chaque fois, car l'adresse peut contenir la conversation. Courte, elle passe si la saisie est permise sur ce site |
| Écrire dans un champ | Accord avec le texte affiché, puis libre sur ce site pour 200 caractères en tout, adresses comprises. Ensuite, nouvel accord |
| Envoyer un formulaire POST, ou cliquer sur un bouton ou un lien court « acheter », « publier », « supprimer », etc. | Accord à chaque fois, un seul pour le clic et l'envoi qui suit |
| Mot de passe, code reçu, carte bancaire, fichier | Interdit : l'utilisateur s'en charge |
| Réseau local, adresse IP, `file:`, pages internes | Interdit |

- **Outils :** `ouvrir`, `lire`, `cliquer`, `remplir`, `retour`, `onglets`, `fermer`. Il n'existe ni script, ni cookie, ni capture d'écran.
- **Arrêt :** le bouton d'arrêt, un refus de la session ou trois refus de suite ferment l'accès. Seul l'utilisateur le rouvre, depuis le navigateur.
- **Accords affichés par le navigateur,** jamais par MCP : l'assistant pourrait y répondre lui-même.
- **Envoi de formulaire :** le navigateur annule tout envoi sans accord, même lancé par un script. La session demande, puis refait le clic : il se produit donc deux fois dans la page, l'envoi une seule. Un envoi déjà parti n'est jamais refait.
- **Canal :** la passerelle vérifie une preuve lue dans `ia/acces` avant d'envoyer une commande. Un programme d'un autre compte qui reprendrait le nom du canal après un plantage n'apprend rien.
- **Lecture :** arbre d'accessibilité du moteur et attributs HTML, sans script dans la page. Le texte masqué est écarté (caché, transparent, hors de l'écran, caractères invisibles), pas le texte de la couleur du fond. Un bouton ou un lien transparent n'est pas proposé, un lien hors de l'écran l'est. Les cadres intégrés ne sont pas lus. Un clic est refusé si l'élément a changé depuis la lecture.
- **Journal :** `ia/journal.jsonl`, en local, 2 Mo au plus. Il garde l'heure, l'action, le site et le résultat, ni l'adresse entière ni le texte. C'est une trace sur le disque des sites visités par l'assistant, alors que ses onglets n'en laissent pas. Si le journal ne peut pas s'écrire, l'action est annulée.
- **Limites :** la liste de mots sensibles est contournable par un site. Seul un chargement de page en POST est retenu à coup sûr : un envoi par script (`fetch`) ou en GET ne l'est pas. Un envoi que la page lance d'elle-même est annulé sans recours, ce qui arrête certains paiements et connexions entre sites. Une case transparente posée sous un dessin n'est pas proposée. Les champs secrets mal déclarés sont reconnus à leur nom, donc pas tous. Un nom de domaine public qui pointe vers le réseau local n'est pas détecté. Un élément cliquable sans rôle ni accès au clavier n'est pas proposé.
- **Activation :** page « Claude » du menu ☰. L'accès est coupé à chaque démarrage, c'est donc un choix à refaire. La même page donne la configuration à coller dans Claude Desktop ou Claude Code.
- **Onglets de l'assistant :** orange, marqués « [Claude] », ouverts en arrière-plan sans prendre l'affichage ni le clavier. Ils sont en **connexion directe, sans compte**, dans un contexte en mémoire effacé à la fin de la session. Tor est écarté pour l'instant : ses onglets vivent dans un autre processus, et beaucoup de sites y refusent un visiteur automatisé. Conséquence : les sites voient l'adresse IP. Téléchargements, choix de fichier, autorisations et boîtes de dialogue y sont refusés, et une pop-up se charge dans le même onglet.
- **Commande des pages :** méthodes DevTools appelées à l'intérieur du processus (`send_dev_tools_message`), sur une liste fixe et sans port ouvert. Essayé avec CEF par `tests-e2e/assistant.mjs`.

## Moteur livré

- L'application est compilée avec le crate `cef`, puis livrée avec la libcef épinglée dans `moteur.json`, plus récente et de la même branche. L'API de CEF est versionnée, et le démarrage échoue si elle ne correspond pas.
- La branche 156 reçoit des correctifs jusqu'au 4 janvier 2027. **Le passage à la 160 est à faire avant cette date.**
- Les archives de compilation et de livraison sont vérifiées par SHA-256. La première empreinte vient du site de CEF, qui ne signe pas ses fichiers.

### Notre moteur, à l'essai

`moteur/` compile CEF pour Windows sur GitHub (`.github/workflows/moteur.yml`), pour lire H.264 et AAC. Le paquet livré n'en dépend pas encore : il reste à mesurer s'il lit TikTok, Facebook, franceinfo et Arte.

- **Aucun décodeur breveté livré.** FFmpeg garde sa configuration « Chromium ». La vidéo passe par la carte graphique (D3D11) et le son par Media Foundation, deux décodeurs fournis avec Windows ou son pilote. C'est la voie que [décrit CEF](https://github.com/chromiumembedded/cef/issues/3559) : Microsoft laisse les applications s'en servir sans licence de plus. Ce n'est pas un avis juridique. La compilation échoue si FFmpeg contient un de ces décodeurs.
- **Écarté : `ffmpeg_branding=Chrome`.** Ce serait livrer nos propres décodeurs. Via LA demande une licence pour l'AAC dès la première copie, et le projet n'a pas de budget.
- **Essai :** `.github/workflows/moteur-essai.yml` met ce moteur dans le navigateur, vérifie les sons AAC et prépare une version Windows à essayer, avec ses propres données. Les machines de GitHub n'ont pas de carte graphique : l'image se vérifie sur un vrai PC.
- **Le correctif**, `moteur/decodeurs-windows.patch`, touche trois fichiers de Chromium. Il faut le revoir à chaque branche.
- **Limites :** sans carte graphique qui décode le H.264, un site apprend que le format manque. Les éditions N de Windows n'ont pas Media Foundation. Linux n'a pas d'équivalent pour l'AAC. Mesuré le 26 décembre 2026 : l'AAC des vidéos se lit, mais pas un fichier ou une webradio `.aac` ouverts directement, ni `decodeAudioData` (Web Audio), qui passent par FFmpeg.
- **Coût :** 10 heures pour la première compilation (25 décembre 2026), 45 minutes pour un petit changement de la même version, avec des scripts venus de [BoCEFwPC](https://github.com/KodeinKoders/BoCEFwPC). Un correctif de sécurité de Chromium nous arriverait donc plus tard qu'avec le moteur officiel. C'est à peser avant de le livrer.
- **Branche 160**, et non 156, qui n'est plus corrigée après le 4 janvier 2027.

## Connexions de fond

Relevées sous Linux avec le journal réseau du moteur, profil neuf, au repos sur le hub. Windows reste à relever.

| Connexion | Décision |
|---|---|
| `update.googleapis.com`, `dl.google.com`, `edgedl.me.gvt1.com`, `www.google.com/dl` : composants du moteur | Gardée : elle apporte les listes de certificats révoqués |
| `redirector.gvt1.com` : dictionnaire orthographique | Correcteur coupé, mais un téléchargement subsiste au premier lancement. À supprimer |
| `clients2.google.com/time` (heure), `www.google.com/async/folae` (IA) | Coupées |
| Préchargement des pages et résolutions DNS anticipées | Coupés |
| `sb-ssl.google.com` : Safe Browsing, à chaque téléchargement | Coupée : sans clé Google il ne protège pas, mais il enverrait l'adresse et l'empreinte du fichier |
| `raw.githubusercontent.com` : liste des sites dangereux, au plus toutes les 12 h, sans cookie | Ajoutée : GitHub voit l'adresse IP et l'heure, jamais les sites visités. La fenêtre Tor ne la demande pas |
| Microsoft, seulement si un service vidéo accepté est ouvert : WebView2 envoie des [données de diagnostic](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy), dont une part obligatoire | Exception à « aucune télémétrie », impossible à couper. SmartScreen et l'envoi des plantages sont coupés. Les hôtes contactés restent à relever |
| Adresse des mises à jour (à choisir), au plus une fois par jour, par `naviguateur-maj` | Ajoutée, inactive tant que l'adresse et la clé manquent. En direct, comme tout l'espace Comptes, jamais depuis l'instance Tor : le serveur voit l'adresse IP et l'heure, sans identifiant, ni version, ni cookie |
| `clients2.google.com` et `clients2.googleusercontent.com` (installation), `update.googleapis.com` (mises à jour), seulement avec des extensions | Gardées : une extension sans correctifs serait un danger. Google voit l'adresse IP et la liste des extensions installées, comme avec Chrome |
| Icône de chaque site visité | Gardée : demandée au site lui-même, dans le contexte de l'onglet |

Dans la fenêtre Tor, tout passe par le proxy, trafic de fond compris : les mises à jour de composants (`update.googleapis.com`, `redirector.gvt1.com`) y sont demandées à travers Tor.

## Fonctions courantes (V1)

- **Pages internes :** `naviguateur://hub/`, `historique/`, `telechargements/` et `reglages/` sont rendues en Rust. Les actions sont des formulaires. Le seul script autorisé est celui du fond, `src/moteur/grille.js` : la CSP porte son empreinte SHA-256 (`script-src 'sha256-…'`), sans `'unsafe-inline'`. L'empreinte suffit, car le moteur n'exécute que ce texte exact : un titre ou un nom de site mal échappé ne pourrait ajouter ni un script ni un gestionnaire `onclick`. Aucune donnée n'est insérée dans le script, qui lit sa couleur dans une variable CSS. S'il change sans son empreinte, il ne tourne plus et un essai de bout en bout échoue. Un site ne peut ni les lire, ni les afficher chez lui, ni leur envoyer un formulaire : chacun porte un jeton secret, car une redirection 307 passe la barrière de Chromium (essai de bout en bout). Les onglets éphémères et la fenêtre Tor n'y ont pas accès.
- **Ce qui est écrit :** la base `navigation.sqlite` n'est ouverte que par la fenêtre Comptes. Un onglet éphémère n'y laisse rien. Un onglet Tor non plus, sauf s'il est rangé dans un groupe. Elle garde :

  | Table | Contenu |
  |---|---|
  | `visites` | Adresse, titre et date des pages de Comptes |
  | `favoris` | Les sites du tableau de bord : adresse, titre, connexion choisie, icône si le site a été visité dans Comptes |
  | `telechargements` | Chemin, adresse, date, interruption |
  | `groupes` | Nom, couleur, ouvert ou mis de côté dans le hub |
  | `onglets_groupes` | Groupe, adresse, titre et connexion des onglets groupés, Tor compris |

  L'historique propre à Chromium est coupé, et son fichier est supprimé à l'arrêt. « Effacer l'historique » ne touche ni les cookies, ni le cache, ni le tableau de bord, ni les groupes.
- **Profils :** un profil est un dossier de données entier (`profils/1`, etc.), avec ses propres fenêtres Comptes et Tor, donc un navigateur séparé. Aucun code de séparation n'est à maintenir, au prix de la mémoire d'une instance de plus par profil ouvert. Un verrou dans le dossier dit que le profil est ouvert : il ne peut alors pas être effacé. Un profil ne protège pas d'une autre personne qui utilise la même session de l'ordinateur.
- **Réglages par service :** YouTube, les autres services Google et chaque service vidéo peuvent avoir leur choix (demander, Comptes, Tor). Sinon, ils suivent le réglage général. « Toujours » ne vaut que pour le service du lien.
- **Sites dangereux :** avant chaque navigation, le nom du site est cherché dans une liste publique gardée sur le PC. S'il y figure, un avertissement remplace la page et rien n'est envoyé au site. « Ouvrir quand même » vaut jusqu'à la fermeture du navigateur, et porte un jeton secret pour qu'un site ne puisse pas s'en servir. La liste est [Threat Intelligence Feeds de HaGeZi](https://github.com/hagezi/dns-blocklists) (GPL-3.0, 871 159 noms, refaite trois fois par jour), téléchargée par le navigateur et non livrée avec lui.
  - **Limite mesurée** le 24 décembre 2026 sur les 262 sites du flux public d'OpenPhish, qui n'est pas dans ses sources : 73 reconnus (28 %), contre 4 pour Phishing.Database. Un seul jour, un seul flux : c'est un ordre de grandeur. La protection aide, elle ne garantit rien.
  - **Non couvert :** les cadres intégrés dans une page, les adresses IP, une page piégée hébergée sur un service honnête, et la fenêtre Tor tant que la fenêtre Comptes n'a jamais été ouverte. La liste n'est pas signée : quelqu'un qui contrôlerait sa source pourrait bloquer ou débloquer des sites, rien de plus.
  - **Écarté :** Safe Browsing de Google, plus complet sans doute, mais qui demande une clé et envoie des empreintes partielles à Google.
- **Permissions :** la seule source de vérité est le réglage par site de Chromium. Sont demandés : caméra, micro, notifications, lecture du presse-papiers, téléchargements multiples et pop-ups. Une réponse se change dans le menu du site, à gauche de l'adresse. Sous Tor, tout est refusé sauf les pop-ups. Une caméra ou un micro accordés à un cadre intégré ne valent que pour cette fois.
- **Refusés sans demander :** la position (Chromium la demande à Google, qui refuse sans clé, et lui enverrait les réseaux Wi-Fi proches) et le partage d'écran (pas encore d'écran pour choisir la fenêtre).
- **Veille des onglets :** la page est détruite et l'onglet reste. Au retour, elle se recharge dans le même contexte, à la même place, avec ses boutons « Retour » et « Suivant ». Le style Alloy n'offre pas la mise en veille de Chrome.
  - **Quand :** l'onglet affiché et les deux derniers vus attendent le délai choisi (30 minutes par défaut). Les autres s'endorment après 5 minutes. Quand il reste moins d'un dixième de la mémoire du PC, tous les onglets cachés s'endorment après 1 minute. « Jamais » coupe tout. Comptes et Tor comptent chacun leurs onglets.
  - **Restent éveillés :** ceux qui jouent un média, utilisent la caméra ou le micro, contiennent une saisie ou un téléchargement, préviennent avant leur fermeture (`beforeunload`), et ceux reliés à une pop-up.
  - **Perdus :** le `sessionStorage`, et la position dans un bloc qui défile à l'intérieur de la page. La position et les pages d'avant et d'après ne sont gardées qu'en mémoire, jamais sur le disque.
  - **Mesure** (`tests-e2e/memoire.mjs`, 25 décembre 2026, 8 onglets d'applications web, délai raccourci) : sous Linux, 1 232 Mo tous éveillés, 649 Mo avec trois éveillés. Sous Windows Server 2025, 656 puis 221 Mo, contre 753 Mo pour Chrome sans veille. Tout est mesuré sans carte graphique. Windows ne compte que la mémoire privée, donc les deux systèmes ne se comparent pas entre eux.
  - **Écarté, un seul processus par site** (`process-per-site`) : 8 onglets du même site passent de 1 226 à 975 Mo sans veille. Avec la veille, il ne reste rien à gagner (676 Mo après 45 secondes, contre 642 sans l'option), et le plantage d'un onglet fermerait les autres.
  - **Écarté, le nettoyage forcé des onglets cachés :** environ 4 % sur 8 onglets, donc une dizaine de Mo sur les deux qui restent éveillés. Le gel de la page couperait en plus ses minuteries et ses notifications.
- **Téléchargements :** l'emplacement est toujours demandé. Un téléchargement s'arrête quand son onglet se ferme, donc cette fermeture se confirme en fermant deux fois.

## Mises à jour signées

**Pas encore en service :** il manque l'adresse publique et la clé. Sans elles, le navigateur ne se connecte à rien et la page Réglages le dit.

- **Un programme à part, `naviguateur-maj`,** cherche, vérifie et échange les dossiers. Le navigateur n'embarque donc pas le client TUF, et Windows peut déplacer son dossier une fois qu'il est fermé. Le navigateur lit seulement l'état laissé dans `maj/`, dans le dossier de données.
- **Recherche :** quelques secondes après le démarrage, puis au plus une fois par jour, démarrages compris, une seule pour tous les profils. Elle s'arrête avec le navigateur.
- **Vérification :** un paquet ou des métadonnées modifiés, une autre clé, une publication périmée et un retour à une ancienne version sont refusés (essais du crate `maj`).
- **Une date limite signée** empêche de cacher une mise à jour en resservant l'ancienne publication. En échange, il faut signer de nouveau avant chaque échéance, même sans nouvelle version.
- **Installation, seulement après un clic** sur « Redémarrer pour mettre à jour » : le nouveau dossier, déjà extrait à côté, est échangé avec l'ancien par renommage une fois toutes les fenêtres fermées. Les onglets ouverts ne reviennent pas.
- **Retour en arrière :** la nouvelle version a deux minutes pour créer le fichier `maj/demarree`, ce qu'elle fait cinq secondes après l'ouverture de sa fenêtre. Sinon, l'ancienne est remise et rouverte, et la version refusée n'est plus proposée. **Chaque version future doit continuer à créer ce fichier.** Si une nouvelle version a déjà converti la base de données avant d'échouer, l'ancienne devra savoir la lire.
- **Dossier non modifiable** (`/opt` sous Linux) : la nouvelle version est signalée, pas téléchargée.

**Pour publier**, avec `tuftool`, du même projet que `tough` (nous n'écrivons pas la signature) :

1. Mettre dans `maj/publication/` la racine publique `racine.json` et `adresse.txt`, une ligne en `https`. `empaqueter.py` les ajoute au paquet. La clé privée reste hors ligne et n'entre jamais dans le dépôt.
2. Augmenter `version` dans `Cargo.toml`, puis assembler les paquets.
3. Les renommer `naviguateur-linux64-1.2.3.tar.gz` et `naviguateur-windows64-1.2.3.zip` : la version est lue dans ce nom, qui est signé. Les signer avec `tuftool create`, puis `tuftool update`.
4. Mettre en ligne `metadata/` et `targets/` sous l'adresse choisie.

La première version qui contient ces deux fichiers doit encore être installée à la main.

## Coffre (V3, expérimental)

Le programme `coffre/` est livré à côté du navigateur, qui le lance au premier besoin (`src/coffre.rs`, `src/moteur/coffre.rs`). Il n'a pas été audité, et l'interface le dit.

- **Fichier :** KDBX 4.1, clé dérivée par Argon2id (256 Mio, 4 passages). Ouverture en 0,4 s et enregistrement en 0,8 s environ, mesurés sur une machine Linux à 4 cœurs. L'échange avec KeePassXC 2.7.6 a été essayé dans les deux sens. Les formats KeePass plus anciens que KDBX 4 sont refusés.
- **Enregistrement :** l'écriture de `keepass-rs` est annoncée comme expérimentale. Le coffre relit donc et compare ce qu'il va écrire avant de remplacer l'ancien fichier, en une seule opération. Si un autre programme a changé le fichier entre-temps, il refuse d'enregistrer. Un fichier dont les réglages de clé demanderaient plus de 1 Gio ou un temps démesuré est refusé avant tout calcul.
- **Suppression :** le compte va dans la corbeille du fichier, visible dans KeePassXC.
- **Origine :** un mot de passe ne sort que pour le schéma, l'hôte et le port exacts de son entrée, en HTTPS. Un sous-domaine est un autre site. Le coffre refait ce contrôle lui-même.
- **Verrouillage :** après dix minutes sans action de l'utilisateur, et à la fin du navigateur. Les demandes automatiques d'une page ne prolongent pas ce délai.
- **Limites :** ouvert, le coffre garde le mot de passe maître en mémoire, car chaque enregistrement dérive une nouvelle clé. L'effacement de la mémoire est fait au mieux : les bibliothèques gardent des copies. Sous Linux, les autres programmes de l'utilisateur ne peuvent pas lire cette mémoire. Windows n'a pas encore d'équivalent. L'absence de réseau tient au code, pas à une barrière du système.

Dans le navigateur :
- Un mot de passe ne sort que sur un geste (menu ou Ctrl+Maj+L), pour l'origine que donne le moteur. Le script de remplissage revérifie l'origine dans la page, qui a pu changer entre-temps.
- Un document isolé par `CSP: sandbox` a l'adresse du site sans être le site, par exemple un fichier déposé par un inconnu. Le navigateur lit cet en-tête et ne remplit plus rien pour ce site dans cet onglet.
- La page « Mots de passe » attend le coffre hors du fil réseau. Un coffre bloqué est arrêté après deux minutes.
- Onglets Comptes seulement : rien sous Tor ni dans les onglets éphémères.
- Les secrets se tapent dans une fenêtre native, jamais dans une page. Ils traversent le processus principal, qui efface ses copies au mieux : le moteur garde les siennes.
- Sans mot de passe tapé, le coffre en crée un de 20 caractères et la page le reçoit.
- La page « Mots de passe » liste les comptes sans leurs mots de passe. Pour en lire un ou changer le mot de passe maître, il faut KeePassXC.
- **Pas encore fait :** verrouiller à la mise en veille et au verrouillage de la session (sous Linux, le délai s'arrête pendant la veille), proposer d'enregistrer ce qu'on vient de taper, importer depuis un autre navigateur.

## Modèle de menace

**Couvert :** site malveillant, traqueur, hameçonnage, extension abusive, page qui manipule l'assistant IA, vol du fichier de coffre, mise à jour falsifiée.

**Non couvert, à dire à l'utilisateur :** machine déjà infectée, administrateur malveillant, coffre déverrouillé sur un poste compromis, adversaire capable d'observer tout le réseau, faille inconnue de Chromium.

## Tests

- `mcp/tests/passerelle.rs` lance la vraie passerelle face à un navigateur simulé. Les pages piégées de `mcp/tests/pieges` sont enregistrées avec un vrai Chromium par `enregistrer.mjs`, à relancer quand le moteur change de branche.
- Isolation, sandbox et fuites Tor : rejouées à chaque mise à jour du moteur.
- `tests-e2e/fuites.sh` (Linux, compteurs du noyau) et `tests-e2e/fuites.ps1` (journaux de Windows) prouvent que rien ne sort hors du proxy. La même page ouverte en direct sert de témoin : si la mesure ne voit pas ses fuites, l'essai échoue.
- Capture réseau au démarrage, au repos et en navigation. Une connexion inconnue bloque la version.
- Échecs provoqués : Tor coupé, disque plein, mise à jour interrompue ou falsifiée.
- Playwright sur des builds de test pour la navigation, les pop-ups et l'authentification.
- Benchmarks face à Chrome et Brave, même machine et mêmes sites, au moins dix passages, médiane et dispersion publiées.

## Décisions ouvertes

| Décision | Se tranche |
|---|---|
| CEF comme moteur définitif, selon la connexion Google et les codecs | Fin du proto 1 |
| WebSockets des traqueurs, séparation des circuits par site | Avant la V1 |
| Moteur de recherche par défaut (DuckDuckGo proposé) | Avant la V1 |
| Passkey Google avec Windows Hello : essayer le contournement sur le PC d'essai, sinon lire le journal WebAuthN de Windows | Avant la V1 |
| Protection contre l'hameçonnage et les fichiers malveillants (Safe Browsing est coupé) | Avant la V1 |
| Adresse publique des mises à jour et garde de la clé de signature | Avant la première version publiée |
| Obligations européennes (CRA), à faire confirmer par un juriste | Avant toute distribution |
| Extensions : compiler CEF avec un correctif pour que `chrome.tabs.query` et `tabs.create` voient nos onglets depuis un service worker | Avec le moteur compilé par nous, s'il se fait |
