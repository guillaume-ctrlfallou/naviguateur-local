//! Les deux instances du navigateur, Comptes et Tor : qui est ce processus, comment ouvrir une
//! adresse dans l'autre, et le service Tor que lance l'instance Tor.

use super::{fenetre, greffe};
use crate::adresse;
use crate::profils;
use cef::*;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// Adresse à ouvrir, transmise à l'autre instance par l'environnement : contrairement aux
/// arguments, il n'est pas lisible par les autres utilisateurs de la machine.
const VARIABLE_ADRESSE: &str = "NAVIGUATEUR_ADRESSE";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Espace {
    Comptes,
    Tor,
}

impl Espace {
    fn argument(self) -> &'static str {
        match self {
            Espace::Comptes => "--espace=comptes",
            Espace::Tor => "--espace=tor",
        }
    }
}

pub struct Instance {
    pub espace: Espace,
    /// Dossier commun aux deux instances.
    pub racine: PathBuf,
    /// Port local du proxy Tor, 0 dans l'instance Comptes.
    pub port_tor: u16,
    /// Instance Tor affichée dans la fenêtre de l'instance Comptes qui l'a lancée.
    pub greffe: bool,
    /// Nom du profil, `None` pour le principal.
    pub profil: Option<String>,
    /// Gardé ouvert : signale aux autres profils que celui-ci sert.
    _verrou: std::fs::File,
}

static INSTANCE: OnceLock<Instance> = OnceLock::new();

/// Fixée au lancement du processus principal, jamais modifiée ensuite.
pub fn instance() -> &'static Instance {
    INSTANCE.get().expect("fixée avant l'initialisation de CEF")
}

pub fn fixer(racine: PathBuf) -> std::io::Result<()> {
    let tor = std::env::args().any(|a| a == Espace::Tor.argument());
    let (espace, port_tor) = if tor {
        (Espace::Tor, port_proxy()?)
    } else {
        (Espace::Comptes, 0)
    };
    let _ = INSTANCE.set(Instance {
        espace,
        profil: profils::nom(&racine),
        _verrou: profils::occuper(&racine)?,
        racine,
        port_tor,
        greffe: tor && std::env::args().any(|a| a == greffe::ARGUMENT),
    });
    Ok(())
}

impl Instance {
    /// Données de CEF. Deux instances ne peuvent pas partager le même dossier.
    pub fn dossier_moteur(&self) -> PathBuf {
        match self.espace {
            Espace::Comptes => self.racine.clone(),
            Espace::Tor => self.racine.join("tor").join("moteur"),
        }
    }
}

#[cfg(feature = "essais")]
fn port_impose() -> Option<u16> {
    std::env::var("NAVIGUATEUR_ESSAI_SOCKS").ok()?.parse().ok()
}

#[cfg(not(feature = "essais"))]
fn port_impose() -> Option<u16> {
    None
}

/// Le port doit être connu avant l'initialisation de CEF, donc avant de savoir si une autre fenêtre
/// Tor est déjà ouverte : le service n'est lancé qu'ensuite, sur ce port. S'il a été pris entre-temps,
/// le service échoue et rien ne se charge.
fn port_proxy() -> std::io::Result<u16> {
    if let Some(port) = port_impose() {
        return Ok(port);
    }
    let ecoute = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    Ok(ecoute.local_addr()?.port())
}

/// Adresse demandée au lancement : celle de l'autre instance, sinon celle d'un autre programme.
pub fn adresse_demandee() -> Option<String> {
    std::env::var(VARIABLE_ADRESSE)
        .ok()
        .into_iter()
        .chain(std::env::args().skip(1))
        .find_map(|a| adresse::externe(&a))
}

/// Relance ce programme dans un espace, avec l'adresse à y ouvrir.
pub fn commande(espace: Espace, racine: &Path, url: Option<&str>) -> std::io::Result<Command> {
    let mut donnees = std::ffi::OsString::from("--donnees=");
    donnees.push(racine);
    let mut commande = Command::new(std::env::current_exe()?);
    commande.arg(espace.argument()).arg(donnees);
    match url {
        Some(url) => commande.env(VARIABLE_ADRESSE, url),
        None => commande.env_remove(VARIABLE_ADRESSE),
    };
    Ok(commande)
}

