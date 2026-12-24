//! Mise à jour signée (TUF) : recherche et téléchargement ici, installation dans `installation`.
//!
//! Le programme `naviguateur-maj` s'en sert. Le navigateur ne lit que les fichiers laissés ici : voir
//! `src/maj.rs`, à la racine du dépôt.

pub mod installation;

use installation::{modifiable, preparer, vider, voisin};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tough::{
    DefaultTransport, HttpTransportBuilder, Prefix, Repository, RepositoryLoader, TargetName,
};
use url::Url;

pub type Erreur = Box<dyn std::error::Error + Send + Sync>;

type Version = [u32; 3];

/// Résultat de la dernière recherche, dans le dossier `maj` des données : `a-jour`, `prete 1.2.3`,
/// `disponible 1.2.3` (dossier non modifiable), `refusee 1.2.3` ou `echec`.
pub const ETAT: &str = "etat.txt";
/// Dernière version qui n'a pas démarré sur ce PC.
pub const REFUSEE: &str = "refusee.txt";

/// Dossier contenu dans le paquet, et extension du paquet. Publié sous `naviguateur-linux64-1.2.3.tar.gz` :
/// la version est dans le nom, qui est signé, car `tuftool` ne sait pas l'écrire ailleurs.
const PAQUET: (&str, &str) = if cfg!(windows) {
    ("naviguateur-windows64", ".zip")
} else {
    ("naviguateur-linux64", ".tar.gz")
};

/// Une version plus récente, dont les signatures sont bonnes. Le fichier n'est pas encore là.
pub struct Nouvelle {
    depot: Repository,
    cible: TargetName,
    pub version: String,
}

/// `1.2.3`, sans rien d'autre : une version qu'on ne sait pas comparer ne s'installe pas.
fn lire_version(texte: &str) -> Option<Version> {
    let nombres: Vec<u32> = texte
        .split('.')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    nombres.try_into().ok()
}

/// Adresse de publication livrée avec le navigateur. Les signatures suffisent à la sécurité, mais
/// sans HTTPS le réseau verrait ce qui est demandé. En clair : cette machine seulement (essais).
pub fn adresse(texte: &str) -> Result<Url, Erreur> {
    let mut url = Url::parse(texte.trim())?;
    let locale = url.scheme() == "http" && url.host_str() == Some("127.0.0.1");
    if url.scheme() != "https" && !locale {
        return Err("l'adresse des mises à jour doit être en https".into());
    }
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path()));
    }
    Ok(url)
}

/// Cherche une version plus récente et la prépare à côté de `installation`, sans l'installer. Rend
/// la ligne à garder dans `ETAT`.
pub async fn actualiser(
    racine: &[u8],
    source: &Url,
    installation: &Path,
    donnees: &Path,
) -> Result<String, Erreur> {
    let etat = donnees.join("tuf");
    fs::create_dir_all(&etat)?;
    let actuelle = installation::version(installation)?;
    let Some(nouvelle) = chercher(racine, source, &etat, &actuelle).await? else {
        return Ok("a-jour".into());
    };
    let version = &nouvelle.version;
    if fs::read_to_string(donnees.join(REFUSEE)).is_ok_and(|v| v == *version) {
        return Ok(format!("refusee {version}"));
    }
    if !modifiable(installation) {
        return Ok(format!("disponible {version}"));
    }
    let prete = installation::version(&voisin(installation, ".nouveau"));
    if !prete.is_ok_and(|v| v == *version) {
        let recu = donnees.join("recu");
        vider(&recu)?;
        fs::create_dir(&recu)?;
        let archive = nouvelle.telecharger(&recu).await?;
        preparer(&archive, PAQUET.0, installation, version)?;
        vider(&recu)?;
    }
    Ok(format!("prete {version}"))
}

