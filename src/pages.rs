//! Pages internes, rendues en Rust et sans aucun script : les actions sont des formulaires.
//!
//! L'appelant ne doit transmettre un POST que s'il vient d'une page `naviguateur://` : rien ici
//! ne permet de le vérifier.

use std::fmt::Write;
use std::path::Path;

use url::Url;
use url::form_urlencoded::{Serializer, parse};

use crate::adresse::{self, nettoyer};
use crate::stockage::{Etat, Stockage};

pub enum Reponse {
    Page(String),
    Redirection(String),
}

const PAGES: [(&str, &str); 4] = [
    ("favoris", "Favoris"),
    ("historique", "Historique"),
    ("telechargements", "Téléchargements"),
    ("reglages", "Réglages"),
];
const PAR_PAGE: usize = 100;
const VEILLES: [(u32, &str); 5] = [
    (0, "Jamais"),
    (15, "Après 15 minutes"),
    (30, "Après 30 minutes"),
    (60, "Après 1 heure"),
    (120, "Après 2 heures"),
];

const STYLE: &str = "
:root { color-scheme: light dark; font: 16px/1.5 system-ui, sans-serif; }
body { max-width: 48rem; margin: 0 auto; padding: 0 1rem 3rem; overflow-wrap: anywhere; }
nav { display: flex; flex-wrap: wrap; gap: .25rem; padding: .75rem 0; border-bottom: 1px solid color-mix(in srgb, currentColor 30%, transparent); }
nav a { padding: .35rem .7rem; border-radius: .5rem; color: inherit; text-decoration: none; }
nav a[aria-current] { font-weight: 600; background: color-mix(in srgb, currentColor 12%, transparent); }
nav a:hover { text-decoration: underline; }
ul.liste { list-style: none; padding: 0; }
ul.liste > li { display: flex; flex-wrap: wrap; gap: .5rem 1rem; align-items: start; justify-content: space-between; padding: .75rem 0; border-bottom: 1px solid color-mix(in srgb, currentColor 20%, transparent); }
ul.liste div { flex: 1 1 16rem; min-width: 0; }
small { display: block; opacity: .8; }
form { display: flex; flex-wrap: wrap; gap: .5rem; align-items: center; }
input, button { font: inherit; color: inherit; padding: .35rem .7rem; border: 1px solid color-mix(in srgb, currentColor 55%, transparent); border-radius: .5rem; background: transparent; }
button, summary { cursor: pointer; }
input[type=search], input[type=text] { flex: 1 1 12rem; min-width: 0; }
input[type=radio] { margin: 0; }
details, form[role=search] { margin: .5rem 0; }
details form { margin-top: .5rem; }
fieldset { flex-basis: 100%; border: 0; padding: 0; margin: 0 0 1rem; display: grid; gap: .5rem; }
:focus-visible { outline: 3px solid Highlight; outline-offset: 2px; }
.cache { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
";

/// `None` : adresse inconnue. Le corps d'un POST est en `application/x-www-form-urlencoded`.
pub fn repondre(
    stockage: &Stockage,
    methode: &str,
    url: &str,
    corps: &[u8],
) -> rusqlite::Result<Option<Reponse>> {
    let Ok(url) = Url::parse(url) else {
        return Ok(None);
    };
    let page = PAGES.iter().find(|p| url.host_str() == Some(p.0));
    let Some(&(page, titre)) = page else {
        return Ok(None);
    };
    if url.scheme() != "naviguateur" || !matches!(url.path(), "" | "/") {
        return Ok(None);
    }
    let parametre = |nom: &str| url.query_pairs().find(|p| p.0 == nom).map(|p| p.1);
    let recherche = parametre("q").unwrap_or_default();
    let avant: Option<i64> = parametre("avant").and_then(|v| v.parse().ok());

    if methode == "POST" {
        let efface = agir(stockage, page, corps)?;
        let mut suite = Serializer::new(String::new());
        if !recherche.is_empty() {
            suite.append_pair("q", &recherche);
        }
        if let Some(avant) = avant.filter(|_| !efface) {
            suite.append_pair("avant", &avant.to_string());
        }
        let suite = suite.finish();
        let separateur = if suite.is_empty() { "" } else { "?" };
        return Ok(Some(Reponse::Redirection(format!(
            "naviguateur://{page}/{separateur}{suite}"
        ))));
    }

    let contenu = match page {
        "favoris" => favoris(stockage)?,
        "historique" => historique(stockage, &recherche, avant)?,
        "telechargements" => telechargements(stockage)?,
        _ => reglages(stockage),
    };
    let mut liens = r#"<a href="naviguateur://hub/">Hub</a>"#.to_string();
    for (nom, libelle) in PAGES {
        let courant = if nom == page {
            r#" aria-current="page""#
        } else {
            ""
        };
        let _ = write!(
            liens,
            r#"<a href="naviguateur://{nom}/"{courant}>{libelle}</a>"#
        );
    }
    Ok(Some(Reponse::Page(format!(
        r#"<!doctype html>
<html lang="fr">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'">
<title>{titre}</title>
<style>{STYLE}</style>
<nav aria-label="Pages du navigateur">{liens}</nav>
<main>
<h1>{titre}</h1>
{contenu}</main>
</html>
"#
    ))))
}

/// Applique un formulaire, ignoré s'il est invalide. Vrai si des visites ont été effacées.
fn agir(stockage: &Stockage, page: &str, corps: &[u8]) -> rusqlite::Result<bool> {
    let champ = |nom: &str| parse(corps).find(|p| p.0 == nom).map(|p| p.1);
    let action = champ("action").unwrap_or_default();
    let id: Option<i64> = champ("id").and_then(|v| v.parse().ok());
    match (page, &*action, id) {
        ("favoris", "renommer", Some(id)) => {
            if let Some(titre) = champ("titre") {
                stockage.renommer_favori(id, titre.trim())?;
            }
        }
        ("favoris", "retirer", Some(id)) => stockage.retirer_favori(id)?,
        ("historique", "oublier", Some(id)) => {
            stockage.oublier_visite(id)?;
        }
        ("historique", "effacer", _) => {
            let secondes = match champ("periode").as_deref() {
                Some("heure") => Some(3600),
                Some("jour") => Some(86_400),
                Some("tout") => None,
                _ => return Ok(false),
            };
            stockage.oublier_historique(secondes)?;
            return Ok(true);
        }
        ("telechargements", "retirer", Some(id)) => stockage.oublier_telechargement(id)?,
        ("telechargements", "vider", _) => stockage.oublier_telechargements()?,
        ("reglages", "veille", _) => {
            if let Some(minutes) = champ("minutes").and_then(|v| veille_valide(&v)) {
                stockage.regler("veille_minutes", &minutes.to_string())?;
            }
        }
        _ => {}
    }
    Ok(false)
}

fn veille_valide(valeur: &str) -> Option<u32> {
    let minutes = valeur.parse().ok()?;
    VEILLES.iter().any(|v| v.0 == minutes).then_some(minutes)
}

/// Minutes avant la mise en veille d'un onglet inactif, 0 pour jamais.
pub fn veille_minutes(stockage: &Stockage) -> u32 {
    let valeur = stockage.reglage("veille_minutes").ok().flatten();
    valeur.and_then(|v| veille_valide(&v)).unwrap_or(30)
}

fn echapper(texte: &str) -> String {
    texte
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Titre ou adresse tel qu'on peut l'afficher ; un titre vide laisse la place à l'URL.
fn libelle(titre: &str, url: &str) -> String {
    let texte = if titre.trim().is_empty() { url } else { titre };
    echapper(&nettoyer(texte, 200))
}

/// Un lien pour une adresse web, du texte seul pour tout le reste.
fn lien(url: &str, texte: &str) -> String {
    match adresse::externe(url) {
        Some(url) => format!(r#"<a href="{}">{texte}</a>"#, echapper(&url)),
        None => format!("<span>{texte}</span>"),
    }
}

fn bouton(action: &str, id: i64, texte: &str, nom: &str) -> String {
    format!(
        r#"<form method="post"><input type="hidden" name="id" value="{id}"><button name="action" value="{action}" aria-label="{texte} {nom}">{texte}</button></form>"#
    )
}

/// Les favoris à insérer dans la liste du hub.
pub fn favoris_du_hub(stockage: &Stockage) -> rusqlite::Result<String> {
    Ok(stockage
        .favoris()?
        .iter()
        .filter(|f| adresse::externe(&f.url).is_some())
        .map(|f| format!("<li>{}\n", lien(&f.url, &libelle(&f.titre, &f.url))))
        .collect())
}

fn favoris(stockage: &Stockage) -> rusqlite::Result<String> {
    let favoris = stockage.favoris()?;
    if favoris.is_empty() {
        return Ok("<p>Vous n'avez pas encore de favori. Les pages que vous ajoutez apparaîtront ici et sur le hub.</p>".into());
    }
    let mut html = String::from("<ul class=\"liste\">\n");
    for f in favoris {
        let nom = libelle(&f.titre, &f.url);
        let id = f.id;
        let _ = writeln!(
            html,
            r#"<li><div>{}<small>{}</small><details><summary>Renommer<span class="cache"> {nom}</span></summary><form method="post"><input type="hidden" name="id" value="{id}"><label class="cache" for="t{id}">Nouveau nom de {nom}</label><input type="text" id="t{id}" name="titre" value="{}"><button name="action" value="renommer">Enregistrer</button></form></details></div>{}"#,
            lien(&f.url, &nom),
            libelle("", &f.url),
            echapper(&nettoyer(&f.titre, 200)),
            bouton("retirer", id, "Retirer", &nom),
        );
    }
    Ok(html + "</ul>\n")
}

fn historique(stockage: &Stockage, q: &str, avant: Option<i64>) -> rusqlite::Result<String> {
    let mut visites = stockage.historique(q, avant, PAR_PAGE as u32 + 1)?;
    let suite = visites.len() > PAR_PAGE;
    visites.truncate(PAR_PAGE);
    let mut html = format!(
        r#"<form method="get" role="search"><label class="cache" for="q">Rechercher dans l'historique</label><input type="search" id="q" name="q" value="{}" placeholder="Titre ou adresse"><button>Rechercher</button></form>
<details><summary>Effacer l'historique</summary><form method="post"><input type="hidden" name="action" value="effacer"><button name="periode" value="heure">La dernière heure</button><button name="periode" value="jour">Les dernières 24 heures</button><button name="periode" value="tout">Tout l'historique</button></form></details>
"#,
        echapper(q)
    );
    if visites.is_empty() {
        html += match (q.is_empty(), avant) {
            (false, _) => "<p>Aucune visite ne correspond à votre recherche.</p>\n",
            (true, Some(_)) => "<p>Il n'y a pas de visite plus ancienne.</p>\n",
            (true, None) => {
                "<p>Votre historique est vide. Seules les pages de l'espace Comptes y sont gardées.</p>\n"
            }
        };
    } else {
        html += "<ul class=\"liste\">\n";
        for v in &visites {
            let nom = libelle(&v.titre, &v.url);
            let _ = writeln!(
                html,
                "<li><div>{}<small>{}</small><small>{}</small></div>{}",
                lien(&v.url, &nom),
                libelle("", &v.url),
                echapper(&v.date),
                bouton("oublier", v.id, "Oublier", &nom),
            );
        }
        html += "</ul>\n";
    }
    let recherche: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
    if avant.is_some() {
        let _ = writeln!(
            html,
            r#"<p><a href="?q={recherche}">Revenir aux plus récentes</a></p>"#
        );
    }
    if let Some(dernier) = visites.last().filter(|_| suite) {
        let _ = writeln!(
            html,
            r#"<p><a href="?q={recherche}&amp;avant={}">Visites plus anciennes</a></p>"#,
            dernier.id
        );
    }
    Ok(html)
}

fn telechargements(stockage: &Stockage) -> rusqlite::Result<String> {
    let liste = stockage.telechargements()?;
    let mut html = String::from(
        "<p>Retirer une ligne ou vider la liste ne supprime rien : les fichiers restent sur votre disque.</p>\n",
    );
    if liste.is_empty() {
        return Ok(html + "<p>Aucun téléchargement dans la liste.</p>\n");
    }
    html += r#"<details><summary>Vider la liste</summary><form method="post"><button name="action" value="vider">Confirmer : vider la liste</button></form></details>
<ul class="liste">
"#;
    for t in liste {
        let chemin = Path::new(&t.chemin);
        let fichier = chemin.file_name().map(|n| n.to_string_lossy());
        // 255 : un nom de fichier n'est jamais coupé, pour que son extension reste visible.
        let nom = echapper(&nettoyer(fichier.as_deref().unwrap_or(&t.chemin), 255));
        let dossier = chemin.parent().map(|d| d.to_string_lossy());
        let origine = Url::parse(&t.url).map(|u| u.origin());
        let site = match origine {
            Ok(origine) if origine.is_tuple() => origine.ascii_serialization(),
            _ => "inconnu".into(),
        };
        let etat = match t.etat {
            Etat::Termine => "Terminé",
            Etat::Interrompu => "Interrompu",
        };
        let _ = writeln!(
            html,
            "<li><div><strong>{nom}</strong><small>Dossier : {}</small><small>Depuis : {}</small><small>{etat}, {}</small></div>{}",
            echapper(&nettoyer(dossier.as_deref().unwrap_or_default(), 500)),
            echapper(&nettoyer(&site, 200)),
            echapper(&t.date),
            bouton("retirer", t.id, "Retirer", &nom),
        );
    }
    Ok(html + "</ul>\n")
}

fn reglages(stockage: &Stockage) -> String {
    let actuel = veille_minutes(stockage);
    let mut html = String::from(
        "<form method=\"post\"><fieldset><legend>Mise en veille des onglets inactifs</legend>\n",
    );
    for (minutes, texte) in VEILLES {
        let coche = if minutes == actuel { " checked" } else { "" };
        let _ = writeln!(
            html,
            r#"<label><input type="radio" name="minutes" value="{minutes}"{coche}> {texte}</label>"#
        );
    }
    html + "</fieldset><button name=\"action\" value=\"veille\">Enregistrer</button></form>\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stockage::tests::dossier;

    fn page(s: &Stockage, url: &str) -> String {
        match repondre(s, "GET", url, b"").unwrap() {
            Some(Reponse::Page(html)) => html,
            _ => panic!("pas de page pour {url}"),
        }
    }

    fn post(s: &Stockage, url: &str, corps: &str) -> String {
        match repondre(s, "POST", url, corps.as_bytes()).unwrap() {
            Some(Reponse::Redirection(vers)) => vers,
            _ => panic!("pas de redirection pour {url}"),
        }
    }

    #[test]
    fn texte_hostile_echappe_et_liens_web_seulement() {
        let d = dossier("echappement");
        let s = Stockage::ouvrir(&d).unwrap();
        let titre = "\"><script>alert('x')</script>";
        s.visiter("https://a.fr/", titre).unwrap();
        s.basculer_favori("https://a.fr/", titre).unwrap();
        // Une base altérée sur le disque.
        rusqlite::Connection::open(d.join("navigation.sqlite"))
            .unwrap()
            .execute(
                "INSERT INTO favoris (url, titre) VALUES ('javascript:alert(1)', 'piège')",
                [],
            )
            .unwrap();
        for html in [
            page(&s, "naviguateur://favoris/"),
            page(&s, "naviguateur://historique/?q=%22%3E%3Cscript%3E"),
            favoris_du_hub(&s).unwrap(),
        ] {
            assert!(!html.contains("<script"), "{html}");
            assert!(html.contains("&quot;&gt;&lt;script&gt;"));
            assert!(!html.contains("href=\"javascript:"));
        }
        assert!(!favoris_du_hub(&s).unwrap().contains("piège"));
    }

    #[test]
    fn formulaires() {
        let s = Stockage::ouvrir(&dossier("formulaires")).unwrap();
        s.visiter("https://a.fr/", "A").unwrap();
        let url = "naviguateur://historique/?q=a+b&avant=9";
        for corps in [
            "",
            "action=oublier&id=x",
            "action=effacer",
            "action=effacer&periode=an",
        ] {
            assert_eq!(post(&s, url, corps), url, "{corps}");
        }
        assert_eq!(s.historique("", None, 10).unwrap().len(), 1);
        assert_eq!(
            post(&s, url, "action=effacer&periode=tout"),
            "naviguateur://historique/?q=a+b"
        );
        assert!(s.historique("", None, 10).unwrap().is_empty());

        let reglages = "naviguateur://reglages/";
        assert_eq!(veille_minutes(&s), 30);
        post(&s, reglages, "action=veille&minutes=60");
        post(&s, reglages, "action=veille&minutes=7");
        assert_eq!(veille_minutes(&s), 60);
        s.regler("veille_minutes", "-1").unwrap();
        assert_eq!(veille_minutes(&s), 30);

        for inconnue in [
            "naviguateur://hub/",
            "naviguateur://favoris/x",
            "https://favoris/",
        ] {
            assert!(repondre(&s, "GET", inconnue, b"").unwrap().is_none());
        }
    }
}
