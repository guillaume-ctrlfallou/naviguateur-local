# naviguateur

Navigateur de bureau local, gratuit et open source, pour Windows et Linux. L'application est écrite en Rust et s'appuie sur le moteur Chromium, via CEF.

L'idée : naviguer par Tor par défaut, et ouvrir en connexion directe les services où l'on est connecté (Google, YouTube, Gmail). Les deux espaces ne partagent ni cookies ni stockage.

**État : conception terminée, aucun code pour l'instant.** La prochaine étape est le proto 1.

| Document | Contenu |
|---|---|
| [Roadmap](docs/roadmap.md) | Proto 1, proto 2, V1, V2, V3 et leurs critères de réussite |
| [Architecture](docs/architecture.md) | Espaces, processus, modules, contraintes vérifiées, décisions ouvertes |
| [Cahier des charges](docs/cahier_des_charges_navigateur.md) | Vision produit d'origine |
| [CLAUDE.md](CLAUDE.md) | Règles de travail pour les agents |

« Routé par Tor » ne veut pas dire anonyme : ce navigateur masque l'adresse IP, sans offrir les protections de Tor Browser contre l'empreinte numérique.
