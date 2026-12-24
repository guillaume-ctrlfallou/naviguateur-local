# Cahier des charges --- Navigateur privé, modulaire et pilotable par IA

**Statut :** vision produit et feuille de route initiale\
**Plateformes ciblées :** Windows et Linux\
**Langue de travail :** français\
**Principe directeur :** un navigateur local-first, respectueux de la
vie privée, sécurisé, personnalisable et extensible.

------------------------------------------------------------------------

## 1. Vision du produit

Créer un navigateur de bureau moderne qui combine :

-   La compatibilité web d'un navigateur basé sur Chromium.
-   Une interface familière, proche de Chrome, avec certaines
    possibilités de personnalisation inspirées d'Opera GX.
-   Une architecture principalement écrite en Rust pour les composants
    développés par le projet.
-   Une confidentialité renforcée par défaut, sans compte obligatoire
    auprès de l'éditeur.
-   Un fonctionnement local : les données du navigateur restent sur
    l'appareil, sauf lorsqu'une fonctionnalité en ligne est
    explicitement utilisée.
-   Un contrôle précis des permissions, des extensions, des sites et des
    assistants IA.
-   À terme, une intégration MCP/Playwright permettant à des assistants
    comme Claude de piloter le navigateur avec l'accord de
    l'utilisateur.

L'objectif n'est pas de promettre une navigation « invisible » ou
impossible à suivre. Le navigateur doit plutôt réduire le pistage,
limiter les fuites de données et rendre les choix de confidentialité
compréhensibles.

## 2. Principes fondamentaux

1.  **Local-first :** pas de compte éditeur obligatoire et pas de
    serveur propriétaire requis pour les fonctions essentielles.
2.  **Confidentialité par défaut :** limiter les traqueurs et les accès
    non nécessaires.
3.  **Sécurité sans compromis artificiel :** ne pas désactiver les
    protections de Chromium pour gagner quelques ressources.
4.  **Contrôle utilisateur :** permissions visibles, révocables et
    configurables.
5.  **Isolation :** séparer les profils, les sessions et les contextes
    réseau lorsque nécessaire.
6.  **Transparence :** indiquer clairement si un onglet utilise une
    connexion directe ou Tor, et si un compte est connecté.
7.  **Progressivité :** commencer par un socle fiable, puis ajouter les
    fonctions complexes.
8.  **Pas de promesse irréaliste :** Rust ne garantit pas à lui seul un
    navigateur plus rapide ou plus léger ; chaque gain doit être mesuré.

## 3. Plateformes et technologies envisagées

### 3.1 Plateformes

-   Windows
-   Linux

Une prise en charge d'autres systèmes pourra être étudiée
ultérieurement.

### 3.2 Langages et composants

-   **Rust :** application principale, gestion des profils, politiques
    de sécurité, permissions, intégrations, stockage local et futurs
    composants maison.
-   **Chromium / Blink / V8 :** moteur web initial afin de conserver une
    large compatibilité avec les sites modernes.
-   **CEF :** piste à évaluer pour intégrer Chromium dans l'application
    Rust.
-   **SQLite :** stockage local des paramètres et métadonnées lorsque
    pertinent.
-   **Coffre système :** intégration au gestionnaire sécurisé de secrets
    du système d'exploitation lorsque disponible.

Le moteur web ne doit pas être réécrit en Rust pour la première version.
Un moteur alternatif comme Servo peut être étudié à long terme, mais ne
constitue pas une dépendance du lancement.

### 3.3 Points techniques à valider avant de choisir définitivement la pile

-   Maturité et maintenance des bindings Rust de CEF.
-   Possibilités réelles de gestion de plusieurs contextes de navigation
    isolés.
-   Gestion des profils, des cookies et des sessions.
-   Compatibilité avec les extensions Chromium et les APIs nécessaires.
-   Maintien du sandbox Chromium et de Site Isolation.
-   Possibilité de mettre à jour Chromium rapidement et de façon sûre.
-   Consommation mémoire et CPU dans des scénarios réalistes.

