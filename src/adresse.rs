//! Ce que l'utilisateur tape dans la barre d'adresse, traduit en URL.

use url::Url;

/// Schémas qu'on peut ouvrir en les tapant. `javascript:` et `data:` en sont exclus : ce sont
/// les vecteurs classiques du « collez ceci dans la barre d'adresse ».
const SCHEMAS_TAPES: [&str; 5] = ["http", "https", "file", "chrome", "naviguateur"];

/// Saisie de l'utilisateur : une adresse si elle en a l'air, sinon une recherche.
pub fn interpreter(saisie: &str) -> Option<String> {
    let saisie = saisie.trim();
    if saisie.is_empty() {
        return None;
    }
    if let Ok(url) = Url::parse(saisie)
        && SCHEMAS_TAPES.contains(&url.scheme())
    {
        return Some(url.into());
    }
    if let Some(url) = sans_schema(saisie) {
        return Some(url);
    }
    let recherche = Url::parse_with_params("https://duckduckgo.com/", [("q", saisie)]);
    Some(recherche.expect("URL constante").into())
}

/// Adresse reçue d'un autre programme (ligne de commande) : web seulement.
pub fn externe(argument: &str) -> Option<String> {
    let url = Url::parse(argument).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.into())
}

/// Adresse d'un site tapée dans un formulaire : web seulement, et jamais une recherche.
pub fn site(saisie: &str) -> Option<String> {
    let saisie = saisie.trim();
    externe(saisie).or_else(|| sans_schema(saisie))
}

/// Adresse à charger pour ouvrir `cible` dans un nouvel onglet depuis la page `source`.
///
/// Un onglet que nous ouvrons passe pour une adresse tapée : le site visé reçoit alors ses cookies
/// SameSite=Strict, et un lien piégé pourrait agir en votre nom. Entre deux origines, on passe donc
/// par une page vide qui redirige, pour que la requête reste marquée comme venue d'ailleurs.
pub fn depuis_lien(source: &str, cible: &str) -> Option<String> {
    let cible = externe(cible)?;
    if Url::parse(source).is_ok_and(|s| Url::parse(&cible).is_ok_and(|c| s.origin() == c.origin()))
    {
        return Some(cible);
    }
    // Une URL normalisée ne contient ni guillemet double ni chevron.
    let page = format!(
        r#"<meta http-equiv="refresh" content="0;url={}">"#,
        cible.replace('&', "&amp;")
    );
    let page: String = url::form_urlencoded::byte_serialize(page.as_bytes()).collect();
    Some(format!("data:text/html,{}", page.replace('+', "%20")))
}

/// Pour l'affichage : `https://banque.fr@pirate.fr` ne doit montrer que `pirate.fr`.
pub fn sans_identifiants(url: &str) -> String {
    match Url::parse(url) {
        Ok(mut propre) if !propre.username().is_empty() || propre.password().is_some() => {
            let _ = propre.set_username("");
            let _ = propre.set_password(None);
            propre.into()
        }
        _ => url.into(),
    }
}

/// Texte venu d'un site ou d'un nom de fichier : sans caractères de contrôle ni d'inversion du
/// sens d'écriture, qui permettraient de falsifier l'interface.
pub fn nettoyer(texte: &str, max: usize) -> String {
    let mut propre = texte.chars().filter(|c| {
        !c.is_control() && !matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    });
    let mut court: String = propre.by_ref().take(max).collect();
    if propre.next().is_some() {
        court.push('…');
    }
    court
}

