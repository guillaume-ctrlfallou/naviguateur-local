# CLAUDE.md

Navigateur de bureau local (Windows et Linux), gratuit et open source : application en Rust, moteur Chromium via CEF. Tor par défaut, comptes en connexion directe. La langue de travail est le français.

## État

Proto 1 intégré à `main`. YouTube et la connexion Google par mot de passe marchent sur le PC de Guillaume. Il reste des essais sur un vrai PC (voir `docs/roadmap.md`), et la passkey est reportée avant la V1. Proto 2 demandé par Guillaume et en cours (Tor, blocage, bascule vers Comptes). Tor par défaut fait. V1 démarrée le 24 décembre 2026 à sa demande : ce qui est fait et ce qui reste est dans la roadmap. V3 commencée : Claude pilote ses propres onglets par MCP, et le coffre de mots de passe (`coffre/`) est branché dans l'espace Comptes. Les deux sont expérimentaux et restent à essayer sur un vrai PC. Nouveau design et Netflix (moteur d'Edge, Windows) intégrés. Hub avec tableau de bord, avatar, groupes d'onglets et thème sombre seul ajoutés, à essayer sur un vrai PC. Onglets et groupes déplacés à la souris, groupes fermés mais gardés dans le hub : à essayer sur un vrai PC. Veille intelligente des onglets ajoutée (trois restent éveillés), à éprouver à l'usage. Extensions du Chrome Web Store dans les onglets directs : à essayer sur un vrai PC. Mettre cette section à jour à chaque changement d'étape.

## À lire avant de travailler

1. `docs/roadmap.md` : étape en cours, périmètre et critères de réussite.
2. `docs/architecture.md` : conception, contraintes vérifiées et décisions encore ouvertes.
3. `docs/cahier_des_charges_navigateur.md` : vision d'origine.

