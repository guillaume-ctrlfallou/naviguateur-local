//! Avertissement avant d'ouvrir un site dangereux, et mise à jour de la liste.

use super::instance::{Espace, instance};
use crate::danger::{self, Liste};
use cef::*;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::SystemTime;
use url::form_urlencoded::{Serializer, parse};

pub const PAGE: &str = "naviguateur://danger/";
/// La liste fait 16 Mo. Au-delà, ce n'est plus elle.
const MAXIMUM: usize = 64 << 20;
const HEURE: i64 = 3_600_000;

/// Lue du disque au premier besoin : une navigation qui arrive avant la fin attend.
static LISTE: LazyLock<RwLock<Option<Liste>>> =
    LazyLock::new(|| RwLock::new(Liste::ouvrir(&instance().racine)));

/// Le lien « Continuer » doit le rendre : un site ne peut donc pas lever l'avertissement lui-même.
pub static JETON: LazyLock<String> = LazyLock::new(|| {
    rusqlite::Connection::open_in_memory()
        .and_then(|b| b.query_row("SELECT hex(randomblob(16))", [], |l| l.get(0)))
        .expect("SQLite en mémoire")
});

thread_local! {
    /// Sites ouverts malgré l'avertissement, jusqu'à la fermeture du navigateur.
    static ACCEPTES: RefCell<HashSet<String>> = RefCell::default();
    static EN_COURS: RefCell<Option<Urlrequest>> = const { RefCell::new(None) };
    static DATE: Cell<Option<SystemTime>> = const { Cell::new(None) };
}

#[cfg(feature = "essais")]
fn source() -> Option<String> {
    std::env::var("NAVIGUATEUR_ESSAI_DANGER").ok()
}

#[cfg(not(feature = "essais"))]
fn source() -> Option<String> {
    const SOURCE: &str =
        "https://raw.githubusercontent.com/hagezi/dns-blocklists/main/wildcard/tif-onlydomains.txt";
    Some(SOURCE.into())
}

/// Où aller à la place de `cible`, si on ne doit pas l'ouvrir telle quelle.
pub fn detour(cible: &str) -> Option<String> {
    if let Some(demande) = cible.strip_prefix(PAGE) {
        let (jeton, url) = lire(demande);
        if jeton != *JETON {
            return None;
        }
        ACCEPTES.with_borrow_mut(|a| a.insert(danger::hote(&url).unwrap_or_default()));
        return Some(url);
    }
    let hote = danger::hote(cible)?;
    let dangereux = LISTE
        .read()
        .ok()?
        .as_ref()
        .is_some_and(|l| l.contient(&hote));
    (dangereux && !ACCEPTES.with_borrow(|a| a.contains(&hote))).then(|| adresse(PAGE, "", cible))
}

/// `page` attend `url`, et `jeton` prouve que le lien vient de nous.
pub fn adresse(page: &str, jeton: &str, url: &str) -> String {
    let mut demande = Serializer::new(String::new());
    demande.append_pair("url", url);
    if !jeton.is_empty() {
        demande.append_pair("jeton", jeton);
    }
    format!("{page}?{}", demande.finish())
}

pub fn lire(demande: &str) -> (String, String) {
    let champ = |nom: &str| {
        let demande = demande.trim_start_matches('?').as_bytes();
        parse(demande)
            .find(|p| p.0 == nom)
            .map(|p| p.1.into_owned())
            .unwrap_or_default()
    };
    (champ("jeton"), champ("url"))
}

pub fn page(adresse_page: &str, accueil: &str) -> String {
    let (_, url) = lire(adresse_page.trim_start_matches(PAGE));
    crate::pages::danger(
        &danger::hote(&url).unwrap_or_default(),
        &adresse(PAGE, &JETON, &url),
        accueil,
    )
}

/// Une fois par heure : reprend la liste du disque si elle a changé, la télécharge si elle a vieilli.
pub fn programmer() {
    let racine = &instance().racine;
    let date = danger::date(racine);
    // Au démarrage, `LISTE` se charge seule.
    let changee = DATE.replace(date) != date;
    std::thread::spawn(move || {
        LazyLock::force(&LISTE);
        if changee && let Some(liste) = Liste::ouvrir(racine) {
            poser(liste);
        }
    });
    // L'instance Tor ne télécharge rien : elle lit la liste que l'autre a laissée.
    if instance().espace == Espace::Comptes && danger::perimee(racine) {
        telecharger();
    }
    post_delayed_task(ThreadId::UI, Some(&mut Ronde::new()), HEURE);
}

fn poser(liste: Liste) {
    if let Ok(mut place) = LISTE.write() {
        *place = Some(liste);
    }
}

/// À appeler avant la fin de CEF.
pub fn arreter() {
    if let Some(requete) = EN_COURS.take() {
        requete.cancel();
    }
}

fn telecharger() {
    let (Some(source), Some(mut requete)) = (source(), request_create()) else {
        return;
    };
    requete.set_url(Some(&source.as_str().into()));
    // Sans cookie (réglage par défaut), et sans copie dans le cache : la liste est déjà gardée.
    requete.set_flags(sys::cef_urlrequest_flags_t::UR_FLAG_DISABLE_CACHE.0 as i32);
    let mut reception = Reception::new(Arc::default());
    let en_cours = urlrequest_create(Some(&mut requete), Some(&mut reception), None);
    EN_COURS.set(en_cours);
}

wrap_task! {
    struct Ronde;

    impl Task {
        fn execute(&self) {
            programmer();
        }
    }
}

wrap_urlrequest_client! {
    struct Reception {
        recu: Arc<Mutex<Vec<u8>>>,
    }

    impl UrlrequestClient {
        fn on_download_data(&self, requete: Option<&mut Urlrequest>, octets: *const u8, taille: usize) {
            let Ok(mut recu) = self.recu.lock() else { return };
            let debut = recu.len();
            if debut + taille > MAXIMUM {
                requete.inspect(|r| r.cancel());
                return;
            }
            // CEF copie les octets dans le flux, puis du flux vers notre tampon.
            let Some(flux) = stream_reader_create_for_data(octets.cast_mut(), taille) else { return };
            recu.resize(debut + taille, 0);
            flux.read(recu[debut..].as_mut_ptr(), 1, taille);
        }

        fn on_request_complete(&self, requete: Option<&mut Urlrequest>) {
            EN_COURS.set(None);
            let complete = requete.is_some_and(|r| {
                r.request_status() == UrlrequestStatus::SUCCESS
                    && r.response().is_some_and(|r| r.status() == 200)
            });
            // Un échec laisse la liste précédente, et la ronde suivante recommence.
            if !complete {
                return eprintln!("Liste des sites dangereux : téléchargement impossible");
            }
            let recu = self.recu.lock().map(|mut r| std::mem::take(&mut *r)).unwrap_or_default();
            std::thread::spawn(|| match danger::remplacer(&instance().racine, recu) {
                Ok(liste) => poser(liste),
                Err(erreur) => eprintln!("Liste des sites dangereux : {erreur}"),
            });
        }
    }
}
