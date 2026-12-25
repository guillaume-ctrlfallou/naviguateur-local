//! Services dont notre moteur ne lit pas les vidéos : il n'a ni H.264, ni AAC, ni Widevine signé.
//! Sous Windows, celui d'Edge les affiche. Fichier partagé avec `naviguateur-edge`, qui revérifie
//! chaque adresse : un processus n'affiche que le service pour lequel il a été ouvert.

use url::Url;

#[derive(PartialEq, Eq, Debug)]
pub struct Service {
    /// Nom interne, dans le fichier des réglages.
    pub nom: &'static str,
    pub affiche: &'static str,
    /// Domaines, sous-domaines compris, suivis au besoin d'un début de chemin.
    sites: &'static [&'static str],
    /// Pages de connexion sur un autre domaine : permises une fois le service ouvert.
    connexion: &'static [&'static str],
}

const fn service(
    nom: &'static str,
    affiche: &'static str,
    sites: &'static [&'static str],
) -> Service {
    Service {
        nom,
        affiche,
        sites,
        connexion: &[],
    }
}

pub const SERVICES: [Service; 10] = [
    service("netflix", "Netflix", &["netflix.com"]),
    service("twitch", "Twitch", &["twitch.tv"]),
    service("kick", "Kick", &["kick.com"]),
    Service {
        connexion: &["amazon.fr/ap/", "amazon.com/ap/"],
        ..service(
            "primevideo",
            "Prime Video",
            &["primevideo.com", "amazon.fr/gp/video/"],
        )
    },
    service("disney", "Disney+", &["disneyplus.com"]),
    Service {
        connexion: &["pass.canal-plus.com"],
        ..service("canal", "Canal+", &["canalplus.com"])
    },
    Service {
        connexion: &["accounts.spotify.com", "challenge.spotify.com"],
        ..service("spotify", "Spotify", &["open.spotify.com"])
    },
    service("crunchyroll", "Crunchyroll", &["crunchyroll.com"]),
    service("tf1", "TF1+", &["tf1.fr"]),
    service("m6", "M6+", &["m6.fr", "6play.fr"]),
];

fn parmi(url: &Url, sites: &[&str]) -> bool {
    let Some(hote) = url.host_str().map(|h| h.trim_end_matches('.')) else {
        return false;
    };
    sites.iter().any(|site| {
        let (domaine, chemin) = site.split_at(site.find('/').unwrap_or(site.len()));
        hote.strip_suffix(domaine)
            .is_some_and(|debut| debut.is_empty() || debut.ends_with('.'))
            && url.path().starts_with(chemin)
    })
}

/// Service de cette adresse, chiffrée ou non.
pub fn de(url: &Url) -> Option<&'static Service> {
    SERVICES.iter().find(|s| parmi(url, s.sites))
}

fn sure(url: &str) -> Option<Url> {
    let url = Url::parse(url).ok()?;
    (url.scheme() == "https" && url.port().is_none()).then_some(url)
}

/// Service à ouvrir dans le moteur d'Edge pour cette adresse.
pub fn pour_edge(url: &str) -> Option<&'static Service> {
    de(&sure(url)?)
}

impl Service {
    pub fn permet(&self, url: &str) -> bool {
        sure(url).is_some_and(|u| parmi(&u, self.sites) || parmi(&u, self.connexion))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_sans_imitation() {
        for (url, nom) in [
            ("https://www.netflix.com/watch/1", "netflix"),
            ("https://netflix.com/", "netflix"),
            ("https://www.twitch.tv/directory", "twitch"),
            ("https://www.amazon.fr/gp/video/detail/1", "primevideo"),
        ] {
            assert_eq!(pour_edge(url).map(|s| s.nom), Some(nom), "{url}");
        }
        for refusee in [
            "http://www.netflix.com/",
            "https://www.netflix.com:8443/",
            "https://fauxnetflix.com/",
            "https://netflix.com.pirate.fr/",
            "https://netflix.com@pirate.fr/",
            "https://www.amazon.fr/dp/1",
            "https://www.amazon.fr/ap/signin",
            "file:///C:/netflix.com",
            "",
        ] {
            assert_eq!(pour_edge(refusee), None, "{refusee}");
        }
    }

    #[test]
    fn chaque_service_reste_chez_lui() {
        let prime = pour_edge("https://www.primevideo.com/").unwrap();
        assert!(prime.permet("https://www.amazon.com/ap/signin?x=1"));
        assert!(!prime.permet("https://www.amazon.com/dp/1"));
        assert!(!prime.permet("https://www.netflix.com/"));
    }
}
