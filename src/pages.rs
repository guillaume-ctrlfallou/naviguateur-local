//! Pages internes, rendues en Rust et sans aucun script : les actions sont des formulaires.
//!
//! Un site peut envoyer ici son propre formulaire par une redirection 307, et Chromium n'indique
//! alors aucune origine fiable. Chaque formulaire porte donc un jeton qu'un site ne peut pas lire.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use url::Url;
use url::form_urlencoded::{Serializer, parse};

use crate::adresse::{self, nettoyer};
use crate::bascule::SERVICES;
use crate::coffre;
use crate::maj::{self, Etat as Maj};
use crate::profils;
use crate::reglages::{self, Bascule};
use crate::stockage::{Etat, Stockage};

pub enum Reponse {
    Page(String),
    Redirection(String),
    /// Ouvrir le profil de ce dossier, puis revenir à la page des profils.
    Profil(PathBuf),
    /// Ouvrir ou couper l'accès de Claude, puis revenir à sa page.
    Assistant(bool),
    /// Fermer, installer la version prête et rouvrir.
    MiseAJour,
    /// À faire par le coffre, puis revenir à la page des mots de passe.
    Coffre(coffre::Demande),
    /// Page des mots de passe, à finir par `mots_de_passe` hors du fil réseau : le coffre peut tarder.
    MotsDePasse {
        jeton: String,
    },
}

/// L'accès de Claude est ouvert.
pub static ACCES_ASSISTANT: AtomicBool = AtomicBool::new(false);

/// Adresse, titre et tracé de l'icône (20x20).
const PAGES: [(&str, &str, &str); 7] = [
    (
        "favoris",
        "Favoris",
        "M10 3l2.1 4.400 4.800.6-3.500 3.300.9 4.800L10 13.800l-4.300 2.300.9-4.800-3.500-3.300 4.800-.6z",
    ),
    (
        "historique",
        "Historique",
        "M10 3a7 7 0 1 0 0 14 7 7 0 0 0 0-14M10 6v4l3 2",
    ),
    (
        "telechargements",
        "Téléchargements",
        "M10 3v9M6 9l4 4 4-4M4 16h12",
    ),
    (
        "motsdepasse",
        "Mots de passe",
        "M7 9a4 4 0 1 0 0 8 4 4 0 0 0 0-8M10 10l7-7M14 6l2 2",
    ),
    (
        "profils",
        "Profils",
        "M10 4a3 3 0 1 0 0 6 3 3 0 0 0 0-6M4 17c.5-3.500 3-5 6-5s5.500 1.500 6 5",
    ),
    (
        "reglages",
        "Réglages",
        "M3 6h8M15 6h2M3 14h2M9 14h8M13 4v4M7 12v4",
    ),
    ("assistant", "Claude", "M4 4h12v9H9l-3 3v-3H4z"),
];
const PAR_PAGE: usize = 100;
/// Choix, titre, explication et glyphe du trajet.
const BASCULES: [(Bascule, &str, &str, &str); 3] = [
    (
        Bascule::Demander,
        "Demander à chaque fois",
        "Vous choisissez avant l'ouverture.",
        r#"<span class="trajet" aria-hidden="true">?</span>"#,
    ),
    (
        Bascule::Compte,
        "Ouvrir dans Comptes sans demander",
        "Le site d'où vient le lien peut vous reconnaître grâce à une adresse fabriquée pour vous.",
        r#"<svg class="trajet dir" aria-hidden="true" viewBox="-1 0 40 17" fill="currentColor"><path d="M3 8H35" stroke="currentColor" stroke-width="1.7"/><circle cx="3" cy="8" r="2.6"/><circle cx="35" cy="8" r="2.6"/></svg>"#,
    ),
    (
        Bascule::Tor,
        "Rester sous Tor",
        "Sans votre compte.",
        r#"<svg class="trajet tor" aria-hidden="true" viewBox="-1 0 40 17" fill="currentColor"><path d="M3 11L11 4 19 12 27 4 35 9" fill="none" stroke="currentColor" stroke-width="1.7"/><circle cx="3" cy="11" r="2.6"/><circle cx="11" cy="4" r="2.6"/><circle cx="19" cy="12" r="2.6"/><circle cx="27" cy="4" r="2.6"/><circle cx="35" cy="9" r="2.6"/></svg>"#,
    ),
];

