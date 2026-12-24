//! Canal local entre la passerelle et le navigateur : socket Unix ou canal nommé Windows, jamais un
//! port réseau, qu'un site pourrait atteindre.
//!
//! Le fichier `ia/acces` du dossier de données, lisible par l'utilisateur seul, dit où se connecter
//! et avec quel jeton. Il n'existe que pendant que l'accès est ouvert.

use crate::garde::{Arret, Garde};
use crate::session::{Journal, Navigateur, Session, ouvrir_prive};
use crate::{Commande, Reponse};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::fs::OpenOptions;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

/// Une commande contient au plus 10 000 caractères de saisie, une réponse 20 000 de page.
const LIGNE_MAX: u64 = 256 * 1024;
const DELAI_JETON: Duration = Duration::from_secs(5);
const DELAI_FIN: Duration = Duration::from_millis(300);

#[derive(Serialize, Deserialize)]
struct Acces {
    adresse: String,
    jeton: String,
    /// Rendue par le navigateur. Après un plantage, un autre compte peut reprendre le nom du canal
    /// Windows : il ne la connaît pas, et la passerelle ne lui envoie rien.
    preuve: String,
}

/// Première réponse du navigateur. `refus` : pourquoi il n'y a pas de session.
#[derive(Serialize, Deserialize)]
struct Accueil {
    preuve: String,
    refus: Option<String>,
}

/// Retire le fichier d'accès à la fin, quelle qu'en soit la raison.
struct Fichier(PathBuf);

impl Drop for Fichier {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Ouvre l'accès jusqu'à `arret`. Bloque : à appeler dans un fil à part.
///
/// `donnees` : dossier du profil. `navigateur` est appelé pour chaque session, une seule à la fois.
pub fn servir<F>(donnees: &Path, arret: Arc<Arret>, navigateur: F) -> Result<()>
where
    F: Fn(Arc<Garde>) -> Box<dyn Navigateur> + Send + Sync + 'static,
{
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let dossier = donnees.join("ia");
    let fini = runtime.block_on(async {
        dossier_prive(&dossier)?;
        let mut ecoute = systeme::Ecoute::ouvrir(&dossier)?;
        let (jeton, preuve) = (hasard()?, hasard()?);
        let _fichier = publier(
            &dossier,
            &Acces {
                adresse: ecoute.adresse.clone(),
                jeton: jeton.clone(),
                preuve: preuve.clone(),
            },
        )?;
        let service = Arc::new(Service {
            jeton,
            preuve,
            journal: dossier.join("journal.jsonl"),
            occupe: AtomicBool::new(false),
            arret: arret.clone(),
            navigateur,
        });
        loop {
            tokio::select! {
                () = arret.attendre() => {
                    // Laisse partir la réponse en cours : l'assistant saura que c'est un refus.
                    let fin = async {
                        while service.occupe.load(SeqCst) {
                            tokio::time::sleep(Duration::from_millis(10)).await;
                        }
                    };
                    let _ = tokio::time::timeout(DELAI_FIN, fin).await;
                    return Ok(());
                }
                flux = ecoute.accepter() => {
                    let service = service.clone();
                    match flux {
                        // Une session finie ou refusée n'arrête pas l'écoute.
                        Ok(flux) => _ = tokio::spawn(async move { service.recevoir(flux).await }),
                        // Client reparti aussitôt, ou d'un autre compte : on continue d'écouter.
                        Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                    }
                }
            }
        }
    });
    // Une question encore affichée ne retient pas la fermeture.
    runtime.shutdown_background();
    fini
}

struct Service<F> {
    jeton: String,
    preuve: String,
    journal: PathBuf,
    occupe: AtomicBool,
    arret: Arc<Arret>,
    navigateur: F,
}

struct Occupation<'a>(&'a AtomicBool, Arc<Garde>);

impl Drop for Occupation<'_> {
    fn drop(&mut self) {
        self.1.finir();
        self.0.store(false, SeqCst);
    }
}

