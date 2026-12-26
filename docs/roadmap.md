# Roadmap

Étapes en cours : **proto 2** et **V1**, menées en parallèle à la demande de Guillaume pour approcher de la V3 avant le changement de moteur du 5 janvier 2027. Le code du proto 1 est intégré à `main`, une partie de ses essais sur un vrai PC reste à faire.

L'ordre et le contenu général des étapes viennent de Guillaume. Les critères de réussite et les chiffres sont des propositions à ajuster.

## Proto 1 : un navigateur qui marche

**Contenu :** fenêtre et onglets en Rust avec CEF, barre d'adresse, retour, rechargement, téléchargement simple, hub minimal (page de nouvel onglet), connexion Google. L'interface est volontairement basique.

**Critères de réussite**
- [ ] 20 sites courants fonctionnent, dont YouTube, Gmail et Google Docs. Les vidéos qui échouent faute de codec sont listées. *Le 25 décembre 2026, sans compte, sur une machine Windows de GitHub : 21 pages d'accueil sur 23 s'affichent. Reddit a refusé l'adresse du centre de données, Leboncoin a demandé une vérification. Le direct de Twitch ne se lit pas (H.264).*
- [ ] La sandbox est active sous Windows 11 et Ubuntu LTS, et le navigateur refuse de démarrer sans elle.
- [ ] La connexion Google va jusqu'au bout et survit à un redémarrage (fait) et à une mise à jour du moteur (à essayer). La passkey est reportée avant la V1.
- [x] Deux contextes ne partagent ni cookies ni stockage.
- [ ] Un nouveau build du moteur est intégré, testé et empaqueté en 48 h maximum.
- [ ] Le clavier, la haute résolution et un lecteur d'écran sont utilisables, sous X11 et Wayland pour Linux.

**Ce qui est vérifié automatiquement :** sandbox active et refus de démarrer sans elle, séparation des contextes, conservation de la session au redémarrage, pop-ups, deuxième instance, port de débogage absent de la version distribuée.

**Ce qui reste à essayer sur un vrai PC :** les 20 sites avec un compte, la haute résolution sous Windows (vue à 150 % sous Linux), le lecteur d'écran, Wayland.