Le choix final de la pile doit être confirmé par un prototype technique,
pas seulement par la facilité d'intégration apparente.

## 4. Interface et expérience utilisateur

L'interface doit rester simple et familière.

### Éléments envisagés

-   Barre d'adresse et de recherche.
-   Barre d'onglets unifiée.
-   Favoris et historique.
-   Gestionnaire de téléchargements.
-   Gestionnaire de profils.
-   Panneau latéral configurable.
-   Thèmes et personnalisation visuelle.
-   Tableau de bord des ressources : mémoire, CPU et activité des
    onglets.
-   Indicateurs de confidentialité et de connexion visibles.

L'inspiration d'Opera GX peut concerner la personnalisation, le panneau
latéral et les outils de suivi des ressources, sans reprendre
inutilement sa complexité.

## 5. Confidentialité et modes de navigation

### 5.1 Navigation privée par défaut

Le comportement souhaité est de privilégier un contexte privé pour les
nouvelles navigations, avec des règles configurables.

Le terme « privé » doit être défini précisément dans l'interface : il
peut désigner une session isolée, un stockage temporaire et un blocage
renforcé des traqueurs. Cela ne signifie pas automatiquement que le
trafic passe par Tor.

### 5.2 Connexion directe et Tor

L'interface doit distinguer deux états indépendants :

-   **Réseau :** connexion directe ou réseau Tor.
-   **Identité :** connecté à un compte ou non connecté.

Un onglet peut donc être en connexion directe sans être connecté à un
compte, ou utiliser Tor tout en étant connecté à un service. Dans ce
dernier cas, le service connaît l'identité utilisée.

### 5.3 Exemple de comportement par site

Lorsqu'un utilisateur ouvre YouTube depuis un contexte privé/Tor, le
navigateur pourrait proposer :

-   **Continuer en privé (Tor)**.
-   **Continuer avec mon compte** --- ouvrir un contexte direct isolé.

Les préférences par site pourront proposer : - Toujours demander. -
Toujours ouvrir en privé/Tor. - Toujours utiliser un contexte direct. -
Ne jamais proposer de connexion automatique.

Les choix doivent être modifiables dans les paramètres.

### 5.4 Isolation obligatoire

Si l'utilisateur choisit de se connecter à un service depuis une session
Tor :

-   Ne pas transformer silencieusement l'onglet Tor en onglet direct.
-   Ouvrir un nouveau contexte direct et isolé.
-   Ne transférer ni cookies, ni stockage local, ni session entre les
    deux contextes.
-   Afficher clairement le changement de contexte.
-   Ne jamais basculer automatiquement vers une connexion directe si Tor
    échoue.

### 5.5 Faisabilité de Tor

Un simple proxy Tor dans Chromium n'offre pas nécessairement les
protections anti-identification de Tor Browser. Tor Browser repose aussi
sur des adaptations spécifiques du navigateur et de son comportement.

La voie la plus prudente consiste à étudier une intégration de Tor
Browser comme moteur/processus distinct, ou une solution officiellement
maintenue offrant des garanties équivalentes. L'intégration de ses
onglets dans une barre unique est techniquement complexe et doit être
validée par un prototype.

Ne pas présenter un simple routage proxy comme équivalent à Tor Browser.

## 6. Blocage des publicités et des traqueurs

### Première étape

-   Protection contre les traqueurs connus.
-   Blocage des fenêtres intrusives.
-   Contrôles simples par site.
-   Possibilité de désactiver une protection pour un site précis.

### Évolution envisagée

Développer un bloqueur interne inspiré des fonctions d'AdGuard et
d'uBlock Origin, avec des composants écrits en Rust.

