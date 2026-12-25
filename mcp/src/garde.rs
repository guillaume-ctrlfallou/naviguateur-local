//! Ce que l'assistant a le droit de faire. Refus par défaut, et l'utilisateur tranche le reste.

use crate::page::{Element, propre};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard};
use tokio::sync::watch;
use url::{Host, Url};

/// Caractères écrits sur un site après un accord, avant de le redemander. C'est un total : par petits
/// morceaux, une page piégée ferait sinon sortir une conversation entière.
const SAISIE_LIBRE: usize = 200;

/// Bouton d'arrêt. Définitif : pour reprendre, l'utilisateur réactive l'accès dans le navigateur.
pub struct Arret(watch::Sender<bool>);

impl Default for Arret {
    fn default() -> Self {
        Self(watch::Sender::new(false))
    }
}

impl Arret {
    pub fn arreter(&self) {
        self.0.send_replace(true);
    }

    pub fn est_arrete(&self) -> bool {
        *self.0.borrow()
    }

    pub(crate) async fn attendre(&self) {
        // L'émetteur est dans `self` : l'attente ne peut pas échouer.
        let _ = self.0.subscribe().wait_for(|arrete| *arrete).await;
    }
}

/// Question à afficher par le navigateur, hors de la page. Les textes venus d'un site ou de
/// l'assistant sont déjà nettoyés, et toujours entre guillemets.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Question {
    /// Un programme de l'ordinateur veut piloter des onglets sans compte.
    Session,
    /// Ouvrir ce site, avec cette adresse. L'accord vaut pour le site pendant la session.
    Site { site: String, url: String },
    /// Envoyer cette adresse, écrite par l'assistant, à un site déjà permis. Pour cette fois.
    Adresse { site: String, url: String },
    /// Écrire ce texte. L'accord vaut ensuite pour quelques textes courts sur ce site.
    Saisie {
        site: String,
        champ: String,
        texte: String,
    },
    /// Cliquer sur un élément qui engage, ou dont le clic envoie un formulaire. Pour cette fois.
    Clic { site: String, bouton: String },
}

/// Droits d'une session, partagés entre elle et les gestionnaires du moteur.
#[derive(Default)]
pub struct Garde {
    finie: AtomicBool,
    etat: Mutex<Etat>,
}

#[derive(Default)]
struct Etat {
    sites: HashSet<String>,
    /// Caractères qui restent à écrire sans question, par site où la saisie est permise.
    saisies: HashMap<String, usize>,
    liens: HashSet<Url>,
    /// Dernier chargement annulé de chaque onglet.
    bloquees: HashMap<i32, Bloquee>,
    /// Onglets dont le prochain envoi de formulaire est permis.
    envois: HashSet<i32>,
}

/// Chargement annulé, en attente de l'accord de l'utilisateur.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Bloquee {
    pub url: Url,
    pub envoi: bool,
}

impl Garde {
    /// À appeler avant chaque chargement du cadre principal d'un onglet de l'assistant, redirections
    /// et clics compris. `envoi` : la méthode n'est pas GET. `false` : annuler. La session demandera
    /// alors l'accord, puis rouvrira l'adresse ou refera le clic.
    pub fn navigation(&self, onglet: i32, url: &Url, envoi: bool) -> bool {
        if self.est_finie() || refus(url).is_some() {
            return false;
        }
        let mut etat = self.etat();
        // Vers un nouveau site, l'accord d'envoi n'est pas consommé : il servira au clic refait.
        let permise = etat.sites.contains(&site(url)) && (!envoi || etat.envois.remove(&onglet));
        if !permise {
            let url = url.clone();
            etat.bloquees.insert(onglet, Bloquee { url, envoi });
        }
        permise
    }

    /// La session est terminée : une question encore affichée doit se fermer.
    pub fn est_finie(&self) -> bool {
        self.finie.load(SeqCst)
    }

    pub(crate) fn finir(&self) {
        self.finie.store(true, SeqCst);
    }

    pub(crate) fn prendre_bloquee(&self, onglet: i32) -> Option<Bloquee> {
        self.etat().bloquees.remove(&onglet)
    }

    /// Permet un seul envoi de formulaire dans cet onglet.
    pub(crate) fn permettre_envoi(&self, onglet: i32) {
        self.etat().envois.insert(onglet);
    }

