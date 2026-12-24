# Architecture

Synthèse du plan technique du 24 décembre 2026. Seul le proto 1 est codé (espace Comptes et espace éphémère, en direct) : le reste décrit une cible. Les contraintes ont été relevées à cette date et sont à revérifier avant de s'appuyer dessus.

## Les trois espaces

| Espace | Réseau | Mémoire | Usage |
|---|---|---|---|
| **Tor** (par défaut) | Tor | Effacée à la fermeture | Recherches et sites sans compte |
| **Comptes** | Direct | Conservée | Services connectés depuis le hub : YouTube, Gmail, etc. |
| **Direct sans compte** | Direct | Effacée | Sites qui refusent Tor, seulement à la demande |

- Le hub est la page de nouvel onglet. « Connecter Google » y ouvre la vraie page de Google dans l'espace Comptes. Le navigateur garde la session, jamais le mot de passe.
- Tor et le direct tournent dans deux instances séparées du moteur, avec des dossiers de données distincts.
- L'interface affiche « Routé par Tor », pas « anonyme ».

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

**Ce qui peut quand même relier les deux espaces :** une adresse unique fabriquée par un site, l'heure des visites, l'empreinte de la machine, un fichier téléchargé sous Tor puis ouvert dans une autre application. Le mode « sans demander » doit indiquer ce risque dans son réglage.

## Processus

| Processus | Rôle | N'a jamais accès à |
|---|---|---|
| Principal (Rust + CEF) | Fenêtres, contextes, politiques, permissions | La clé maître du coffre |
| Rendu, GPU, réseau (Chromium) | Affichage des sites | Coffre, règles |
| Instance Tor (proto 2) | Navigation routée par Tor | Profils directs |
| Service Tor (proto 2) | Client Tor, mis à jour à part | Contenu du navigateur |
| Mise à jour | Télécharge, vérifie, installe | Données de navigation |
| Coffre (V3) | Chiffrement, déverrouillage | Réseau |
| Passerelle MCP (V3) | Traduit MCP en actions autorisées | Cookies, coffre, protocole de débogage |

Les processus maison communiquent par canal local (named pipe sous Windows, socket Unix sous Linux), avec messages typés, vérification de l'appelant et taille limitée.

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
| Interface | Fenêtre CEF Views, style Alloy, commandes natives. Seul le hub est une page locale, sans script | Utilisé au proto 1 |
| Stockage | SQLite via rusqlite | Proposé |
| Blocage | [adblock-rust](https://github.com/brave/adblock-rust) (MPL-2.0) | Proposé, licences des listes à vérifier |
| Client Tor | [Arti](https://arti.torproject.org/FAQs), C tor en repli | À confirmer au proto 2 |
| Mises à jour | Métadonnées signées de type TUF | À concevoir |
| Dépendances | cargo-deny, cargo-audit | Dès le premier code |
| Coffre | Format KeePass (KDBX 4) plutôt que maison | À étudier en V3 |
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
- Essai de Guillaume sous Windows 11 : la connexion Google passe avec le mot de passe et survit au redémarrage. Avec une passkey, elle échoue. Cause probable, lue dans le code et pas encore reproduite : Chromium [n'affiche pas sa fenêtre de passkey](https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/webauthn/authenticator_request_dialog_view_controller_views.cc) (choix du téléphone, code QR) quand la page n'a pas de gestionnaire de boîtes de dialogue, ce qui serait le cas de nos onglets de style Alloy. Les passkeys enregistrées dans Windows Hello seul n'en ont pas besoin et pourraient marcher.
- Safe Browsing est [réservé à un usage non commercial](https://developers.google.com/safe-browsing/reference/Appropriate.Usage), sauf accord.

**Tor**
- Le projet Tor [déconseille](https://support.torproject.org/tbb/tbb-9) tout autre navigateur que Tor Browser.
- Avec SOCKS5, Chromium [résout les noms côté proxy et n'y relaie pas l'UDP](https://chromium.googlesource.com/chromium/src/+/HEAD/net/docs/proxy.md) : QUIC est désactivé, WebRTC bloqué ou limité au proxy.
- Chromium ne gère pas l'authentification SOCKS5 : il faut un port local par contexte pour séparer les circuits.
- Les adresses locales contournent le proxy par défaut : cette exception est à supprimer.
- Le bloqueur de Brave [a fait fuiter des requêtes DNS](https://www.eset.com/blog/en/home-topics/privacy-and-identity-protection/brave-browser-tor-mode-exposed-dark-web-activity/) en 2021 : un module annexe suffit à casser la protection.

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

L'espace Tor du proto 2 devra supprimer ou router toutes ces connexions.

## Modèle de menace

**Couvert :** site malveillant, traqueur, hameçonnage, extension abusive, page qui manipule l'assistant IA, vol du fichier de coffre, mise à jour falsifiée.

**Non couvert, à dire à l'utilisateur :** machine déjà infectée, administrateur malveillant, coffre déverrouillé sur un poste compromis, adversaire capable d'observer tout le réseau, faille inconnue de Chromium.

## Tests

- Isolation, sandbox et fuites Tor : rejouées à chaque mise à jour du moteur.
- Capture réseau au démarrage, au repos et en navigation. Une connexion inconnue bloque la version.
- Échecs provoqués : Tor coupé, disque plein, mise à jour interrompue ou falsifiée.
- Playwright sur des builds de test pour la navigation, les pop-ups et l'authentification.
- Benchmarks face à Chrome et Brave, même machine et mêmes sites, au moins dix passages, médiane et dispersion publiées.

## Décisions ouvertes

| Décision | Se tranche |
|---|---|
| CEF comme moteur définitif, selon la connexion Google et les codecs | Fin du proto 1 |
| Arti ou C tor, Tor par défaut | Proto 2 |
| Moteur de recherche par défaut (DuckDuckGo proposé) | Avant la V1 |
| Passkeys, sans doute par une fenêtre de connexion à part, de style Chrome | Avant la V1 |
| Protection contre l'hameçonnage | Avant la V1 |
| Licence open source du projet | Avant de rendre le dépôt public |
| Obligations européennes (CRA), à faire confirmer par un juriste | Avant toute distribution |
| Format du coffre | V3 |
| Extensions tierces | Après la V3 |