fn sans_schema(saisie: &str) -> Option<String> {
    if saisie.contains(char::is_whitespace) || saisie.contains('@') {
        return None;
    }
    let hote = saisie.split(['/', '?', '#']).next()?;
    let (nom, port) = match hote.rsplit_once(':') {
        Some((nom, port)) => (nom, Some(port)),
        None => (hote, None),
    };
    if port.is_some_and(|p| p.parse::<u16>().is_err()) {
        return None;
    }
    let local = nom == "localhost" || nom.parse::<std::net::Ipv4Addr>().is_ok();
    let domaine = nom.rsplit_once('.').is_some_and(|(debut, fin)| {
        !debut.is_empty() && fin.chars().count() >= 2 && fin.starts_with(char::is_alphabetic)
    });
    if !local && !domaine {
        return None;
    }
    let schema = if local { "http" } else { "https" };
    Url::parse(&format!("{schema}://{saisie}"))
        .ok()
        .map(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saisie_vers_url() {
        for (saisie, attendu) in [
            ("youtube.com", "https://youtube.com/"),
            (
                " mail.google.com/mail?x=1 ",
                "https://mail.google.com/mail?x=1",
            ),
            ("http://exemple.fr", "http://exemple.fr/"),
            ("localhost:3000/a", "http://localhost:3000/a"),
            ("192.168.1.1", "http://192.168.1.1/"),
            ("été.fr", "https://xn--t-9fab.fr/"),
            ("chrome://sandbox", "chrome://sandbox"),
            (
                "météo paris",
                "https://duckduckgo.com/?q=m%C3%A9t%C3%A9o+paris",
            ),
            ("3.14", "https://duckduckgo.com/?q=3.14"),
            ("rust", "https://duckduckgo.com/?q=rust"),
            (
                "moi@exemple.fr",
                "https://duckduckgo.com/?q=moi%40exemple.fr",
            ),
            (
                "javascript:alert(1)",
                "https://duckduckgo.com/?q=javascript%3Aalert%281%29",
            ),
            (
                "data:text/html,x",
                "https://duckduckgo.com/?q=data%3Atext%2Fhtml%2Cx",
            ),
        ] {
            assert_eq!(interpreter(saisie).as_deref(), Some(attendu), "{saisie}");
        }
        assert_eq!(interpreter("  "), None);
    }

    #[test]
    fn site_du_tableau_de_bord() {
        for (saisie, attendu) in [
            (" exemple.fr/a ", Some("https://exemple.fr/a")),
            ("http://exemple.fr", Some("http://exemple.fr/")),
            ("localhost:3000", Some("http://localhost:3000/")),
            ("exemple", None),
            ("météo à paris.fr", None),
            ("javascript:alert(1)//a.fr", None),
            ("file:///a.fr", None),
            ("naviguateur://hub/", None),
            ("", None),
        ] {
            assert_eq!(site(saisie).as_deref(), attendu, "{saisie}");
        }
    }

    #[test]
    fn lien_vers_une_autre_origine() {
        let page = "https://site.fr/a";
        assert_eq!(
            depuis_lien(page, "https://site.fr/b?c=1&d=2").as_deref(),
            Some("https://site.fr/b?c=1&d=2")
        );
        assert_eq!(
            depuis_lien(page, "https://banque.fr/\">?a=1+2&b").as_deref(),
            Some(concat!(
                "data:text/html,%3Cmeta%20http-equiv%3D%22refresh%22%20content%3D%220%3Burl%3D",
                "https%3A%2F%2Fbanque.fr%2F%2522%253E%3Fa%3D1%2B2%26amp%3Bb%22%3E"
            ))
        );
        assert_eq!(depuis_lien(page, "javascript:alert(1)"), None);
        assert_eq!(depuis_lien(page, "file:///etc/passwd"), None);
    }

    #[test]
    fn identifiants_masques() {
        for (url, attendu) in [
            ("https://banque.fr@pirate.fr/a", "https://pirate.fr/a"),
            ("https://banque.fr:x@pirate.fr/", "https://pirate.fr/"),
            ("https://site.fr/@moi", "https://site.fr/@moi"),
            ("about:blank", "about:blank"),
        ] {
            assert_eq!(sans_identifiants(url), attendu);
        }
    }

    #[test]
    fn texte_nettoye() {
        assert_eq!(nettoyer("facture\u{202E}fdp.exe\n", 50), "facturefdp.exe");
        assert_eq!(nettoyer("abcdef", 3), "abc…");
        assert_eq!(nettoyer("abc", 3), "abc");
    }

    #[test]
    fn argument_externe_limite_au_web() {
        assert!(externe("https://exemple.fr").is_some());
        for refuse in [
            "file:///etc/passwd",
            "chrome://settings",
            "--no-sandbox",
            "exemple.fr",
        ] {
            assert_eq!(externe(refuse), None, "{refuse}");
        }
    }
}