    /// Rend vrai si l'envoi permis n'avait pas servi.
    pub(crate) fn retirer_envoi(&self, onglet: i32) -> bool {
        self.etat().envois.remove(&onglet)
    }

    pub(crate) fn oublier(&self, onglet: i32) {
        let mut etat = self.etat();
        etat.bloquees.remove(&onglet);
        etat.envois.remove(&onglet);
    }

    pub(crate) fn permettre_site(&self, url: &Url) {
        let mut etat = self.etat();
        etat.sites.insert(site(url));
        if url.scheme() == "http" {
            // La plupart des sites redirigent aussitôt vers HTTPS. L'inverse redemande l'accord.
            etat.sites
                .insert(site(url).replacen("http://", "https://", 1));
        }
    }

    pub(crate) fn permettre_saisie(&self, url: &Url) {
        self.etat().saisies.insert(site(url), SAISIE_LIBRE);
    }

    /// Liens d'une page lue : les suivre n'apprend rien au site sur la conversation.
    pub(crate) fn retenir_liens<'a>(&self, liens: impl Iterator<Item = &'a Url>) {
        self.etat().liens.extend(liens.cloned());
    }

    /// Question à poser avant d'ouvrir `url`, s'il en faut une. `suivie` : l'adresse vient de la page.
    pub(crate) fn question_adresse(&self, url: &Url, suivie: bool) -> Option<Question> {
        let mut etat = self.etat();
        let (site, affichee) = (site(url), propre(url.as_str(), usize::MAX));
        if !etat.sites.contains(&site) {
            return Some(Question::Site {
                site,
                url: affichee,
            });
        }
        let nue = url.path() == "/" && url.query().is_none() && url.fragment().is_none();
        if suivie || nue || etat.liens.contains(url) || etat.depenser(&site, url.as_str().len()) {
            return None;
        }
        Some(Question::Adresse {
            site,
            url: affichee,
        })
    }

    pub(crate) fn question_saisie(
        &self,
        url: &Url,
        champ: &Element,
        texte: &str,
    ) -> Option<Question> {
        let site = site(url);
        if self.etat().depenser(&site, texte.chars().count()) {
            return None;
        }
        Some(Question::Saisie {
            site,
            champ: champ.libelle(),
            texte: texte.into(),
        })
    }

    pub(crate) fn question_clic(&self, url: &Url, bouton: &Element) -> Option<Question> {
        let bouton = bouton.sensible().then(|| bouton.libelle())?;
        Some(Question::Clic {
            site: site(url),
            bouton,
        })
    }

    fn etat(&self) -> MutexGuard<'_, Etat> {
        self.etat.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Etat {
    /// Retire ces caractères de ce qui peut encore être écrit sans question. Faux s'il en reste trop peu.
    fn depenser(&mut self, site: &str, caracteres: usize) -> bool {
        let reste = self
            .saisies
            .get(site)
            .and_then(|r| r.checked_sub(caracteres));
        reste.map(|r| self.saisies.insert(site.into(), r)).is_some()
    }
}

/// `https://exemple.fr`. `www.` ne compte pas, les autres sous-domaines si.
pub fn site(url: &Url) -> String {
    let hote = url.host_str().unwrap_or_default();
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    format!(
        "{}://{}{port}",
        url.scheme(),
        hote.strip_prefix("www.").unwrap_or(hote)
    )
}