impl<F: Fn(Arc<Garde>) -> Box<dyn Navigateur> + Send + Sync + 'static> Service<F> {
    async fn recevoir(&self, flux: impl AsyncRead + AsyncWrite + Unpin) -> Result<()> {
        let mut flux = BufReader::new(flux);
        let jeton: String = tokio::time::timeout(DELAI_JETON, recevoir(&mut flux)).await??;
        if jeton != self.jeton {
            return Err(ErrorKind::PermissionDenied.into());
        }
        if self.occupe.swap(true, SeqCst) {
            let refus = "Une autre session pilote déjà le navigateur.";
            return self.accueillir(&mut flux, Some(refus.into())).await;
        }
        let garde = Arc::new(Garde::default());
        let _occupation = Occupation(&self.occupe, garde.clone());
        let ouverture = {
            let (navigateur, garde) = ((self.navigateur)(garde.clone()), garde.clone());
            let (arret, journal) = (self.arret.clone(), Journal::new(self.journal.clone()));
            move || Session::ouvrir(navigateur, garde, arret, journal)
        };
        let mut session = match self.pendant(&mut flux, &garde, ouverture).await? {
            Ok(session) => session,
            Err(refus) => return self.accueillir(&mut flux, Some(refus)).await,
        };
        self.accueillir(&mut flux, None).await?;
        loop {
            let commande: Commande = recevoir(&mut flux).await?;
            let reponse;
            (session, reponse) = self
                .pendant(&mut flux, &garde, move || {
                    let reponse = session.executer(commande);
                    (session, reponse)
                })
                .await?;
            envoyer(&mut flux, &reponse).await?;
        }
    }

    async fn accueillir(
        &self,
        flux: &mut (impl AsyncWrite + Unpin),
        refus: Option<String>,
    ) -> Result<()> {
        let preuve = self.preuve.clone();
        envoyer(flux, &Accueil { preuve, refus }).await
    }

    /// Exécute sur un autre fil. Si l'assistant part avant la fin, la session est finie : un accord
    /// donné ensuite ne déclenche plus rien.
    async fn pendant<T: Send + 'static>(
        &self,
        flux: &mut (impl AsyncBufReadExt + Unpin),
        garde: &Garde,
        travail: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T> {
        let mut tache = tokio::task::spawn_blocking(travail);
        tokio::select! {
            biased;
            fini = &mut tache => Ok(fini?),
            // La passerelle attend sa réponse avant de reparler : ceci est donc une coupure.
            _ = flux.fill_buf() => {
                garde.finir();
                let _ = tache.await;
                Err(ErrorKind::ConnectionAborted.into())
            }
        }
    }
}

/// Côté passerelle : une session avec le navigateur.
pub struct Connexion(BufReader<systeme::Flux>);

impl Connexion {
    /// L'erreur est un message pour l'assistant.
    pub async fn ouvrir(donnees: &Path) -> std::result::Result<Self, String> {
        let acces = lire_acces(donnees).map_err(|_| {
            "Le navigateur est fermé, ou l'accès de l'assistant n'y est pas activé. L'utilisateur doit l'activer lui-même : menu ☰ puis Claude."
        })?;
        let flux = systeme::connecter(&acces.adresse).await;
        let mut flux = BufReader::new(flux.map_err(|e| format!("Navigateur injoignable : {e}"))?);
        let ouverture = async {
            envoyer(&mut flux, &acces.jeton).await?;
            recevoir::<Accueil>(&mut flux).await
        };
        match ouverture.await {
            Ok(accueil) if accueil.preuve != acces.preuve => {
                Err("Un autre programme a pris la place du navigateur.".into())
            }
            Ok(Accueil { refus: None, .. }) => Ok(Self(flux)),
            Ok(Accueil {
                refus: Some(refus), ..
            }) => Err(refus),
            Err(e) => Err(format!("Session refusée : {e}")),
        }
    }

    pub async fn demander(&mut self, commande: &Commande) -> Result<Reponse> {
        // Envoyée quand même, elle ferait couper la session par le navigateur.
        if serde_json::to_vec(commande)?.len() as u64 >= LIGNE_MAX {
            return Ok(Reponse {
                message: "Texte ou adresse beaucoup trop long.".into(),
                ..Reponse::default()
            });
        }
        envoyer(&mut self.0, commande).await?;
        recevoir(&mut self.0).await
    }
}

async fn envoyer(flux: &mut (impl AsyncWrite + Unpin), message: &impl Serialize) -> Result<()> {
    let mut ligne = serde_json::to_vec(message)?;
    ligne.push(b'\n');
    flux.write_all(&ligne).await?;
    flux.flush().await
}

