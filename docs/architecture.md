# Architecture

Synthèse du plan technique du 24 décembre 2026. Les protos 1 et 2 sont codés (trois espaces, blocage, bascule) : le reste décrit une cible. Les contraintes ont été relevées à cette date et sont à revérifier avant de s'appuyer dessus.

## Les trois espaces

| Espace | Réseau | Mémoire | Usage |
|---|---|---|---|
| **Tor** (par défaut) | Tor | Effacée à la fermeture | Recherches et sites sans compte |
| **Comptes** | Direct | Conservée | Services connectés depuis le hub : YouTube, Gmail, etc. |
| **Direct sans compte** | Direct | Effacée | Sites qui refusent Tor, seulement à la demande |

- Le hub est la page de nouvel onglet. « Connecter Google » y ouvre la vraie page de Google dans l'espace Comptes. Le navigateur garde la session, jamais le mot de passe.
- Tor et le direct tournent dans deux instances séparées du moteur, avec des dossiers de données distincts.
- L'interface affiche « Routé par Tor », pas « anonyme ».
- Une seule fenêtre réunit les onglets Comptes, éphémères et Tor (voir « Une fenêtre, deux moteurs »). Le navigateur s'ouvre sur le hub, une page locale.

- **Tor par défaut :** une recherche, une adresse tapée ou un lien venu d'un autre programme part sous Tor. Restent en direct les services Google, les sites autorisés, les appareils du réseau local (Tor ne peut pas les joindre) et une autre page du site déjà affiché. Pour un site qui refuse Tor, « + Direct » ouvre un onglet où tout ce qu'on tape reste en direct. Un favori s'ouvre dans l'espace où il a été gardé.

## Passer de Tor à Comptes

La décision se prend avant l'envoi de la moindre requête.

| Situation | Comportement |
|---|---|
| YouTube ouvert depuis le hub, un favori ou la barre d'adresse | Direct, sans question |
| Clic sur un lien YouTube dans une page Tor | Question la première fois, puis réglage choisi : demander, compte ou Tor |
| Page Tor qui redirige seule vers YouTube | Toujours une question, même en mode automatique |
| Sortie de YouTube vers un autre site | Nouvel onglet Tor, sans indiquer la page d'origine |
| Vidéo YouTube intégrée dans une page Tor | Reste sous Tor, sans compte. En cas d'échec, un bouton propose de l'ouvrir dans Comptes |
| « Se connecter avec Google » sur un autre site | Le site entier est rouvert dans Comptes, après accord |
| Recherche Google | Reste sous Tor et sans compte |

La règle est dans `src/bascule.rs`, sans dépendance au moteur. L'adresse passe d'une instance à l'autre par le canal décrit ci-dessous. Aucun cookie ni page d'origine ne passe, et l'adresse s'ouvre comme un lien venu d'un autre site, donc sans les cookies `SameSite=Strict`.

- **Services pris sous Tor :** YouTube et les sous-domaines Google à compte (Gmail, Drive, Docs, Agenda, etc.). La recherche Google n'en fait pas partie.
- **Rebond :** un service qui redirige aussitôt vers un site quelconque l'ouvre sous Tor, jamais en direct.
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

Le service Tor est un enfant de l'instance Tor : il dit son état sur sa sortie standard et s'arrête quand son entrée se ferme, donc aussi si le navigateur plante. Le coffre fait de même, avec des messages typés et de taille limitée : ses entrée et sortie standard ne sont reliées qu'au navigateur, donc aucun autre programme ne peut s'y connecter. Un canal nommé aurait demandé de vérifier l'appelant. La passerelle MCP, lancée par une autre application, en aura besoin.

## Une fenêtre, deux moteurs

L'instance Comptes tient la fenêtre et la barre d'onglets. Elle lance l'instance Tor au premier onglet Tor, et affiche sa fenêtre, sans bordure, sous la barre d'onglets commune (`src/moteur/greffe.rs`).

