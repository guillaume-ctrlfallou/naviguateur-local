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
        _ => return None,
    })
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
}