async fn recevoir<T: DeserializeOwned>(flux: &mut (impl AsyncBufReadExt + Unpin)) -> Result<T> {
    let mut ligne = Vec::new();
    flux.take(LIGNE_MAX).read_until(b'\n', &mut ligne).await?;
    if ligne.last() != Some(&b'\n') {
        // Coupée, ou trop longue.
        return Err(ErrorKind::UnexpectedEof.into());
    }
    Ok(serde_json::from_slice(&ligne)?)
}

fn lire_acces(donnees: &Path) -> Result<Acces> {
    let mut json = String::new();
    let fichier = std::fs::File::open(donnees.join("ia").join("acces"))?;
    fichier.take(4096).read_to_string(&mut json)?;
    Ok(serde_json::from_str(&json)?)
}

fn publier(dossier: &Path, acces: &Acces) -> Result<Fichier> {
    let chemin = dossier.join("acces");
    // Laissé par un arrêt brutal. Recréé plutôt que réécrit, pour en fixer les droits.
    let _ = std::fs::remove_file(&chemin);
    let mut fichier = ouvrir_prive(OpenOptions::new().write(true).create_new(true), &chemin)?;
    fichier.write_all(&serde_json::to_vec(acces)?)?;
    Ok(Fichier(chemin))
}

fn dossier_prive(dossier: &Path) -> Result<()> {
    std::fs::create_dir_all(dossier)?;
    #[cfg(unix)]
    std::fs::set_permissions(dossier, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

fn hasard() -> Result<String> {
    let mut octets = [0; 32];
    getrandom::fill(&mut octets).map_err(Error::other)?;
    Ok(octets.iter().map(|o| format!("{o:02x}")).collect())
}

#[cfg(unix)]
mod systeme {
    use std::io::{ErrorKind, Result};
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;
    use tokio::net::{UnixListener, UnixStream};

    pub type Flux = UnixStream;

    pub struct Ecoute {
        socket: UnixListener,
        utilisateur: u32,
        pub adresse: String,
    }

    impl Ecoute {
        pub fn ouvrir(dossier: &Path) -> Result<Self> {
            let chemin = dossier.join("canal");
            let _ = std::fs::remove_file(&chemin);
            Ok(Self {
                socket: UnixListener::bind(&chemin)?,
                utilisateur: std::fs::metadata(dossier)?.uid(),
                adresse: chemin.to_str().ok_or(ErrorKind::InvalidFilename)?.into(),
            })
        }

        pub async fn accepter(&mut self) -> Result<Flux> {
            let (flux, _) = self.socket.accept().await?;
            if flux.peer_cred()?.uid() != self.utilisateur {
                return Err(ErrorKind::PermissionDenied.into());
            }
            Ok(flux)
        }
    }

    pub async fn connecter(adresse: &str) -> Result<Flux> {
        UnixStream::connect(adresse).await
    }
}

#[cfg(windows)]
mod systeme {
    use std::io::Result;
    use std::path::Path;
    use tokio::net::windows::named_pipe::{
        ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
    };

    pub type Flux = NamedPipeClient;

    /// Les droits par défaut d'un canal nommé réservent l'écriture à l'utilisateur, au système et
    /// aux administrateurs. Le nom au hasard et `first_pipe_instance` empêchent un autre compte de
    /// prendre la place du navigateur.
    pub struct Ecoute {
        suivant: NamedPipeServer,
        pub adresse: String,
    }

    impl Ecoute {
        pub fn ouvrir(_dossier: &Path) -> Result<Self> {
            let adresse = format!(r"\\.\pipe\naviguateur-ia-{}", super::hasard()?);
            let suivant = ServerOptions::new()
                .first_pipe_instance(true)
                .reject_remote_clients(true)
                .create(&adresse)?;
            Ok(Self { suivant, adresse })
        }

        pub async fn accepter(&mut self) -> Result<NamedPipeServer> {
            let connexion = self.suivant.connect().await;
            let suivant = ServerOptions::new()
                .reject_remote_clients(true)
                .create(&self.adresse)?;
            // Remplacé même après un échec : l'ancien ne servirait plus.
            let flux = std::mem::replace(&mut self.suivant, suivant);
            connexion.map(|()| flux)
        }
    }

    pub async fn connecter(adresse: &str) -> Result<Flux> {
        ClientOptions::new().open(adresse)
    }
}