/// `racine` : clés de confiance, livrées avec le navigateur. `etat` : dossier où TUF retient ce
/// qu'il a déjà vu, pour refuser un retour en arrière.
pub async fn chercher(
    racine: &[u8],
    source: &Url,
    etat: &Path,
    actuelle: &str,
) -> Result<Option<Nouvelle>, Erreur> {
    // Par défaut, tout téléchargement de plus de 30 secondes est coupé : trop court pour le paquet.
    let http = HttpTransportBuilder::new().timeout(Duration::from_secs(3600));
    let depot = RepositoryLoader::new(&racine, source.join("metadata/")?, source.join("targets/")?)
        .transport(DefaultTransport::new_with_http_settings(http))
        .datastore(etat)
        .load()
        .await?;
    let paquets = depot.targets().signed.targets.keys();
    let (publiee, version, cible) = paquets
        .filter_map(|cible| {
            let reste = cible.resolved().strip_prefix(PAQUET.0)?;
            let version = reste.strip_prefix('-')?.strip_suffix(PAQUET.1)?;
            Some((lire_version(version)?, version.to_string(), cible.clone()))
        })
        .max_by_key(|paquet| paquet.0)
        .ok_or("aucun paquet pour ce système dans la publication")?;
    let actuelle = lire_version(actuelle).ok_or("version actuelle illisible")?;
    Ok((publiee > actuelle).then_some(Nouvelle {
        depot,
        cible,
        version,
    }))
}

