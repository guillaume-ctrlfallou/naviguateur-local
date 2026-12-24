//! État des mises à jour. La recherche, la vérification et l'échange des dossiers sont faits par un
//! programme à part, `naviguateur-maj` : ici, on ne lit que les fichiers qu'il laisse.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::profils;

const JOUR: Duration = Duration::from_secs(24 * 3600);
const VERSION: &str = "maj/version.txt";

#[derive(PartialEq, Eq, Debug)]
pub enum Etat {
    /// Paquet livré sans clé ni adresse : aucune connexion.
    Inactive,
    Jamais,
    AJour,
    /// Vérifiée et extraite à côté : il reste à redémarrer.
    Prete(String),
    /// Le dossier du navigateur n'est pas modifiable, `/opt` par exemple.
    Disponible(String),
    /// Elle n'a pas démarré sur ce PC : l'ancienne a été remise.
    Refusee(String),
    Echec,
}

/// Dossier du navigateur.
pub fn installation() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.into())
}

/// Commun à tous les profils, qui partagent le même navigateur.
pub fn donnees(racine: &Path) -> PathBuf {
    profils::base(racine).join("maj")
}

fn active(installation: &Path) -> bool {
    ["racine.json", "adresse.txt"]
        .iter()
        .all(|f| installation.join("maj").join(f).is_file())
}

fn version(dossier: &Path) -> Option<String> {
    Some(
        fs::read_to_string(dossier.join(VERSION))
            .ok()?
            .trim()
            .into(),
    )
}

fn nombres(version: &str) -> Option<Vec<u32>> {
    version.split('.').map(|n| n.parse().ok()).collect()
}

pub fn etat(installation: &Path, racine: &Path) -> Etat {
    if !active(installation) {
        return Etat::Inactive;
    }
    let Ok(ligne) = fs::read_to_string(donnees(racine).join("etat.txt")) else {
        return Etat::Jamais;
    };
    let (mot, trouvee) = ligne.split_once(' ').unwrap_or((&ligne, ""));
    if mot == "a-jour" {
        return Etat::AJour;
    }
    let (Some(numero), Some(actuelle)) = (
        nombres(trouvee),
        version(installation).as_deref().and_then(nombres),
    ) else {
        return Etat::Echec;
    };
    if numero <= actuelle {
        // Installée depuis la recherche.
        return Etat::AJour;
    }
    let mut pret = installation.as_os_str().to_owned();
    pret.push(".nouveau");
    match mot {
        "prete" if version(Path::new(&pret)).as_deref() == Some(trouvee) => {
            Etat::Prete(trouvee.into())
        }
        "disponible" => Etat::Disponible(trouvee.into()),
        "refusee" => Etat::Refusee(trouvee.into()),
        _ => Etat::Echec,
    }
}

/// Temps écoulé depuis la dernière recherche. Une date dans le futur ne compte pas.
pub fn age(racine: &Path) -> Option<Duration> {
    let date: SystemTime = fs::metadata(donnees(racine).join("etat.txt"))
        .and_then(|m| m.modified())
        .ok()?;
    date.elapsed().ok()
}

pub fn a_chercher(installation: &Path, racine: &Path) -> bool {
    active(installation) && age(racine).is_none_or(|a| a >= JOUR)
}

/// Le dossier ne s'échange pas tant qu'un autre profil s'en sert.
pub fn autre_profil_ouvert(racine: &Path) -> bool {
    profils::lister(racine)
        .iter()
        .any(|p| p.dossier != racine && profils::ouvert(&p.dossier))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stockage::tests::dossier;

    #[test]
    fn lecture_de_l_etat() {
        let base = dossier("maj");
        let (navigateur, racine) = (base.join("navigateur"), base.join("donnees"));
        let nouveau = base.join("navigateur.nouveau");
        for d in [&navigateur, &nouveau, &racine] {
            fs::create_dir_all(d.join("maj")).unwrap();
        }
        fs::write(navigateur.join(VERSION), "0.9.0\n").unwrap();
        fs::write(nouveau.join(VERSION), "0.10.0\n").unwrap();
        fs::write(navigateur.join("maj/racine.json"), "").unwrap();
        // Il manque l'adresse.
        assert_eq!(etat(&navigateur, &racine), Etat::Inactive);
        assert!(!a_chercher(&navigateur, &racine));
        fs::write(navigateur.join("maj/adresse.txt"), "").unwrap();
        assert_eq!(etat(&navigateur, &racine), Etat::Jamais);
        assert!(a_chercher(&navigateur, &racine));

        for (ligne, attendu) in [
            ("a-jour", Etat::AJour),
            ("prete 0.10.0", Etat::Prete("0.10.0".into())),
            // Le dossier préparé n'est pas celui-là.
            ("prete 0.11.0", Etat::Echec),
            ("prete 0.9.0", Etat::AJour),
            ("disponible 0.10.0", Etat::Disponible("0.10.0".into())),
            ("refusee 0.10.0", Etat::Refusee("0.10.0".into())),
            ("echec", Etat::Echec),
            ("prete <b>", Etat::Echec),
            ("", Etat::Echec),
        ] {
            fs::write(racine.join("maj/etat.txt"), ligne).unwrap();
            assert_eq!(etat(&navigateur, &racine), attendu, "{ligne}");
        }
        assert!(!a_chercher(&navigateur, &racine), "une fois par jour");
        // Un profil partage la recherche du navigateur.
        assert!(!a_chercher(&navigateur, &racine.join("profils").join("1")));
    }
}
