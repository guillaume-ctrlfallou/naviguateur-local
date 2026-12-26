# naviguateur

Navigateur de bureau local, gratuit et open source, pour Windows et Linux. L'application est écrite en Rust et s'appuie sur le moteur Chromium, via CEF.

L'idée : naviguer par Tor par défaut, et ouvrir en connexion directe les services où l'on est connecté (Google, YouTube, Gmail). Les deux espaces ne partagent ni cookies ni stockage.

**État : proto 2 en cours d'essai.** Une recherche ou une adresse tapée s'ouvre sous Tor. YouTube, les services Google, les services vidéo (Netflix, Twitch, etc.) et les sites que vous ajoutez dans Réglages passent en connexion directe, dans le même onglet et sans question : ils voient alors votre vraie adresse IP. La barre d'adresse dit toujours « Tor » ou « Direct ». À ne pas utiliser comme navigateur principal, ni quand votre sécurité dépend de l'anonymat : pour cela, utilisez Tor Browser.

## Essayer

**Windows 11 :** extraire tout le fichier zip, puis ouvrir `naviguateur.exe`. Windows peut afficher un avertissement, car le programme n'est pas signé.

**Linux :** extraire l'archive dans `/opt/naviguateur`. Les lignes AppArmor servent à Ubuntu, qui bloque sinon la sandbox :

```sh
sudo mkdir /opt/naviguateur
sudo tar -xzf naviguateur-linux64.tar.gz -C /opt/naviguateur --strip-components=1
sudo cp /opt/naviguateur/naviguateur.apparmor /etc/apparmor.d/naviguateur
sudo apparmor_parser -r /etc/apparmor.d/naviguateur
/opt/naviguateur/naviguateur
```

| Raccourci | Action |
|---|---|
| Ctrl+T, Ctrl+Maj+N | Nouvel onglet, nouvel onglet éphémère |
| Ctrl+W, Ctrl+Tab | Fermer, onglet suivant |
| Ctrl+L, Ctrl+R | Barre d'adresse, recharger |
| Alt+Gauche, Alt+Droite | Page précédente, page suivante |

Un onglet éphémère ne garde rien et ne voit pas les comptes connectés, mais il est en connexion directe.

Sous Tor, un clic vers un service Google passe en direct sans question. Une redirection ou un script, sans clic de votre part, demande toujours. La page Réglages permet de tout faire demander, ou de rester sous Tor. Les traqueurs connus sont bloqués dans tous les onglets.

La page de nouvel onglet, le hub, a une recherche au centre et un tableau de bord de vos sites, chacun sous Tor ou en direct. L'étoile de la barre y ajoute la page. Les onglets se déplacent à la souris et se rangent en groupes de couleur, qui reviennent en veille au démarrage. Un groupe fermé peut rester gardé dans le hub. Les adresses des onglets d'un groupe sont écrites sur le PC, Tor compris. Historique, téléchargements, mots de passe, profils et réglages sont dans le menu en haut à droite.

**Vidéos saccadées avec une carte NVIDIA :** clic droit sur `fiche-nvidia.ps1`, « Exécuter avec PowerShell », puis relancer le navigateur. Le script crée une fiche pour `naviguateur.exe` dans le pilote. Il demande les droits d'administrateur. Pour la retirer : `powershell -ExecutionPolicy Bypass -File fiche-nvidia.ps1 -Supprimer`.

## Documents

| Document | Contenu |
|---|---|
| [Roadmap](docs/roadmap.md) | Proto 1, proto 2, V1, V2, V3 et leurs critères de réussite |
| [Architecture](docs/architecture.md) | Espaces, processus, modules, contraintes vérifiées, décisions ouvertes |
| [Cahier des charges](docs/cahier_des_charges_navigateur.md) | Vision produit d'origine |
| [CLAUDE.md](CLAUDE.md) | Règles de travail pour les agents |

## Licence

[GPL version 3 ou ultérieure](LICENSE). Chacun peut utiliser, modifier et redistribuer ce navigateur ; une version modifiée et distribuée doit rester libre, avec son code. Chromium, CEF, les bibliothèques et les listes de blocage gardent leurs propres licences.

« Routé par Tor » ne veut pas dire anonyme : ce navigateur masque l'adresse IP, sans offrir les protections de Tor Browser contre l'empreinte numérique.
