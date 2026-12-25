//! Un profil est un dossier de données à lui seul : cookies, historique, favoris, réglages et Tor.
//! Chaque profil ouvert est un navigateur à part, donc rien ne peut passer de l'un à l'autre.
//!
//! Le profil principal est le dossier de données lui-même, les autres sont dans `profils/1`, etc.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use crate::adresse::nettoyer;

const DOSSIER: &str = "profils";
const NOM: &str = "nom.txt";
const VERROU: &str = "verrou";
const LONGUEUR: usize = 40;
/// Nom affiché du profil principal.
pub const PRINCIPAL: &str = "Principal";

pub struct Profil {
    /// 0 : le profil principal.
    pub numero: u32,
    pub nom: String,
    pub dossier: PathBuf,
}

/// Dossier principal, vu depuis n'importe quel profil.
pub fn base(racine: &Path) -> &Path {
    match racine.parent() {
        Some(parent) if parent.ends_with(DOSSIER) && numero(racine).is_some() => {
            parent.parent().unwrap_or(racine)
        }
        _ => racine,
    }
}

fn numero(dossier: &Path) -> Option<u32> {
    dossier.file_name()?.to_str()?.parse().ok()
}

/// Nom du profil de ce dossier, `None` pour le principal.
pub fn nom(racine: &Path) -> Option<String> {
    let numero = numero(racine).filter(|_| base(racine) != racine)?;
    let nom = fs::read_to_string(racine.join(NOM)).unwrap_or_default();
    let nom = nettoyer(nom.trim(), LONGUEUR);
    Some(if nom.is_empty() {
        format!("Profil {numero}")
    } else {
        nom
    })
}

/// Tous les profils, le principal en premier.
pub fn lister(racine: &Path) -> Vec<Profil> {
    let base = base(racine);
    let mut profils = vec![Profil {
        numero: 0,
        nom: PRINCIPAL.into(),
        dossier: base.into(),
    }];
    for entree in fs::read_dir(base.join(DOSSIER))
        .into_iter()
        .flatten()
        .flatten()
    {
        let dossier = entree.path();
        if let (Some(numero), Some(nom)) = (numero(&dossier), nom(&dossier)) {
            profils.push(Profil {
                numero,
                nom,
                dossier,
            });
        }
    }
    profils.sort_by_key(|p| p.numero);
    profils
}

/// Sans effet si le nom est vide.
pub fn creer(racine: &Path, nom: &str) -> io::Result<()> {
    let nom = nettoyer(nom.trim(), LONGUEUR);
    if nom.is_empty() {
        return Ok(());
    }
    let numero = lister(racine).last().map_or(0, |p| p.numero) + 1;
    let dossier = base(racine).join(DOSSIER).join(numero.to_string());
    fs::create_dir_all(&dossier)?;
    fs::write(dossier.join(NOM), nom)
}

/// Dit aux autres fenêtres que ce profil est ouvert, tant que le fichier rendu reste ouvert.
pub fn occuper(racine: &Path) -> io::Result<File> {
    let verrou = File::create(racine.join(VERROU))?;
    verrou.lock_shared()?;
    Ok(verrou)
}

/// Un profil ouvert, dans Comptes ou sous Tor. Dans le doute, il l'est : on ne l'effacera pas.
pub fn ouvert(dossier: &Path) -> bool {
    match File::open(dossier.join(VERROU)) {
        Ok(verrou) => !matches!(verrou.try_lock(), Ok(())),
        // Jamais ouvert depuis sa création.
        Err(erreur) => erreur.kind() != io::ErrorKind::NotFound,
    }
}

/// Efface toutes les données d'un profil fermé. Le principal ne s'efface pas.
pub fn supprimer(racine: &Path, numero: u32) -> io::Result<()> {
    let Some(profil) = lister(racine)
        .into_iter()
        .find(|p| p.numero == numero && numero != 0)
    else {
        return Ok(());
    };
    if ouvert(&profil.dossier) {
        return Err(io::Error::other("ce profil est ouvert"));
    }
    // Renommé d'abord : il disparaît de la liste même si un fichier résiste à l'effacement.
    let efface = profil.dossier.with_extension("efface");
    if efface.exists() {
        fs::remove_dir_all(&efface)?;
    }
    fs::rename(&profil.dossier, &efface)?;
    fs::remove_dir_all(efface)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stockage::tests::dossier;

    #[test]
    fn vie_d_un_profil() {
        let base = dossier("profils");
        creer(&base, " Travail\n").unwrap();
        creer(&base, "  ").unwrap();
        let travail = base.join("profils").join("1");
        assert_eq!(nom(&travail).as_deref(), Some("Travail"));
        assert_eq!(nom(&base), None);

        // Depuis un autre profil, la liste est la même.
        creer(&travail, "Perso").unwrap();
        let noms = |d: &Path| lister(d).into_iter().map(|p| p.nom).collect::<Vec<_>>();
        assert_eq!(noms(&base), ["Principal", "Travail", "Perso"]);
        assert_eq!(noms(&travail), noms(&base));

        let verrou = occuper(&travail).unwrap();
        assert!(ouvert(&travail) && !ouvert(&base.join("profils").join("2")));
        assert!(supprimer(&base, 1).is_err() && travail.exists());
        drop(verrou);
        supprimer(&base, 1).unwrap();
        supprimer(&base, 0).unwrap();
        assert!(!travail.exists() && base.exists());
        assert_eq!(noms(&base), ["Principal", "Perso"]);
    }
}