En cas de contradiction, la roadmap et l'architecture l'emportent sur le cahier des charges, qui est plus ancien (son ordre des versions, par exemple, n'est plus valable).

## Règles non négociables

- La sécurité, la confidentialité et la maintenabilité passent avant tout. Aucune protection n'est retirée pour gagner en performance.
- La sandbox Chromium et Site Isolation restent actives. Le navigateur refuse de démarrer sans sandbox.
- Rien ne sort en direct de l'espace Tor. Si Tor tombe, la page affiche une erreur, sans repli.
- Un contexte ne change jamais de réseau ni d'identité. On en ouvre un autre, sans transférer cookies, stockage ni page d'origine.
- L'identité du navigateur est honnête : ne pas se faire passer pour Chrome.
- Aucun port de débogage ouvert dans une version distribuée.
- Aucune télémétrie. Toute connexion de fond du moteur est inventoriée et justifiée. Seule exception, acceptée par Guillaume : le moteur d'Edge pour les services vidéo de `src/video.rs`, qui ne démarre qu'après l'accord de l'utilisateur, service par service.
- Ne pas écrire de cryptographie maison.
- Une mise à jour n'est publiée qu'avec l'accord de Guillaume.

## Façon de travailler

- Rester dans le périmètre de l'étape en cours.
- Vérifier les contraintes d'une fonctionnalité dans une source à jour avant de la dire réalisable. Signaler ce qui n'est pas confirmé.
- Contester un choix technique, y compris ceux de Guillaume, quand il y a mieux.
- Un gain de performance s'annonce avec une mesure reproductible.
- Quand une décision ouverte est tranchée, mettre à jour `docs/architecture.md` dans le même changement.

## Pièges connus

- **Version de CEF :** ne pas prendre d'office la dernière version du crate `cef`. Elle peut viser une branche qui ne reçoit plus de correctifs. Vérifier d'abord le canal Extended.
- **Moteur livré :** le crate `cef` fixe l'API de compilation et a souvent des semaines de retard sur les correctifs. Le paquet embarque la libcef de `moteur.json`, plus récente, de la même branche.
- **Réponses par défaut du crate `cef` :** une méthode non écrite répond 0, même quand CEF répondrait oui. Sans `can_download` ou `can_resize`, les téléchargements sont annulés et la fenêtre est figée.
- **Chaînes de sortie CEF :** passer `CefString::from("")`. Avec `CefString::default()`, l'appel échoue sans explication.
- **Sandbox Windows :** depuis la version 138, l'application est une DLL chargée par le `bootstrap.exe` de CEF.
- **Sandbox Linux :** Ubuntu peut bloquer les espaces de noms utilisateur. Il faut livrer un profil AppArmor.
- **Vidéos saccadées sous NVIDIA :** la limite d'images en arrière-plan du pilote touche tout exécutable sans fiche à son nom, donc aussi une copie renommée. Voir `outils/fiche-nvidia.ps1`.
- **Tor :** Chromium ne gère pas l'authentification SOCKS5, et les adresses locales contournent le proxy par défaut.
- **Filtre de requêtes :** le contexte global de CEF n'accepte pas de `RequestContextHandler`, et il écrit sur le disque même sans `cache_path`. Passer par un contexte partagé (Comptes) ou en mémoire (Tor).
- **Clic droit :** CEF Views n'annonce pas le clic droit sur ses boutons. Un menu s'ouvre par un bouton visible.
- **Fenêtre commune :** la fenêtre Tor appartient à un autre processus. Toute action de `fenetre.rs` doit dire de quel côté elle s'exécute (`de_la_page`, `de_la_fenetre`). Sous Linux, elle impose X11.
- **Netflix, Twitch et autres services de `src/video.rs` :** l'onglet est affiché par un autre processus, avec le moteur d'Edge (`edge/`). Sous l'onglet, la page CEF existe encore : pour l'adresse affichée, utiliser `url_active()`.
- **Couleurs de la fenêtre :** Chromium remet les siennes à l'affichage et à chaque changement de thème. Passer par `Habillage`, que `colorer` applique de nouveau.
- **Boutons de la fenêtre :** un bouton cliqué prendrait le clavier et Chromium l'entourerait d'un cadre carré. Le délégué de chaque bouton appelle `habillage::reagir`, qui l'évite et anime le dessin confié à `animer`.
- **Souris sur la barre d'onglets :** CEF Views n'annonce pas les mouvements sur un bouton. `fenetre/glisser.rs` lit la position auprès du système tant que le bouton est enfoncé, puis avale le clic qui termine un déplacement.
- **Extensions :** Chromium ne voit pas nos onglets comme des onglets de fenêtre (`tabs.query` est vide). Il ajoute `chrome.tabs` après `on_context_created`, et sans `default_client` il ouvre ses propres fenêtres, qui bloquent l'arrêt.
- **rusqlite et Arti :** les deux lient la même bibliothèque SQLite, et Cargo n'en accepte qu'une. Monter rusqlite seulement avec Arti.
- **Pages internes :** une redirection 307 permet à un site d'y envoyer un formulaire, avec une origine nulle. Tout formulaire doit porter le jeton de `stockage.jeton()`.
- **`CefStringMultimap` du crate `cef` :** une copie est vide, donc les en-têtes confiés à `StreamResourceHandler` disparaissent sans erreur. Passer par `response.set_header_by_name`.
- **`transition_type()` du crate `cef` :** ne pas l'appeler. CEF y ajoute des drapeaux que l'énumération Rust ne connaît pas, ce qui est un comportement indéfini.

Les sources sont dans `docs/architecture.md`.

## Commandes

Prérequis : Rust, CMake, Ninja, Python 3.12 et Node 22. `.github/workflows/ci.yml` est la référence pour Windows (`--lib`, cible `windows64`).

```sh
export CEF_PATH="$HOME/cef"
python3 outils/empaqueter.py compilation --cible linux64 --dossier "$CEF_PATH"  # archive vérifiée
cargo fmt --all --check && cargo clippy --locked --workspace --all-targets -- -D warnings
LD_LIBRARY_PATH="$(dirname "$(find "$CEF_PATH" -name libcef.so -print -quit)")" cargo test --locked --workspace
python3 outils/empaqueter.py --test

# Version distribuée
cargo build --release --locked && cargo build --release --locked -p naviguateur-tor -p naviguateur-maj -p naviguateur-mcp -p naviguateur-coffre
python3 outils/empaqueter.py paquet --cible linux64 --binaires target/release --sortie dist

# Version d'essais : port de débogage, jamais distribuée
cargo build --release --locked --features essais --target-dir target-essais
cp target/release/naviguateur-{tor,maj,mcp,coffre} target-essais/release/
python3 outils/empaqueter.py paquet --cible linux64 --binaires target-essais/release --sortie dist-essais

# Essais de bout en bout, sans être root (la sandbox l'exige). Paquets xvfb et xdotool
xvfb-run -a node tests-e2e/essais.mjs dist-essais/naviguateur-linux64 dist/naviguateur-linux64
xvfb-run -a node tests-e2e/assistant.mjs dist-essais/naviguateur-linux64

# Fuites de la fenêtre Tor, en root (paquets iproute2, nftables et xvfb). Le navigateur tourne sous « nobody »
tests-e2e/fuites.sh dist-essais/naviguateur-linux64
```

Mémoire avec 8 onglets, en root sous Linux : `node tests-e2e/memoire.mjs DOSSIER_ESSAIS MODULES` (voir l'en-tête du fichier). `NAVIGUATEUR_ESSAI_VEILLE=1800,2` endort les onglets en trop après 2 secondes.

Passerelle MCP seule, sans CEF : `cargo test --locked -p naviguateur-mcp`. Réenregistrer ses pages piégées : `node mcp/tests/pieges/enregistrer.mjs CHROMIUM`.

Mettre à jour le moteur : `python3 outils/empaqueter.py epingler`, puis relancer les essais, fuites comprises. Mettre à jour les listes de blocage : `python3 outils/empaqueter.py listes`.
