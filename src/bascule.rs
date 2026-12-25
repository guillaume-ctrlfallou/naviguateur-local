//! Quel espace pour quelle adresse. Décidé avant l'envoi de la moindre requête, sans rien savoir du
//! moteur : la table de docs/architecture.md, « Passer de Tor à Comptes ».

use crate::reglages::{Bascule, Reglages};
use crate::video;
use url::{Host, Url};

/// Services où l'on a un compte. La recherche Google n'en est pas : elle reste sous Tor.
const SERVICES_GOOGLE: [&str; 13] = [
    "accounts",
    "calendar",
    "chat",
    "classroom",
    "contacts",
    "docs",
    "drive",
    "keep",
    "mail",
    "meet",
    "myaccount",
    "photos",
    "tasks",
];

/// Services réglables un par un : nom interne, nom affiché.
pub fn services() -> impl Iterator<Item = (&'static str, &'static str)> {
    [
        ("youtube", "YouTube"),
        ("google", "Gmail, Drive et autres services Google"),
    ]
    .into_iter()
    .chain(video::SERVICES.iter().map(|s| (s.nom, s.affiche)))
}

#[derive(PartialEq, Eq, Debug)]
pub enum Decision {
    Continuer,
    /// Schéma qui sortirait de Tor sans passer par le proxy.
    Refuser,
    /// Ouvrir la cible dans Comptes.
    Compte,
    Demander {
        /// « Toujours » n'est proposé que pour un clic : une redirection redemande à chaque fois.
        toujours: bool,
        /// « Se connecter avec Google » : c'est ce site qu'il faut rouvrir dans Comptes.
        site: Option<String>,
    },
}

fn hote(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    // Le point final est la même adresse pour le DNS, mais pas pour nos comparaisons.
    Some(url.host_str()?.trim_end_matches('.').into())
}

fn sous_domaine(hote: &str, domaine: &str) -> bool {
    hote.strip_suffix(domaine)
        .is_some_and(|debut| debut.is_empty() || debut.ends_with('.'))
}

/// Regroupe les services d'une même maison, avec les noms de `services`.
pub fn maison(url: &str) -> Option<&'static str> {
    let hote = hote(url)?;
    if sous_domaine(&hote, "youtube.com") || hote == "youtu.be" {
        return Some("youtube");
    }
    if let Some(service) = Url::parse(url).ok().as_ref().and_then(video::de) {
        return Some(service.nom);
    }
    let nom = hote.strip_suffix(".google.com")?;
    SERVICES_GOOGLE.contains(&nom).then_some("google")
}

/// Ce qui s'ouvre en connexion directe : un service, ou un site de la liste de l'utilisateur.
pub fn service<'a>(url: &str, reglages: &'a Reglages) -> Option<&'a str> {
    maison(url).or_else(|| autorise(&hote(url)?, reglages))
}

fn autorise<'a>(hote: &str, reglages: &'a Reglages) -> Option<&'a str> {
    let mut sites = reglages.autorises.iter();
    sites.find(|s| sous_domaine(hote, s)).map(String::as_str)
}

/// Nom de site à ajouter à la liste, d'après ce que l'utilisateur a écrit : `forum.fr` ou une adresse.
pub fn nom_de_site(saisie: &str) -> Option<String> {
    let saisie = saisie.trim();
    let hote = hote(saisie).or_else(|| hote(&format!("https://{saisie}")))?;
    let nom = hote.strip_prefix("www.").unwrap_or(&hote);
    // shortcut: « co.uk » est accepté et vaudrait pour tous ses sites. Il faudra la liste des
    // suffixes publics si ce champ se remplit un jour autrement qu'à la main.
    (nom.contains('.') && !nom.starts_with('.')).then(|| nom.into())
}

/// Ce que l'utilisateur a choisi pour le service de cette adresse.
pub fn choix(url: &str, reglages: &Reglages) -> Bascule {
    maison(url)
        .and_then(|service| reglages.propre(service))
        .unwrap_or(reglages.bascule)
}

/// `accounts.google.com`, `.fr` ou `.co.uk`, mais pas `accounts.google.pirate.fr`.
fn connexion_google(hote: &str) -> bool {
    let Some(fin) = hote.strip_prefix("accounts.google.") else {
        return false;
    };
    let pays = fin.strip_prefix("co.").or(fin.strip_prefix("com."));
    fin == "com" || pays.unwrap_or(fin).len() == 2
}

