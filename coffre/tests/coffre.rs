//! Le programme réel, lancé comme le fera le navigateur, avec la vraie dérivation de clé.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::{Value as Champ, fields};
use keepass::{Database, DatabaseKey};
use serde_json::{Value, json};

const MAITRE: &str = "cheval agrafe pile";

struct Coffre {
    processus: Child,
    sortie: BufReader<ChildStdout>,
}

impl Coffre {
    fn lancer(fichier: &Path, delai: u32) -> Self {
        let mut processus = commande(fichier, delai).spawn().unwrap();
        let sortie = BufReader::new(processus.stdout.take().unwrap());
        Self { processus, sortie }
    }

    fn brut(&mut self, ligne: &str) -> Value {
        let entree = self.processus.stdin.as_mut().unwrap();
        entree.write_all(ligne.as_bytes()).unwrap();
        entree.write_all(b"\n").unwrap();
        let mut reponse = String::new();
        self.sortie.read_line(&mut reponse).unwrap();
        serde_json::from_str(&reponse).unwrap_or(Value::Null)
    }

    fn dire(&mut self, commande: Value) -> Value {
        self.brut(&commande.to_string())
    }

    fn entrees(&mut self) -> Vec<Value> {
        self.dire(json!("lister"))["entrees"]
            .as_array()
            .unwrap()
            .clone()
    }

    fn ajouter(&mut self, origine: &str, identifiant: &str, mot_de_passe: &str) -> Value {
        self.dire(json!({"ajouter": {
            "origine": origine, "identifiant": identifiant, "mot_de_passe": mot_de_passe
        }}))
    }

    fn remplir(&mut self, id: &Value, origine: &str) -> Value {
        self.dire(json!({"remplir": {"id": id, "origine": origine}}))
    }

    /// Ferme l'entrée, comme le système à la mort du navigateur.
    fn quitter(mut self) {
        drop(self.processus.stdin.take());
        assert!(self.processus.wait().unwrap().success());
    }
}

impl Drop for Coffre {
    fn drop(&mut self) {
        let _ = self.processus.kill();
        let _ = self.processus.wait();
    }
}