impl Nouvelle {
    /// Télécharge dans `dossier`. Taille et empreinte sont comparées à celles qui sont signées.
    pub async fn telecharger(&self, dossier: &Path) -> Result<PathBuf, Erreur> {
        self.depot
            .save_target(&self.cible, dossier, Prefix::None)
            .await?;
        Ok(dossier.join(self.cible.resolved()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::signature::Ed25519KeyPair;
    use jiff::{Timestamp, ToSpan};
    use std::collections::HashMap;
    use std::num::NonZeroU64;
    use tough::editor::RepositoryEditor;
    use tough::editor::signed::{PathExists, SignedRole};
    use tough::key_source::{KeySource, LocalKeySource};
    use tough::schema::{KeyHolder, RoleKeys, RoleType, Root, Target};

    fn cible(version: &str) -> String {
        format!("{}-{version}{}", PAQUET.0, PAQUET.1)
    }

    /// Publication dans un dossier, avec une clé unique pour tous les rôles.
    struct Essai {
        dossier: PathBuf,
        racine: Vec<u8>,
    }

    fn un(n: u64) -> NonZeroU64 {
        NonZeroU64::new(n).unwrap()
    }

    fn dans(jours: i64) -> Timestamp {
        Timestamp::now() + (jours * 24).hours()
    }

    impl Essai {
        async fn neuf(nom: &str) -> Self {
            let dossier = std::env::temp_dir().join(format!("maj-{}-{nom}", std::process::id()));
            let _ = fs::remove_dir_all(&dossier);
            for sous_dossier in ["etat", "recu", "envoi"] {
                fs::create_dir_all(dossier.join(sous_dossier)).unwrap();
            }
            let paire = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
            fs::write(dossier.join("cle"), paire).unwrap();
            let mut essai = Self {
                dossier,
                racine: Vec::new(),
            };
            let cle = essai.cles()[0].as_sign().await.unwrap().tuf_key();
            let id = cle.key_id().unwrap();
            let role = RoleKeys {
                keyids: vec![id.clone()],
                threshold: un(1),
                _extra: HashMap::new(),
            };
            let racine = Root {
                spec_version: "1.0.0".into(),
                consistent_snapshot: true,
                version: un(1),
                expires: dans(365),
                keys: HashMap::from([(id, cle)]),
                roles: [
                    RoleType::Root,
                    RoleType::Snapshot,
                    RoleType::Targets,
                    RoleType::Timestamp,
                ]
                .map(|r| (r, role.clone()))
                .into(),
                _extra: HashMap::new(),
            };
            let holder = KeyHolder::Root(racine.clone());
            let signee = SignedRole::new(racine, &holder, &essai.cles(), &SystemRandom::new())
                .await
                .unwrap();
            essai.racine.clone_from(signee.buffer());
            fs::write(essai.dossier.join("racine.json"), &essai.racine).unwrap();
            essai
        }

        fn cles(&self) -> Vec<Box<dyn KeySource>> {
            vec![Box::new(LocalKeySource {
                path: self.dossier.join("cle"),
            })]
        }

        /// `numero` : version des métadonnées, distincte de celle du navigateur.
        async fn publier(&self, numero: u64, version: &str, expire: Timestamp) {
            let envoi = self.dossier.join("envoi");
            let nom = cible(version);
            let paquet = envoi.join(&nom);
            if !paquet.exists() {
                fs::write(&paquet, format!("paquet {version}")).unwrap();
            }
            let cible = Target::from_path(&paquet).await.unwrap();
            let mut depot = RepositoryEditor::new(self.dossier.join("racine.json"))
                .await
                .unwrap();
            depot.targets_version(un(numero)).unwrap();
            depot.targets_expires(dans(30)).unwrap();
            depot.snapshot_version(un(numero));
            depot.snapshot_expires(dans(30));
            depot.timestamp_version(un(numero));
            depot.timestamp_expires(expire);
            depot.add_target(nom.as_str(), cible).unwrap();
            let signe = depot.sign(&self.cles()).await.unwrap();
            for sous_dossier in ["metadata", "targets"] {
                let _ = fs::remove_dir_all(self.dossier.join(sous_dossier));
            }
            signe.write(self.dossier.join("metadata")).await.unwrap();
            signe
                .copy_targets(&envoi, self.dossier.join("targets"), PathExists::Fail)
                .await
                .unwrap();
        }

        async fn chercher(&self, actuelle: &str) -> Result<Option<Nouvelle>, Erreur> {
            let source = Url::from_directory_path(&self.dossier).unwrap();
            let etat = self.dossier.join("etat");
            chercher(&self.racine, &source, &etat, actuelle).await
        }

        fn alterer_paquet(&self) {
            for f in fs::read_dir(self.dossier.join("targets")).unwrap() {
                let chemin = f.unwrap().path();
                let mut octets = fs::read(&chemin).unwrap();
                octets[0] ^= 1;
                fs::write(chemin, octets).unwrap();
            }
        }

        /// Modifie le fichier publié dont le nom finit ainsi.
        fn alterer(&self, sous_dossier: &str, fin: &str, avant: &str, apres: &str) {
            let fichier = fs::read_dir(self.dossier.join(sous_dossier))
                .unwrap()
                .map(|f| f.unwrap().path())
                .find(|f| f.to_str().unwrap().ends_with(fin))
                .unwrap();
            let texte = fs::read_to_string(&fichier).unwrap();
            assert!(texte.contains(avant));
            fs::write(fichier, texte.replace(avant, apres)).unwrap();
        }
    }

    impl Drop for Essai {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dossier);
        }
    }

    #[tokio::test]
    async fn seule_une_version_plus_recente_est_proposee() {
        let e = Essai::neuf("recente").await;
        e.publier(1, "0.10.0", dans(7)).await;
        for actuelle in ["0.10.0", "0.10.1", "1.0.0"] {
            assert!(e.chercher(actuelle).await.unwrap().is_none(), "{actuelle}");
        }
        assert!(e.chercher("0.9").await.is_err());
        let nouvelle = e.chercher("0.9.9").await.unwrap().unwrap();
        assert_eq!(nouvelle.version, "0.10.0");
        let recu = nouvelle.telecharger(&e.dossier.join("recu")).await.unwrap();
        assert_eq!(fs::read_to_string(recu).unwrap(), "paquet 0.10.0");
    }

    #[tokio::test]
    async fn paquet_falsifie_refuse_et_non_garde() {
        let e = Essai::neuf("paquet").await;
        e.publier(1, "0.2.0", dans(7)).await;
        // Même taille : seule l'empreinte peut le voir.
        e.alterer("targets", &cible("0.2.0"), "paquet", "pirate");
        let recu = e.dossier.join("recu");
        let nouvelle = e.chercher("0.1.0").await.unwrap().unwrap();
        assert!(nouvelle.telecharger(&recu).await.is_err());
        assert!(!recu.join(cible("0.2.0")).exists());
    }

    #[tokio::test]
    async fn metadonnees_falsifiees_perimees_ou_d_une_autre_cle_refusees() {
        let e = Essai::neuf("metadonnees").await;
        e.publier(1, "0.2.0", dans(7)).await;
        let autre = Essai::neuf("autre-cle").await;
        autre.publier(1, "0.2.0", dans(7)).await;
        let source = Url::from_directory_path(&autre.dossier).unwrap();
        let etat = autre.dossier.join("etat");
        let resultat = chercher(&e.racine, &source, &etat, "0.1.0").await;
        assert!(resultat.is_err(), "signée par une autre clé");

        e.alterer("metadata", "targets.json", "0.2.0", "0.3.0");
        assert!(e.chercher("0.1.0").await.is_err());

        e.publier(2, "0.2.0", dans(-1)).await;
        assert!(e.chercher("0.1.0").await.is_err(), "publication figée");
    }

    #[tokio::test]
    async fn retour_en_arriere_refuse() {
        let e = Essai::neuf("retour").await;
        e.publier(2, "0.3.0", dans(7)).await;
        assert!(e.chercher("0.1.0").await.unwrap().is_some());
        // Ancienne publication, signée par la bonne clé, avec une faille déjà corrigée depuis.
        e.publier(1, "0.2.0", dans(7)).await;
        assert!(e.chercher("0.1.0").await.is_err());
    }

    #[test]
    fn adresse_en_https_seulement() {
        assert_eq!(
            adresse(" https://a.fr/maj\n").unwrap().as_str(),
            "https://a.fr/maj/"
        );
        assert!(adresse("http://127.0.0.1:8000/").is_ok());
        for refusee in ["http://a.fr/", "file:///tmp/", "a.fr", ""] {
            assert!(adresse(refusee).is_err(), "{refusee}");
        }
    }

    #[tokio::test]
    async fn preparee_a_cote_puis_plus_jamais_si_refusee() {
        let e = Essai::neuf("actualiser").await;
        let (envoi, donnees) = (e.dossier.join("envoi"), e.dossier.join("donnees"));
        let installation = e.dossier.join("navigateur");
        for (dossier, version) in [(&installation, "0.1.0"), (&envoi.join(PAQUET.0), "0.2.0")] {
            fs::create_dir_all(dossier.join("maj")).unwrap();
            fs::write(dossier.join("maj").join("version.txt"), version).unwrap();
        }
        let tar = if cfg!(windows) {
            r"C:\Windows\System32\tar.exe"
        } else {
            "/usr/bin/tar"
        };
        let mut creer = std::process::Command::new(tar);
        creer.arg("-cf").arg(envoi.join(cible("0.2.0"))).arg("-C");
        assert!(creer.arg(&envoi).arg(PAQUET.0).status().unwrap().success());
        fs::remove_dir_all(envoi.join(PAQUET.0)).unwrap();
        e.publier(1, "0.2.0", dans(7)).await;

        let source = Url::from_directory_path(&e.dossier).unwrap();
        let actualiser = || actualiser(&e.racine, &source, &installation, &donnees);
        assert_eq!(actualiser().await.unwrap(), "prete 0.2.0");
        let pret = voisin(&installation, ".nouveau");
        assert_eq!(installation::version(&pret).unwrap(), "0.2.0");
        assert_eq!(installation::version(&installation).unwrap(), "0.1.0");

        // Déjà prête : rien n'est téléchargé de nouveau.
        e.alterer_paquet();
        assert_eq!(actualiser().await.unwrap(), "prete 0.2.0");
        vider(&pret).unwrap();
        assert!(actualiser().await.is_err(), "paquet falsifié");
        assert!(!pret.exists());

        fs::write(donnees.join(REFUSEE), "0.2.0").unwrap();
        assert_eq!(actualiser().await.unwrap(), "refusee 0.2.0");
        fs::write(installation.join("maj").join("version.txt"), "0.2.0").unwrap();
        assert_eq!(actualiser().await.unwrap(), "a-jour");
    }
}
