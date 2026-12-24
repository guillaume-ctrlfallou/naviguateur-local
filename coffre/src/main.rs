//! Coffre de mots de passe, dans son propre processus : lui seul lit le fichier déchiffré.
//!
//! EXPÉRIMENTAL : ce programme n'a pas été audité.
//!
//! Il ne parle qu'au navigateur qui l'a lancé, par ses entrée et sortie standard : aucun autre
//! programme ne peut s'y connecter. Il n'ouvre aucune connexion réseau et n'écrit aucun journal.

// Sans fenêtre de console sous Windows. Les tubes du parent marchent quand même.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod coffre;
mod entete;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use coffre::Coffre;
use naviguateur_coffre::{Commande, Erreur, Reponse};
use zeroize::Zeroizing;

const TAILLE_MAX: usize = 64 * 1024;

type Ligne = Zeroizing<Vec<u8>>;

fn main() -> ExitCode {
    match lancer() {
        Ok(()) => ExitCode::SUCCESS,
        Err(erreur) => {
            eprintln!("{erreur}");
            ExitCode::FAILURE
        }
    }
}

fn lancer() -> Result<(), Box<dyn std::error::Error>> {
    let arguments = std::env::args_os().skip(1).map(|a| a.into_string());
    let (fichier, delai) = arguments
        .collect::<Result<Vec<_>, _>>()
        .ok()
        .and_then(|a| lire_arguments(&a))
        .ok_or("usage : naviguateur-coffre --fichier=COFFRE.kdbx --delai=SECONDES")?;
    // Ni image mémoire en cas de plantage, ni lecture de la mémoire par un autre programme de
    // l'utilisateur.
    #[cfg(target_os = "linux")]
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)?;

    let coffre = Coffre::nouveau(fichier).map_err(|e| format!("coffre indisponible : {e}"))?;
    let (envoi, reception) = sync_channel(0);
    std::thread::spawn(move || lire(&envoi));
    servir(coffre, delai, &reception)?;
    Ok(())
}

fn lire_arguments(arguments: &[String]) -> Option<(PathBuf, Duration)> {
    let [fichier, delai] = arguments else {
        return None;
    };
    let fichier = fichier.strip_prefix("--fichier=")?;
    let delai = delai.strip_prefix("--delai=")?.parse().ok()?;
    (!fichier.is_empty() && (1..=86_400).contains(&delai))
        .then(|| (fichier.into(), Duration::from_secs(delai)))
}

/// Transmet chaque ligne. S'arrête à la mort du navigateur, ou sur une ligne trop longue.
fn lire(envoi: &SyncSender<Ligne>) {
    let mut entree = BufReader::new(io::stdin());
    loop {
        // Taille maximale réservée d'avance : un agrandissement laisserait des copies en mémoire.
        let mut ligne = Zeroizing::new(Vec::with_capacity(TAILLE_MAX));
        let lue = (&mut entree)
            .take(TAILLE_MAX as u64)
            .read_until(b'\n', &mut ligne);
        if lue.is_err() || !ligne.ends_with(b"\n") || envoi.send(ligne).is_err() {
            return;
        }
    }
}

/// Se termine avec le navigateur, une fois la demande en cours finie.
fn servir(mut coffre: Coffre, delai: Duration, reception: &Receiver<Ligne>) -> io::Result<()> {
    let mut echeance = Instant::now() + delai;
    loop {
        let recue = reception.recv_timeout(echeance.saturating_duration_since(Instant::now()));
        if Instant::now() >= echeance {
            coffre.verrouiller();
            echeance = Instant::now() + delai;
        }
        let ligne = match recue {
            Ok(ligne) => ligne,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        // L'erreur de lecture citerait le message, donc parfois un secret : elle est jetée.
        let reponse = match serde_json::from_slice::<Commande>(&ligne) {
            Ok(commande) => {
                let passive = commande.passive();
                let reponse = coffre.executer(commande);
                if !passive {
                    echeance = Instant::now() + delai;
                }
                reponse.unwrap_or_else(Reponse::Erreur)
            }
            Err(_) => Reponse::Erreur(Erreur::Illisible),
        };
        let mut texte = Zeroizing::new(serde_json::to_vec(&reponse)?);
        texte.push(b'\n');
        let mut sortie = io::stdout().lock();
        sortie.write_all(&texte)?;
        sortie.flush()?;
    }
}
