//! Une connexion SOCKS5 du navigateur, relayée par Tor. Rien ici ne résout un nom ni n'ouvre de
//! connexion : tout passe par le client Arti.

use std::net::IpAddr;

use arti_client::{ErrorKind, HasKind, StreamPrefs, TorClient};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tor_rtcompat::Runtime;
use tor_socksproto::{
    Buffer, Error, Handshake, NextStep, SocksCmd, SocksProxyHandshake, SocksRequest, SocksStatus,
    SocksVersion,
};

type Erreur = Box<dyn std::error::Error + Send + Sync>;

/// Une erreur ferme la connexion, sans être écrite nulle part.
pub async fn servir<R: Runtime>(mut navigateur: TcpStream, client: &TorClient<R>) {
    let _ = relayer(&mut navigateur, client).await;
}

async fn relayer<R: Runtime>(
    navigateur: &mut TcpStream,
    client: &TorClient<R>,
) -> Result<(), Erreur> {
    let demande = negocier(navigateur).await?;
    if demande.version() != SocksVersion::V5 {
        return Err("SOCKS5 seulement".into());
    }
    if demande.command() != SocksCmd::CONNECT {
        return repondre(navigateur, &demande, SocksStatus::COMMAND_NOT_SUPPORTED).await;
    }

    let hote = demande.addr().to_string();
    let mut preferences = StreamPrefs::new();
    if hote.parse().is_ok_and(|ip: IpAddr| ip.is_ipv6()) {
        // Sinon Arti choisit une sortie qui n'a peut-être pas d'IPv6.
        preferences.ipv6_only();
    }
    let mut octet = [0];
    let flux = tokio::select! {
        // Avant la fin de l'amorçage, cet appel l'attend.
        flux = client.connect_with_prefs((hote, demande.port()), &preferences) => flux,
        // Le navigateur se tait jusqu'à notre réponse : s'il y a à lire, c'est qu'il est parti.
        _ = navigateur.peek(&mut octet) => return Ok(()),
    };
    match flux {
        Ok(mut flux) => {
            repondre(navigateur, &demande, SocksStatus::SUCCEEDED).await?;
            tokio::io::copy_bidirectional(navigateur, &mut flux).await?;
            Ok(())
        }
        Err(erreur) => repondre(navigateur, &demande, statut(erreur.kind())).await,
    }
}

async fn negocier(navigateur: &mut TcpStream) -> Result<SocksRequest, Erreur> {
    let mut echange = SocksProxyHandshake::new();
    let mut tampon = Buffer::new();
    let mut methode_choisie = false;
    loop {
        match echange.step(&mut tampon) {
            Ok(NextStep::Recv(mut suite)) => {
                let lus = navigateur.read(suite.buf()).await?;
                suite.note_received(lus)?;
            }
            Ok(NextStep::Send(reponse)) => {
                navigateur.write_all(&reponse).await?;
                methode_choisie = true;
            }
            Ok(NextStep::Finished(fin)) => return Ok(fin.into_output_forbid_pipelining()?),
            Err(erreur) => {
                // BIND et UDP ASSOCIATE : la crate les rejette sans donner de demande à laquelle
                // répondre.
                if methode_choisie && matches!(erreur, Error::NotImplemented(_)) {
                    let refus = SocksStatus::COMMAND_NOT_SUPPORTED.into();
                    navigateur
                        .write_all(&[5, refus, 0, 1, 0, 0, 0, 0, 0, 0])
                        .await?;
                }
                return Err(erreur.into());
            }
        }
    }
}

async fn repondre(
    navigateur: &mut TcpStream,
    demande: &SocksRequest,
    statut: SocksStatus,
) -> Result<(), Erreur> {
    Ok(navigateur.write_all(&demande.reply(statut, None)?).await?)
}

fn statut(erreur: ErrorKind) -> SocksStatus {
    match erreur {
        // Adresse locale ou invalide.
        ErrorKind::ForbiddenStreamTarget | ErrorKind::InvalidStreamTarget => {
            SocksStatus::NOT_ALLOWED
        }
        ErrorKind::RemoteHostNotFound => SocksStatus::HOST_UNREACHABLE,
        ErrorKind::RemoteConnectionRefused => SocksStatus::CONNECTION_REFUSED,
        _ => SocksStatus::GENERAL_FAILURE,
    }
}