- **Rien ne change pour le réseau :** ce sont toujours deux processus, deux dossiers et deux réseaux. Réunir les deux dans un seul moteur, avec un proxy par contexte, a été écarté : le DNS et le trafic de fond de Chromium sont communs à tout le processus, donc une erreur suffirait à les faire sortir en direct.
- **Canal :** l'entrée et la sortie standard de l'instance Tor, sans port ouvert. Y passent des ordres d'affichage, les titres des onglets Tor et les adresses à ouvrir de l'autre côté, vérifiées à l'arrivée. Les titres restent en mémoire. L'instance Tor s'arrête quand son entrée se ferme.
- **Windows :** la fenêtre Tor est posée sur la fenêtre commune, qui la possède. En faire une fenêtre enfant a été essayé : la barre d'adresse et le menu n'y répondaient plus aux clics.
- **Linux :** la fenêtre Tor devient une fenêtre enfant X11. Le clavier passe par un relais, car le gestionnaire de fenêtres le redonne à la fenêtre commune à chaque clic, ce qui refermait les menus de la page Tor. Essayé avec Mutter (X11 et Wayland), KWin, Xfwm, Metacity et Openbox.
- **Wayland :** il ne permet pas d'afficher la fenêtre d'un autre processus. Le navigateur passe donc par XWayland, présent par défaut sur GNOME et KDE. Contrepartie : le système n'isole pas les frappes entre les applications X11, comme sous X11. Sans XWayland, Tor s'ouvre dans sa propre fenêtre.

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
| Stockage | Historique, favoris, réglages | Une base par profil, migrations testées |

## Technologies