Fonctions possibles : - Listes de filtres maintenues et actualisées. -
Blocage des publicités et traqueurs. - Règles personnalisées. - Liste
des éléments bloqués. - Autorisation temporaire ou permanente par
site. - Importation de listes compatibles, après validation de leur
format et de leur sécurité.

Le bloqueur doit être conçu comme un composant du navigateur ou une
extension maison selon les contraintes techniques. Il ne faut pas
présumer qu'un bloqueur complet en Rust peut être ajouté sans adaptation
aux APIs du moteur Chromium.

## 7. Anti-pop-up et contrôle des liens

Le navigateur doit bloquer par défaut les fenêtres et ouvertures
intrusives, tout en laissant l'utilisateur décider.

### Menu contextuel sur un lien

Au clic droit sur un lien, proposer notamment :

-   Ouvrir dans cet onglet.
-   Ouvrir dans un nouvel onglet.
-   Ouvrir en arrière-plan.
-   Ouvrir dans une fenêtre séparée.
-   Bloquer ce lien ou ce type d'ouverture, lorsque cela est
    techniquement identifiable.

### Gestion des pop-ups

-   Bloquer les pop-ups non sollicités.
-   Afficher un indicateur lorsqu'un pop-up est bloqué.
-   Permettre d'afficher la liste des pop-ups bloqués.
-   Autoriser les pop-ups pour un site de confiance.
-   Retirer facilement une autorisation.
-   Conserver des règles par site.

Le navigateur doit éviter de bloquer les fenêtres légitimes nécessaires
à certains services, par exemple une authentification ou un paiement,
sans demander confirmation.

## 8. Réglages spécifiques à chaque site

Chaque site pourra disposer d'une fiche de réglages dédiée.

Exemples de réglages : - Mode réseau : direct ou Tor, selon les
capacités disponibles. - Politique de connexion au compte. - Pop-ups
autorisés ou bloqués. - Notifications. - Caméra et microphone. -
Localisation. - Presse-papiers, si l'API et le contexte le permettent. -
Cookies et stockage du site. - Protection contre les traqueurs. -
Lecture automatique des médias. - Accès aux téléchargements.

Les réglages par site doivent être visibles, compréhensibles et faciles
à réinitialiser.

## 9. Gestionnaire de mots de passe local

Un gestionnaire de mots de passe intégré fait partie des fonctionnalités
importantes du produit.

### 9.1 Fonctions prévues

-   Enregistrer les identifiants après une connexion, avec accord de
    l'utilisateur.
-   Proposer le remplissage automatique sur les sites compatibles.
-   Générer des mots de passe forts et uniques.
-   Rechercher et modifier les entrées enregistrées.
-   Supprimer et copier un identifiant ou un mot de passe.
-   Verrouiller automatiquement le coffre après une période
    d'inactivité.
-   Déverrouiller avec un mot de passe maître.
-   Utiliser la biométrie ou le mécanisme sécurisé du système si
    disponible.
-   Importer et exporter les données dans des formats documentés.
-   Prévoir plusieurs coffres ou une séparation par profil.

### 9.2 Stockage et chiffrement

-   Stocker le coffre localement par défaut.
-   Chiffrer les données sensibles au repos avec une bibliothèque
    cryptographique reconnue et maintenue.
-   Utiliser une dérivation de clé adaptée à partir du secret maître,
    avec paramètres documentés et calibrés.
-   Protéger les clés avec le coffre sécurisé du système lorsque
    possible.
-   Éviter de conserver les mots de passe en clair en mémoire plus
    longtemps que nécessaire.
-   Effacer les secrets temporaires de façon prudente, en tenant compte
    des limites réelles de la gestion mémoire.
-   Ne jamais envoyer les mots de passe aux serveurs de l'éditeur.

Les algorithmes et paramètres cryptographiques finaux doivent être
choisis après revue de sécurité. Des options comme AES-256-GCM ou
XChaCha20-Poly1305 peuvent être évaluées ; il ne faut pas implémenter sa
propre cryptographie.

