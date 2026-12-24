//! Client Tor local, lancé par le navigateur : un proxy SOCKS5 sur 127.0.0.1, relayé par Arti.
//!
//! Aucun journal d'Arti n'est branché, et aucune erreur de connexion n'est écrite : elles
//! pourraient révéler les sites visités.

// Sans fenêtre de console sous Windows. Les tubes du parent marchent quand même.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod socks;

use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use arti_client::TorClient;
use arti_client::config::TorClientConfigBuilder;
use arti_client::status::BootstrapStatus;
use futures::StreamExt;
use tokio::net::TcpListener;
use tor_rtcompat::ToplevelBlockOn;
use tor_rtcompat::tokio::TokioRustlsRuntime;

type Erreur = Box<dyn std::error::Error>;

fn main() -> ExitCode {
    let arguments = std::env::args_os().skip(1).map(|a| a.into_string());
    let (port, donnees) = match arguments
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "argument illisible (UTF-8 attendu)".into())
        .and_then(|a| lire_arguments(&a))
    {
        Ok(lus) => lus,
        Err(message) => {
            eprintln!("{message}\nusage : naviguateur-tor --port=N --donnees=DOSSIER");
            return ExitCode::FAILURE;
        }
    };
    arreter_avec_le_parent();
    match servir(port, &donnees) {
        Ok(()) => ExitCode::SUCCESS,
        Err(erreur) => {
            eprintln!("{erreur}");
            ExitCode::FAILURE
        }
    }
}

fn lire_arguments(arguments: &[String]) -> Result<(u16, PathBuf), String> {
    let (mut port, mut donnees) = (None, None);
    for argument in arguments {
        if let Some(valeur) = argument.strip_prefix("--port=") {
            port = Some(
                valeur
                    .parse()
                    .map_err(|_| format!("port invalide : {valeur}"))?,
            );
        } else if let Some(valeur) = argument
            .strip_prefix("--donnees=")
            .filter(|v| !v.is_empty())
        {
            donnees = Some(PathBuf::from(valeur));
        } else {
            return Err(format!("argument invalide : {argument}"));
        }
    }
    Ok((
        port.ok_or("--port manque")?,
        donnees.ok_or("--donnees manque")?,
    ))
}

/// Le système ferme l'entrée standard quand le navigateur meurt, même tué : pas d'orphelin.
fn arreter_avec_le_parent() {
    std::thread::spawn(|| {
        let mut entree = std::io::stdin().lock();
        while entree.read(&mut [0; 64]).is_ok_and(|lus| lus > 0) {}
        std::process::exit(0);
    });
}

fn servir(port: u16, donnees: &Path) -> Result<(), Erreur> {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("premier appel");
    let execution = TokioRustlsRuntime::create()?;
    execution.clone().block_on(async {
        let ecoute = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(|e| format!("impossible d'écouter sur le port {port} : {e}"))?;
        // Arti crée ces deux dossiers en accès privé, et refuse de démarrer s'ils ne le sont pas.
        let reglages =
            TorClientConfigBuilder::from_directories(donnees.join("etat"), donnees.join("cache"))
                .build()?;
        let client = TorClient::with_runtime(execution)
            .config(reglages)
            .create_unbootstrapped_async()
            .await?;
        annoncer(&format!("ecoute {}", ecoute.local_addr()?.port()));

        let amorcage = async {
            tokio::select! {
                // En premier : c'est cet appel qui doit prendre le verrou d'amorçage d'Arti. Une
                // connexion peut être abandonnée en route, et l'amorçage le serait avec elle.
                biased;
                fini = client.bootstrap() => fini?,
                () = suivre(client.bootstrap_events()) => {}
            }
            annoncer("pret");
            std::future::pending::<Result<(), Erreur>>().await
        };
        tokio::select! {
            biased;
            echec = amorcage => echec,
            () = accepter(&ecoute, &client) => Ok(()),
        }
    })
}

async fn accepter(ecoute: &TcpListener, client: &std::sync::Arc<TorClient<TokioRustlsRuntime>>) {
    loop {
        match ecoute.accept().await {
            Ok((connexion, _)) => {
                let client = client.clone();
                tokio::spawn(async move { socks::servir(connexion, &client).await });
            }
            // Le plus souvent, trop de fichiers ouverts : on laisse des connexions se fermer.
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
}

/// Annonce la progression, sans répéter une ligne identique. Ne rend jamais la main.
async fn suivre(mut etats: arti_client::status::BootstrapEvents) {
    let mut derniere = String::new();
    while let Some(etat) = etats.next().await {
        let ligne = ligne_etat(&etat);
        if ligne != derniere {
            annoncer(&ligne);
            derniere = ligne;
        }
    }
    std::future::pending().await
}

fn ligne_etat(etat: &BootstrapStatus) -> String {
    let texte = match etat.blocked() {
        Some(blocage) => format!("bloqué : {blocage}").replace(['\r', '\n'], " "),
        None => "connexion en cours".into(),
    };
    format!("etat {:.0} {texte}", etat.as_frac() * 100.0)
}

fn annoncer(ligne: &str) {
    let mut sortie = std::io::stdout().lock();
    // Si le navigateur n'écoute plus, c'est l'entrée standard qui décide de l'arrêt.
    let _ = writeln!(sortie, "{ligne}").and_then(|()| sortie.flush());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lire(arguments: &[&str]) -> Result<(u16, PathBuf), String> {
        lire_arguments(&arguments.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn arguments() {
        assert_eq!(
            lire(&["--port=0", "--donnees=/d e"]),
            Ok((0, "/d e".into()))
        );
        assert_eq!(
            lire(&["--donnees=d", "--port=9150"]),
            Ok((9150, "d".into()))
        );
        for refuses in [
            &[][..],
            &["--port=1"],
            &["--donnees=d"],
            &["--port=65536", "--donnees=d"],
            &["--port=", "--donnees=d"],
            &["--port=1", "--donnees="],
            &["--port=1", "--donnees=d", "--autre"],
        ] {
            assert!(lire(refuses).is_err(), "{refuses:?}");
        }
    }

    #[test]
    fn etat_sur_une_ligne() {
        let ligne = ligne_etat(&BootstrapStatus::default());
        assert!(ligne.starts_with("etat 0 "), "{ligne}");
        assert!(!ligne.contains('\n'));
    }
}