| Besoin | Choix proposé | Statut |
|---|---|---|
| Moteur | CEF, canal Extended (156) | Utilisé au proto 1 |
| Bindings | [cef-rs](https://github.com/tauri-apps/cef-rs), version figée | Utilisé au proto 1 |
| Interface | Fenêtre CEF Views, style Alloy, commandes natives. Le hub, les favoris, l'historique, les téléchargements et les réglages sont des pages locales sans script | Utilisé au proto 1 |
| Stockage | SQLite via rusqlite, pour l'espace Comptes seul | Utilisé en V1. Sa version suit celle d'Arti : les deux lient la même bibliothèque SQLite |
| Blocage | [adblock-rust](https://github.com/brave/adblock-rust) (MPL-2.0), listes EasyList et EasyPrivacy épinglées dans `listes.json` | Utilisé. Listes [au choix en GPL 3 ou CC BY-SA 3.0](https://easylist.to/pages/licence.html), donc livrables avec attribution |
| Client Tor | [Arti](https://arti.torproject.org/FAQs) dans un programme à part, `tor/` | Utilisé au proto 2 |
| Mises à jour | [tough](https://github.com/awslabs/tough) 0.24, client TUF (MIT ou Apache-2.0) | Vérification écrite et testée (`maj/`), pas encore branchée |
| Licence du projet | GPL 3 ou ultérieure : les versions modifiées et distribuées restent libres, et elle va avec les licences de nos bibliothèques (MIT, Apache-2.0, BSD, MPL-2.0) | Proposée, modifiable par Guillaume tant que le dépôt est privé |
| Dépendances | cargo-deny, cargo-audit | Dès le premier code |
| Coffre | Format KeePass (KDBX 4), avec [keepass-rs](https://github.com/sseemayer/keepass-rs), dans un programme à part, `coffre/` | Branché, expérimental |
| IA | SDK MCP officiel en Rust, transport stdio | V3 |

## Contraintes vérifiées

**Moteur**
- La branche stable de CEF ne reçoit des correctifs qu'environ 2 semaines sur un cycle de 4. Le canal Extended couvre environ 8 semaines ([CEF](https://chromiumembedded.github.io/cef/branches_and_building)). Certains correctifs complexes [peuvent ne pas y être reportés](https://chromium.googlesource.com/chromium/src/+/lkgr/docs/process/release_cycle.md).
- Sous Windows, la sandbox impose [une DLL chargée par l'exécutable de CEF](https://chromiumembedded.github.io/cef/sandbox_setup) depuis la version 138.
- Ubuntu peut bloquer les espaces de noms utilisateur, d'où [un profil AppArmor à livrer](https://ubuntu.com/blog/ubuntu-23-10-restricted-unprivileged-user-namespaces).
- Deux contextes CEF différents ne partagent pas de processus de rendu ([en-tête CEF](https://github.com/chromiumembedded/cef/blob/master/include/cef_request_context.h)).
- H.264 et AAC sont absents des builds officiels de CEF : mesuré sur la version 156.0.35. VP9, AV1, Opus et MP3 sont présents. Les sites qui ne servent que du H.264 n'afficheront pas leurs vidéos. Les ajouter demande de compiler CEF nous-mêmes et de régler la question des brevets.
- Le pilote NVIDIA peut limiter les applications en arrière-plan (20 images par seconde dès que l'option est activée). Il compte notre processus graphique parmi elles, car la fenêtre appartient à un autre processus : les vidéos saccadent. Mesuré sur un PC avec une RTX 4060, avec le même défaut dans le `cefclient` officiel. Chrome et Edge y échappent, car le pilote les reconnaît à leur nom. Le réglage `0x1077A11A` à 0 dans une fiche à notre nom lève la limite : `outils/fiche-nvidia.ps1` la crée, une fois, en administrateur. Ce réglage n'est pas documenté par NVIDIA, une mise à jour du pilote peut donc le changer. Mettre le processus graphique dans celui de la fenêtre lève aussi la limite, mais retire sa sandbox : exclu. L'installateur de la V1 créera la fiche et la retirera à la désinstallation.
- Une fenêtre CEF n'accepte qu'une seule vue de style Chrome. Des onglets dans une même fenêtre imposent donc le style Alloy, sans les écrans de Chrome (permissions, extensions).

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

## Moteur livré

- L'application est compilée avec le crate `cef`, puis livrée avec la libcef épinglée dans `moteur.json`, plus récente et de la même branche. L'API de CEF est versionnée, et le démarrage échoue si elle ne correspond pas.
- La branche 156 reçoit des correctifs jusqu'au 4 janvier 2027. **Le passage à la 160 est à faire avant cette date.**
- Les archives de compilation et de livraison sont vérifiées par SHA-256. La première empreinte vient du site de CEF, qui ne signe pas ses fichiers.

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
| Icône de chaque site visité | Gardée : demandée au site lui-même, dans le contexte de l'onglet |

Dans la fenêtre Tor, tout passe par le proxy, trafic de fond compris : les mises à jour de composants (`update.googleapis.com`, `redirector.gvt1.com`) y sont demandées à travers Tor.

## Fonctions courantes (V1)

- **Pages internes :** `naviguateur://favoris/`, `historique/`, `telechargements/` et `reglages/` sont rendues en Rust, sans script. Les actions sont des formulaires. Un site ne peut ni les lire, ni les afficher chez lui, ni leur envoyer un formulaire : chacun porte un jeton secret, car une redirection 307 passe la barrière de Chromium (essai de bout en bout). Les onglets éphémères et la fenêtre Tor n'y ont pas accès.
- **Ce qui est écrit :** la base n'est ouverte que par la fenêtre Comptes. Un onglet éphémère n'y laisse rien. L'historique propre à Chromium est coupé, et son fichier est supprimé à l'arrêt. « Effacer l'historique » ne touche ni les cookies ni le cache.
- **Profils :** un profil est un dossier de données entier (`profils/1`, etc.), avec ses propres fenêtres Comptes et Tor, donc un navigateur séparé. Aucun code de séparation n'est à maintenir, au prix de la mémoire d'une instance de plus par profil ouvert. Un verrou dans le dossier dit que le profil est ouvert : il ne peut alors pas être effacé. Un profil ne protège pas d'une autre personne qui utilise la même session de l'ordinateur.
- **Réglages par service :** YouTube et les autres services Google peuvent avoir chacun leur choix (demander, Comptes, Tor). Sinon, ils suivent le réglage général. « Toujours » ne vaut que pour le service du lien.
- **Sites dangereux :** avant chaque navigation, le nom du site est cherché dans une liste publique gardée sur le PC. S'il y figure, un avertissement remplace la page et rien n'est envoyé au site. « Ouvrir quand même » vaut jusqu'à la fermeture du navigateur, et porte un jeton secret pour qu'un site ne puisse pas s'en servir. La liste est [Threat Intelligence Feeds de HaGeZi](https://github.com/hagezi/dns-blocklists) (GPL-3.0, 871 159 noms, refaite trois fois par jour), téléchargée par le navigateur et non livrée avec lui.
  - **Limite mesurée** le 24 décembre 2026 sur les 262 sites du flux public d'OpenPhish, qui n'est pas dans ses sources : 73 reconnus (28 %), contre 4 pour Phishing.Database. Un seul jour, un seul flux : c'est un ordre de grandeur. La protection aide, elle ne garantit rien.
  - **Non couvert :** les cadres intégrés dans une page, les adresses IP, une page piégée hébergée sur un service honnête, et la fenêtre Tor tant que la fenêtre Comptes n'a jamais été ouverte. La liste n'est pas signée : quelqu'un qui contrôlerait sa source pourrait bloquer ou débloquer des sites, rien de plus.
  - **Écarté :** Safe Browsing de Google, plus complet sans doute, mais qui demande une clé et envoie des empreintes partielles à Google.
- **Permissions :** la seule source de vérité est le réglage par site de Chromium. Sont demandés : caméra, micro, notifications, lecture du presse-papiers, téléchargements multiples et pop-ups. Une réponse se change dans le menu du site, à gauche de l'adresse. Sous Tor, tout est refusé sauf les pop-ups. Une caméra ou un micro accordés à un cadre intégré ne valent que pour cette fois.
- **Refusés sans demander :** la position (Chromium la demande à Google, qui refuse sans clé, et lui enverrait les réseaux Wi-Fi proches) et le partage d'écran (pas encore d'écran pour choisir la fenêtre).
- **Veille des onglets :** après 30 minutes par défaut, la page est détruite et l'onglet reste. Au retour, elle se recharge dans le même contexte. Le style Alloy n'offre pas la mise en veille de Chrome, qui garde l'état : le défilement, « Suivant » et le `sessionStorage` sont perdus. Restent éveillés : l'onglet affiché, ceux qui jouent un média, utilisent la caméra ou le micro, contiennent une saisie ou un téléchargement, préviennent avant leur fermeture (`beforeunload`), et ceux reliés à une pop-up.
- **Téléchargements :** l'emplacement est toujours demandé. Un téléchargement s'arrête quand son onglet se ferme, donc cette fermeture se confirme en fermant deux fois.

## Mises à jour signées

- **Fait :** le crate `maj` cherche une version plus récente et la télécharge. Ses essais prouvent qu'il refuse un paquet ou des métadonnées modifiés, une autre clé, une publication périmée et un retour à une ancienne version. Il n'est pas livré et rien ne l'appelle.
- **Une date limite signée** empêche de cacher une mise à jour en resservant l'ancienne publication. En échange, il faut signer de nouveau avant chaque échéance, même sans nouvelle version.
- **Installation :** le nouveau dossier est extrait à côté, puis échangé avec l'ancien par renommage. Si la nouvelle version ne démarre pas, l'ancienne est remise en place. Sous Linux dans `/opt`, le dossier appartient à root : le navigateur ne pourra que signaler la mise à jour.
- **À faire :** le brancher au démarrage du navigateur, quand aucune autre fenêtre n'est ouverte, retenir une version refusée pour ne pas la réessayer, et l'afficher dans l'interface. Si une nouvelle version a déjà converti la base de données avant d'échouer, l'ancienne devra savoir la lire. Pour publier, l'outil `tuftool` du même projet crée les clés et signe : nous n'écrivons pas cette partie.
- **Il faut Guillaume pour :** garder la clé de signature hors ligne, et choisir une adresse publique, car le dépôt est privé.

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
| Joindre au paquet les licences des bibliothèques Rust (celles de Chromium y sont déjà) | Avant toute distribution |
| Obligations européennes (CRA), à faire confirmer par un juriste | Avant toute distribution |
| Extensions tierces | Après la V3 |