### 9.3 Protection du remplissage automatique

-   Ne proposer les identifiants que pour le domaine attendu.
-   Éviter le remplissage automatique dans des iframes ou formulaires
    suspects.
-   Demander une confirmation pour les opérations sensibles.
-   Protéger le coffre contre les extensions non fiables.
-   Ne pas exposer les mots de passe aux assistants IA par défaut.
-   Exiger une permission explicite et limitée si une intégration
    autorisée doit agir sur un formulaire de connexion.

### 9.4 Synchronisation future

La synchronisation n'est pas nécessaire au lancement. Si elle est
ajoutée : - Elle doit être facultative. - Le chiffrement doit être
effectué côté client. - Le serveur ne doit pas pouvoir lire le contenu
du coffre. - L'utilisateur doit pouvoir continuer à utiliser le
gestionnaire sans compte ni synchronisation.

## 10. Extensions et permissions

Les extensions sont du code tiers et doivent être considérées comme
potentiellement risquées.

Principes : - Permissions minimales. - Affichage clair des permissions
demandées. - Contrôle de l'accès à tous les sites ou à certains sites. -
Possibilité de désactiver ou supprimer rapidement une extension. -
Alerte lors d'une demande de permission sensible. - Contrôle strict des
accès aux fichiers, au presse-papiers et aux données de navigation. -
Native Messaging désactivé ou soumis à une autorisation explicite. -
Indication des extensions actives et de leur consommation de ressources
lorsque possible.

Le sandbox réduit certains risques mais ne rend pas une extension
inoffensive. Une extension autorisée à lire les pages peut accéder à des
informations sensibles affichées sur ces pages.

## 11. Gestion des ressources et performances

Objectif : réduire l'usage de mémoire, CPU et énergie par rapport à des
navigateurs comparables, à fonctionnalités et scénarios équivalents.

Fonctions envisagées : - Suspension ou déchargement des onglets
inactifs. - Réactivation rapide des onglets. - Détection des onglets ou
extensions particulièrement consommateurs. - Limitation configurable de
certaines tâches en arrière-plan. - Tableau de bord mémoire/CPU. -
Réglages de performance simples.

La sécurité Chromium, le sandbox et Site Isolation doivent rester
activés. Les gains doivent être validés par des benchmarks
reproductibles avec les mêmes sites, onglets et extensions.

## 12. Intégration IA : MCP et Playwright

À terme, le navigateur doit pouvoir être piloté par des assistants IA
externes comme Claude, ainsi que par d'autres outils compatibles.

### 12.1 Objectif

Proposer une interface d'automatisation inspirée des capacités de
contrôle de navigateur de Claude dans Chrome, avec une architecture
ouverte et des permissions maîtrisées.

### 12.2 Composants envisagés

-   Serveur MCP local.
-   API d'automatisation.
-   Playwright installé et configuré pour les tests et les
    automatisations autorisées.
-   Documentation et exemples pour les assistants compatibles.
-   Gestionnaire de permissions dédié aux actions IA.

L'inspiration peut inclure les approches de Cloudflare Browser
Rendering/Browser Run, sans supposer que leur infrastructure ou leurs
services sont nécessaires au fonctionnement local du navigateur.

### 12.3 Actions possibles

Avec l'autorisation de l'utilisateur, l'assistant pourrait : - Ouvrir
une page et naviguer. - Créer, fermer et organiser des onglets. -
Cliquer sur des éléments. - Remplir des formulaires. - Lire le contenu
visible d'une page. - Résumer ou comparer des informations. - Effectuer
des tâches web répétitives. - Prendre des captures d'écran lorsque cela
est autorisé.

### 12.4 Permissions IA

L'accès de l'IA doit être limité et explicite.

