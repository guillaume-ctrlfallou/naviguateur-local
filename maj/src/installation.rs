//! Remplace le dossier du navigateur par une version déjà vérifiée, et remet l'ancienne si la
//! nouvelle ne démarre pas. Les données de navigation sont ailleurs et ne sont pas touchées.
//!
//! À lancer depuis une copie placée hors du dossier : Windows refuse de déplacer un programme ouvert.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::{ETAT, REFUSEE};

const VERSION: &str = "maj/version.txt";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Resultat {
    Installee,
    /// La nouvelle version n'a pas démarré : l'ancienne est de nouveau en place.
    Annulee,
}

/// `dossier.suffixe`, à côté : un renommage n'est instantané que sur le même disque.
pub fn voisin(dossier: &Path, suffixe: &str) -> PathBuf {
    let mut nom = dossier.as_os_str().to_owned();
    nom.push(suffixe);
    nom.into()
}

/// Version du navigateur de ce dossier, écrite par `empaqueter.py`.
pub fn version(dossier: &Path) -> io::Result<String> {
    Ok(fs::read_to_string(dossier.join(VERSION))?.trim().into())
}

/// Vrai si on peut poser un dossier à côté, donc aussi renommer celui-ci. Faux dans `/opt`.
pub fn modifiable(dossier: &Path) -> bool {
    let essai = voisin(dossier, ".essai");
    fs::create_dir(&essai).is_ok() && fs::remove_dir(essai).is_ok()
}

/// Extrait le paquet vérifié à côté de `dossier`. L'archive contient un seul dossier, `racine`, et
/// doit porter la version annoncée : sinon la même mise à jour reviendrait sans fin.
pub fn preparer(archive: &Path, racine: &str, dossier: &Path, attendue: &str) -> io::Result<()> {
    let (travail, pret) = (voisin(dossier, ".extrait"), voisin(dossier, ".nouveau"));
    vider(&travail)?;
    // D'abord : un effacement interrompu ne doit pas laisser un dossier qui semble installable.
    match fs::remove_file(pret.join(VERSION)) {
        Err(erreur) if erreur.kind() != io::ErrorKind::NotFound => return Err(erreur),
        _ => vider(&pret)?,
    }
    fs::create_dir_all(&travail)?;
    // Présent dans Windows depuis la version 1803, où il lit aussi les zip. Chemin complet : un
    // `tar` déposé dans un dossier du PATH ne doit pas servir.
    let tar = match std::env::var_os("SystemRoot") {
        Some(windows) if cfg!(windows) => Path::new(&windows).join("System32").join("tar.exe"),
        _ => "/usr/bin/tar".into(),
    };
    let etat = Command::new(tar)
        .args(["--no-same-owner", "-xf"])
        .arg(archive)
        .arg("-C")
        .arg(&travail)
        .status()?;
    if !etat.success() {
        return Err(io::Error::other(format!("extraction impossible ({etat})")));
    }
    if version(&travail.join(racine))? != attendue {
        return Err(io::Error::other("le paquet n'a pas la version annoncée"));
    }
    // Renommé seulement une fois complet : `.nouveau` est toujours installable.
    fs::rename(travail.join(racine), &pret)?;
    vider(&travail)
}

/// `demarre` lance la version en place et dit si elle a démarré. `patience` : temps laissé aux
/// fenêtres encore ouvertes pour se fermer.
pub fn installer(
    dossier: &Path,
    patience: Duration,
    demarre: impl FnOnce() -> bool,
) -> io::Result<Resultat> {
    let (pret, ancien) = (voisin(dossier, ".nouveau"), voisin(dossier, ".ancien"));
    if !pret.is_dir() {
        return Err(io::ErrorKind::NotFound.into());
    }
    vider(&ancien)?;
    // shortcut: une coupure de courant entre ces deux renommages laisse le navigateur dans
    // `.ancien`. Passer à un lanceur fixe et un dossier par version si cela arrive.
    deplacer(dossier, &ancien, patience)?;
    if let Err(erreur) = deplacer(&pret, dossier, patience) {
        deplacer(&ancien, dossier, patience)?;
        return Err(erreur);
    }
    if demarre() {
        // Au pire, l'ancienne version prend de la place jusqu'à la mise à jour suivante.
        let _ = vider(&ancien);
        return Ok(Resultat::Installee);
    }
    let refuse = voisin(dossier, ".refuse");
    vider(&refuse)?;
    deplacer(dossier, &refuse, patience)?;
    deplacer(&ancien, dossier, patience)?;
    let _ = vider(&refuse);
    Ok(Resultat::Annulee)
}