/// Pourquoi une adresse est toujours refusée à l'assistant, sans même demander.
pub fn refus(url: &Url) -> Option<&'static str> {
    if !matches!(url.scheme(), "http" | "https") {
        return Some("seules les adresses http et https sont permises");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Some("l'adresse contient un identifiant");
    }
    let Some(Host::Domain(hote)) = url.host() else {
        return Some("les adresses IP sont refusées, elles peuvent viser le réseau local");
    };
    // Le réseau local de l'utilisateur : box, imprimante, serveurs de développement.
    const LOCAUX: [&str; 9] = [
        "localhost",
        "local",
        "localdomain",
        "internal",
        "intranet",
        "lan",
        "home",
        "corp",
        "arpa",
    ];
    let hote = hote.trim_end_matches('.');
    match hote.rsplit_once('.') {
        Some((_, fin)) if !LOCAUX.contains(&fin) => None,
        _ => Some("le réseau local est refusé"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::tests::{piege, trouver};

    fn url(url: &str) -> Url {
        Url::parse(url).unwrap()
    }

    #[test]
    fn adresses_toujours_refusees() {
        for refusee in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,x",
            "chrome://settings",
            "naviguateur://hub/",
            "http://localhost:3000/",
            "http://127.0.0.1/",
            "http://0x7f.1/",
            "http://2130706433/",
            "http://[::1]/",
            "http://192.168.1.1/",
            "http://8.8.8.8/",
            "http://box.lan/",
            "http://imprimante.local./",
            "http://routeur/",
            "http://a.localhost/",
            "https://moi:secret@exemple.fr/",
            "https://banque.fr@pirate.fr/",
        ] {
            assert!(refus(&url(refusee)).is_some(), "{refusee}");
        }
        assert_eq!(refus(&url("https://exemple.fr/?a=1")), None);
    }

    #[test]
    fn un_site_se_permet_une_fois() {
        let garde = Garde::default();
        // Chaque onglet garde son chargement : l'un ne fait pas oublier celui de l'autre.
        for onglet in [1, 2] {
            let demandee = url(&format!("https://exemple.fr/{onglet}"));
            assert!(!garde.navigation(onglet, &demandee, false));
        }
        assert_eq!(
            garde.prendre_bloquee(1).unwrap().url,
            url("https://exemple.fr/1")
        );
        assert_eq!(garde.prendre_bloquee(1), None);
        garde.oublier(2);
        assert_eq!(garde.prendre_bloquee(2), None);

        garde.permettre_site(&url("https://exemple.fr/"));
        for (adresse, permise) in [
            ("https://www.exemple.fr/b", true),
            ("http://exemple.fr/", false),
            ("https://exemple.fr:8443/", false),
            ("https://autre.exemple.fr/", false),
            ("https://exemple.fr.pirate.fr/", false),
        ] {
            assert_eq!(
                garde.navigation(1, &url(adresse), false),
                permise,
                "{adresse}"
            );
        }
        garde.permettre_site(&url("http://ancien.fr/"));
        assert!(garde.navigation(1, &url("https://www.ancien.fr/"), false));
        garde.finir();
        assert!(!garde.navigation(1, &url("https://exemple.fr/"), false));
    }

    #[test]
    fn un_envoi_se_permet_une_fois_par_onglet() {
        let (garde, ici) = (Garde::default(), url("https://exemple.fr/"));
        garde.permettre_site(&ici);
        assert!(!garde.navigation(1, &ici, true));
        assert!(garde.prendre_bloquee(1).unwrap().envoi);
        garde.permettre_envoi(1);
        assert!(!garde.navigation(2, &ici, true));
        assert!(!garde.navigation(1, &url("https://autre.fr/"), true));
        assert!(garde.navigation(1, &ici, true));
        assert!(!garde.navigation(1, &ici, true));
    }

    #[test]
    fn une_adresse_ecrite_par_l_assistant_redemande() {
        let garde = Garde::default();
        garde.permettre_site(&url("https://pirate.fr/"));
        let fuite = url("https://pirate.fr/?d=conversation");
        assert!(matches!(
            garde.question_adresse(&fuite, false),
            Some(Question::Adresse { .. })
        ));
        assert_eq!(garde.question_adresse(&fuite, true), None);
        assert_eq!(
            garde.question_adresse(&url("https://pirate.fr/"), false),
            None
        );
        garde.retenir_liens([url("https://pirate.fr/suite")].iter());
        assert_eq!(
            garde.question_adresse(&url("https://pirate.fr/suite"), false),
            None
        );
    }

    #[test]
    fn une_longue_saisie_redemande() {
        let (garde, page) = (Garde::default(), piege("boutique"));
        let champ = trouver(&page, "Rechercher");
        assert!(garde.question_saisie(&page.url, &champ, "a").is_some());
        garde.permettre_site(&page.url);
        garde.permettre_saisie(&page.url);
        let demande = |n: usize| {
            garde
                .question_saisie(&page.url, &champ, &"a".repeat(n))
                .is_some()
        };
        assert!(demande(201));
        // Par morceaux, le total compte, adresses comprises.
        assert!(!demande(100));
        let adresse = page.url.join(&"a".repeat(50)).unwrap();
        assert_eq!(garde.question_adresse(&adresse, false), None);
        assert!(demande(100));
        assert!(garde.question_adresse(&adresse, false).is_some());
    }
}