Par défaut, l'assistant ne doit pas pouvoir : - Lire le coffre de mots
de passe. - Extraire les cookies ou jetons de session. - Lire les
fichiers locaux. - Accéder librement aux données d'autres profils. -
Effectuer des paiements ou actions irréversibles sans confirmation. -
Modifier les paramètres de sécurité sans autorisation.

Prévoir des niveaux de permission, par exemple : - Lecture de la page
courante. - Interaction avec la page courante. - Gestion des onglets. -
Accès à certains profils ou sites, après accord. - Confirmation
obligatoire avant les actions sensibles.

L'utilisateur doit pouvoir interrompre immédiatement une automatisation
et voir les actions effectuées.

## 13. Architecture logique envisagée

Architecture indicative, à confirmer par prototypage :

-   **Application Shell (Rust) :** fenêtre, interface, navigation,
    paramètres.
-   **Browser Core :** abstraction du moteur de rendu.
-   **Chromium/CEF :** moteur web initial.
-   **Profile & Context Manager :** profils, cookies, stockage, sessions
    et isolation.
-   **Network Policy Manager :** choix des contextes réseau et règles
    par site.
-   **Permission Broker :** autorisations pour les pages, extensions et
    assistants.
-   **Privacy & Content Blocking :** blocage des traqueurs, publicités
    et pop-ups.
-   **Password Vault :** coffre local chiffré.
-   **Resource Manager :** suivi et gestion des ressources.
-   **Automation Bridge :** MCP, Playwright et API locale.
-   **Local Data Store :** paramètres et données non sensibles, avec
    SQLite si adapté.

Les différents modules doivent communiquer par des interfaces
explicites. Les composants sensibles doivent être isolés autant que
possible.

## 14. Télémétrie, mises à jour et confiance

-   Pas de télémétrie obligatoire.
-   Si des statistiques sont proposées, elles doivent être facultatives,
    documentées et désactivées par défaut.
-   Les mises à jour du navigateur et du moteur doivent être signées et
    vérifiées.
-   Prévoir un processus rapide de mise à jour des correctifs de
    sécurité Chromium.
-   Publier une politique de confidentialité claire.
-   Documenter les données conservées localement et les éventuelles
    communications réseau.
-   Ne pas inclure de compte éditeur obligatoire.
-   Les services tiers (Google, Microsoft, etc.) restent utilisables
    avec leurs propres comptes, sans que cela implique un compte auprès
    de l'éditeur du navigateur.

## 15. Feuille de route proposée

### Phase 0 --- Recherche et prototypes techniques

-   Comparer les options Rust + Chromium/CEF.
-   Vérifier les bindings et leur maintenance.
-   Construire un prototype de fenêtre, d'onglets et de navigation.
-   Tester les profils et contextes isolés.
-   Vérifier les possibilités d'extensions.
-   Mesurer les performances de référence.
-   Étudier la faisabilité de Tor comme moteur ou processus distinct.
-   Définir le modèle de menace et les exigences de sécurité.

### Version 1 --- Socle du navigateur

-   Application Windows et Linux.
-   Interface simple et familière.
-   Chromium intégré.
-   Onglets, favoris, historique et téléchargements.
-   Profils locaux.
-   Permissions web.
-   Protection anti-pop-up de base.
-   Réglages de confidentialité essentiels.
-   Gestionnaire de mots de passe local dans sa version essentielle.
-   Pas de compte obligatoire ni de télémétrie obligatoire.

### Version 2 --- Confidentialité avancée

-   Règles de confidentialité par site.
-   Contextes de navigation isolés.
-   Étude et prototype de l'intégration Tor.
-   Choix direct/Tor visible.
-   Règles de connexion par service.
-   Contrôle plus fin des permissions.
-   Tableau de bord des ressources.

### Version 3 --- Protection de contenu

-   Bloqueur maison de publicités et de traqueurs.
-   Listes de filtres.
-   Règles personnalisées.
-   Tableau de bord des éléments bloqués.
-   Amélioration du contrôle des pop-ups et des redirections.