**Déjà connu :** les vidéos H.264 et le son AAC ne passent pas (voir l'architecture). Le correcteur orthographique est coupé. La connexion Google marche avec un mot de passe ou la passkey d'un téléphone. Avec Windows Hello, un contournement est à essayer.

**Si Google refuse la connexion,** on s'arrête pour en parler avant le proto 2.

## Proto 2 : Tor, protections et bascule Google

**Contenu :** espace Tor dans une instance séparée, blocage des traqueurs, passage entre les espaces Tor et Comptes avec trois réglages (demander, compte, Tor).

**Critères de réussite**
- [ ] Aucune connexion directe ne sort de l'espace Tor : DNS, WebRTC, adresses locales, trafic de fond. La preuve est faite au niveau du système. *Sur le moteur 156 et Linux, avec un faux proxy : aucun paquet hors du proxy. À refaire sur la branche 160.*
- [x] Quand Tor est coupé en pleine navigation, la page affiche une erreur et rien ne part en direct.
- [ ] YouTube s'ouvre connecté depuis le hub (à essayer avec un vrai compte). Une redirection venue d'une page Tor demande toujours l'accord (fait).
- [x] Aucun cookie ne passe d'un espace à l'autre.
- [x] Les onglets Tor et Comptes sont dans la même fenêtre, sans réunir les deux moteurs.
- [ ] Le blocage couvre toutes les requêtes, y compris celles des service workers, et ne fait aucune requête DNS lui-même. *Fait, sauf les WebSockets : CEF ne les montre pas au filtre.*
- [x] La mémoire des deux instances est mesurée. L'objectif de performance de la V1 est fixé à partir de là.

**Mémoire mesurée** sous Linux, au repos sur l'accueil, sans carte graphique (mémoire partagée répartie entre les processus, deux passages) : 388 Mo avec Comptes seule, 519 Mo avec les deux fenêtres, sans compter le service Tor. Windows reste à mesurer.

Le résultat est comparé à Brave et à Tor Browser, sans promettre leur niveau. **Si le test de fuite échoue,** on en parle. La solution de repli proposée est d'ouvrir Tor Browser à part.

## V1 bêta : l'expérience d'un navigateur classique

**Contenu :** interface propre, favoris, historique, téléchargements, profils, permissions, anti-pop-up, mise en veille des onglets, réglages par service, mises à jour automatiques signées. Tor devient le mode par défaut une fois le test de fuite réussi.

**État**
- [x] Interface : onglets avec fermeture et icône, menu, zoom, recherche dans la page.
- [x] Nouveau design choisi par Guillaume : onglets en haut, toujours sombre (noir violacé, plus de thème clair), violet et trajet brisé pour Tor, rouge vif et trait droit pour la connexion directe.
- [x] Favoris, historique, téléchargements, permissions par site, pop-ups par site, veille des onglets.
- [x] Veille intelligente : trois onglets éveillés, position et « Suivant » retrouvés au réveil. Reste à vérifier sur une semaine d'usage que rien ne se perd.
- [x] Hub : recherche au centre et tableau de bord de sites, qui remplace la page des favoris. Chaque site choisit Tor ou la connexion directe.
- [x] En haut à droite du hub : profil et bouton « Se connecter », puis avatar et son menu quand une session Google existe.
- [x] Boutons dessinés, avec retour au survol et au clic.
- [x] Groupes d'onglets : puce repliable, onglets gardés et rouverts en veille, Tor compris.
- [x] Onglets et groupes déplacés à la souris. Groupe fermé mais gardé, à rouvrir depuis le hub.
- [x] Historique, téléchargements, mots de passe, profils, Claude et réglages dans le menu du bouton Réglages.
- [ ] À essayer sur un vrai PC : l'avatar après une vraie connexion Google, puis après une déconnexion.
- [ ] À essayer sur un vrai PC Windows : les groupes avec une page Tor affichée.
- [ ] À essayer sur un vrai PC : caméra et micro, notifications Windows, impression, lecteur d'écran.
- [x] Profils et réglages par service.
- [x] Avertissement avant un site dangereux, avec une liste publique gardée sur le PC. Elle reconnaît environ un faux site récent sur quatre (voir l'architecture).
- [ ] Mises à jour signées : branchées, avec retour à l'ancienne version si la nouvelle ne démarre pas. Il reste l'adresse publique et la clé (voir l'architecture), puis un essai sur un vrai PC Windows.
- [x] Tor par défaut pour ce qu'on tape et pour les liens venus d'autres programmes. Un seul « + » : un clic vers YouTube, un service Google, un service vidéo ou un site de la liste passe en direct à la même place, sans question.
- [ ] À essayer sur un vrai PC Windows : le passage de Tor au direct, puis « Retour ».
- [ ] Passkey Google sur un vrai PC.
- [ ] Netflix sous Windows, par le moteur d'Edge : intégré. Il reste à lire un film avec un compte dans le navigateur lui-même.
- [ ] Twitch, Kick et autres services vidéo par le même moteur : intégrés, avec un accord par service. Il reste à les essayer avec un compte.
- [ ] Non prévu pour l'instant, à décider : restauration des onglets hors groupe au démarrage, suggestions dans la barre d'adresse.

**Sortie quand :** les tests des protos passent à chaque version, après 4 semaines d'usage réel sans perte de données.

La V1 sort en bêta et affiche qu'elle n'a pas été auditée. Sans certificat, Windows peut afficher un avertissement à l'installation.

## V2 : confort

**Contenu :** panneau latéral, thèmes, tableau des ressources façon Opera GX, compte Microsoft, réglages fins par site.

**Sortie quand :** aucune perte de performance ou de protection face à la V1.

## V3 : mots de passe et IA

**Contenu :** gestionnaire de mots de passe local (coffre branché dans l'espace Comptes, expérimental), serveur MCP pour Claude, journal des actions et bouton d'arrêt. [Kitesurf](https://blog.cloudflare.com/kitesurf/) sert de référence pour la navigation par IA. Il ne remplace pas le moteur, car il ne gère ni la vidéo ni les longues sessions connectées.

**État**
- [x] Passerelle MCP, permissions, journal et arrêt, essayés avec des pages piégées face à un navigateur simulé (`mcp/`).
- [x] Branchement dans le navigateur : onglets de l'assistant, questions, bouton d'arrêt, page d'activation (menu ☰, Claude). Essayé de bout en bout avec des pages piégées.
- [ ] Essai avec Claude sur un vrai PC.
- [x] Extensions du Chrome Web Store dans les onglets directs, avancées à la demande de Guillaume le 25 décembre 2026 : installation, réglage, petites fenêtres (voir l'architecture pour leurs limites).
- [ ] Essai des extensions sur un vrai PC.

**Sortie quand :** les tests d'attaque et de pages piégées passent. Le gestionnaire de mots de passe reste marqué expérimental tant qu'il n'est pas audité, et sa publication est rediscutée avant.

## Plus tard, à rediscuter

Synchronisation chiffrée, H.264 et AAC dans notre moteur (TikTok, Facebook, Arte, Linux), Netflix sous Linux.
