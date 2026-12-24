//! Remplace le dossier du navigateur par une version déjà vérifiée, et remet l'ancienne si la
//! nouvelle ne démarre pas. Les données de navigation sont ailleurs et ne sont pas touchées.
//!
//! À lancer depuis une copie placée hors du dossier : Windows refuse de déplacer un programme ouvert.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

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

/// Extrait le paquet vérifié à côté de `dossier`. L'archive contient un seul dossier, `racine`.
pub fn preparer(archive: &Path, racine: &str, dossier: &Path) -> io::Result<()> {
    let (travail, pret) = (voisin(dossier, ".extrait"), voisin(dossier, ".nouveau"));
    vider(&travail)?;
    vider(&pret)?;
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

fn vider(dossier: &Path) -> io::Result<()> {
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
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("version"), version).unwrap();
        }
        (base, dossier)
    }

    fn version(dossier: &Path) -> String {
        fs::read_to_string(dossier.join("version")).unwrap()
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
        let resultat = installer(&dossier, COURT, || false).unwrap();
        assert_eq!(resultat, Resultat::Annulee);
        assert_eq!(
            (version(&dossier).as_str(), voisins(&base)),
            ("ancienne", 1)
        );
        fs::remove_dir_all(base).unwrap();
    }

    /// Sous Windows, un fichier ouvert bloque le dossier : rien ne doit bouger.
    #[cfg(windows)]
    #[test]
    fn navigateur_encore_ouvert() {
        let (base, dossier) = essai("ouvert");
        let ouvert = fs::File::open(dossier.join("version")).unwrap();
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
        assert!(preparer(&archive, "paquet", &dossier).is_err());
        assert!(!voisin(&dossier, ".nouveau").exists());

        let source = base.join("paquet");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("version"), "extraite").unwrap();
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
        preparer(&archive, "paquet", &dossier).unwrap();
        assert_eq!(version(&voisin(&dossier, ".nouveau")), "extraite");
        assert_eq!(version(&dossier), "ancienne");
        fs::remove_dir_all(base).unwrap();
    }
}