/// Adresse à ouvrir dans Comptes quand on la tape.
pub fn est_service(url: &str) -> bool {
    maison(url).is_some()
}

/// Une adresse tapée ou reçue d'un autre programme part sous Tor, sauf un service, un site autorisé
/// ou un appareil du réseau local, que Tor ne peut pas joindre. Rester sur le site affiché n'est pas
/// en changer.
pub fn tapee_sous_tor(url: &str, affichee: &str, reglages: &Reglages) -> bool {
    let Some(cible) = hote(url) else { return false };
    let service = est_service(url) && choix(url, reglages) != Bascule::Tor;
    !(service
        || autorise(&cible, reglages).is_some()
        || locale(url)
        || hote(affichee).is_some_and(|h| h == cible))
}

fn locale(url: &str) -> bool {
    match Url::parse(url).ok().as_ref().and_then(Url::host) {
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Some(Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        Some(Host::Domain(nom)) => nom == "localhost",
        None => false,
    }
}

/// Pages de Google où mènent les services. Pas tout `google.com` : `sites`, `script`, `colab` ou
/// `storage.cloud` affichent des pages écrites par n'importe qui, qui verraient l'adresse IP.
fn page_google(url: &str, hote: &str) -> bool {
    if let Some(nom) = hote.strip_suffix(".googleusercontent.com") {
        // Images et pièces jointes. Les autres noms servent des pages de tiers.
        return nom == "mail-attachment"
            || nom.ends_with("-docs")
            || nom
                .strip_prefix("lh")
                .is_some_and(|n| n.parse::<u8>().is_ok());
    }
    match hote.strip_suffix(".google.com") {
        // `/amp` affiche la page d'un autre site.
        Some("www") => !Url::parse(url).is_ok_and(|u| u.path().starts_with("/amp")),
        Some(nom) => AUTRES_GOOGLE.contains(&nom),
        None => false,
    }
}

const AUTRES_GOOGLE: [&str; 10] = [
    "admin",
    "drive.usercontent",
    "gemini",
    "one",
    "passwords",
    "pay",
    "payments",
    "policies",
    "support",
    "voice",
];

/// Sites chez eux dans Comptes : ceux des comptes Google et ceux que l'utilisateur a autorisés.
fn chez_comptes(url: &str, reglages: &Reglages) -> bool {
    let Some(hote) = hote(url) else { return false };
    est_service(url)
        || page_google(url, &hote)
        // Étape de la connexion Google propre à chaque pays.
        || connexion_google(&hote)
        || autorise(&hote, reglages).is_some()
}

/// Une page de l'espace Tor veut aller vers `cible`. `clic` : geste de l'utilisateur, sans
/// redirection entre-temps. `accepte` : adresse pour laquelle il a déjà choisi Tor dans cet onglet.
pub fn depuis_tor(
    source: &str,
    cible: &str,
    clic: bool,
    accepte: Option<&str>,
    reglages: &Reglages,
) -> Decision {
    let schema = cible.split(':').next().unwrap_or_default();
    // `file://serveur/x` ouvre un partage réseau en direct sous Windows.
    if ![
        "http",
        "https",
        "data",
        "blob",
        "about",
        "chrome",
        "naviguateur",
    ]
    .contains(&schema)
    {
        return Decision::Refuser;
    }
    let Some(voulu) = service(cible, reglages) else {
        return Decision::Continuer;
    };
    let bascule = choix(cible, reglages);
    if bascule == Bascule::Tor
        || service(source, reglages) == Some(voulu)
        || accepte.and_then(|url| service(url, reglages)) == Some(voulu)
    {
        return Decision::Continuer;
    }
    let connexion = hote(cible).as_deref() == Some("accounts.google.com");
    let site = hote(source).filter(|_| connexion && !chez_comptes(source, reglages));
    if clic && site.is_none() && bascule == Bascule::Compte {
        return Decision::Compte;
    }
    Decision::Demander {
        toujours: clic && site.is_none() && maison(cible).is_some(),
        site: site.map(|s| s.trim_start_matches("www.").into()),
    }
}

/// Une page de Comptes veut aller vers `cible` : vrai s'il faut l'ouvrir sous Tor.
///
/// Un site tapé dans Comptes n'est pas « chez lui » : ses liens restent dans son onglet. La page de
/// connexion de Google fait exception, elle renvoie vers le site ou l'employeur qui la demande.
/// Mais seulement si elle est `affichee` : sinon un lien piégé ouvert depuis Tor s'en servirait de
/// tremplin pour atteindre son site en direct.
pub fn quitte_comptes(source: &str, affichee: bool, cible: &str, reglages: &Reglages) -> bool {
    hote(cible).is_some()
        && chez_comptes(source, reglages)
        && !(affichee && hote(source).is_some_and(|h| connexion_google(&h)))
        && !chez_comptes(cible, reglages)
}

#[cfg(test)]
mod tests {
    use super::*;

    const YT: &str = "https://www.youtube.com/watch?v=1";
    const SITE: &str = "https://www.exemple.fr/a";

    fn avec(bascule: Bascule) -> Reglages {
        Reglages {
            bascule,
            autorises: vec!["forum.fr".into()],
            ..Reglages::default()
        }
    }

    #[test]
    fn services_reconnus_sans_imitation() {
        for oui in [
            YT,
            "https://youtu.be/1",
            "https://mail.google.com/",
            "https://music.youtube.com./",
            "https://www.netflix.com/browse",
            "http://twitch.tv/",
        ] {
            assert!(est_service(oui), "{oui}");
        }
        for non in [
            "https://www.google.com/search?q=a",
            "https://faux-youtube.com/",
            "https://fauxnetflix.com/",
            "https://youtube.com.pirate.fr/",
            "https://mail.google.com.pirate.fr/",
            "https://youtube.com@pirate.fr/",
            "https://www.youtube-nocookie.com/embed/1",
        ] {
            assert!(!est_service(non), "{non}");
        }
    }

    #[test]
    fn adresse_tapee() {
        let r = avec(Bascule::Demander);
        for (url, affichee, tor) in [
            (SITE, "naviguateur://hub/", true),
            (SITE, YT, true),
            ("https://duckduckgo.com/?q=a", YT, true),
            ("https://www.google.com/", YT, true),
            ("https://93.184.216.34/", "", true),
            (YT, "", false),
            (SITE, "https://www.exemple.fr/b", false),
            ("https://www.forum.fr/", "", false),
            ("http://192.168.1.1/", "", false),
            ("http://[::1]:8080/", "", false),
            ("http://localhost:3000/", "", false),
            ("http://localhost.pirate.fr/", "", true),
            ("naviguateur://reglages/", "", false),
        ] {
            assert_eq!(tapee_sous_tor(url, affichee, &r), tor, "{url} {affichee}");
        }
        assert!(tapee_sous_tor(YT, "", &avec(Bascule::Tor)));
    }

    #[test]
    fn de_tor_vers_un_service() {
        let demander = |toujours| Decision::Demander {
            toujours,
            site: None,
        };
        for (bascule, clic, attendu) in [
            (Bascule::Demander, true, demander(true)),
            (Bascule::Compte, true, Decision::Compte),
            (Bascule::Tor, true, Decision::Continuer),
            // Une redirection demande toujours, même en mode automatique.
            (Bascule::Demander, false, demander(false)),
            (Bascule::Compte, false, demander(false)),
        ] {
            assert_eq!(
                depuis_tor(SITE, YT, clic, None, &avec(bascule)),
                attendu,
                "{bascule:?} {clic}"
            );
        }
        let r = avec(Bascule::Demander);
        assert_eq!(depuis_tor(YT, YT, true, None, &r), Decision::Continuer);
        assert_eq!(
            depuis_tor(SITE, YT, true, Some(YT), &r),
            Decision::Continuer
        );
        // Avoir accepté YouTube sous Tor ne vaut pas pour Gmail.
        let gmail = "https://mail.google.com/";
        assert_eq!(depuis_tor(SITE, gmail, true, Some(YT), &r), demander(true));
        assert_eq!(depuis_tor(YT, SITE, true, None, &r), Decision::Continuer);
    }

    #[test]
    fn un_service_a_son_propre_reglage() {
        let gmail = "https://mail.google.com/";
        let mut r = avec(Bascule::Compte);
        r.regler("youtube", Some(Bascule::Tor));
        assert_eq!(depuis_tor(SITE, YT, true, None, &r), Decision::Continuer);
        assert_eq!(depuis_tor(SITE, gmail, true, None, &r), Decision::Compte);
        r.regler("youtube", None);
        assert_eq!(depuis_tor(SITE, YT, true, None, &r), Decision::Compte);
    }

    #[test]
    fn la_liste_de_l_utilisateur_vaut_un_service() {
        let forum = "https://www.forum.fr/sujet";
        let mut r = avec(Bascule::Compte);
        assert_eq!(depuis_tor(SITE, forum, true, None, &r), Decision::Compte);
        let demande = Decision::Demander {
            toujours: false,
            site: None,
        };
        assert_eq!(depuis_tor(SITE, forum, false, None, &r), demande);
        assert_eq!(
            depuis_tor(SITE, forum, false, Some(forum), &r),
            Decision::Continuer
        );
        r.autorises.clear();
        assert_eq!(depuis_tor(SITE, forum, true, None, &r), Decision::Continuer);
    }

    #[test]
    fn site_ajoute_a_la_liste() {
        for (saisie, nom) in [
            ("forum.fr", Some("forum.fr")),
            (" https://www.Forum.fr/sujet?a=1 ", Some("forum.fr")),
            ("forum.fr:8080", Some("forum.fr")),
            ("fr", None),
            ("", None),
            ("a b.fr", None),
            ("javascript:alert(1)", None),
            // Une ligne de plus dans `reglages.txt` serait un autre réglage.
            ("forum.fr/\nedge=accepte", Some("forum.fr")),
        ] {
            assert_eq!(nom_de_site(saisie).as_deref(), nom, "{saisie}");
        }
    }

    #[test]
    fn se_connecter_avec_google_rouvre_le_site() {
        let compte = "https://accounts.google.com/o/oauth2/auth";
        for bascule in [Bascule::Demander, Bascule::Compte] {
            assert_eq!(
                depuis_tor(SITE, compte, true, None, &avec(bascule)),
                Decision::Demander {
                    toujours: false,
                    site: Some("exemple.fr".into())
                }
            );
        }
    }

    #[test]
    fn schemas_hors_proxy_refuses_sous_tor() {
        let r = avec(Bascule::Tor);
        for refuse in ["file://serveur/partage", "ftp://a.fr", "mailto:a@b.fr", ""] {
            assert_eq!(depuis_tor("", refuse, true, None, &r), Decision::Refuser);
        }
    }

    #[test]
    fn sortie_de_comptes() {
        let r = avec(Bascule::Demander);
        for (source, cible, sort) in [
            (YT, SITE, true),
            ("https://mail.google.com/", SITE, true),
            ("https://forum.fr/", SITE, true),
            (YT, "https://accounts.google.com/", false),
            (YT, "https://accounts.google.co.uk/", false),
            (YT, "https://accounts.google.pirate.fr/", true),
            (YT, "https://www.google.com/url?q=x", false),
            (YT, "https://www.forum.fr/", false),
            (YT, "https://lh3.googleusercontent.com/a", false),
            (YT, "https://1.2.3.4.bc.googleusercontent.com/", true),
            // Pages écrites par n'importe qui, hébergées par Google.
            (YT, "https://sites.google.com/view/piege", true),
            (YT, "https://script.google.com/macros/s/x/exec", true),
            (YT, "https://n-x-0lu-script.googleusercontent.com/", true),
            (YT, "https://storage.cloud.google.com/x/piege.html", true),
            (YT, "https://www.google.com/amp/s/pirate.fr", true),
            (
                "https://drive.google.com/open?id=x",
                "https://sites.google.com/x",
                true,
            ),
            (
                YT,
                "https://drive.usercontent.google.com/download?id=x",
                false,
            ),
            (YT, "https://doc-0c-bs-docs.googleusercontent.com/a", false),
            ("https://accounts.google.com/", SITE, false),
            (SITE, "https://autre.fr/", false),
            ("naviguateur://hub/", SITE, false),
            (YT, "about:blank", false),
        ] {
            assert_eq!(
                quitte_comptes(source, true, cible, &r),
                sort,
                "{source} {cible}"
            );
        }
        let sortie = "https://accounts.google.com/Logout?continue=x";
        assert!(quitte_comptes(sortie, false, SITE, &r));
    }
}