/// Attend que toutes les fenêtres, de tous les profils, soient fermées, et qu'aucune recherche ne
/// soit en cours. `donnees` : dossier `maj` des données. Le verrou rendu bloque toute recherche.
// shortcut: un navigateur ouvert avec un autre `--donnees` n'est pas vu. Windows refuse alors
// l'échange. Sous Linux il se fait quand même, comme pour un navigateur
// relancé juste après ce contrôle : garder les verrous des profils avant d'activer les mises à jour.
pub fn attendre_fermeture(donnees: &Path, patience: Duration) -> io::Result<File> {
    let base = donnees.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let recherche = File::create(donnees.join("verrou"))?;
    let debut = Instant::now();
    loop {
        let profils = fs::read_dir(base.join("profils")).into_iter().flatten();
        let mut dossiers = profils
            .flatten()
            .map(|p| p.path())
            .chain([base.to_path_buf()]);
        if dossiers.all(|d| ferme(&d)) && recherche.try_lock().is_ok() {
            return Ok(recherche);
        }
        if debut.elapsed() > patience {
            return Err(io::Error::other("le navigateur est encore ouvert"));
        }
        sleep(Duration::from_millis(100));
    }
}

/// Même verrou que `profils::occuper`, côté navigateur.
fn ferme(profil: &Path) -> bool {
    match File::open(profil.join("verrou")) {
        Ok(verrou) => verrou.try_lock().is_ok(),
        Err(erreur) => matches!(
            erreur.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        ),
    }
}

/// `installer`, puis retient la version si elle n'a pas démarré, pour ne plus la proposer.
pub fn remplacer(
    dossier: &Path,
    donnees: &Path,
    patience: Duration,
    demarre: impl FnOnce() -> bool,
) -> io::Result<Resultat> {
    let nouvelle = version(&voisin(dossier, ".nouveau"))?;
    let resultat = installer(dossier, patience, demarre)?;
    if resultat == Resultat::Annulee {
        fs::write(donnees.join(REFUSEE), &nouvelle)?;
        fs::write(donnees.join(ETAT), format!("refusee {nouvelle}"))?;
    }
    Ok(resultat)
}

/// Windows refuse tant qu'un fichier du dossier est ouvert, par le navigateur ou un antivirus.
fn deplacer(de: &Path, vers: &Path, patience: Duration) -> io::Result<()> {
    let debut = Instant::now();
    loop {
        match fs::rename(de, vers) {
            Err(_) if debut.elapsed() < patience => sleep(Duration::from_millis(100)),
            fini => return fini,
        }
    }
}