/// Ouvre un onglet dans l'autre espace. Rien d'autre que l'adresse ne passe d'un espace à l'autre,
/// ni cookie, ni page d'origine.
pub fn ouvrir_espace(espace: Espace, url: Option<&str>) {
    if instance().greffe {
        return greffe::dire(greffe::Nouvelle::Comptes(url.map(String::from)));
    }
    if espace == Espace::Tor && greffe::possible() {
        return greffe::ouvrir_tor(url.map(String::from));
    }
    // Sans fenêtre commune : si l'autre est déjà ouverte, CEF lui transmet l'adresse.
    if let Err(erreur) = lancer(espace, &instance().racine, url) {
        fenetre::statut(&format!("Impossible d'ouvrir l'autre fenêtre : {erreur}"));
    }
}

/// `racine` : dossier de données du profil à ouvrir.
pub fn lancer(espace: Espace, racine: &Path, url: Option<&str>) -> std::io::Result<()> {
    let mut enfant = commande(espace, racine, url)?
        .stdin(Stdio::null())
        .spawn()?;
    // Attendre l'enfant évite un processus zombie sous Linux.
    std::thread::spawn(move || enfant.wait());
    Ok(())
}

/// Ce que dit le service Tor, montré à côté de la barre d'adresse.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum EtatTor {
    Connexion(u8),
    Pret,
    /// Le port du proxy ne répond plus : les pages échouent, rien ne part en direct.
    Arrete,
}

/// Lance le service Tor et suit son état. `ecoute` est signalé dès que le port répond.
pub fn lancer_tor() {
    if port_impose().is_some() {
        signaler(EtatTor::Pret);
        return;
    }
    std::thread::spawn(|| {
        if let Err(erreur) = suivre_tor() {
            eprintln!("Service Tor : {erreur}");
        }
        signaler(EtatTor::Arrete);
    });
}

fn suivre_tor() -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let nom = format!("naviguateur-tor{}", std::env::consts::EXE_SUFFIX);
    let mut donnees = std::ffi::OsString::from("--donnees=");
    donnees.push(instance().racine.join("tor").join("service"));
    let mut commande = Command::new(exe.parent().unwrap_or(Path::new(".")).join(nom));
    commande
        .arg(format!("--port={}", instance().port_tor))
        .arg(donnees)
        .env_remove(VARIABLE_ADRESSE)
        // Elle couperait la vérification des droits sur les dossiers d'Arti.
        .env_remove("ARTI_FS_DISABLE_PERMISSION_CHECKS")
        // Le service s'arrête quand ce tuyau se ferme, donc aussi si le navigateur plante.
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut commande, CREATE_NO_WINDOW);
    }
    let mut service = commande.spawn()?;
    let sortie = service.stdout.take().expect("demandée ci-dessus");
    for ligne in BufReader::new(sortie).lines() {
        if let Some(etat) = lire_etat(&ligne?) {
            signaler(etat);
        }
    }
    let fin = service.wait()?;
    Err(std::io::Error::other(format!("arrêté ({fin})")))
}

fn lire_etat(ligne: &str) -> Option<EtatTor> {
    let mut mots = ligne.split(' ');
    match mots.next()? {
        "ecoute" => Some(EtatTor::Connexion(0)),
        "etat" => Some(EtatTor::Connexion(mots.next()?.parse().ok()?)),
        "pret" => Some(EtatTor::Pret),
        _ => None,
    }
}

fn signaler(etat: EtatTor) {
    post_task(ThreadId::UI, Some(&mut Signal::new(etat)));
}

wrap_task! {
    struct Signal {
        etat: EtatTor,
    }

    impl Task {
        fn execute(&self) {
            fenetre::etat_tor(self.etat.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lignes_du_service() {
        assert_eq!(lire_etat("ecoute 9150"), Some(EtatTor::Connexion(0)));
        assert_eq!(
            lire_etat("etat 45 téléchargement"),
            Some(EtatTor::Connexion(45))
        );
        assert_eq!(lire_etat("pret"), Some(EtatTor::Pret));
        assert_eq!(lire_etat("etat beaucoup"), None);
        assert_eq!(lire_etat("autre"), None);
    }
}
