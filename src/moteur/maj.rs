//! Mises à jour : lance `naviguateur-maj`, annonce ce qu'il a trouvé et lui laisse la place quand
//! l'utilisateur accepte de redémarrer. Seule l'instance Comptes s'en occupe.

use super::fenetre;
use super::instance::instance;
use crate::maj::{self, Etat};
use cef::*;
use std::cell::Cell;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Laisse la première page se charger. Une version qui plante à l'ouverture ne va pas jusque-là.
const DEPART: i64 = 5_000;
const HEURE: i64 = 3_600_000;
/// Au-delà, l'utilisateur a refusé de fermer une page : sa prochaine fermeture n'installe rien.
const ACCORD: Duration = Duration::from_secs(60);

thread_local! {
    /// Moment du clic sur « Redémarrer pour mettre à jour ».
    static ACCORDEE: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn programme() -> String {
    format!("naviguateur-maj{}", std::env::consts::EXE_SUFFIX)
}

/// Sous Windows, ce programme ouvrirait sinon une fenêtre noire.
fn sans_console(commande: &mut Command) -> &mut Command {
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(commande, CREATE_NO_WINDOW);
    }
    commande
}

pub fn programmer() {
    post_delayed_task(ThreadId::UI, Some(&mut Ronde::new(true)), DEPART);
}

fn etat() -> Option<Etat> {
    Some(maj::etat(&maj::installation()?, &instance().racine))
}

fn annoncer() {
    match etat() {
        Some(Etat::Prete(v)) => fenetre::statut(&format!(
            "La version {v} est prête. Page Réglages : « Redémarrer pour mettre à jour »."
        )),
        Some(Etat::Disponible(v)) => fenetre::statut(&format!(
            "La version {v} est disponible, à télécharger à la main."
        )),
        _ => {}
    }
}

fn ronde(premiere: bool) {
    let racine = &instance().racine;
    if premiere {
        // Dit à `naviguateur-maj` que cette version démarre. Sans lui, le dossier n'existe pas.
        let _ = std::fs::write(maj::donnees(racine).join("demarree"), "");
        annoncer();
        // Juste après un retour en arrière, et pas à chaque lancement.
        if let Some(Etat::Refusee(v)) = etat()
            && maj::age(racine).is_some_and(|a| a < Duration::from_secs(120))
        {
            fenetre::statut(&format!(
                "La version {v} n'a pas démarré. L'ancienne a été remise en place."
            ));
        }
    }
    if let Some(installation) = maj::installation()
        && maj::a_chercher(&installation, racine)
    {
        std::thread::spawn(move || match chercher(installation) {
            Ok(()) => {
                post_task(ThreadId::UI, Some(&mut Annonce::new()));
            }
            Err(erreur) => eprintln!("Mise à jour non cherchée : {erreur}"),
        });
    }
    post_delayed_task(ThreadId::UI, Some(&mut Ronde::new(false)), HEURE);
}

fn chercher(installation: PathBuf) -> io::Result<()> {
    let mut commande = Command::new(installation.join(programme()));
    commande
        .arg("chercher")
        .arg(maj::donnees(&instance().racine))
        .stdin(Stdio::piped());
    let mut enfant = sans_console(&mut commande).spawn()?;
    // Il s'arrête quand ce tuyau se ferme, et `wait` fermerait celui qu'on lui laisse.
    let _tuyau = enfant.stdin.take();
    enfant.wait().map(|_| ())
}

/// Depuis n'importe quel fil.
pub fn redemarrer() {
    post_task(ThreadId::UI, Some(&mut Redemarrage::new()));
}

fn copie() -> PathBuf {
    maj::donnees(&instance().racine).join(programme())
}

fn preparer_redemarrage() {
    if !matches!(etat(), Some(Etat::Prete(_))) || maj::autre_profil_ouvert(&instance().racine) {
        return;
    }
    // Hors du dossier à échanger : Windows refuse de déplacer un programme ouvert.
    let copiee = maj::installation()
        .ok_or(io::ErrorKind::NotFound.into())
        .and_then(|i| std::fs::copy(i.join(programme()), copie()));
    if let Err(erreur) = copiee {
        return fenetre::statut(&format!("Mise à jour impossible : {erreur}"));
    }
    ACCORDEE.set(Some(Instant::now()));
    // Comme un clic sur la croix : une page ou un téléchargement peut encore demander d'attendre.
    if let Some(fenetre) = browser_view_get_for_browser(fenetre::navigateur_actif().as_mut())
        .and_then(|vue| vue.window())
    {
        fenetre.close();
    }
}

/// À appeler en tout dernier : l'échange attend la fin de ce processus.
pub fn installer() {
    if ACCORDEE.get().is_none_or(|t| t.elapsed() > ACCORD) {
        return;
    }
    let Some(installation) = maj::installation() else {
        return;
    };
    let racine = &instance().racine;
    let donnees = maj::donnees(racine);
    let mut commande = Command::new(copie());
    commande
        .arg("installer")
        .args([&donnees, &installation, racine])
        // Un dossier courant ne se déplace pas sous Windows.
        .current_dir(&donnees)
        .stdin(Stdio::null());
    if let Err(erreur) = sans_console(&mut commande).spawn() {
        eprintln!("Mise à jour non installée : {erreur}");
    }
}

wrap_task! {
    struct Ronde {
        premiere: bool,
    }

    impl Task {
        fn execute(&self) {
            ronde(self.premiere);
        }
    }
}

wrap_task! {
    struct Annonce;

    impl Task {
        fn execute(&self) {
            annoncer();
        }
    }
}

wrap_task! {
    struct Redemarrage;

    impl Task {
        fn execute(&self) {
            preparer_redemarrage();
        }
    }
}
