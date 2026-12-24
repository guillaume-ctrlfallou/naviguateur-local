//! Mise à jour signée (TUF) : recherche et téléchargement ici, installation dans `installation`.
//!
//! Rien n'appelle encore ce code : il manque la clé de Guillaume et l'adresse de publication.

pub mod installation;

use std::path::{Path, PathBuf};
use tough::{Prefix, Repository, RepositoryLoader, TargetName};
use url::Url;

pub type Erreur = Box<dyn std::error::Error + Send + Sync>;

type Version = [u32; 3];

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

/// `racine` : clés de confiance, livrées avec le navigateur. `etat` : dossier où TUF retient ce
/// qu'il a déjà vu, pour refuser un retour en arrière. `cible` : nom du paquet de cette machine.
pub async fn chercher(
    racine: &[u8],
    source: &Url,
    etat: &Path,
    cible: &str,
    actuelle: &str,
) -> Result<Option<Nouvelle>, Erreur> {
    let depot = RepositoryLoader::new(&racine, source.join("metadata/")?, source.join("targets/")?)
        .datastore(etat)
        .load()
        .await?;
    let cible = TargetName::new(cible)?;
    let version = depot
        .targets()
        .signed
        .targets
        .get(&cible)
        .and_then(|c| c.custom.get("version")?.as_str())
        .ok_or("paquet absent de la publication")?
        .to_string();
    let publiee = lire_version(&version).ok_or("version publiée illisible")?;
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
    use std::fs;
    use std::num::NonZeroU64;
    use tough::editor::RepositoryEditor;
    use tough::editor::signed::{PathExists, SignedRole};
    use tough::key_source::{KeySource, LocalKeySource};
    use tough::schema::{KeyHolder, RoleKeys, RoleType, Root, Target};

    const CIBLE: &str = "naviguateur-linux64.tar.gz";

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
            let paquet = envoi.join(CIBLE);
            fs::write(&paquet, format!("paquet {version}")).unwrap();
            let mut cible = Target::from_path(&paquet).await.unwrap();
            cible.custom.insert("version".into(), version.into());
            let mut depot = RepositoryEditor::new(self.dossier.join("racine.json"))
                .await
                .unwrap();
            depot.targets_version(un(numero)).unwrap();
            depot.targets_expires(dans(30)).unwrap();
            depot.snapshot_version(un(numero));
            depot.snapshot_expires(dans(30));
            depot.timestamp_version(un(numero));
            depot.timestamp_expires(expire);
            depot.add_target(CIBLE, cible).unwrap();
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
            chercher(&self.racine, &source, &etat, CIBLE, actuelle).await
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
        e.alterer("targets", CIBLE, "paquet", "pirate");
        let recu = e.dossier.join("recu");
        let nouvelle = e.chercher("0.1.0").await.unwrap().unwrap();
        assert!(nouvelle.telecharger(&recu).await.is_err());
        assert!(!recu.join(CIBLE).exists());
    }

    #[tokio::test]
    async fn metadonnees_falsifiees_perimees_ou_d_une_autre_cle_refusees() {
        let e = Essai::neuf("metadonnees").await;
        e.publier(1, "0.2.0", dans(7)).await;
        let autre = Essai::neuf("autre-cle").await;
        autre.publier(1, "0.2.0", dans(7)).await;
        let source = Url::from_directory_path(&autre.dossier).unwrap();
        let etat = autre.dossier.join("etat");
        let resultat = chercher(&e.racine, &source, &etat, CIBLE, "0.1.0").await;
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
}
