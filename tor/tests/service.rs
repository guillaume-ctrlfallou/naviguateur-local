//! Le programme réel, lancé comme le fera le navigateur. Aucun essai n'a besoin de joindre Tor.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Service {
    processus: Child,
    port: u16,
}

impl Service {
    fn lancer(nom: &str) -> Self {
        let mut processus = commande(0, &dossier(nom)).spawn().unwrap();
        let mut ligne = String::new();
        BufReader::new(processus.stdout.as_mut().unwrap())
            .read_line(&mut ligne)
            .unwrap();
        let port = ligne.trim_end().strip_prefix("ecoute ").expect(&ligne);
        let port = port.parse().unwrap();
        Self { processus, port }
    }

    /// Connexion SOCKS5 sans authentification, demande envoyée.
    fn demander(&self, commande: u8, hote: &str, port: u16) -> TcpStream {
        let mut flux = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        flux.write_all(&[5, 1, 0]).unwrap();
        let mut choix = [0; 2];
        flux.read_exact(&mut choix).unwrap();
        assert_eq!(choix, [5, 0]);

        let mut demande = vec![5, commande, 0];
        match hote.parse() {
            Ok(IpAddr::V4(ip)) => {
                demande.push(1);
                demande.extend(ip.octets());
            }
            Ok(IpAddr::V6(ip)) => {
                demande.push(4);
                demande.extend(ip.octets());
            }
            Err(_) => {
                demande.extend([3, hote.len() as u8]);
                demande.extend(hote.as_bytes());
            }
        }
        demande.extend(port.to_be_bytes());
        flux.write_all(&demande).unwrap();
        flux
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.processus.kill();
        let _ = self.processus.wait();
    }
}

fn dossier(nom: &str) -> PathBuf {
    let dossier = Path::new(env!("CARGO_TARGET_TMPDIR")).join(nom);
    let _ = std::fs::remove_dir_all(&dossier);
    dossier
}

fn commande(port: u16, donnees: &Path) -> Command {
    let mut commande = Command::new(env!("CARGO_BIN_EXE_naviguateur-tor"));
    commande
        .arg(format!("--port={port}"))
        .arg(format!("--donnees={}", donnees.display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    commande
}

fn code_de_sortie(processus: &mut Child) -> Option<i32> {
    let limite = Instant::now() + Duration::from_secs(20);
    while Instant::now() < limite {
        if let Some(etat) = processus.try_wait().unwrap() {
            return etat.code();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("le service tourne encore");
}

fn statut(mut flux: TcpStream) -> u8 {
    let mut reponse = [0; 4];
    flux.read_exact(&mut reponse).unwrap();
    reponse[1]
}

/// Écoute locale qui ne doit rien recevoir : le service n'ouvre pas de connexion directe.
fn temoin() -> (TcpListener, u16) {
    let temoin = TcpListener::bind("127.0.0.1:0").unwrap();
    temoin.set_nonblocking(true).unwrap();
    let port = temoin.local_addr().unwrap().port();
    (temoin, port)
}

fn silencieux(temoin: &TcpListener) -> bool {
    temoin
        .accept()
        .is_err_and(|e| e.kind() == ErrorKind::WouldBlock)
}

#[test]
fn s_arrete_quand_l_entree_se_ferme() {
    let mut service = Service::lancer("arret");
    assert!(service.processus.try_wait().unwrap().is_none());
    drop(service.processus.stdin.take());
    assert_eq!(code_de_sortie(&mut service.processus), Some(0));
}

#[test]
fn refuse_un_port_deja_pris() {
    let (_temoin, port) = temoin();
    let mut processus = commande(port, &dossier("port-pris")).spawn().unwrap();
    assert_eq!(code_de_sortie(&mut processus), Some(1));
    let sortie = processus.wait_with_output().unwrap();
    assert!(sortie.stdout.is_empty());
    assert!(!sortie.stderr.is_empty());
}

#[test]
fn refuse_des_arguments_invalides() {
    let mut processus = commande(0, Path::new("")).spawn().unwrap();
    assert_eq!(code_de_sortie(&mut processus), Some(1));
}

#[test]
fn connect_en_socks5_seulement() {
    let service = Service::lancer("commandes");
    // BIND, UDP ASSOCIATE, RESOLVE, RESOLVE_PTR.
    for commande in [2, 3, 0xF0, 0xF1] {
        assert_eq!(statut(service.demander(commande, "192.0.2.1", 80)), 7);
    }
    // SOCKS4 puis HTTP : fermés sans réponse.
    for debut in [
        &b"\x04\x01\x00\x50\x01\x01\x01\x01\x00"[..],
        b"GET / HTTP/1.1\r\n\r\n",
    ] {
        let mut flux = TcpStream::connect(("127.0.0.1", service.port)).unwrap();
        flux.set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        flux.write_all(debut).unwrap();
        let mut recu = Vec::new();
        // Une fermeture brutale est aussi un refus, mais pas un délai dépassé.
        if let Err(erreur) = flux.read_to_end(&mut recu) {
            assert_eq!(erreur.kind(), ErrorKind::ConnectionReset);
        }
        assert!(recu.is_empty());
    }
}

#[test]
fn refuse_les_adresses_locales() {
    let service = Service::lancer("locales");
    let (temoin, port) = temoin();
    for hote in [
        "127.0.0.1",
        "::1",
        "::ffff:127.0.0.1",
        "localhost",
        "0.0.0.0",
        "10.0.0.1",
        "192.168.1.1",
        "169.254.169.254",
        "fe80::1",
        "fd00::1",
    ] {
        assert_eq!(statut(service.demander(1, hote, port)), 2, "{hote}");
    }
    assert!(silencieux(&temoin));
}

#[test]
fn rien_ne_part_en_direct() {
    let service = Service::lancer("direct");
    let (temoin, port) = temoin();
    // Un système qui résoudrait ces noms lui-même tomberait sur le témoin.
    for hote in ["naviguateur.localhost", "ip6-localhost"] {
        let mut flux = service.demander(1, hote, port);
        flux.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut reponse = [0; 4];
        match flux.read_exact(&mut reponse) {
            // Sans Tor, la demande attend l'amorçage.
            Err(erreur) => assert!(
                matches!(erreur.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut),
                "{erreur}"
            ),
            // Avec Tor, le relais de sortie ne trouve pas ce nom.
            Ok(()) => assert_ne!(reponse[1], 0),
        }
    }
    assert!(silencieux(&temoin));
}

#[cfg(unix)]
#[test]
fn donnees_privees() {
    use std::os::unix::fs::PermissionsExt;
    let _service = Service::lancer("prive");
    for nom in ["etat", "cache"] {
        let chemin = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("prive")
            .join(nom);
        let droits = std::fs::metadata(chemin).unwrap().permissions().mode();
        assert_eq!(droits & 0o077, 0, "{nom} : {droits:o}");
    }
}
