//! Pages internes, rendues en Rust. Les actions sont des formulaires. Le seul script est celui du
//! fond, `grille.js`, le même partout : la CSP n'accepte que son empreinte, donc aucun autre.
//!
//! Un site peut envoyer ici son propre formulaire par une redirection 307, et Chromium n'indique
//! alors aucune origine fiable. Chaque formulaire porte donc un jeton qu'un site ne peut pas lire.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use url::Url;
use url::form_urlencoded::{Serializer, parse};

use crate::adresse::{self, nettoyer};
use crate::bascule::{nom_de_site, services};
use crate::coffre;
use crate::maj::{self, Etat as Maj};
use crate::moteur::dessin;
use crate::profils;
use crate::reglages::{self, Bascule};
use crate::stockage::{Etat, Favori, GroupeGarde, Stockage};
use crate::video;

pub enum Reponse {
    Page(String),
    Redirection(String),
    /// Ouvrir le profil de ce dossier, puis revenir à la page des profils.
    Profil(PathBuf),
    /// Ouvrir ou couper l'accès de Claude, puis revenir à sa page.
    Assistant(bool),
    /// Rouvrir ce groupe, puis revenir au hub.
    Groupe(GroupeGarde),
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
/// Une session Google existe dans l'espace Comptes.
pub static COMPTE_CONNECTE: AtomicBool = AtomicBool::new(false);

/// Fond décoratif, avec son script. Rien n'y est jamais inséré.
const GRILLE: &str = concat!(
    r#"<div class="grille" aria-hidden="true"><canvas></canvas></div><script>"#,
    include_str!("moteur/grille.js"),
    "</script>"
);
/// Empreinte de `grille.js`. Les essais de bout en bout échouent si elle ne suit pas.
const EMPREINTE: &str = "sha256-/H8cUaHR+MCRW4yUUdlAzfqVRFr9Y5R/C9e5Syb0Tfc=";

/// Adresse, titre et tracé de l'icône (20x20).
const PAGES: [(&str, &str, &str); 7] = [
    ("hub", "Hub", "M3 9l7-6 7 6v8H3z"),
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
    ("profils", "Profils", PERSONNE),
    (
        "reglages",
        "Réglages",
        "M3 6h8M15 6h2M3 14h2M9 14h8M13 4v4M7 12v4",
    ),
    ("assistant", "Claude", "M4 4h12v9H9l-3 3v-3H4z"),
];
const HUB: &str = "naviguateur://hub/";
const PERSONNE: &str = "M10 4a3 3 0 1 0 0 6 3 3 0 0 0 0-6M4 17c.5-3.500 3-5 6-5s5.500 1.500 6 5";
const PAR_PAGE: usize = 100;
/// Choix, titre, explication et glyphe du trajet.
const BASCULES: [(Bascule, &str, &str, &str); 3] = [
    (
        Bascule::Compte,
        "Passer en direct sans demander",
        "Le service voit votre adresse IP. Le site d'où vient le lien peut vous reconnaître grâce à une adresse fabriquée pour vous. Une page qui y mène toute seule, sans clic, demande quand même.",
        r#"<svg class="trajet dir" aria-hidden="true" viewBox="-1 0 40 17" fill="currentColor"><path d="M3 8H35" stroke="currentColor" stroke-width="1.7"/><circle cx="3" cy="8" r="2.6"/><circle cx="35" cy="8" r="2.6"/></svg>"#,
    ),
    (
        Bascule::Demander,
        "Demander à chaque fois",
        "Vous choisissez avant l'ouverture.",
        r#"<span class="trajet" aria-hidden="true">?</span>"#,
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
:root { color-scheme: dark; font: 16px/1.5 'Segoe UI Variable', 'Segoe UI', Inter, system-ui, sans-serif;
  --page: #120E19; --card: #1C1626; --txt: #F5F2F9; --mut: #B0A7C0; --line: #3A2F4D; --hover: #3A2F4D;
  --tor: #B99CFF; --torInk: #1A0F33; --dir: #FF4D6D; --dirInk: #22040C;
  --grille: 255,77,109; --bord: #241C33; --dirBord: #A3213B; }
* { box-sizing: border-box; -webkit-tap-highlight-color: transparent; }
body { position: relative; z-index: 0; margin: 0; padding: 2rem 1.5rem 3rem; background: var(--page); color: var(--txt); overflow-wrap: anywhere; }
h1 { margin: 0 0 1rem; font-size: 1.75rem; line-height: 1.2; letter-spacing: -.02em; font-weight: 600; }
h2, legend { margin: 2rem 0 .75rem; padding: 0; font-size: 1.125rem; font-weight: 600; }
a { color: var(--dir); }
a:hover { color: var(--txt); }
.grille { position: fixed; inset: 0; z-index: -1; pointer-events: none; -webkit-mask-image: linear-gradient(#000 60%, transparent); mask-image: linear-gradient(#000 60%, transparent);
  background: linear-gradient(rgba(var(--grille), .07) 1px, transparent 1px) 0 0 / 36px 36px, linear-gradient(90deg, rgba(var(--grille), .07) 1px, transparent 1px) 0 0 / 36px 36px; }
.grille canvas { display: block; width: 100%; height: 100%; }
@media (forced-colors: active) { .grille { display: none; } }
svg { flex: none; width: 1.25rem; height: 1.25rem; }
small { display: block; color: var(--mut); font-size: .8125rem; }
.cadre { display: flex; flex-wrap: wrap; gap: 2.25rem; max-width: 58rem; margin: 0 auto; }
.cadre > main { flex: 1 1 26rem; min-width: 0; }
.seul { max-width: 40rem; margin: 6vh auto 0; }
nav { flex: 0 0 12rem; display: flex; flex-direction: column; gap: .25rem; align-self: start; }
nav a { display: flex; align-items: center; gap: .75rem; min-height: 2.75rem; padding: 0 .875rem; border: 1px solid transparent; border-radius: .875rem; color: var(--txt); text-decoration: none; font-size: .875rem; }
nav a svg { color: var(--mut); }
nav a:hover { background: var(--hover); }
nav a:active { background: var(--bord); }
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
/* Une touche : son épaisseur se voit dessous, et disparaît quand elle s'enfonce. */
button, .bouton { border-color: transparent; background: var(--hover); box-shadow: 0 3px 0 var(--bord); font-weight: 600; cursor: pointer; }
button:disabled { opacity: .45; box-shadow: none; cursor: default; }
button:enabled:hover { background: #4C3E65; }
button[value=enregistrer], button[value=creer], .bouton { background: var(--dir); box-shadow: 0 3px 0 var(--dirBord); color: var(--dirInk); }
button:is([value=enregistrer], [value=creer]):enabled:hover, .bouton:hover { background: #FF7A93; color: var(--dirInk); }
button:enabled:active, .bouton:active { box-shadow: 0 0 0 var(--bord); }
button[value=enregistrer] { padding: .5rem 1.25rem; margin-top: 1rem; }
.bouton { display: inline-flex; align-items: center; text-decoration: none; }
select { appearance: none; padding-right: 2.25rem; background: conic-gradient(from -45deg at 50% 100%, var(--mut) 90deg, transparent 0) right .875rem center / .75rem .375rem no-repeat, var(--card); cursor: pointer; }
:is(input:not([type=radio]), select):hover { border-color: var(--txt); }
input[type=search], input[type=text] { flex: 1 1 12rem; min-width: 0; }
input[type=radio] { flex: none; width: 1.125rem; height: 1.125rem; min-height: 0; margin: 0; padding: 0; accent-color: var(--dir); }
::placeholder { color: var(--mut); opacity: 1; }
summary { width: fit-content; min-height: 2.5rem; padding: .5rem .75rem; margin-left: -.75rem; border-radius: .75rem; cursor: pointer; }
summary:hover { background: var(--hover); }
summary:active { background: var(--bord); }
details, form[role=search] { margin: .5rem 0; }
details form { margin-top: .5rem; }
fieldset { flex-basis: 100%; min-width: 0; border: 0; padding: 0; margin: 0; display: grid; gap: .625rem; }
fieldset + fieldset { margin-top: 1.5rem; }
.choix { display: flex; align-items: center; gap: 1rem; padding: .875rem 1.125rem; border: 1px solid transparent; border-radius: 1rem; background: var(--card); font-weight: 600; cursor: pointer; }
.choix:hover { background: #251D32; border-color: var(--mut); }
.choix:active { background: var(--bord); }
.choix:has(:checked) { border-color: var(--dir); box-shadow: inset 0 0 0 1px var(--dir); }
.choix small { margin-top: .125rem; font-weight: 400; }
.trajet { width: 2.75rem; height: 1.25rem; text-align: center; font-size: 1.5rem; line-height: 1.25rem; }
.dir { color: var(--dir); }
.tor { color: var(--tor); }
.ligne { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: .5rem .75rem; padding: .5rem 0; border-top: 1px solid var(--line); }
select { max-width: 100%; min-width: 13rem; }
a { border-radius: .25rem; }
:focus-visible { outline: 2px solid var(--txt); outline-offset: 3px; }
.cache { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
form.barre { position: relative; width: 100%; max-width: 42rem; margin: 0 auto; }
.barre input { flex: 1; width: 100%; min-height: 3.5rem; padding: 0 3.5rem 0 1.25rem; border-radius: 1.75rem; background: var(--card); font-size: 1rem; }
.barre button { position: absolute; right: .375rem; display: grid; place-items: center; width: 2.75rem; height: 2.75rem; padding: 0; border-radius: 50%; box-shadow: none; }
.barre button:enabled:hover { background: var(--dir); color: var(--dirInk); }
@media (prefers-reduced-motion: no-preference) {
  a, button, select, summary, .choix, .barre input { transition: background-color .14s, border-color .14s, color .14s, box-shadow .16s, transform .16s cubic-bezier(.3, 1.7, .5, 1); }
  :is(button, a, summary, .choix):active { transition-duration: .05s; }
  button:enabled:active, .bouton:active { transform: translateY(3px); }
  .choix:active, nav a:active { transform: scale(.985); }
  .barre button:enabled:active { transform: scale(.9); }
  /* La zone cliquable ne suit pas la touche : un clic sur son bord compterait pour rien. */
  button:active::before, .bouton:active::before { content: ''; position: absolute; inset: -4px 0 0; }
  button, .bouton { position: relative; }
}
";

fn icone(trace: &str) -> String {
    format!(
        r#"<svg aria-hidden="true" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="{trace}"/></svg>"#
    )
}

/// `racine` : dossier des réglages, partagés avec la fenêtre Tor. `profil` : son nom, `None` pour le
/// principal. Rend `None` pour une adresse inconnue. Le corps d'un POST est en `application/x-www-form-urlencoded`.
pub fn repondre(
    stockage: &Stockage,
    racine: &Path,
    profil: Option<&str>,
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
        if page == "hub"
            && parse(corps).any(|p| p.0 == "action" && p.1 == "rouvrir")
            && let Some(id) = parse(corps).find(|p| p.0 == "id")
            && let Ok(id) = id.1.parse()
            && let Some(groupe) = stockage.reprendre_groupe(id)?
        {
            return Ok(Some(Reponse::Groupe(groupe)));
        }
        let efface = agir(stockage, racine, page, corps)?;
        if page == "hub" {
            return Ok(Some(Reponse::Redirection(HUB.into())));
        }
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
        "hub" => {
            let html = hub(
                Some(&stockage.favoris()?),
                &stockage.groupes_fermes()?,
                profil,
                stockage.jeton(),
            );
            return Ok(Some(Reponse::Page(html)));
        }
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
    let mut liens = String::new();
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
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src '{EMPREINTE}'; form-action 'self'; base-uri 'none'">
<title>{titre}</title>
<style>{STYLE}</style>
{GRILLE}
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
pub fn avis_edge(service: &str, continuer: &str) -> String {
    let continuer = echapper(continuer);
    format!(
        r#"<!doctype html>
<html lang="fr">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'">
<title>Avant d'ouvrir {service}</title>
<style>{STYLE}</style>
<main class="seul">
<h1>{service} s'ouvre avec le moteur d'Edge</h1>
<p>Notre moteur ne sait pas lire les vidéos ou la musique de ce site. Cet onglet utilise donc celui de Microsoft Edge, déjà présent dans Windows.</p>
<p><strong>Quand {service} est ouvert, ce moteur envoie des données de diagnostic à Microsoft, et le site voit votre adresse IP.</strong> Une partie de l'envoi à Microsoft ne peut pas être coupée. Le réglage « Données de diagnostic » de Windows limite le reste. Notre blocage des traqueurs ne s'applique pas à cette page.</p>
<p>Rien n'a encore démarré. Votre accord ne vaut que pour {service}. Il est retenu, et se retire dans les réglages.</p>
<p><a class="bouton" href="{continuer}">Accepter et ouvrir {service}</a></p>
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
        ("hub", "enregistrer", _) => {
            if let Some(url) = champ("url").and_then(|u| adresse::site(&u)) {
                let titre = nettoyer(champ("titre").unwrap_or_default().trim(), 200);
                let tor = champ("tor").as_deref() != Some("0");
                match id {
                    Some(id) => stockage.modifier_favori(id, &url, &titre, tor)?,
                    None => stockage.ajouter_favori(&url, &titre, tor)?,
                }
            }
        }
        ("hub", "avant" | "apres", Some(id)) => stockage.deplacer_favori(id, action == "avant")?,
        ("hub", "retirer", Some(id)) => stockage.retirer_favori(id)?,
        ("hub", "oublier-groupe", Some(id)) => stockage.oublier_groupe(id)?,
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
        ("reglages", "enregistrer" | "ajouter" | "retirer" | "refuser-edge", _) => {
            let mut voulus = reglages::lire(racine);
            if action == "refuser-edge" {
                voulus.edge.clear();
            } else if action == "ajouter" {
                let site = champ("site").and_then(|s| nom_de_site(&s));
                if let Some(site) = site.filter(|s| !voulus.autorises.contains(s)) {
                    voulus.autorises.push(site);
                }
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
                for (service, _) in services() {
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

/// Page d'accueil d'un espace, avec sa barre de recherche. La fenêtre intercepte ce formulaire.
pub fn accueil(modele: &str, adresse: &str) -> String {
    let barre = format!(
        r#"<form class="barre" role="search" method="get" action="{adresse}"><input type="search" name="q" aria-label="Rechercher ou saisir une adresse" placeholder="Rechercher ou saisir une adresse" autocomplete="off" autocapitalize="off" spellcheck="false" required><button aria-label="Rechercher">{}</button></form>"#,
        icone("M9 3.500a5.500 5.500 0 1 0 0 11 5.500 5.500 0 0 0 0-11M13 13l4 4")
    );
    modele
        .replace("/*commun*/", STYLE)
        .replace("/*empreinte*/", EMPREINTE)
        .replace("<!--grille-->", GRILLE)
        .replace("<!--recherche-->", &barre)
}

/// `sites` : `None` si la base manque ou hors de l'espace Comptes. Le compte n'y est alors pas montré.
pub fn hub(
    sites: Option<&[Favori]>,
    groupes: &[(i64, GroupeGarde)],
    profil: Option<&str>,
    jeton: &str,
) -> String {
    let (compte, tableau) = sites
        .map(|s| (compte(profil), tableau_de_bord(s, jeton)))
        .unwrap_or_default();
    accueil(include_str!("moteur/hub.html"), HUB)
        .replace("<!--compte-->", &compte)
        .replace("<!--sites-->", &tableau)
        .replace("<!--groupes-->", &groupes_fermes(groupes, jeton))
}

/// Le profil et le compte Google, en haut à droite. Ni nom ni photo du compte : on ne les lit pas.
fn compte(profil: Option<&str>) -> String {
    let personne = icone(PERSONNE);
    let profil = format!(
        r#"<a class="profil" href="naviguateur://profils/">{personne}<span><span class="cache">Profil : </span>{}</span></a>"#,
        echapper(profil.unwrap_or(profils::PRINCIPAL))
    );
    let google = if COMPTE_CONNECTE.load(SeqCst) {
        format!(
            r#"<button class="avatar" popovertarget="compte" aria-label="Compte Google connecté">{personne}</button>
<nav class="menu" id="compte" popover aria-label="Compte Google">
<a href="https://myaccount.google.com/">Gérer le compte Google</a>
<a href="https://accounts.google.com/AddSession">Ajouter un autre compte</a>
<a href="naviguateur://profils/">Profils</a>
<a href="https://accounts.google.com/Logout">Se déconnecter de Google</a></nav>"#
        )
    } else {
        r#"<a class="bouton" href="https://accounts.google.com/">Se connecter</a>"#.into()
    };
    format!("<header>{profil}{google}</header>")
}

fn groupes_fermes(groupes: &[(i64, GroupeGarde)], jeton: &str) -> String {
    if groupes.is_empty() {
        return String::new();
    }
    let mut html = String::from("<h2>Groupes sauvegardés</h2>\n<ul class=\"groupes\">\n");
    for (id, g) in groupes {
        let nom = libelle(&g.nom, "Groupe sans nom");
        // Une base altérée peut donner n'importe quel numéro.
        let couleur = dessin::GROUPES[g.couleur % dessin::GROUPES.len()].1 & 0xFF_FFFF;
        let nombre = g.onglets.len();
        let pluriel = if nombre > 1 { "s" } else { "" };
        let apercu = g.onglets.iter().take(3).fold(String::new(), |html, o| {
            html + "<li>" + &libelle(&o.titre, &o.url) + "</li>"
        });
        let champs = format!(
            r#"<input type="hidden" name="jeton" value="{jeton}"><input type="hidden" name="id" value="{id}">"#
        );
        let _ = writeln!(
            html,
            r#"<li><h3><span class="pastille" style="background:#{couleur:06X}" aria-hidden="true"></span><span>{nom}</span><small>{nombre} onglet{pluriel}</small></h3>
<ul class="apercu">{apercu}</ul>
<div class="actions"><form method="post" action="{HUB}">{champs}<button class="bouton" name="action" value="rouvrir" aria-label="Rouvrir {nom}">Rouvrir</button></form><button class="discret" popovertarget="groupe{id}" aria-label="Oublier {nom}">Oublier</button></div>
<div class="fiche" id="groupe{id}" popover role="dialog" aria-labelledby="groupe{id}-titre"><h3 id="groupe{id}-titre">Oublier {nom} ?</h3>
<form method="post" action="{HUB}">{champs}<span>Le groupe et la liste de ses onglets seront effacés pour de bon.</span>
<div class="actions"><button name="action" value="oublier-groupe" aria-label="Oublier définitivement {nom}">Oublier définitivement</button><button type="button" popovertarget="groupe{id}" popovertargetaction="hide" autofocus>Annuler</button></div></form></div></li>"#
        );
    }
    html + "</ul>\n"
}

fn tableau_de_bord(sites: &[Favori], jeton: &str) -> String {
    let mut html = String::from("<h2 class=\"cache\">Vos sites</h2>\n");
    if sites.is_empty() {
        html += "<p class=\"vide\">Ajoutez ici les sites que vous ouvrez souvent. L'étoile, à côté de l'adresse d'une page, les ajoute aussi.</p>\n";
    }
    html += "<ul class=\"sites\">\n";
    // Une base altérée sur le disque peut contenir autre chose qu'une adresse web.
    let web = |f: &&Favori| adresse::externe(&f.url).is_some();
    let sites: Vec<_> = sites.iter().filter(web).collect();
    for (rang, f) in sites.iter().enumerate() {
        let id = f.id;
        let hote = Url::parse(&f.url).ok();
        let hote = hote.as_ref().and_then(Url::host_str).unwrap_or_default();
        let hote = hote.trim_start_matches("www.");
        let nom = libelle(&f.titre, hote);
        let _ = writeln!(
            html,
            r#"<li>{}<button class="plus" popovertarget="site{id}" aria-label="Modifier {nom}">⋯</button>{}"#,
            lien(&f.url, &format!("{}<span>{nom}</span>", vignette(f, hote))),
            fiche(Some(f), &nom, rang == 0, rang + 1 == sites.len(), jeton),
        );
    }
    let _ = writeln!(
        html,
        r#"<li><button class="ajout" popovertarget="ajout"><span class="vignette" aria-hidden="true">+</span>Ajouter un site</button>{}"#,
        fiche(None, "", true, true, jeton)
    );
    html + "</ul>\n"
}

/// L'icône gardée, sinon la première lettre du nom sur une couleur propre au site.
fn vignette(f: &Favori, hote: &str) -> String {
    if let Some(png) = &f.icone {
        let octets = png.iter().fold(String::new(), |mut octets, o| {
            let _ = write!(octets, "%{o:02X}");
            octets
        });
        return format!(r#"<img class="vignette" alt="" src="data:image/png,{octets}">"#);
    }
    let lettre = |texte: &str| texte.chars().find(|c| c.is_alphanumeric());
    let lettre = lettre(&f.titre).or_else(|| lettre(hote)).unwrap_or('?');
    let couleur = hote.bytes().map(usize::from).sum::<usize>() % 6;
    format!(
        r#"<span class="vignette c{couleur}" aria-hidden="true">{}</span>"#,
        lettre.to_uppercase()
    )
}

/// Formulaire d'ajout, ou de modification si le site existe. `nom` est déjà échappé.
fn fiche(f: Option<&Favori>, nom: &str, premier: bool, dernier: bool, jeton: &str) -> String {
    let (cle, titre, cache) = match f {
        Some(f) => (
            format!("site{}", f.id),
            format!("Modifier {nom}"),
            format!(r#"<input type="hidden" name="id" value="{}">"#, f.id),
        ),
        None => ("ajout".into(), "Ajouter un site".into(), String::new()),
    };
    let inactif = |oui| if oui { " disabled" } else { "" };
    // Sans `formnovalidate`, une adresse à moitié corrigée empêcherait de déplacer ou de retirer.
    let gestion = f.map_or(String::new(), |_| {
        format!(
            r#"<div class="actions"><button name="action" value="avant" formnovalidate{}>Déplacer avant</button><button name="action" value="apres" formnovalidate{}>Déplacer après</button><button name="action" value="retirer" formnovalidate>Retirer</button></div>"#,
            inactif(premier),
            inactif(dernier)
        )
    });
    let coche = |oui| if oui { " checked" } else { "" };
    let tor = f.is_none_or(|f| f.tor);
    format!(
        r#"<div class="fiche" id="{cle}" popover role="dialog" aria-labelledby="{cle}-titre"><h3 id="{cle}-titre">{titre}</h3>
<form method="post" action="{HUB}"><input type="hidden" name="jeton" value="{jeton}">{cache}
<label>Nom<input type="text" name="titre" value="{}" autocomplete="off" autofocus></label>
<label>Adresse<input type="text" name="url" value="{}" inputmode="url" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="exemple.fr" required pattern="\s*\S+[.:]\S+\s*" title="Une adresse web, comme exemple.fr"></label>
<fieldset><legend>Connexion</legend>
<label class="choix"><input type="radio" name="tor" value="1"{}><span>Tor<small>Le site ne voit pas votre adresse IP. Vos services Google et vidéo s'ouvrent quand même avec votre compte.</small></span></label>
<label class="choix"><input type="radio" name="tor" value="0"{}><span>Directe<small>Le site voit votre adresse IP. Utile pour une banque, par exemple.</small></span></label></fieldset>
<div class="actions"><button name="action" value="enregistrer">Enregistrer</button><button type="button" popovertarget="{cle}" popovertargetaction="hide">Annuler</button></div>{gestion}</form></div>"#,
        f.map_or(String::new(), |f| echapper(&nettoyer(&f.titre, 200))),
        f.map_or(String::new(), |f| echapper(&f.url)),
        coche(tor),
        coche(!tor),
    )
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
        "<form method=\"post\"><fieldset><legend>Clic sous Tor vers un service en connexion directe</legend>\n",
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
    for (service, nom) in services() {
        let propre = actuels.propre(service);
        let _ = write!(
            html,
            r#"<label class="ligne">{nom}<select name="{service}"><option value="general">Comme ci-dessus</option>"#
        );
        for (bascule, texte) in [
            (Bascule::Demander, "Demander"),
            (Bascule::Compte, "Passer en direct"),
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
    html += "</select></label>\n<small>Un onglet en veille libère sa mémoire et se recharge à la même place quand vous y revenez. Seuls les trois derniers onglets vus attendent ce délai : les autres s'endorment après 5 minutes, ou plus tôt si le PC manque de mémoire. Un onglet qui joue un média, utilise la caméra ou contient une saisie reste actif.</small></fieldset>\n<button name=\"action\" value=\"enregistrer\">Enregistrer</button></form>\n";
    let _ = writeln!(
        html,
        "<h2>Sites dangereux</h2>\n<p>{}</p>",
        etat_danger(racine)
    );
    let acceptes: Vec<_> = video::SERVICES
        .iter()
        .filter(|s| actuels.edge.iter().any(|nom| nom == s.nom))
        .map(|s| s.affiche)
        .collect();
    if !acceptes.is_empty() {
        let _ = writeln!(
            html,
            "<h2>Moteur d'Edge</h2>\n<form method=\"post\"><span>Vous l'avez accepté pour {}. Il envoie des données de diagnostic à Microsoft.</span><button name=\"action\" value=\"refuser-edge\">Retirer mon accord</button></form>",
            acceptes.join(", ")
        );
    }
    let maj = maj::installation().map_or(Maj::Inactive, |i| maj::etat(&i, racine));
    let _ = writeln!(
        html,
        "<h2>Mises à jour</h2>\n{}",
        etat_maj(maj, maj::autre_profil_ouvert(racine))
    );
    html += "<h2>Vos sites en connexion directe</h2>\n<p>YouTube, les services Google à compte et les services vidéo listés plus haut y sont d'office. Ajoutez ici un site qui refuse Tor : il verra votre adresse IP. Un site où vous vous connectez avec Google s'y ajoute avec votre accord.</p>\n<form method=\"post\"><input name=\"site\" required placeholder=\"exemple.fr\" aria-label=\"Site à ouvrir en direct\"><button name=\"action\" value=\"ajouter\">Ajouter</button></form>\n";
    if actuels.autorises.is_empty() {
        return html;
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
    use crate::stockage::{OngletGarde, tests::dossier};

    fn page(s: &Stockage, url: &str) -> String {
        match repondre(s, Path::new(""), None, "GET", url, b"").unwrap() {
            Some(Reponse::Page(html)) => html,
            _ => panic!("pas de page pour {url}"),
        }
    }

    fn post(s: &Stockage, d: &Path, url: &str, corps: &str) -> String {
        assert!(
            repondre(s, d, None, "POST", url, corps.as_bytes())
                .unwrap()
                .is_none(),
            "sans jeton, rien ne se fait"
        );
        let corps = format!("jeton={}&{corps}", s.jeton());
        match repondre(s, d, None, "POST", url, corps.as_bytes()).unwrap() {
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
            page(&s, "naviguateur://hub/?q=%3Cscript%3E"),
            page(&s, "naviguateur://historique/?q=%22%3E%3Cscript%3E"),
        ] {
            // Le seul script est le nôtre, à l'octet près.
            assert_eq!(html.matches(GRILLE).count(), 1);
            assert_eq!(html.matches("<script").count(), 1, "{html}");
            assert!(html.contains(&format!("script-src '{EMPREINTE}';")));
            assert!(html.contains("&quot;&gt;&lt;script&gt;"));
            assert!(!html.contains("href=\"javascript:"));
        }
        assert!(!page(&s, HUB).contains("piège"));
    }

    #[test]
    fn tableau_de_bord_modifiable() {
        let d = dossier("hub");
        let s = Stockage::ouvrir(&d).unwrap();
        assert!(page(&s, HUB).contains("class=\"vide\""));
        let sites = || -> Vec<(String, String, bool)> {
            let favoris = s.favoris().unwrap().into_iter();
            favoris.map(|f| (f.titre, f.url, f.tor)).collect()
        };
        let hub_cherche = "naviguateur://hub/?q=x";
        for corps in [
            "action=enregistrer&titre=+A+&url=a.fr&tor=0",
            "action=enregistrer&titre=&url=https%3A%2F%2Fwww.b.fr%2F%3Fx%3D%22%3E%27",
            "action=enregistrer&titre=C&url=javascript%3Aalert(1)",
            "action=enregistrer&titre=C&url=chercher+moi",
            "action=retirer&id=x",
        ] {
            assert_eq!(post(&s, &d, hub_cherche, corps), HUB, "{corps}");
        }
        let b = ("".into(), "https://www.b.fr/?x=%22%3E%27".into(), true);
        assert_eq!(
            sites(),
            [("A".into(), "https://a.fr/".into(), false), b.clone()]
        );
        let html = page(&s, HUB);
        assert!(html.contains("Modifier b.fr") && !html.contains("class=\"vide\""));
        let jetons = format!(r#"name="jeton" value="{}""#, s.jeton());
        assert_eq!(html.matches("method=\"post\"").count(), 3);
        assert_eq!(html.matches(&jetons).count(), 3);

        s.garder_icone("https://a.fr/", b"\x89PNG\r\n").unwrap();
        assert!(page(&s, HUB).contains("data:image/png,%89%50%4E%47%0D%0A\""));
        let id = s.favoris().unwrap()[0].id;
        post(&s, &d, HUB, &format!("action=apres&id={id}"));
        assert_eq!(sites()[0], b);
        let corps = format!("action=enregistrer&id={id}&titre=Z&url=z.fr&tor=1");
        post(&s, &d, HUB, &corps);
        assert_eq!(sites()[1], ("Z".into(), "https://z.fr/".into(), true));
        post(&s, &d, HUB, &format!("action=retirer&id={id}"));
        assert_eq!(sites(), [b]);

        let sans_base = hub(None, &[], None, "");
        assert!(!sans_base.contains("accounts.google.com"));
        assert!(sans_base.contains("role=\"search\"") && !sans_base.contains("method=\"post\""));
    }

    #[test]
    fn groupes_sauvegardes() {
        let d = dossier("hub-groupes");
        let s = Stockage::ouvrir(&d).unwrap();
        assert!(!page(&s, HUB).contains("Groupes sauvegardés"));
        let onglet = |titre: &str| OngletGarde {
            url: "https://a.fr/".into(),
            titre: titre.into(),
            direct: true,
            tor: false,
        };
        let hostile = "\"><script>x</script>";
        let groupe = GroupeGarde {
            nom: hostile.into(),
            couleur: 5,
            onglets: [hostile, "", "Trois", "Quatre"].map(onglet).into(),
        };
        s.fermer_groupe(&groupe).unwrap();
        s.fermer_groupe(&GroupeGarde {
            nom: String::new(),
            couleur: 1000,
            onglets: vec![onglet("Seul")],
        })
        .unwrap();
        let html = page(&s, HUB);
        assert!(!html.contains("<script>x"), "{html}");
        for attendu in [
            "Groupes sauvegardés",
            "4 onglets",
            "1 onglet<",
            "<li>https://a.fr/</li>",
            "background:#5CB3FF",
            "Rouvrir &quot;&gt;&lt;script&gt;",
            "Oublier Groupe sans nom",
        ] {
            assert!(html.contains(attendu), "{attendu}");
        }
        assert!(html.contains("Trois") && !html.contains("Quatre"));

        let ids: Vec<i64> = s.groupes_fermes().unwrap().iter().map(|g| g.0).collect();
        assert_eq!(post(&s, &d, HUB, "action=rouvrir&id=99"), HUB);
        assert_eq!(post(&s, &d, HUB, "action=rouvrir&id=x"), HUB);
        let corps = format!("action=oublier-groupe&id={}", ids[0]);
        assert_eq!(post(&s, &d, HUB, &corps), HUB);
        let corps = format!("action=rouvrir&id={}", ids[1]);
        let sans_jeton = repondre(&s, &d, None, "POST", HUB, corps.as_bytes()).unwrap();
        assert!(sans_jeton.is_none() && s.groupes_fermes().unwrap().len() == 1);
        let corps = format!("jeton={}&{corps}", s.jeton());
        match repondre(&s, &d, None, "POST", HUB, corps.as_bytes()).unwrap() {
            Some(Reponse::Groupe(rendu)) => assert_eq!(rendu, groupe),
            _ => panic!("groupe non rouvert"),
        }
        assert!(!page(&s, HUB).contains("Groupes sauvegardés"));
    }

    #[test]
    fn compte_du_hub() {
        let anonyme = hub(Some(&[]), &[], None, "");
        assert!(anonyme.contains("Principal</span>") && anonyme.contains("Se connecter"));
        assert!(!anonyme.contains("popovertarget=\"compte\""));
        COMPTE_CONNECTE.store(true, SeqCst);
        let connecte = hub(Some(&[]), &[], Some("<b>"), "");
        COMPTE_CONNECTE.store(false, SeqCst);
        assert!(connecte.contains("&lt;b&gt;</span>") && !connecte.contains("<b>"));
        assert!(connecte.contains("popovertarget=\"compte\"") && connecte.contains("/Logout"));
        assert!(!connecte.contains("Se connecter"));
    }

    #[test]
    fn avertissements_sans_script() {
        for html in [danger("a.fr", "", ""), avis_edge("Netflix", "")] {
            assert!(!html.contains("<script") && !html.contains("script-src"));
        }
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
        for site in ["www.a.fr", "https://b.fr/x", "b.fr", "fr"] {
            post(&s, &d, page, &format!("action=ajouter&site={site}"));
        }
        assert_eq!(reglages::lire(&d).autorises, ["a.fr", "b.fr"]);
        lus.autorises = vec!["a.fr".into(), "b.fr".into()];
        reglages::ecrire(&d, &lus).unwrap();
        post(&s, &d, page, "action=retirer&site=a.fr");
        assert_eq!(reglages::lire(&d).autorises, ["b.fr"]);

        // Paquet sans clé ni adresse.
        assert!(super::page_reglages(&d).contains("pas encore en service"));
        let prete = |autre| etat_maj(Maj::Prete("1.2.3".into()), autre);
        assert!(prete(false).contains("<form") && !prete(true).contains("<form"));
        assert!(
            repondre(&s, &d, None, "POST", page, b"action=mettre-a-jour")
                .unwrap()
                .is_none()
        );
        let corps = format!("jeton={}&action=mettre-a-jour", s.jeton());
        let reponse = repondre(&s, &d, None, "POST", page, corps.as_bytes()).unwrap();
        assert!(matches!(reponse, Some(Reponse::MiseAJour)));

        let page = "naviguateur://profils/";
        assert_eq!(post(&s, &d, page, "action=creer&nom=%3Cb%3E"), page);
        let html = super::page_profils(&d);
        assert!(html.contains("&lt;b&gt;") && !html.contains("<b>"));
        let corps = format!("jeton={}&action=ouvrir&id=1", s.jeton());
        match repondre(&s, &d, None, "POST", page, corps.as_bytes()).unwrap() {
            Some(Reponse::Profil(dossier)) => assert_eq!(dossier, d.join("profils").join("1")),
            _ => panic!("profil non ouvert"),
        }
        post(&s, &d, page, "action=supprimer&id=1");
        assert_eq!(profils::lister(&d).len(), 1);

        for inconnue in [
            "naviguateur://favoris/",
            "naviguateur://hub/x",
            "https://hub/",
        ] {
            assert!(
                repondre(&s, &d, None, "GET", inconnue, b"")
                    .unwrap()
                    .is_none()
            );
        }
    }
}
