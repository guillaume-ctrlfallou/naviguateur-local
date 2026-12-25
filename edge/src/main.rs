//! Netflix dans le moteur d'Edge (WebView2) : le nôtre n'a ni H.264, ni AAC, ni Widevine signé.
//!
//! Processus à part, une page chacun. Il crée une fenêtre sans bordure, cachée, que la fenêtre
//! commune place sous sa barre d'onglets. Les ordres arrivent par l'entrée standard et les
//! nouvelles repartent par la sortie, une par ligne, comme pour l'instance Tor. Windows seulement.
//!
//! Usage : naviguateur-edge --donnees=DOSSIER ADRESSE
#![windows_subsystem = "windows"]

#[cfg(target_os = "windows")]
mod vue;

use url::Url;

/// Seul Netflix a le droit de s'afficher ici. Tout le reste retourne dans notre moteur.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn chez_netflix(adresse: &str) -> bool {
    Url::parse(adresse).is_ok_and(|u| {
        u.scheme() == "https"
            && u.port().is_none()
            && u.host_str()
                .and_then(|h| h.strip_suffix("netflix.com"))
                .is_some_and(|debut| debut.is_empty() || debut.ends_with('.'))
    })
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(PartialEq, Eq, Debug)]
enum Ordre {
    Ouvrir(String),
    Retour,
    Avance,
    Recharger,
    Clavier,
    /// Quitter le plein écran.
    Reduire,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn lire(ligne: &str) -> Option<Ordre> {
    let (mot, reste) = ligne.split_once('\t').unwrap_or((ligne, ""));
    Some(match mot {
        "ouvrir" if chez_netflix(reste) => Ordre::Ouvrir(reste.into()),
        "retour" => Ordre::Retour,
        "avance" => Ordre::Avance,
        "recharger" => Ordre::Recharger,
        "clavier" => Ordre::Clavier,
        "reduire" => Ordre::Reduire,
        _ => return None,
    })
}

/// Raccourcis de la fenêtre commune (`RACCOURCIS` dans fenetre.rs). Les autres restent à la page.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn raccourci(touche: u32, maj: bool, ctrl: bool, alt: bool) -> bool {
    match (maj, ctrl, alt) {
        // F3, F5, F6.
        (false, false, false) => matches!(touche, 0x72 | 0x74 | 0x75),
        (true, false, false) => touche == 0x72,
        (false, false, true) => matches!(touche, 0x25 | 0x27),
        // Tabulation, puis « + » et « - » des deux claviers.
        (false, true, false) => {
            matches!(touche, 0x09 | 0xBB | 0x6B | 0xBD | 0x6D)
                || b"TWLRDHJFP0".iter().any(|c| u32::from(*c) == touche)
        }
        (true, true, false) => touche == 0x09 || touche == u32::from(b'N'),
        _ => false,
    }
}

fn main() {
    #[cfg(target_os = "windows")]
    if let Err(erreur) = vue::lancer() {
        dire("echec", &erreur.to_string());
        std::process::exit(1);
    }
    #[cfg(not(target_os = "windows"))]
    {
        eprintln!("Le moteur d'Edge n'existe que sous Windows.");
        std::process::exit(1);
    }
}

/// Une nouvelle par ligne : le texte vient d'une page et ne doit pas pouvoir en ajouter une.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn dire(mot: &str, texte: &str) {
    use std::io::Write;
    let texte: String = texte.chars().filter(|c| !c.is_control()).collect();
    let _ = writeln!(std::io::stdout().lock(), "{mot}\t{texte}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netflix_seulement() {
        assert!(chez_netflix("https://www.netflix.com/watch/1"));
        assert!(chez_netflix("https://netflix.com/"));
        for refusee in [
            "http://www.netflix.com/",
            "https://www.netflix.com:8443/",
            "https://fauxnetflix.com/",
            "https://netflix.com.pirate.fr/",
            "https://netflix.com@pirate.fr/",
            "file:///C:/netflix.com",
            "",
        ] {
            assert!(!chez_netflix(refusee), "{refusee}");
        }
    }

    #[test]
    fn ordres() {
        let url = "https://www.netflix.com/";
        assert_eq!(
            lire("ouvrir\thttps://www.netflix.com/"),
            Some(Ordre::Ouvrir(url.into()))
        );
        assert_eq!(lire("ouvrir\thttps://exemple.fr/"), None);
        assert_eq!(lire("retour"), Some(Ordre::Retour));
        assert_eq!(lire("autre"), None);
    }

    #[test]
    fn raccourcis_sans_ceux_de_la_page() {
        assert!(raccourci(u32::from(b'T'), false, true, false));
        assert!(raccourci(0x25, false, false, true));
        // Copier, et AltGr qui vaut Ctrl+Alt : ils écrivent dans la page.
        assert!(!raccourci(u32::from(b'C'), false, true, false));
        assert!(!raccourci(u32::from(b'0'), false, true, true));
        assert!(!raccourci(u32::from(b'T'), false, false, false));
    }
}