### Version 4 --- Automatisation et IA

-   API locale d'automatisation.
-   Intégration Playwright.
-   Serveur MCP local.
-   Connexion à Claude et à d'autres assistants compatibles.
-   Permissions détaillées et journal des actions IA.
-   Confirmation des actions sensibles.

### Évolutions ultérieures

-   Synchronisation chiffrée facultative.
-   Gestionnaire de mots de passe enrichi.
-   Moteur alternatif ou composants Rust supplémentaires si leur
    maturité le permet.
-   Personnalisation avancée de l'interface.
-   Fonctionnalités supplémentaires selon les retours des utilisateurs.

## 16. Risques et points de vigilance

  -----------------------------------------------------------------------
  Sujet                   Risque                  Réponse prévue
  ----------------------- ----------------------- -----------------------
  Chromium/CEF            Intégration Rust        Prototype avant
                          complexe ou bindings    décision définitive
                          insuffisamment mûrs     

  Extensions              Accès à des données     Permissions minimales,
                          sensibles               isolation et révocation

  Tor                     Confondre proxy Tor et  Moteur/processus Tor
                          protections de Tor      dédié à étudier
                          Browser                 

  Routage par onglet      Isolation réseau        Contextes distincts et
                          difficile dans un même  validation technique
                          moteur/profil           

  Performance             Rust ne garantit pas    Benchmarks
                          une consommation        reproductibles
                          inférieure              

  Mots de passe           Vol du coffre ou        Chiffrement,
                          remplissage sur un faux vérification du
                          site                    domaine, revue de
                                                  sécurité

  IA                      Actions non voulues ou  Permissions limitées,
                          fuite de données        confirmations et arrêt
                                                  immédiat

  Mises à jour            Retard de correctifs    Processus de mise à
                          Chromium                jour prioritaire et
                                                  vérifié
  -----------------------------------------------------------------------

## 17. Critères de réussite

Le projet progresse si :

-   Les sites modernes fonctionnent correctement.
-   Les données du navigateur restent locales par défaut.
-   Les profils et contextes sont réellement isolés.
-   L'utilisateur comprend clairement le mode réseau et l'état de
    connexion.
-   Les pop-ups intrusifs sont bloqués sans casser les usages légitimes.
-   Le gestionnaire de mots de passe protège correctement les secrets.
-   Les extensions disposent de permissions compréhensibles et
    révocables.
-   Les performances sont mesurées et compétitives.
-   Les assistants IA ne peuvent agir que dans les limites autorisées.
-   Les mises à jour de sécurité sont distribuées rapidement.

## 18. Décisions à prendre avant le développement

1.  Confirmer la pile Chromium/CEF après un prototype Rust.
2.  Définir le modèle de menace et les objectifs de confidentialité.
3.  Décider si la première version inclut uniquement des sessions
    privées locales ou une véritable intégration Tor.
4.  Définir précisément les profils et les contextes réseau.
5.  Choisir la stratégie d'extensions compatible avec la pile retenue.
6.  Définir les formats d'import/export du gestionnaire de mots de
    passe.
7.  Déterminer le périmètre initial du MCP et les permissions accordées
    à l'IA.
8.  Fixer des scénarios de benchmark et de tests de sécurité.

------------------------------------------------------------------------

## Résumé

Le projet vise un navigateur de bureau **local-first, principalement
développé en Rust et basé initialement sur Chromium**, qui associe
compatibilité, confidentialité, sécurité et contrôle utilisateur.

Le socle doit d'abord être fiable : navigation, profils, permissions,
anti-pop-up et coffre de mots de passe local. Les fonctions plus
complexes --- Tor réellement intégré, bloqueur maison avancé, réglages
détaillés par site et contrôle IA via MCP/Playwright --- seront ajoutées
progressivement après validation technique.

**Règle centrale :** le navigateur et ses assistants doivent agir pour
l'utilisateur, jamais à son insu.