/// Commun à toutes les pages internes. Les bordures transparentes apparaissent en couleurs forcées.
pub const STYLE: &str = "
:root { color-scheme: light dark; font: 16px/1.5 'Segoe UI Variable', 'Segoe UI', Inter, system-ui, sans-serif;
  --page: #F7F6FA; --card: #FFFFFF; --txt: #1D1A27; --mut: #575266; --line: #C6C1D3; --hover: #E6E2EE;
  --tor: #5633C0; --torInk: #FFFFFF; --torS: #EEE7FF; --dir: #8A5200; }
@media (prefers-color-scheme: dark) { :root {
  --page: #211F2A; --card: #2E2B39; --txt: #F1EFF6; --mut: #B8B3C6; --line: #454154; --hover: #3A3746;
  --tor: #C3AEFF; --torInk: #1E1238; --torS: #33274F; --dir: #F5BF5A; } }
* { box-sizing: border-box; }
body { margin: 0; padding: 2rem 1.5rem 3rem; background: var(--page); color: var(--txt); overflow-wrap: anywhere; }
h1 { margin: 0 0 1rem; font-size: 1.75rem; line-height: 1.2; letter-spacing: -.02em; font-weight: 600; }
h2, legend { margin: 2rem 0 .75rem; padding: 0; font-size: 1.125rem; font-weight: 600; }
a { color: var(--tor); }
a:hover { color: var(--txt); }
svg { flex: none; width: 1.25rem; height: 1.25rem; }
small { display: block; color: var(--mut); font-size: .8125rem; }
.cadre { display: flex; flex-wrap: wrap; gap: 2.25rem; max-width: 58rem; margin: 0 auto; }
.cadre > main { flex: 1 1 26rem; min-width: 0; }
.seul { max-width: 40rem; margin: 6vh auto 0; }
nav { flex: 0 0 12rem; display: flex; flex-direction: column; gap: .25rem; align-self: start; }
nav a { display: flex; align-items: center; gap: .75rem; min-height: 2.75rem; padding: 0 .875rem; border: 1px solid transparent; border-radius: .875rem; color: var(--txt); text-decoration: none; font-size: .875rem; }
nav a svg { color: var(--mut); }
nav a:hover { background: var(--hover); }
nav a[aria-current] { font-weight: 600; background: var(--card); }
nav a[aria-current] svg { color: var(--txt); }
@media (max-width: 44rem) { .cadre { gap: 1.25rem; } nav { flex: 1 1 100%; flex-direction: row; flex-wrap: wrap; } }
@media (forced-colors: active) { nav a[aria-current] { border-color: Highlight; } }
ul.liste { list-style: none; margin: 1rem 0; padding: 0; display: grid; gap: .5rem; }
ul.liste > li { display: flex; flex-wrap: wrap; gap: .5rem 1rem; align-items: start; justify-content: space-between; padding: .875rem 1.125rem; border: 1px solid transparent; border-radius: 1rem; background: var(--card); }
ul.liste div { flex: 1 1 16rem; min-width: 0; }
pre { white-space: pre-wrap; padding: .75rem 1rem; border-radius: 1rem; background: var(--card); }
form { display: flex; flex-wrap: wrap; gap: .5rem; align-items: center; }
input, button, select, .bouton { min-height: 2.5rem; padding: .375rem .875rem; border: 1px solid var(--mut); border-radius: .75rem; background: var(--page); color: var(--txt); font: inherit; font-size: .9375rem; }
button, .bouton { border-color: transparent; background: var(--hover); font-weight: 600; cursor: pointer; }
button:hover, .bouton:hover { box-shadow: inset 0 0 0 1px var(--txt); }
button[value=enregistrer], button[value=creer], .bouton { background: var(--tor); color: var(--torInk); }
button[value=enregistrer] { padding: .5rem 1.25rem; margin-top: 1rem; }
.bouton { display: inline-flex; align-items: center; text-decoration: none; }
.bouton:hover { color: var(--torInk); }
input[type=search], input[type=text] { flex: 1 1 12rem; min-width: 0; }
input[type=radio] { flex: none; width: 1.125rem; height: 1.125rem; min-height: 0; margin: 0; padding: 0; accent-color: var(--tor); }
summary { min-height: 2.5rem; padding: .5rem 0; cursor: pointer; }
details, form[role=search] { margin: .5rem 0; }
details form { margin-top: .5rem; }
fieldset { flex-basis: 100%; min-width: 0; border: 0; padding: 0; margin: 0; display: grid; gap: .625rem; }
fieldset + fieldset { margin-top: 1.5rem; }
.choix { display: flex; align-items: center; gap: 1rem; padding: .875rem 1.125rem; border: 1px solid transparent; border-radius: 1rem; background: var(--card); font-weight: 600; cursor: pointer; }
.choix:has(:checked) { box-shadow: inset 0 0 0 2px var(--txt); }
.choix small { margin-top: .125rem; font-weight: 400; }
.trajet { width: 2.75rem; height: 1.25rem; text-align: center; font-size: 1.5rem; line-height: 1.25rem; }
.dir { color: var(--dir); }
.tor { color: var(--tor); }
.ligne { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: .5rem .75rem; padding: .5rem 0; border-top: 1px solid var(--line); }
select { max-width: 100%; min-width: 13rem; }
:focus-visible { outline: 3px solid var(--txt); outline-offset: 2px; }
.cache { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
";

fn icone(trace: &str) -> String {
    format!(
        r#"<svg aria-hidden="true" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="{trace}"/></svg>"#
    )
}

/// `racine` : dossier des réglages, partagés avec la fenêtre Tor. `None` : adresse inconnue. Le corps d'un POST est en `application/x-www-form-urlencoded`.
pub fn repondre(
    stockage: &Stockage,
    racine: &Path,
    methode: &str,
    url: &str,
    corps: &[u8],
) -> rusqlite::Result<Option<Reponse>> {
    let Ok(url) = Url::parse(url) else {
        return Ok(None);
    };
    let page = PAGES.iter().find(|p| url.host_str() == Some(p.0));
    let Some(&(page, titre, _)) = page else {
        return Ok(None);
    };
    if url.scheme() != "naviguateur" || !matches!(url.path(), "" | "/") {
        return Ok(None);
    }
    let parametre = |nom: &str| url.query_pairs().find(|p| p.0 == nom).map(|p| p.1);
    let recherche = parametre("q").unwrap_or_default();
    let avant: Option<i64> = parametre("avant").and_then(|v| v.parse().ok());

    if methode == "POST" {
        if !parse(corps).any(|p| p.0 == "jeton" && p.1 == stockage.jeton()) {
            return Ok(None);
        }
        if page == "profils"
            && let Some(dossier) = agir_profils(racine, corps)
        {
            return Ok(Some(Reponse::Profil(dossier)));
        }
        if page == "assistant" {
            let ouvrir = parse(corps).any(|p| p.0 == "action" && p.1 == "ouvrir");
            return Ok(Some(Reponse::Assistant(ouvrir)));
        }
        if page == "reglages" && parse(corps).any(|p| p.0 == "action" && p.1 == "mettre-a-jour") {
            return Ok(Some(Reponse::MiseAJour));
        }
        if page == "motsdepasse"
            && let Some(demande) = coffre::lire_formulaire(corps)
        {
            return Ok(Some(Reponse::Coffre(demande)));
        }
        let efface = agir(stockage, racine, page, corps)?;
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
        "motsdepasse" => {
            let jeton = stockage.jeton().into();
            return Ok(Some(Reponse::MotsDePasse { jeton }));
        }
        "favoris" => favoris(stockage)?,
        "historique" => historique(stockage, &recherche, avant)?,
        "telechargements" => telechargements(stockage)?,
        "profils" => page_profils(racine),
        "assistant" => page_assistant(racine),
        _ => page_reglages(racine),
    };
    let html = habiller(page, titre, &contenu, stockage.jeton());
    Ok(Some(Reponse::Page(html)))
}

pub fn mots_de_passe(racine: &Path, jeton: &str) -> String {
    habiller("motsdepasse", "Mots de passe", &coffre::page(racine), jeton)
}

fn habiller(page: &str, titre: &str, contenu: &str, jeton: &str) -> String {
    // Le texte venu des sites est échappé : seuls nos formulaires correspondent.
    let contenu = contenu.replace(
        r#"<form method="post">"#,
        &format!(r#"<form method="post"><input type="hidden" name="jeton" value="{jeton}">"#),
    );
    let mut liens = format!(
        r#"<a href="naviguateur://hub/">{}Hub</a>"#,
        icone("M3 9l7-6 7 6v8H3z")
    );
    for (nom, libelle, trace) in PAGES {
        let courant = if nom == page {
            r#" aria-current="page""#
        } else {
            ""
        };
        let _ = write!(
            liens,
            r#"<a href="naviguateur://{nom}/"{courant}>{}{libelle}</a>"#,
            icone(trace)
        );
    }
    format!(
        r#"<!doctype html>
<html lang="fr">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'">
<title>{titre}</title>
<style>{STYLE}</style>
<div class="cadre">
<nav aria-label="Pages du navigateur">{liens}</nav>
<main>
<h1>{titre}</h1>
{contenu}</main>
</div>
</html>
"#
    )
}

/// Avertissement montré à la place d'un site dangereux, dans tous les espaces.
pub fn danger(hote: &str, continuer: &str, accueil: &str) -> String {
    let (hote, continuer) = (echapper(hote), echapper(continuer));
    format!(
        r#"<!doctype html>
<html lang="fr">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'">
<title>Site dangereux</title>
<style>{STYLE}</style>
<main class="seul">
<h1>Ce site est signalé comme dangereux</h1>
<p><strong>{hote}</strong> figure dans une liste publique de sites qui volent des mots de passe ou installent des logiciels malveillants. La page n'a pas été ouverte.</p>
<p><a class="bouton" href="{accueil}">Revenir à l'accueil</a></p>
<details><summary>Je pense que c'est une erreur</summary>
<p>La liste peut se tromper. N'entrez aucun mot de passe ni numéro de carte si vous avez un doute.</p>
<p><a href="{continuer}">Ouvrir quand même {hote}</a></p></details>
</main>
</html>
"#
    )
}

/// Avant le premier démarrage du moteur d'Edge.
pub fn avis_edge(continuer: &str) -> String {
    let continuer = echapper(continuer);
    format!(
        r#"<!doctype html>
<html lang="fr">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'">
<title>Avant d'ouvrir Netflix</title>
<style>{STYLE}</style>
<main class="seul">
<h1>Netflix s'ouvre avec le moteur d'Edge</h1>
<p>Notre moteur ne sait pas lire les vidéos protégées de Netflix. Cette page, et elle seule, utilise celui de Microsoft Edge, déjà présent dans Windows.</p>
<p><strong>Quand Netflix est ouvert, ce moteur envoie des données de diagnostic à Microsoft.</strong> Une partie ne peut pas être coupée. Le réglage « Données de diagnostic » de Windows limite le reste. Notre blocage des traqueurs ne s'applique pas à cette page.</p>
<p>Rien n'a encore démarré. Votre accord est retenu, et se retire dans les réglages.</p>
<p><a class="bouton" href="{continuer}">Accepter et ouvrir Netflix</a></p>
<p><a href="naviguateur://hub/">Revenir à l'accueil</a></p>
</main>
</html>
"#
    )
}

/// Applique un formulaire, ignoré s'il est invalide. Vrai si des visites ont été effacées.
fn agir(stockage: &Stockage, racine: &Path, page: &str, corps: &[u8]) -> rusqlite::Result<bool> {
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
        ("reglages", "enregistrer" | "retirer" | "refuser-edge", _) => {
            let mut voulus = reglages::lire(racine);
            if action == "refuser-edge" {
                voulus.edge = false;
            } else if action == "retirer" {
                voulus
                    .autorises
                    .retain(|s| champ("site").as_deref() != Some(s));
            } else {
                if let Some(minutes) = champ("veille").and_then(|v| reglages::veille_valide(&v)) {
                    voulus.veille = minutes;
                }
                if let Some(b) = champ("bascule").and_then(|v| Bascule::lire(&v)) {
                    voulus.bascule = b;
                }
                for (service, _) in SERVICES {
                    match champ(service).as_deref() {
                        Some("general") => voulus.regler(service, None),
                        Some(choix) if Bascule::lire(choix).is_some() => {
                            voulus.regler(service, Bascule::lire(choix));
                        }
                        _ => {}
                    }
                }
            }
            // La page réaffichée montre ce qui est vraiment enregistré.
            if let Err(erreur) = reglages::ecrire(racine, &voulus) {
                eprintln!("Réglage non enregistré : {erreur}");
            }
        }
        _ => {}
    }
    Ok(false)
}

/// Rend le dossier du profil à ouvrir, s'il y en a un.
fn agir_profils(racine: &Path, corps: &[u8]) -> Option<PathBuf> {
    let champ = |nom: &str| parse(corps).find(|p| p.0 == nom).map(|p| p.1);
    let numero = champ("id").and_then(|v| v.parse().ok());
    let resultat = match (&*champ("action")?, numero) {
        ("creer", _) => profils::creer(racine, &champ("nom")?),
        ("supprimer", Some(numero)) => profils::supprimer(racine, numero),
        ("ouvrir", Some(numero)) => {
            return profils::lister(racine)
                .into_iter()
                .find(|p| p.numero == numero)
                .map(|p| p.dossier);
        }
        _ => Ok(()),
    };
    // La page réaffichée montre ce qui existe vraiment.
    if let Err(erreur) = resultat {
        eprintln!("Profil inchangé : {erreur}");
    }
    None
}

pub fn echapper(texte: &str) -> String {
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
        .map(|f| {
            let texte = format!("{}{}", icone(PAGES[0].2), libelle(&f.titre, &f.url));
            format!("<li>{}\n", lien(&f.url, &texte))
        })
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

fn page_profils(racine: &Path) -> String {
    let mut html = String::from(
        "<p>Chaque profil a ses propres comptes, favoris, historique et réglages, dans sa propre fenêtre. Tous sont lisibles par la même session de votre ordinateur : un profil ne protège pas d'une autre personne qui l'utilise.</p>\n<ul class=\"liste\">\n",
    );
    for p in profils::lister(racine) {
        let nom = echapper(&p.nom);
        let id = i64::from(p.numero);
        let _ = write!(html, "<li><div><strong>{nom}</strong>");
        if p.dossier == racine {
            html += "<small>Profil de cette fenêtre</small></div>";
        } else if profils::ouvert(&p.dossier) {
            let _ = write!(
                html,
                "<small>Ouvert dans une autre fenêtre</small></div>{}",
                bouton("ouvrir", id, "Ouvrir", &nom)
            );
        } else {
            if p.numero != 0 {
                let _ = write!(
                    html,
                    r#"<details><summary>Supprimer<span class="cache"> {nom}</span></summary><p>Ses connexions, favoris, historique, réglages et mots de passe seront effacés pour de bon.</p>{}</details>"#,
                    bouton("supprimer", id, "Effacer définitivement", &nom)
                );
            }
            let _ = write!(html, "</div>{}", bouton("ouvrir", id, "Ouvrir", &nom));
        }
        html += "</li>\n";
    }
    html + r#"</ul>
<h2>Nouveau profil</h2>
<form method="post"><label for="nom">Nom</label><input type="text" id="nom" name="nom" maxlength="40" required><button name="action" value="creer">Créer</button></form>
"#
}

fn etat_danger(racine: &Path) -> String {
    let Some(date) = crate::danger::date(racine) else {
        return "Protection inactive : la liste n'est pas encore téléchargée. Vérifiez la connexion.".into();
    };
    let heures = date.elapsed().map_or(0, |a| a.as_secs() / 3600);
    let age = match heures {
        0 => "il y a moins d'une heure".into(),
        1..48 => format!("il y a {heures} h"),
        _ => format!("il y a {} jours", heures / 24),
    };
    format!(
        "Un avertissement s'affiche avant d'ouvrir un site signalé. La liste est gardée sur ce PC et aucune adresse visitée n'est envoyée. Dernière mise à jour : {age}."
    )
}

fn page_assistant(racine: &Path) -> String {
    let (etat, action, bouton) = if ACCES_ASSISTANT.load(SeqCst) {
        (
            "L'accès est <strong>ouvert</strong>, jusqu'à la fermeture du navigateur.",
            "couper",
            "Couper l'accès",
        )
    } else {
        (
            "L'accès est <strong>fermé</strong>.",
            "ouvrir",
            "Ouvrir l'accès",
        )
    };
    let programme = std::env::current_exe().unwrap_or_default();
    let programme =
        programme.with_file_name(format!("naviguateur-mcp{}", std::env::consts::EXE_SUFFIX));
    let programme = programme.to_string_lossy();
    let donnees = format!("--donnees={}", racine.display());
    let configuration = serde_json::json!({
        "mcpServers": { "naviguateur": { "command": programme, "args": [donnees] } }
    });
    let configuration = echapper(&format!("{configuration:#}"));
    let commande = echapper(&format!(
        r#"claude mcp add naviguateur -- "{programme}" "{donnees}""#
    ));
    format!(
        r#"<p>Claude peut naviguer ici à votre demande, dans ses propres onglets, sans vos comptes. Il vous demande avant d'ouvrir un nouveau site, d'écrire un texte et de cliquer sur un bouton qui engage, comme un achat ou un envoi. Fonction expérimentale.</p>
<p>Ce qu'il lit est envoyé à Claude. Ses onglets sont en connexion directe : les sites voient votre adresse IP.</p>
<p>{etat}</p>
<form method="post"><button name="action" value="{action}">{bouton}</button></form>
<h2>Relier Claude, une seule fois</h2>
<p>Claude Desktop : Paramètres, Développeur, Modifier la configuration. Ajoutez ceci au fichier, puis relancez Claude.</p>
<pre tabindex="0" aria-label="Configuration de Claude Desktop">{configuration}</pre>
<p>Claude Code : lancez cette commande dans un terminal.</p>
<pre tabindex="0" aria-label="Commande pour Claude Code">{commande}</pre>
"#
    )
}

fn etat_maj(etat: Maj, autre_profil: bool) -> String {
    match etat {
        Maj::Inactive => "<p>Mises à jour automatiques : pas encore en service, téléchargez la nouvelle version à la main.</p>".into(),
        Maj::Jamais => "<p>Aucune recherche n'a encore abouti. Elle se fait en arrière-plan, au plus une fois par jour.</p>".into(),
        Maj::AJour => "<p>Le navigateur est à jour. Il cherche une nouvelle version au plus une fois par jour.</p>".into(),
        Maj::Echec => "<p>La dernière recherche a échoué. Elle recommencera demain. Si cela dure, téléchargez la nouvelle version à la main.</p>".into(),
        Maj::Disponible(v) => format!("<p>La version {v} est disponible. Ce dossier n'est pas modifiable par le navigateur : téléchargez-la et installez-la à la main.</p>"),
        Maj::Refusee(v) => format!("<p>La version {v} n'a pas démarré sur ce PC. L'ancienne a été remise en place, et celle-ci ne sera plus proposée.</p>"),
        Maj::Prete(v) if autre_profil => format!("<p>La version {v} est prête. Fermez les fenêtres des autres profils, puis rechargez cette page pour l'installer.</p>"),
        Maj::Prete(v) => format!(r#"<p>La version {v} est prête. Le navigateur va se fermer puis se rouvrir, sans vos onglets.</p>
<form method="post"><button name="action" value="mettre-a-jour">Redémarrer pour mettre à jour</button></form>"#),
    }
}

fn page_reglages(racine: &Path) -> String {
    let actuels = reglages::lire(racine);
    let mut html = String::from(
        "<form method=\"post\"><fieldset><legend>Clic sous Tor vers un service où vous avez un compte</legend>\n",
    );
    for (bascule, titre, texte, glyphe) in BASCULES {
        let coche = if bascule == actuels.bascule {
            " checked"
        } else {
            ""
        };
        let _ = writeln!(
            html,
            r#"<label class="choix"><input type="radio" name="bascule" value="{}"{coche}>{glyphe}<span>{titre}<small>{texte}</small></span></label>"#,
            bascule.nom()
        );
    }
    html += "</fieldset>\n<fieldset><legend>Exceptions par service</legend>\n";
    for (service, nom) in SERVICES {
        let propre = actuels.propre(service);
        let _ = write!(
            html,
            r#"<label class="ligne">{nom}<select name="{service}"><option value="general">Comme ci-dessus</option>"#
        );
        for (bascule, texte) in [
            (Bascule::Demander, "Demander"),
            (Bascule::Compte, "Ouvrir dans Comptes"),
            (Bascule::Tor, "Rester sous Tor"),
        ] {
            let choisi = if propre == Some(bascule) {
                " selected"
            } else {
                ""
            };
            let _ = write!(
                html,
                r#"<option value="{}"{choisi}>{texte}</option>"#,
                bascule.nom()
            );
        }
        html += "</select></label>\n";
    }
    html += "</fieldset>\n<fieldset><legend>Onglets</legend>\n<label class=\"ligne\">Mettre en veille les onglets inactifs<select name=\"veille\">";
    for minutes in reglages::VEILLES {
        let texte = match minutes {
            0 => "Jamais".into(),
            _ => format!("Après {minutes} minutes"),
        };
        let choisi = if minutes == actuels.veille {
            " selected"
        } else {
            ""
        };
        let _ = write!(
            html,
            r#"<option value="{minutes}"{choisi}>{texte}</option>"#
        );
    }
    html += "</select></label>\n<small>Un onglet en veille libère sa mémoire et se recharge quand vous y revenez. Un onglet qui joue un média, utilise la caméra ou contient une saisie reste actif.</small></fieldset>\n<button name=\"action\" value=\"enregistrer\">Enregistrer</button></form>\n";
    let _ = writeln!(
        html,
        "<h2>Sites dangereux</h2>\n<p>{}</p>",
        etat_danger(racine)
    );
    if actuels.edge {
        html += "<h2>Netflix</h2>\n<form method=\"post\"><span>Vous avez accepté le moteur d'Edge, qui envoie des données de diagnostic à Microsoft.</span><button name=\"action\" value=\"refuser-edge\">Retirer mon accord</button></form>\n";
    }
    let maj = maj::installation().map_or(Maj::Inactive, |i| maj::etat(&i, racine));
    let _ = writeln!(
        html,
        "<h2>Mises à jour</h2>\n{}",
        etat_maj(maj, maj::autre_profil_ouvert(racine))
    );
    html += "<h2>Sites rouverts dans Comptes</h2>\n";
    if actuels.autorises.is_empty() {
        return html
            + "<p>Aucun. Un site apparaît ici quand vous acceptez de l'ouvrir sans Tor pour vous y connecter avec Google.</p>\n";
    }
    html += "<ul class=\"liste\">\n";
    for site in &actuels.autorises {
        let site = echapper(&nettoyer(site, 255));
        let _ = writeln!(
            html,
            r#"<li><div>{site}</div><form method="post"><input type="hidden" name="site" value="{site}"><button name="action" value="retirer" aria-label="Retirer {site}">Retirer</button></form></li>"#
        );
    }
    html + "</ul>\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stockage::tests::dossier;

    fn page(s: &Stockage, url: &str) -> String {
        match repondre(s, Path::new(""), "GET", url, b"").unwrap() {
            Some(Reponse::Page(html)) => html,
            _ => panic!("pas de page pour {url}"),
        }
    }

    fn post(s: &Stockage, d: &Path, url: &str, corps: &str) -> String {
        assert!(
            repondre(s, d, "POST", url, corps.as_bytes())
                .unwrap()
                .is_none(),
            "sans jeton, rien ne se fait"
        );
        let corps = format!("jeton={}&{corps}", s.jeton());
        match repondre(s, d, "POST", url, corps.as_bytes()).unwrap() {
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
        let d = dossier("formulaires");
        let s = Stockage::ouvrir(&d).unwrap();
        s.visiter("https://a.fr/", "A").unwrap();
        let url = "naviguateur://historique/?q=a+b&avant=9";
        for corps in [
            "",
            "action=oublier&id=x",
            "action=effacer",
            "action=effacer&periode=an",
        ] {
            assert_eq!(post(&s, &d, url, corps), url, "{corps}");
        }
        assert_eq!(s.historique("", None, 10).unwrap().len(), 1);
        assert_eq!(
            post(&s, &d, url, "action=effacer&periode=tout"),
            "naviguateur://historique/?q=a+b"
        );
        assert!(s.historique("", None, 10).unwrap().is_empty());

        let page = "naviguateur://reglages/";
        post(&s, &d, page, "action=enregistrer&veille=60&bascule=tor");
        post(&s, &d, page, "action=enregistrer&veille=7&bascule=direct");
        let mut lus = reglages::lire(&d);
        assert_eq!((lus.veille, lus.bascule), (60, Bascule::Tor));
        post(
            &s,
            &d,
            page,
            "action=enregistrer&youtube=compte&google=direct",
        );
        lus = reglages::lire(&d);
        assert_eq!(lus.services, [("youtube".into(), Bascule::Compte)]);
        assert!(super::page_reglages(&d).contains(r#"value="compte" selected"#));
        post(&s, &d, page, "action=enregistrer&youtube=general");
        lus = reglages::lire(&d);
        assert!(lus.services.is_empty());
        lus.autorises = vec!["a.fr".into(), "b.fr".into()];
        reglages::ecrire(&d, &lus).unwrap();
        post(&s, &d, page, "action=retirer&site=a.fr");
        assert_eq!(reglages::lire(&d).autorises, ["b.fr"]);

        // Paquet sans clé ni adresse.
        assert!(super::page_reglages(&d).contains("pas encore en service"));
        let prete = |autre| etat_maj(Maj::Prete("1.2.3".into()), autre);
        assert!(prete(false).contains("<form") && !prete(true).contains("<form"));
        assert!(
            repondre(&s, &d, "POST", page, b"action=mettre-a-jour")
                .unwrap()
                .is_none()
        );
        let corps = format!("jeton={}&action=mettre-a-jour", s.jeton());
        let reponse = repondre(&s, &d, "POST", page, corps.as_bytes()).unwrap();
        assert!(matches!(reponse, Some(Reponse::MiseAJour)));

        let page = "naviguateur://profils/";
        assert_eq!(post(&s, &d, page, "action=creer&nom=%3Cb%3E"), page);
        let html = super::page_profils(&d);
        assert!(html.contains("&lt;b&gt;") && !html.contains("<b>"));
        let corps = format!("jeton={}&action=ouvrir&id=1", s.jeton());
        match repondre(&s, &d, "POST", page, corps.as_bytes()).unwrap() {
            Some(Reponse::Profil(dossier)) => assert_eq!(dossier, d.join("profils").join("1")),
            _ => panic!("profil non ouvert"),
        }
        post(&s, &d, page, "action=supprimer&id=1");
        assert_eq!(profils::lister(&d).len(), 1);

        for inconnue in [
            "naviguateur://hub/",
            "naviguateur://favoris/x",
            "https://favoris/",
        ] {
            assert!(repondre(&s, &d, "GET", inconnue, b"").unwrap().is_none());
        }
    }
}