pub(crate) fn vider(dossier: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dossier) {
        Err(erreur) if erreur.kind() != io::ErrorKind::NotFound => Err(erreur),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COURT: Duration = Duration::from_millis(300);

    /// Dossier de travail, avec un navigateur « ancienne » installé et « nouvelle » prête.
    fn essai(nom: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("installation-{}-{nom}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dossier = base.join("naviguateur");
        for (d, version) in [
            (dossier.clone(), "ancienne"),
            (voisin(&dossier, ".nouveau"), "nouvelle"),
        ] {
            fs::create_dir_all(d.join("maj")).unwrap();
            fs::write(d.join(VERSION), version).unwrap();
        }
        (base, dossier)
    }

    fn version(dossier: &Path) -> String {
        super::version(dossier).unwrap()
    }

    fn voisins(base: &Path) -> usize {
        fs::read_dir(base).unwrap().count()
    }

    #[test]
    fn nouvelle_version_en_place() {
        let (base, dossier) = essai("en-place");
        let demarre = || version(&dossier) == "nouvelle";
        let resultat = installer(&dossier, COURT, demarre).unwrap();
        assert_eq!(resultat, Resultat::Installee);
        assert_eq!(
            (version(&dossier).as_str(), voisins(&base)),
            ("nouvelle", 1)
        );
        assert!(
            installer(&dossier, COURT, || true).is_err(),
            "rien à installer"
        );
        assert_eq!(version(&dossier), "nouvelle");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn ancienne_version_remise_si_la_nouvelle_ne_demarre_pas() {
        let (base, dossier) = essai("annulee");
        let donnees = base.join("donnees");
        fs::create_dir(&donnees).unwrap();
        let resultat = remplacer(&dossier, &donnees, COURT, || false).unwrap();
        assert_eq!(resultat, Resultat::Annulee);
        assert_eq!(
            (version(&dossier).as_str(), voisins(&base)),
            ("ancienne", 2)
        );
        let lu = |nom| fs::read_to_string(donnees.join(nom)).unwrap();
        assert_eq!(
            (lu(REFUSEE), lu(ETAT)),
            ("nouvelle".into(), "refusee nouvelle".into())
        );
        fs::remove_dir_all(base).unwrap();
    }

    /// Sous Windows, un fichier ouvert bloque le dossier : rien ne doit bouger.
    #[cfg(windows)]
    #[test]
    fn navigateur_encore_ouvert() {
        let (base, dossier) = essai("ouvert");
        let ouvert = fs::File::open(dossier.join(VERSION)).unwrap();
        assert!(installer(&dossier, COURT, || true).is_err());
        assert_eq!(version(&dossier), "ancienne");
        drop(ouvert);
        assert_eq!(
            installer(&dossier, COURT, || true).unwrap(),
            Resultat::Installee
        );
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn archive_extraite_ou_refusee_en_entier() {
        let (base, dossier) = essai("archive");
        let archive = base.join("paquet.tar");
        fs::write(&archive, "pas une archive").unwrap();
        assert!(preparer(&archive, "paquet", &dossier, "extraite").is_err());
        assert!(!voisin(&dossier, ".nouveau").exists());

        let source = base.join("paquet");
        fs::create_dir_all(source.join("maj")).unwrap();
        fs::write(source.join(VERSION), "extraite\n").unwrap();
        // Même programme que celui qui extrait. Windows livre un zip.
        let (tar, format) = if cfg!(windows) {
            (r"C:\Windows\System32\tar.exe", "--format=zip")
        } else {
            ("/usr/bin/tar", "--format=gnu")
        };
        let mut creer = Command::new(tar);
        creer
            .arg(format)
            .arg("-cf")
            .arg(&archive)
            .arg("-C")
            .arg(&base)
            .arg("paquet");
        assert!(creer.status().unwrap().success());
        assert!(preparer(&archive, "paquet", &dossier, "autre").is_err());
        assert!(!voisin(&dossier, ".nouveau").exists());
        preparer(&archive, "paquet", &dossier, "extraite").unwrap();
        assert_eq!(version(&voisin(&dossier, ".nouveau")), "extraite");
        assert_eq!(version(&dossier), "ancienne");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn un_profil_ouvert_bloque_l_echange() {
        let (base, _) = essai("profils");
        let donnees = base.join("maj");
        let profil = base.join("profils").join("1");
        fs::create_dir_all(&donnees).unwrap();
        fs::create_dir_all(&profil).unwrap();
        let ouvert = File::create(profil.join("verrou")).unwrap();
        ouvert.lock_shared().unwrap();
        assert!(attendre_fermeture(&donnees, COURT).is_err());
        drop(ouvert);
        let garde = attendre_fermeture(&donnees, COURT).unwrap();
        let recherche = File::open(donnees.join("verrou")).unwrap();
        assert!(recherche.try_lock().is_err());
        drop(garde);
        fs::remove_dir_all(base).unwrap();
    }
}