fn commande(fichier: &Path, delai: u32) -> Command {
    let mut commande = Command::new(env!("CARGO_BIN_EXE_naviguateur-coffre"));
    commande
        .arg(format!("--fichier={}", fichier.display()))
        .arg(format!("--delai={delai}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    commande
}

fn fichier(nom: &str) -> PathBuf {
    let dossier = Path::new(env!("CARGO_TARGET_TMPDIR")).join(nom);
    let _ = fs::remove_dir_all(&dossier);
    fs::create_dir_all(&dossier).unwrap();
    dossier.join("coffre.kdbx")
}

fn creer(maitre: &str) -> Value {
    json!({"creer": {"maitre": maitre}})
}

fn ouvrir(maitre: &str) -> Value {
    json!({"ouvrir": {"maitre": maitre}})
}

fn erreur(nom: &str) -> Value {
    json!({ "erreur": nom })
}

#[test]
fn vie_d_un_compte() {
    let fichier = fichier("vie");
    let mut coffre = Coffre::lancer(&fichier, 600);
    assert_eq!(coffre.dire(json!("etat")), json!({"etat": "absent"}));
    assert_eq!(coffre.dire(ouvrir(MAITRE)), erreur("absent"));
    assert_eq!(
        coffre.dire(creer("trop court")),
        erreur("maitre_trop_court")
    );
    assert_eq!(coffre.dire(creer(MAITRE)), json!("fait"));
    assert_eq!(coffre.dire(creer(MAITRE)), erreur("deja_cree"));

    let secret = " é\"<&>\\🔑 ]]> ";
    assert_eq!(
        coffre.ajouter("https://site.fr/connexion", "", secret),
        json!("fait")
    );
    let liste = coffre.entrees();
    assert_eq!(liste[0]["adresse"], "https://site.fr");
    assert!(!json!(liste).to_string().contains("🔑"));
    let id = &liste[0]["id"];
    assert_eq!(
        coffre.dire(json!({"modifier": {"id": id, "identifiant": "moi"}})),
        json!("fait")
    );
    coffre.quitter();

    let octets = fs::read(&fichier).unwrap();
    assert!(!octets.windows(7).any(|o| o == b"site.fr"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&fichier).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    let mut coffre = Coffre::lancer(&fichier, 600);
    assert_eq!(coffre.dire(json!("etat")), json!({"etat": "verrouille"}));
    assert_eq!(coffre.dire(json!("lister")), erreur("verrouille"));
    assert_eq!(coffre.remplir(id, "https://site.fr"), erreur("verrouille"));
    assert_eq!(
        coffre.dire(ouvrir("mauvais mot de passe")),
        erreur("mauvais_mot_de_passe")
    );
    assert_eq!(coffre.dire(ouvrir(MAITRE)), json!("fait"));
    assert_eq!(
        coffre.remplir(id, "https://site.fr/page"),
        json!({"identifiants": {"identifiant": "moi", "mot_de_passe": secret}})
    );
    assert_eq!(coffre.dire(json!({"supprimer": {"id": id}})), json!("fait"));
    assert_eq!(coffre.remplir(id, "https://site.fr"), erreur("introuvable"));
    assert_eq!(coffre.dire(json!("verrouiller")), json!("fait"));
    assert_eq!(coffre.dire(json!("etat")), json!({"etat": "verrouille"}));
}

#[test]
fn un_autre_site_n_obtient_rien() {
    let mut coffre = Coffre::lancer(&fichier("origine"), 600);
    coffre.dire(creer(MAITRE));
    coffre.ajouter("https://banque.fr", "moi", "secret");
    let id = &coffre.entrees()[0]["id"];
    for origine in [
        "https://pirate.fr",
        "https://banque.fr.pirate.fr",
        "https://banque.fr@pirate.fr",
        "https://compte.banque.fr",
        "https://banque.fr:8443",
        "http://banque.fr",
        "null",
        "",
    ] {
        assert_eq!(coffre.remplir(id, origine), erreur("origine"), "{origine}");
        let vues = coffre.dire(json!({"correspondances": {"origine": origine}}));
        assert!(
            vues == erreur("origine") || vues == json!({"entrees": []}),
            "{origine}"
        );
    }
    let vues = coffre.dire(json!({"correspondances": {"origine": "https://banque.fr/"}}));
    assert_eq!(vues["entrees"][0]["identifiant"], "moi");
    assert_eq!(
        coffre.ajouter("http://site.fr", "moi", "secret"),
        erreur("origine")
    );
}

#[test]
fn verrouillage_apres_inactivite() {
    let mut coffre = Coffre::lancer(&fichier("inactivite"), 2);
    assert_eq!(coffre.dire(creer(MAITRE)), json!("fait"));
    assert_eq!(coffre.dire(json!("lister")), json!({"entrees": []}));
    // Les demandes que le navigateur envoie seul ne tiennent pas le coffre ouvert.
    for _ in 0..15 {
        std::thread::sleep(Duration::from_millis(200));
        coffre.dire(json!({"correspondances": {"origine": "https://site.fr"}}));
    }
    assert_eq!(coffre.dire(json!("etat")), json!({"etat": "verrouille"}));
    assert_eq!(coffre.dire(json!("lister")), erreur("verrouille"));
}

#[test]
fn jamais_deux_ecrivains() {
    let fichier = fichier("ecrivains");
    let mut coffre = Coffre::lancer(&fichier, 600);
    coffre.dire(creer(MAITRE));
    let second = commande(&fichier, 600).output().unwrap();
    assert!(!second.status.success());

    // Un autre programme KeePass a enregistré entre-temps : son travail n'est pas écrasé.
    let mut ailleurs = fs::read(&fichier).unwrap();
    ailleurs.push(0);
    fs::write(&fichier, &ailleurs).unwrap();
    assert_eq!(
        coffre.ajouter("https://site.fr", "moi", "secret"),
        erreur("modifie_ailleurs")
    );
    assert_eq!(fs::read(&fichier).unwrap(), ailleurs);
    assert!(coffre.entrees().is_empty());
}

#[test]
fn echec_sans_perte() {
    let fichier = fichier("echec");
    let mut coffre = Coffre::lancer(&fichier, 600);
    coffre.dire(creer(MAITRE));
    let avant = fs::read(&fichier).unwrap();
    // Caractère interdit en XML : KeePassXC ne lirait plus le coffre.
    assert_eq!(
        coffre.ajouter("https://site.fr", "a\u{1}b", "secret"),
        erreur("illisible")
    );
    // Le fichier provisoire ne peut pas être créé.
    let obstacle = fichier.with_file_name("coffre.kdbx.nouveau");
    fs::create_dir(&obstacle).unwrap();
    assert_eq!(
        coffre.ajouter("https://site.fr", "moi", "secret"),
        erreur("non_enregistre")
    );
    assert_eq!(fs::read(&fichier).unwrap(), avant);
    assert!(coffre.entrees().is_empty());
    fs::remove_dir(&obstacle).unwrap();
    assert_eq!(
        coffre.ajouter("https://site.fr", "moi", "secret"),
        json!("fait")
    );
}

#[test]
fn fichier_abime() {
    let fichier = fichier("abime");
    let mut coffre = Coffre::lancer(&fichier, 600);
    coffre.dire(creer(MAITRE));
    let bon = fs::read(&fichier).unwrap();
    let milieu = bon.len() / 2;
    let mut change = bon.clone();
    change[bon.len() - 40] ^= 1;
    for octets in [&bon[..0], &bon[..20], &bon[..milieu], &change[..]] {
        fs::write(&fichier, octets).unwrap();
        assert_eq!(coffre.dire(ouvrir(MAITRE)), erreur("abime"));
    }
    // En-tête trop court pour le champ qu'il annonce : la bibliothèque panique.
    fs::write(
        &fichier,
        [&bon[..12], &[3, 1, 0, 0, 0, 1], &bon[12..]].concat(),
    )
    .unwrap();
    assert_eq!(coffre.dire(ouvrir(MAITRE)), erreur("abime"));
    fs::write(&fichier, &bon).unwrap();
    assert_eq!(coffre.dire(ouvrir(MAITRE)), json!("fait"));
}

/// Coffre créé par ce programme, puis complété par KeePassXC 2.7.6 : un compte dans un groupe, avec
/// une note, une pièce jointe et un historique, et un autre à la corbeille.
#[test]
fn echange_avec_keepassxc() {
    let fichier = fichier("keepassxc");
    fs::write(&fichier, include_bytes!("keepassxc.kdbx")).unwrap();
    let mut coffre = Coffre::lancer(&fichier, 600);
    assert_eq!(coffre.dire(ouvrir(MAITRE)), json!("fait"));
    let mut titres: Vec<_> = coffre
        .entrees()
        .iter()
        .map(|e| e["titre"].clone())
        .collect();
    titres.sort_by_key(Value::to_string);
    assert_eq!(titres, ["Compte", "site.fr"]);

    let vues = coffre.dire(json!({"correspondances": {"origine": "https://banque.fr"}}));
    assert_eq!(
        coffre.remplir(&vues["entrees"][0]["id"], "https://banque.fr"),
        json!({"identifiants": {"identifiant": "moi", "mot_de_passe": "secret"}})
    );
    let jete = coffre.dire(json!({"correspondances": {"origine": "https://jete.fr"}}));
    assert_eq!(jete, json!({"entrees": []}));
    // Refusé si la pièce jointe, la note ou l'historique ne se relisaient pas à l'identique.
    assert_eq!(
        coffre.ajouter("https://neuf.fr", "moi", "secret"),
        json!("fait")
    );
}

#[test]
fn messages_refuses() {
    let mut coffre = Coffre::lancer(&fichier("messages"), 600);
    for ligne in [
        "",
        "bonjour",
        "{}",
        "\"exporter\"",
        r#"{"creer":{}}"#,
        r#"{"etat":1}"#,
        r#"{"creer":{"maitre":"cheval agrafe pile","x":1}}"#,
    ] {
        assert_eq!(coffre.brut(ligne), erreur("illisible"), "{ligne}");
    }
    assert_eq!(coffre.dire(json!("etat")), json!({"etat": "absent"}));
    // Trop long : le programme s'arrête sans répondre.
    let entree = coffre.processus.stdin.as_mut().unwrap();
    let _ = entree.write_all(&[b'a'; 65 * 1024]);
    let mut reponse = String::new();
    let _ = coffre.sortie.read_line(&mut reponse);
    assert_eq!(reponse, "");
    assert!(coffre.processus.wait().unwrap().success());
}

/// Réglage de dérivation des coffres d'essai, écrits avec la bibliothèque.
fn argon2id(passages: u64, memoire: u64) -> KdfConfig {
    KdfConfig::Argon2id {
        iterations: passages,
        memory: memoire,
        parallelism: 1,
        version: argon2::Version::Version13,
    }
}

fn base_neuve(kdf: KdfConfig) -> Database {
    let mut reglages = DatabaseConfig::default();
    reglages.kdf_config = kdf;
    Database::with_config(reglages)
}

fn base_faible() -> Database {
    base_neuve(argon2id(1, 64 * 1024))
}

fn compte(base: &mut Database, titre: &str, mot_de_passe: &str) -> String {
    let mut racine = base.root_mut();
    let mut entree = racine.add_entry();
    entree.set_unprotected(fields::TITLE, titre);
    entree.set_unprotected(fields::URL, format!("https://{titre}"));
    entree.set_unprotected(fields::USERNAME, "moi");
    entree.set_protected(fields::PASSWORD, mot_de_passe);
    entree.id().uuid().to_string()
}

fn cle() -> DatabaseKey {
    DatabaseKey::new().with_password(MAITRE)
}

fn ecrire(fichier: &Path, base: &Database) {
    let mut octets = Vec::new();
    base.save(&mut octets, cle()).unwrap();
    fs::write(fichier, octets).unwrap();
}

fn lire(fichier: &Path) -> Database {
    Database::parse(&fs::read(fichier).unwrap(), cle()).unwrap()
}

/// Un coffre contenant `base`, ouvert par le programme.
fn ouvert(fichier: &Path, base: &Database) -> Coffre {
    ecrire(fichier, base);
    let mut coffre = Coffre::lancer(fichier, 600);
    assert_eq!(coffre.dire(ouvrir(MAITRE)), json!("fait"));
    coffre
}

#[test]
fn mot_de_passe_invente() {
    let fichier = fichier("invente");
    let mut coffre = ouvert(&fichier, &base_faible());
    // Assez de tirages pour que l'absence d'une sorte de caractères se voie à coup sûr.
    for _ in 0..30 {
        assert_eq!(
            coffre.dire(json!({"ajouter": {
                "origine": "https://site.fr", "identifiant": "moi", "mot_de_passe": null
            }})),
            json!("fait")
        );
    }
    let mut vus = std::collections::HashSet::new();
    for entree in coffre.entrees() {
        let reponse = coffre.remplir(&entree["id"], "https://site.fr");
        let mot = reponse["identifiants"]["mot_de_passe"].as_str().unwrap();
        assert_eq!(mot.chars().count(), 20);
        assert!(mot.contains(|c: char| c.is_ascii_lowercase()), "{mot}");
        assert!(mot.contains(|c: char| c.is_ascii_uppercase()), "{mot}");
        assert!(mot.contains(|c: char| c.is_ascii_digit()), "{mot}");
        assert!(mot.contains(|c: char| c.is_ascii_punctuation()), "{mot}");
        assert!(vus.insert(mot.to_owned()), "deux fois {mot}");
    }
    assert_eq!(vus.len(), 30);
}

#[test]
fn ancien_format() {
    let fichier = fichier("ancien");
    ecrire(&fichier, &base_faible());
    let mut octets = fs::read(&fichier).unwrap();
    for version in [3u16, 2] {
        octets[10..12].copy_from_slice(&version.to_le_bytes());
        fs::write(&fichier, &octets).unwrap();
        let mut coffre = Coffre::lancer(&fichier, 600);
        assert_eq!(coffre.dire(ouvrir(MAITRE)), erreur("ancien_format"));
        assert_eq!(coffre.dire(creer(MAITRE)), erreur("deja_cree"));
        assert_eq!(fs::read(&fichier).unwrap(), octets);
    }
}

#[test]
fn historique_du_plus_ancien_au_plus_recent() {
    let fichier = fichier("historique");
    let mut base = base_faible();
    let id = compte(&mut base, "site.fr", "v0");
    let mut coffre = ouvert(&fichier, &base);
    for mot in ["v1", "v2", "v3"] {
        assert_eq!(
            coffre.dire(json!({"modifier": {"id": id, "mot_de_passe": mot}})),
            json!("fait")
        );
    }
    let base = lire(&fichier);
    let entree = base.iter_all_entries().next().unwrap();
    assert_eq!(entree.get_password(), Some("v3"));
    let anciens: Vec<_> = (0..entree.history.as_ref().unwrap().get_entries().len())
        .map(|i| {
            entree
                .historical(i)
                .unwrap()
                .get_password()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(anciens, ["v0", "v1", "v2"]);
}

#[test]
fn icone_personnelle_gardee() {
    let fichier = fichier("icone");
    let mut base = base_faible();
    let id = compte(&mut base, "site.fr", "secret");
    let entree = base.iter_all_entries().next().unwrap().id();
    base.entry_mut(entree)
        .unwrap()
        .set_icon_custom_new(vec![1, 2, 3]);
    let mut coffre = ouvert(&fichier, &base);
    assert_eq!(
        coffre.dire(json!({"modifier": {"id": id, "identifiant": "autre"}})),
        json!("fait")
    );
    let base = lire(&fichier);
    let entree = base.iter_all_entries().next().unwrap();
    assert_eq!(entree.custom_icon().unwrap().data, [1, 2, 3]);
    let ancienne = entree.historical(0).unwrap();
    assert_eq!(ancienne.custom_icon().unwrap().data, [1, 2, 3]);
}

#[test]
fn suppression_definitive_avec_pieces_jointes() {
    let fichier = fichier("jointes");
    let mut base = base_faible();
    base.meta.recyclebin_enabled = Some(false);
    let premier = compte(&mut base, "un.fr", "secret");
    compte(&mut base, "deux.fr", "secret");
    // La pièce de l'entrée supprimée prend le premier numéro.
    for (titre, contenu) in [("un.fr", 1u8), ("deux.fr", 2)] {
        let id = base
            .iter_all_entries()
            .find(|e| e.get_title() == Some(titre))
            .unwrap()
            .id();
        base.entry_mut(id)
            .unwrap()
            .add_attachment(titre, Champ::unprotected(vec![contenu]));
    }
    let mut coffre = ouvert(&fichier, &base);
    assert_eq!(
        coffre.dire(json!({"supprimer": {"id": premier}})),
        json!("fait")
    );
    let base = lire(&fichier);
    assert_eq!(base.num_entries(), 1);
    assert!(base.recycle_bin().is_none());
    let reste = base.iter_all_entries().next().unwrap();
    assert_eq!(
        *reste.attachment_by_name("deux.fr").unwrap().data.get(),
        [2]
    );
}

#[test]
fn suppression_vers_la_corbeille() {
    let fichier = fichier("corbeille");
    let mut base = base_faible();
    let id = compte(&mut base, "site.fr", "secret");
    assert!(base.recycle_bin().is_none());
    let mut coffre = ouvert(&fichier, &base);
    assert_eq!(coffre.dire(json!({"supprimer": {"id": id}})), json!("fait"));
    assert!(coffre.entrees().is_empty());
    let vues = coffre.dire(json!({"correspondances": {"origine": "https://site.fr"}}));
    assert_eq!(vues, json!({"entrees": []}));
    assert_eq!(
        coffre.remplir(&json!(id), "https://site.fr"),
        erreur("introuvable")
    );
    let base = lire(&fichier);
    let corbeille = base.recycle_bin().unwrap().id();
    let entree = base.iter_all_entries().next().unwrap();
    assert_eq!(entree.id().uuid().to_string(), id);
    assert_eq!(entree.parent().id(), corbeille);
}

#[test]
fn enregistrement_d_un_autre_programme_pendant_l_ajout() {
    let fichier = fichier("pendant");
    // Dérivation de plusieurs secondes : l'écriture tombe sûrement pendant l'ajout.
    let mut coffre = ouvert(&fichier, &base_neuve(argon2id(20, 128 * 1024 * 1024)));
    let mut ailleurs = fs::read(&fichier).unwrap();
    ailleurs.push(0);
    let debut = Instant::now();
    let reponse = std::thread::scope(|fils| {
        fils.spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            fs::write(&fichier, &ailleurs).unwrap();
        });
        coffre.ajouter("https://site.fr", "moi", "secret")
    });
    assert!(
        debut.elapsed() > Duration::from_secs(1),
        "essai non probant"
    );
    assert_eq!(reponse, erreur("modifie_ailleurs"));
    assert_eq!(fs::read(&fichier).unwrap(), ailleurs);
}

/// SHA-256 (FIPS 180-4), pour refaire l'empreinte d'un en-tête trafiqué. Le coffre n'en dépend pas.
fn sha256(message: &[u8]) -> Vec<u8> {
    let premiers: Vec<u32> = (2..312)
        .filter(|n| (2..*n).all(|d| n % d != 0))
        .take(64)
        .collect();
    let fraction = |x: f64| (x.fract() * 4_294_967_296.0) as u32;
    let k: Vec<u32> = premiers
        .iter()
        .map(|p| fraction(f64::from(*p).cbrt()))
        .collect();
    let mut h: [u32; 8] = std::array::from_fn(|i| fraction(f64::from(premiers[i]).sqrt()));
    let mut blocs = message.to_vec();
    blocs.push(0x80);
    blocs.resize((blocs.len() + 8).next_multiple_of(64) - 8, 0);
    blocs.extend((message.len() as u64 * 8).to_be_bytes());
    for bloc in blocs.chunks(64) {
        let mut w = [0u32; 64];
        for (mot, octets) in w.iter_mut().zip(bloc.chunks(4)) {
            *mot = u32::from_be_bytes(octets.try_into().unwrap());
        }
        for i in 16..64 {
            let (a, b) = (w[i - 15], w[i - 2]);
            w[i] = w[i - 16]
                .wrapping_add(a.rotate_right(7) ^ a.rotate_right(18) ^ (a >> 3))
                .wrapping_add(w[i - 7])
                .wrapping_add(b.rotate_right(17) ^ b.rotate_right(19) ^ (b >> 10));
        }
        let mut v = h;
        for i in 0..64 {
            let [a, b, c, d, e, f, g, fin] = v;
            let t1 = fin
                .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
                .wrapping_add((e & f) ^ (!e & g))
                .wrapping_add(k[i])
                .wrapping_add(w[i]);
            let t2 = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
                .wrapping_add((a & b) ^ (a & c) ^ (b & c));
            v = [t1.wrapping_add(t2), a, b, c, d.wrapping_add(t1), e, f, g];
        }
        for (total, x) in h.iter_mut().zip(v) {
            *total = total.wrapping_add(x);
        }
    }
    h.iter().flat_map(|x| x.to_be_bytes()).collect()
}

/// Remplace un nombre du dictionnaire de dérivation et refait l'empreinte de l'en-tête.
fn trafiquer(octets: &[u8], nom: u8, valeur: u64) -> Vec<u8> {
    let mut fin = 12;
    loop {
        let sorte = octets[fin];
        let taille = u32::from_le_bytes(octets[fin + 1..fin + 5].try_into().unwrap());
        fin += 5 + taille as usize;
        if sorte == 0 {
            break;
        }
    }
    assert_eq!(sha256(&octets[..fin]), octets[fin..fin + 32]);
    let motif = [1, 0, 0, 0, nom, 8, 0, 0, 0];
    let place = octets[..fin]
        .windows(motif.len())
        .position(|o| o == motif)
        .unwrap()
        + motif.len();
    let mut sortie = octets.to_vec();
    sortie[place..place + 8].copy_from_slice(&valeur.to_le_bytes());
    let empreinte = sha256(&sortie[..fin]);
    sortie[fin..fin + 32].copy_from_slice(&empreinte);
    sortie
}

#[test]
fn reglages_de_cle_demesures() {
    let fichier = fichier("demesure");
    ecrire(&fichier, &base_faible());
    let bon = fs::read(&fichier).unwrap();
    let mut coffre = Coffre::lancer(&fichier, 600);
    // 4 Tio dépasse ce que la bibliothèque sait compter ; 2 Tio, non : elle tenterait de les
    // réserver.
    for (nom, valeur) in [
        (b'M', 4 << 40),
        (b'M', 2 << 40),
        (b'I', u64::from(u32::MAX)),
    ] {
        fs::write(&fichier, trafiquer(&bon, nom, valeur)).unwrap();
        let (envoi, reception) = channel();
        let entree = coffre.processus.stdin.as_mut().unwrap();
        writeln!(entree, "{}", ouvrir(MAITRE)).unwrap();
        let sortie = &mut coffre.sortie;
        let processus = &mut coffre.processus;
        std::thread::scope(|fils| {
            fils.spawn(move || {
                let mut reponse = String::new();
                let _ = sortie.read_line(&mut reponse);
                let _ = envoi.send(reponse);
            });
            let reponse = reception.recv_timeout(Duration::from_secs(10));
            if reponse.is_err() {
                processus.kill().unwrap();
            }
            assert_eq!(
                serde_json::from_str::<Value>(&reponse.expect("aucune réponse")).ok(),
                Some(erreur("abime"))
            );
        });
    }
    assert_eq!(coffre.dire(json!("etat")), json!({"etat": "verrouille"}));
}

#[cfg(unix)]
#[test]
fn un_lien_reste_un_lien() {
    let lien = fichier("lien");
    let cible = lien.with_file_name("cible.kdbx");
    ecrire(&cible, &base_faible());
    std::os::unix::fs::symlink(&cible, &lien).unwrap();
    let mut coffre = Coffre::lancer(&lien, 600);
    assert_eq!(coffre.dire(ouvrir(MAITRE)), json!("fait"));
    assert_eq!(
        coffre.ajouter("https://site.fr", "moi", "secret"),
        json!("fait")
    );
    assert!(fs::symlink_metadata(&lien).unwrap().is_symlink());
    assert_eq!(lire(&cible).num_entries(), 1);
}

#[test]
fn renvoi_refuse() {
    let mut base = base_faible();
    let id = compte(&mut base, "site.fr", "{REF:P@I:0123456789ABCDEF}");
    let mut coffre = ouvert(&fichier("renvoi"), &base);
    assert_eq!(
        coffre.remplir(&json!(id), "https://site.fr"),
        erreur("renvoi")
    );
}

/// Tout ce qu'une entrée contient, versions anciennes comprises.
fn contenu(base: &Database, titre: &str) -> Vec<impl PartialEq + use<>> {
    let entree = base
        .iter_all_entries()
        .find(|e| e.get_title() == Some(titre))
        .unwrap();
    let anciennes = entree.history.as_ref().map_or(0, |h| h.get_entries().len());
    std::iter::once(None)
        .chain((0..anciennes).map(Some))
        .map(|i| {
            let version = match i {
                Some(i) => entree.historical(i).unwrap(),
                None => base.entry(entree.id()).unwrap(),
            };
            let jointes: std::collections::BTreeMap<_, _> = version
                .attachments_named()
                .map(|(nom, piece)| (nom.to_owned(), piece.data.get().clone()))
                .collect();
            (version.fields.clone(), version.times.clone(), jointes)
        })
        .collect()
}

#[test]
fn le_reste_du_coffre_keepassxc_est_intact() {
    let fichier = fichier("intact");
    let mut base = Database::parse(include_bytes!("keepassxc.kdbx"), cle()).unwrap();
    base.upgrade().unwrap();
    // Le coffre de KeePassXC n'a pas de champ personnel : on en ajoute.
    let id = base
        .iter_all_entries()
        .find(|e| e.get_title() == Some("Compte"))
        .unwrap()
        .id();
    let mut entree = base.entry_mut(id).unwrap();
    entree.set_unprotected("Question", "chat");
    entree.set_protected("Code", "1234");
    let avant = contenu(&base, "Compte");
    let autre = base
        .iter_all_entries()
        .find(|e| e.get_title() == Some("site.fr"))
        .unwrap()
        .id()
        .uuid()
        .to_string();
    let mut coffre = ouvert(&fichier, &base);
    assert_eq!(
        coffre.dire(json!({"modifier": {"id": autre, "identifiant": "autre"}})),
        json!("fait")
    );
    let apres = lire(&fichier);
    assert!(contenu(&apres, "Compte") == avant);
    let entree = apres.entry(id).unwrap();
    assert!(entree.get("Notes").unwrap().contains("deux lignes"));
    assert_eq!(entree.get("Code"), Some("1234"));
    assert_eq!(entree.history.as_ref().unwrap().get_entries().len(), 2);
    assert!(entree.attachment_by_name("codes.txt").is_some());
}

#[test]
fn derivation_des_nouveaux_coffres() {
    let fichier = fichier("derivation");
    let mut coffre = Coffre::lancer(&fichier, 600);
    assert_eq!(coffre.dire(creer(MAITRE)), json!("fait"));
    assert_eq!(
        lire(&fichier).config.kdf_config,
        KdfConfig::Argon2id {
            iterations: 4,
            memory: 256 * 1024 * 1024,
            parallelism: 4,
            version: argon2::Version::Version13,
        }
    );
}

#[test]
fn delai_nul_refuse() {
    let sortie = commande(&fichier("delai"), 0).output().unwrap();
    assert!(!sortie.status.success());
    assert!(String::from_utf8_lossy(&sortie.stderr).starts_with("usage"));
}
