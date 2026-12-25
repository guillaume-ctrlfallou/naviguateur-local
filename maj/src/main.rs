//! Programme des mises à jour, livré dans le paquet et lancé par le navigateur.
//!
//!     naviguateur-maj chercher DONNEES
//!     naviguateur-maj installer DONNEES INSTALLATION PROFIL
//!
//! DONNEES : dossier `maj` des données du navigateur. PROFIL : dossier de données à rouvrir.
//! `installer` se lance depuis une copie placée dans DONNEES, juste avant la fin du navigateur.

use naviguateur_maj::installation::{Resultat, attendre_fermeture, remplacer};
use naviguateur_maj::{ETAT, Erreur, actualiser, adresse};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Fin du navigateur, puis fichiers encore tenus par un antivirus.
const FERMETURE: Duration = Duration::from_secs(30);
/// Un antivirus peut lire tout le moteur au premier lancement.
const DEMARRAGE: Duration = Duration::from_secs(120);
/// Créé par le navigateur quelques secondes après l'ouverture de sa fenêtre.
const TEMOIN: &str = "demarree";

fn main() -> ExitCode {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let resultat = match arguments.as_slice() {
        [ordre, donnees] if ordre == "chercher" => chercher(Path::new(donnees)),
        [ordre, donnees, installation, profil] if ordre == "installer" => {
            installer(donnees.as_ref(), installation.as_ref(), profil.as_ref())
        }
        _ => Err("arguments inattendus".into()),
    };
    match resultat {
        Ok(()) => ExitCode::SUCCESS,
        Err(erreur) => {
            eprintln!("Mise à jour : {erreur}");
            ExitCode::FAILURE
        }
    }
}

fn chercher(donnees: &Path) -> Result<(), Erreur> {
    // L'entrée se ferme avec le navigateur, même s'il plante : rien ne continue sans lui.
    thread::spawn(|| {
        let _ = io::copy(&mut io::stdin(), &mut io::sink());
        std::process::exit(1);
    });
    fs::create_dir_all(donnees)?;
    let verrou = File::create(donnees.join("verrou"))?;
    if verrou.try_lock().is_err() {
        // Un autre profil cherche déjà, pour tous.
        return Ok(());
    }
    let programme = std::env::current_exe()?;
    let installation = programme.parent().ok_or("dossier introuvable")?;
    let resultat = recherche(installation, donnees);
    let etat = donnees.join(ETAT);
    let ligne = match &resultat {
        Ok(ligne) => ligne.clone(),
        // Une version déjà prête le reste sans réseau.
        Err(_) => fs::read_to_string(&etat)
            .ok()
            .filter(|avant| avant.starts_with("prete "))
            .unwrap_or("echec".into()),
    };
    fs::write(etat, ligne)?;
    resultat.map(|_| ())
}

fn recherche(installation: &Path, donnees: &Path) -> Result<String, Erreur> {
    let livre = installation.join("maj");
    let racine = fs::read(livre.join("racine.json"))?;
    let source = adresse(&fs::read_to_string(livre.join("adresse.txt"))?)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(actualiser(&racine, &source, installation, donnees))
}

fn installer(donnees: &Path, installation: &Path, profil: &Path) -> Result<(), Erreur> {
    let temoin = donnees.join(TEMOIN);
    let resultat = attendre_fermeture(donnees, FERMETURE).and_then(|_verrou| {
        // Resté d'un lancement passé, il ferait passer une version cassée pour bonne.
        match fs::remove_file(&temoin) {
            Err(erreur) if erreur.kind() != io::ErrorKind::NotFound => return Err(erreur),
            _ => {}
        }
        remplacer(installation, donnees, FERMETURE, || {
            ouvrir(installation, profil).is_ok_and(|navigateur| a_demarre(navigateur, &temoin))
        })
    });
    if !matches!(resultat, Ok(Resultat::Installee)) {
        // L'ancienne version est en place : l'utilisateur ne reste pas sans navigateur.
        ouvrir(installation, profil)?;
    }
    resultat?;
    Ok(())
}

fn ouvrir(installation: &Path, profil: &Path) -> io::Result<Child> {
    let programme: PathBuf =
        installation.join(format!("naviguateur{}", std::env::consts::EXE_SUFFIX));
    let mut donnees = OsString::from("--donnees=");
    donnees.push(profil);
    Command::new(programme)
        .arg(donnees)
        // Adresse ouverte au lancement précédent.
        .env_remove("NAVIGUATEUR_ADRESSE")
        .current_dir(installation)
        .stdin(Stdio::null())
        .spawn()
}

fn a_demarre(mut navigateur: Child, temoin: &Path) -> bool {
    let debut = Instant::now();
    while debut.elapsed() < DEMARRAGE {
        if temoin.exists() {
            return true;
        }
        // Fermé normalement par l'utilisateur avant le témoin : il avait démarré.
        if let Ok(Some(fin)) = navigateur.try_wait() {
            return fin.success();
        }
        thread::sleep(Duration::from_millis(100));
    }
    let _ = navigateur.kill();
    let _ = navigateur.wait();
    false
}
