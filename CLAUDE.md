# CLAUDE.md

Navigateur de bureau local (Windows et Linux), gratuit et open source : application en Rust, moteur Chromium via CEF. Tor par défaut, comptes en connexion directe. La langue de travail est le français.

## État

Aucun code pour l'instant. **Le proto 1 ne démarre que lorsque Guillaume le demande.** Mettre cette section à jour à chaque changement d'étape.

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
- Aucune télémétrie. Toute connexion de fond du moteur est inventoriée et justifiée.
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
- **Sandbox Windows :** depuis la version 138, l'application est une DLL chargée par le `bootstrap.exe` de CEF.
- **Sandbox Linux :** Ubuntu peut bloquer les espaces de noms utilisateur. Il faut livrer un profil AppArmor.
- **Tor :** Chromium ne gère pas l'authentification SOCKS5, et les adresses locales contournent le proxy par défaut.

Les sources sont dans `docs/architecture.md`.

## Commandes

Aucune pour l'instant. À remplir avec le proto 1 : compiler, lancer, tester, vérifier.
