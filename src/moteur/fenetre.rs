//! Fenêtre, onglets et barre d'adresse, en contrôles natifs CEF Views : clavier, haute résolution
//! et lecteurs d'écran sont pris en charge par Chromium, et aucune page n'a accès à l'interface.
//!
//! Règle : ne jamais appeler une méthode CEF qui peut rappeler ce module pendant que `ETAT` est
//! emprunté. On copie d'abord les poignées (ce sont des références comptées), puis on agit.

use super::filtre::{self, Filtre};
use super::instance::{Espace, EtatTor, instance, ouvrir_espace};
use super::permissions::{self, Reponse};
use super::{Contexte, HUB, HUB_EPHEMERE, HUB_TOR, PagesInternes, SCHEMA, clients::ClientOnglet};
use crate::adresse;
use crate::bascule::{self, Decision};
use crate::reglages::{self, Bascule, Reglages};
use cef::*;
use std::cell::RefCell;
use std::time::{Duration, Instant};

struct Onglet {
    vue: BrowserView,
    bouton: LabelButton,
    contexte: Contexte,
    /// Page qui a ouvert l'onglet : elle compte comme source tant qu'aucun site n'est affiché.
    origine: String,
    /// Adresse voulue par l'utilisateur ici, jusqu'à ce qu'un site s'affiche.
    voulue: Option<String>,
}

/// « Ouvrir ce lien dans Comptes ? », en attente de réponse.
struct Question {
    cible: String,
    source: String,
    /// Site à rouvrir en entier dans Comptes (« Se connecter avec Google »).
    site: Option<String>,
    nouvel_onglet: bool,
    posee: Instant,
}

#[derive(Clone)]
struct Interface {
    fenetre: Window,
    barre_onglets: Panel,
    disposition_onglets: BoxLayout,
    barre_outils: Panel,
    retour: LabelButton,
    avance: LabelButton,
    espace: LabelButton,
    adresse: Textfield,
    /// Demande d'autorisation du site : question et réponses.
    demande: Panel,
    texte_demande: LabelButton,
    reglage: LabelButton,
    question: Panel,
    texte_question: LabelButton,
    toujours: [LabelButton; 2],
    zone: Panel,
    statut: LabelButton,
}

#[derive(Default)]
struct Etat {
    interface: Option<Interface>,
    onglets: Vec<Onglet>,
    actif: usize,
    comptes: Option<RequestContext>,
    /// Contexte gardé en mémoire : celui des onglets éphémères, ou de toute la fenêtre Tor.
    memoire: Option<RequestContext>,
    navigateurs: usize,
    /// Dernière adresse écrite par nous dans la barre : si le texte diffère, l'utilisateur tape.
    affichee: String,
    /// Début de l'avis de plein écran, tant qu'il est visible.
    avis: Option<Instant>,
    question: Option<Question>,
    tor: Option<EtatTor>,
    /// Première adresse de la fenêtre Tor, retenue jusqu'à ce que le proxy écoute.
    attendue: Option<String>,
}

thread_local! {
    /// N'existe que sur le fil d'interface de CEF.
    static ETAT: RefCell<Etat> = RefCell::default();
}

#[derive(Clone, Copy)]
enum Action {
    NouvelOnglet,
    NouvelEphemere,
    FermerOnglet,
    Adresse,
    Recharger,
    Retour,
    Avance,
    Suivant,
    Precedent,
    AutreEspace,
    ReglerBascule,
    OuvrirCompte,
    ResterTor,
    ToujoursCompte,
    ToujoursTor,
}

const TOUTES: [Action; 15] = [
    Action::NouvelOnglet,
    Action::NouvelEphemere,
    Action::FermerOnglet,
    Action::Adresse,
    Action::Recharger,
    Action::Retour,
    Action::Avance,
    Action::Suivant,
    Action::Precedent,
    Action::AutreEspace,
    Action::ReglerBascule,
    Action::OuvrirCompte,
    Action::ResterTor,
    Action::ToujoursCompte,
    Action::ToujoursTor,
];

/// (action, touche Windows, maj, ctrl, alt). L'indice sert d'identifiant de commande.
const RACCOURCIS: [(Action, i32, bool, bool, bool); 11] = [
    (Action::NouvelOnglet, b'T' as i32, false, true, false),
    (Action::NouvelEphemere, b'N' as i32, true, true, false),
    (Action::FermerOnglet, b'W' as i32, false, true, false),
    (Action::Adresse, b'L' as i32, false, true, false),
    (Action::Recharger, b'R' as i32, false, true, false),
    (Action::Recharger, 0x74, false, false, false),
    (Action::Retour, 0x25, false, false, true),
    (Action::Avance, 0x27, false, false, true),
    (Action::Suivant, 0x09, false, true, false),
    (Action::Precedent, 0x09, true, true, false),
    (Action::Adresse, 0x75, false, false, false),
];

const ENTREE: i32 = 0x0D;
pub const ECHAP: i32 = 0x1B;

/// Ouvre la fenêtre principale avec un premier onglet.
pub fn ouvrir(url: Option<String>) {
    regler(request_context_get_global_context());
    window_create_top_level(Some(&mut DelegueFenetre::new()));
    if let Some(erreur) = filtre::pret() {
        statut(&format!("Traqueurs non bloqués : {erreur}"));
    }
    if instance().espace == Espace::Tor {
        ETAT.with_borrow_mut(|e| e.attendue = url.and_then(|u| adresse::depuis_lien("", &u)));
        etat_tor(EtatTor::Connexion(0));
        return nouvel_onglet(Contexte::Tor, None, String::new());
    }
    onglet_externe(url);
}

/// Onglet demandé par l'autre espace ou par un autre programme, avec ou sans adresse.
pub fn onglet_externe(url: Option<String>) {
    // Comme un lien venu d'un autre site, pas comme une adresse tapée. L'adresse est sa propre
    // origine : un service qui redirige aussitôt vers un site quelconque ne l'ouvre pas en direct.
    let lien = url.as_deref().and_then(|u| adresse::depuis_lien("", u));
    let origine = match instance().espace {
        Espace::Comptes => url.unwrap_or_default(),
        Espace::Tor => String::new(),
    };
    nouvel_onglet(Contexte::principal(), lien, origine);
    if let Some(ui) = interface() {
        ui.fenetre.activate();
    }
}

/// Réglages communs à tous les contextes.
fn regler(contexte: Option<RequestContext>) {
    let Some(contexte) = contexte else { return };
    contexte.register_scheme_handler_factory(
        Some(&SCHEMA.into()),
        None,
        Some(&mut PagesInternes::new()),
    );
    // Pas de connexion vers une page que l'utilisateur n'a pas ouverte (2 = jamais).
    preference(&contexte, "net.network_prediction_options", |v| {
        v.set_int(2)
    });
    // Le correcteur télécharge ses dictionnaires chez Google.
    preference(&contexte, "browser.enable_spellchecking", |v| v.set_bool(0));
    if instance().espace == Espace::Tor {
        // WebRTC enverrait de l'UDP hors du proxy, avec la vraie adresse IP.
        preference(&contexte, "webrtc.ip_handling_policy", |v| {
            v.set_string(Some(&"disable_non_proxied_udp".into()))
        });
    }
}

fn preference(contexte: &RequestContext, nom: &str, remplir: impl Fn(&Value) -> i32) {
    // Chaîne allouée : avec une chaîne nulle, CEF refuse l'appel.
    let mut erreur = CefString::from("");
    let Some(mut valeur) = value_create() else {
        return;
    };
    remplir(&valeur);
    if contexte.set_preference(Some(&nom.into()), Some(&mut valeur), Some(&mut erreur)) != 1 {
        eprintln!("Réglage {nom} refusé : {erreur}");
    }
}

pub fn nouvel_onglet(contexte: Contexte, url: Option<String>, origine: String) {
    let mut contexte_cef = match (instance().espace, contexte) {
        (Espace::Comptes, Contexte::Comptes) => contexte_comptes(),
        // Le contexte global écrit toujours sur le disque : Tor ne s'en sert pas.
        (Espace::Comptes, Contexte::Ephemere) | (Espace::Tor, Contexte::Tor) => contexte_memoire(),
        _ => None,
    };
    if contexte_cef.is_none() {
        // Ne jamais ouvrir l'onglet dans un autre contexte que celui demandé.
        return statut("Impossible de créer l'espace demandé.");
    }
    let accueil = url.is_none();
    let url = url.unwrap_or_else(|| {
        let hub = match contexte {
            Contexte::Comptes => HUB,
            Contexte::Ephemere => HUB_EPHEMERE,
            Contexte::Tor => HUB_TOR,
        };
        hub.into()
    });
    let vue = browser_view_create(
        Some(&mut ClientOnglet::new()),
        Some(&url.as_str().into()),
        Some(&BrowserSettings::default()),
        None,
        contexte_cef.as_mut(),
        Some(&mut DelegueVue::new()),
    );
    if let Some(vue) = vue {
        ajouter(vue, contexte, origine);
        if accueil {
            agir(Action::Adresse);
        } else {
            focus_page();
        }
    }
}

/// Même stockage que le contexte global, qui n'accepte pas de filtre lui-même.
fn contexte_comptes() -> Option<RequestContext> {
    if let Some(existant) = ETAT.with_borrow(|e| e.comptes.clone()) {
        return Some(existant);
    }
    let nouveau = request_context_cef_create_context_shared(
        request_context_get_global_context().as_mut(),
        Some(&mut Filtre::new()),
    );
    ETAT.with_borrow_mut(|e| e.comptes = nouveau.clone());
    nouveau
}

fn contexte_memoire() -> Option<RequestContext> {
    if let Some(existant) = ETAT.with_borrow(|e| e.memoire.clone()) {
        return Some(existant);
    }
    // Sans cache_path, tout reste en mémoire.
    let nouveau = request_context_create_context(
        Some(&RequestContextSettings::default()),
        Some(&mut Filtre::new()),
    );
    regler(nouveau.clone());
    ETAT.with_borrow_mut(|e| e.memoire = nouveau.clone());
    nouveau
}

fn interface() -> Option<Interface> {
    ETAT.with_borrow(|e| e.interface.clone())
}

fn ajouter(vue: BrowserView, contexte: Contexte, origine: String) {
    let Some(ui) = interface() else { return };
    let Some(bouton) = bouton("Chargement…", "Chargement…") else {
        return;
    };
    bouton.set_maximum_size(Some(&Size {
        width: 220,
        height: 32,
    }));
    ui.barre_onglets
        .add_child_view(Some(&mut View::from(&bouton)));
    ui.zone.add_child_view(Some(&mut View::from(&vue)));
    let indice = ETAT.with_borrow_mut(|e| {
        e.onglets.push(Onglet {
            vue,
            bouton,
            contexte,
            origine,
            voulue: None,
        });
        e.onglets.len() - 1
    });
    ajuster_onglets(&ui);
    activer(indice);
}

/// Au-delà de quelques onglets, les boutons se partagent la largeur au lieu de déborder.
fn ajuster_onglets(ui: &Interface) {
    let boutons: Vec<_> =
        ETAT.with_borrow(|e| e.onglets.iter().map(|o| o.bouton.clone()).collect());
    let flex = (boutons.len() > 5) as i32;
    for bouton in &boutons {
        ui.disposition_onglets
            .set_flex_for_view(Some(&mut View::from(bouton)), flex);
    }
    ui.fenetre.layout();
}

fn activer(indice: usize) {
    let Some(ui) = interface() else { return };
    fermer_question();
    let vues: Vec<_> = ETAT.with_borrow_mut(|e| {
        e.actif = indice;
        e.onglets
            .iter()
            .map(|o| (o.vue.clone(), o.bouton.clone()))
            .collect()
    });
    // Le plein écran d'un onglet ne doit jamais masquer l'adresse d'un autre.
    if ui.barre_outils.is_visible() == 0 {
        for (vue, _) in &vues {
            if let Some(hote) = vue.browser().and_then(|n| n.host())
                && hote.is_fullscreen() == 1
            {
                hote.exit_fullscreen(1);
            }
        }
        plein_ecran(None, false);
    }
    for (i, (vue, _)) in vues.iter().enumerate() {
        vue.set_visible((i == indice) as i32);
    }
    ui.zone.layout();
    // Une saisie commencée dans l'ancien onglet n'a pas à s'afficher au-dessus du nouveau.
    ETAT.with_borrow_mut(|e| e.affichee.clear());
    ui.adresse.set_text(Some(&"".into()));
    rafraichir();
    permissions::montrer();
}

/// CEF donne le focus à la page plus tard, après les appels en cours : ne pas demander ensuite
/// le focus pour la barre d'adresse, il serait repris.
fn focus_page() {
    if let Some((vue, _)) = vue_active() {
        vue.request_focus();
    }
}

fn vue_active() -> Option<(BrowserView, Contexte)> {
    ETAT.with_borrow(|e| e.onglets.get(e.actif).map(|o| (o.vue.clone(), o.contexte)))
}

pub fn navigateur_actif() -> Option<Browser> {
    vue_active()?.0.browser()
}

pub fn identifiant_actif() -> Option<i32> {
    navigateur_actif().map(|n| n.identifier())
}

pub fn contexte_actif() -> Option<RequestContext> {
    navigateur_actif()?.host()?.request_context()
}

/// Affiche la question d'un site au-dessus de la page, ou la retire.
pub fn montrer_demande(demande: Option<&str>) {
    let Some(ui) = interface() else { return };
    if let Some(demande) = demande {
        let texte = nettoyer(demande, 200).as_str().into();
        ui.texte_demande.set_text(Some(&texte));
        ui.texte_demande.set_accessible_name(Some(&texte));
    }
    ui.demande.set_visible(demande.is_some() as i32);
    ui.fenetre.layout();
}

fn url_affichee(navigateur: Option<&Browser>) -> String {
    navigateur
        .and_then(|n| n.main_frame())
        .map(|cadre| CefString::from(&cadre.url()).to_string())
        .unwrap_or_default()
}

/// Indice de l'onglet qui affiche ce navigateur.
fn indice_de(navigateur: Option<&mut Browser>) -> Option<usize> {
    let id = navigateur?.identifier();
    ETAT.with_borrow(|e| {
        e.onglets
            .iter()
            .position(|o| o.vue.browser().is_some_and(|b| b.identifier() == id))
    })
}

/// Distingue le bouton de l'onglet actif.
fn colorer_onglets() {
    let (actif, boutons) = ETAT.with_borrow(|e| {
        let boutons: Vec<_> = e
            .onglets
            .iter()
            .map(|o| (o.bouton.clone(), o.contexte))
            .collect();
        (e.actif, boutons)
    });
    for (i, (bouton, contexte)) in boutons.iter().enumerate() {
        // La couleur ne dépend pas du titre, qu'un site choisit librement.
        let (fond, encre) = match (i == actif, contexte) {
            (true, Contexte::Comptes) => (0xFF1A5FB4, 0xFFFFFFFF),
            (true, Contexte::Ephemere) => (0xFF613583, 0xFFFFFFFF),
            (true, Contexte::Tor) => (0xFF1B6B3A, 0xFFFFFFFF),
            (false, Contexte::Comptes) => (0xFFDEDDDA, 0xFF241F31),
            (false, Contexte::Ephemere) => (0xFFE0C8EE, 0xFF241F31),
            (false, Contexte::Tor) => (0xFFCDE8D6, 0xFF241F31),
        };
        bouton.set_background_color(fond);
        bouton.set_enabled_text_colors(encre);
    }
}

/// Remet les barres en accord avec l'onglet actif.
fn rafraichir() {
    // Aussi au chargement : Chromium remet les couleurs du thème quand la fenêtre s'affiche.
    colorer_onglets();
    let (Some(ui), Some((vue, contexte))) = (interface(), vue_active()) else {
        return;
    };
    let navigateur = vue.browser();
    let url = url_affichee(navigateur.as_ref());
    let etat = |possible: Option<i32>| (possible == Some(1)) as i32;
    ui.retour
        .set_enabled(etat(navigateur.as_ref().map(|n| n.can_go_back())));
    ui.avance
        .set_enabled(etat(navigateur.as_ref().map(|n| n.can_go_forward())));

    let espace = match contexte {
        Contexte::Comptes => "Comptes".into(),
        Contexte::Ephemere => "Éphémère".into(),
        Contexte::Tor => match ETAT.with_borrow(|e| e.tor.clone()) {
            Some(EtatTor::Pret) => "Routé par Tor".into(),
            Some(EtatTor::Connexion(p)) => format!("Connexion à Tor : {p} %"),
            Some(EtatTor::Arrete) | None => "Tor arrêté".into(),
        },
    };
    let securite = if url.starts_with("http://") {
        " · Non sécurisé"
    } else {
        ""
    };
    ui.espace
        .set_text(Some(&format!("{espace}{securite}").as_str().into()));
    // Ne pas effacer ce que l'utilisateur est en train de taper.
    let texte = CefString::from(&ui.adresse.text()).to_string();
    let saisie = ui.adresse.has_focus() == 1 && texte != ETAT.with_borrow(|e| e.affichee.clone());
    let adresse = adresse_affichee(&url);
    if !saisie && texte != adresse {
        ETAT.with_borrow_mut(|e| e.affichee.clone_from(&adresse));
        ui.adresse.set_text(Some(&adresse.as_str().into()));
        // Le début de l'adresse, donc le nom du site, doit rester visible.
        ui.adresse.select_range(Some(&Range::default()));
    }
    ui.barre_outils.layout();
}

fn adresse_affichee(url: &str) -> String {
    if [HUB, HUB_EPHEMERE, HUB_TOR].contains(&url) {
        String::new()
    } else {
        adresse::sans_identifiants(url)
    }
}

fn agir(action: Action) {
    match action {
        Action::NouvelOnglet => nouvel_onglet(Contexte::principal(), None, String::new()),
        Action::NouvelEphemere => match instance().espace {
            Espace::Comptes => nouvel_onglet(Contexte::Ephemere, None, String::new()),
            Espace::Tor => nouvel_onglet(Contexte::Tor, None, String::new()),
        },
        Action::AutreEspace => ouvrir_espace(autre_espace(), None),
        Action::ReglerBascule => {
            regler_bascule(match reglages::lire(&instance().racine).bascule {
                Bascule::Demander => Bascule::Compte,
                Bascule::Compte => Bascule::Tor,
                Bascule::Tor => Bascule::Demander,
            });
        }
        Action::OuvrirCompte => repondre(true, None),
        Action::ResterTor => repondre(false, None),
        Action::ToujoursCompte => repondre(true, Some(Bascule::Compte)),
        Action::ToujoursTor => repondre(false, Some(Bascule::Tor)),
        Action::FermerOnglet => {
            if let Some(hote) = navigateur_actif().and_then(|n| n.host()) {
                hote.close_browser(0);
            }
        }
        Action::Adresse => {
            if let Some(ui) = interface() {
                ui.adresse.request_focus();
                ui.adresse.select_all(0);
            }
        }
        Action::Recharger => {
            if let Some(navigateur) = navigateur_actif() {
                navigateur.reload();
            }
        }
        Action::Retour => {
            if let Some(navigateur) = navigateur_actif() {
                vouloir("");
                navigateur.go_back();
            }
        }
        Action::Avance => {
            if let Some(navigateur) = navigateur_actif() {
                vouloir("");
                navigateur.go_forward();
            }
        }
        Action::Suivant | Action::Precedent => {
            let (actif, total) = ETAT.with_borrow(|e| (e.actif, e.onglets.len()));
            let pas = if matches!(action, Action::Suivant) {
                1
            } else {
                total.saturating_sub(1)
            };
            if total > 1 {
                activer((actif + pas) % total);
                focus_page();
            }
        }
    }
}

fn valider_adresse() {
    let Some(ui) = interface() else { return };
    let saisie = CefString::from(&ui.adresse.text()).to_string();
    let Some(url) = adresse::interpreter(&saisie) else {
        return;
    };
    statut("");
    if instance().espace == Espace::Tor
        && bascule::est_service(&url)
        && reglages::lire(&instance().racine).bascule != Bascule::Tor
    {
        ouvrir_espace(Espace::Comptes, Some(&url));
        return rafraichir();
    }
    vouloir(&url);
    if let Some((vue, _)) = vue_active() {
        if let Some(cadre) = vue.browser().and_then(|n| n.main_frame()) {
            cadre.load_url(Some(&url.as_str().into()));
        }
        vue.request_focus();
    }
}

/// Texte venu d'un site ou d'un nom de fichier : sans caractères de contrôle ni d'inversion du
/// sens d'écriture, qui permettraient de falsifier l'interface.
fn nettoyer(texte: &str, max: usize) -> String {
    let mut propre = texte.chars().filter(|c| {
        !c.is_control() && !matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    });
    let mut court: String = propre.by_ref().take(max).collect();
    if propre.next().is_some() {
        court.push('…');
    }
    court
}

// --- Événements venus des pages ---

pub fn adresse_changee(navigateur: Option<&mut Browser>, url: String) {
    let mut navigateur = navigateur.cloned();
    // La page vide de `depuis_lien` n'est qu'une étape.
    if let Some(indice) = indice_de(navigateur.as_mut())
        && adresse::externe(&url).is_some()
    {
        ETAT.with_borrow_mut(|e| e.onglets[indice].voulue = None);
        if ETAT.with_borrow(|e| e.actif) == indice {
            fermer_question();
        }
    }
    chargement_change(navigateur.as_mut());
    statut("");
}

pub fn chargement_change(navigateur: Option<&mut Browser>) {
    let actif = ETAT.with_borrow(|e| e.actif);
    if indice_de(navigateur) == Some(actif) {
        rafraichir();
    }
}

pub fn titre_change(navigateur: Option<&mut Browser>, titre: String) {
    let Some(indice) = indice_de(navigateur) else {
        return;
    };
    let trouve = ETAT.with_borrow(|e| {
        e.onglets
            .get(indice)
            .map(|o| (o.bouton.clone(), o.contexte))
    });
    let Some((bouton, contexte)) = trouve else {
        return;
    };
    let prefixe = if contexte == Contexte::Ephemere {
        "[Éph.] "
    } else {
        ""
    };
    bouton.set_text(Some(
        &format!("{prefixe}{}", nettoyer(&titre, 24)).as_str().into(),
    ));
    let complet: CefString = format!("Onglet {prefixe}{}", nettoyer(&titre, 200))
        .as_str()
        .into();
    bouton.set_tooltip_text(Some(&complet));
    bouton.set_accessible_name(Some(&complet));
    if let Some(ui) = interface() {
        ui.barre_onglets.layout();
    }
}

pub fn plein_ecran(navigateur: Option<&mut Browser>, actif: bool) {
    let Some(ui) = interface() else { return };
    // Un onglet en arrière-plan ne peut pas masquer l'interface.
    if actif && indice_de(navigateur) != Some(ETAT.with_borrow(|e| e.actif)) {
        return;
    }
    ui.barre_onglets.set_visible(!actif as i32);
    ui.barre_outils.set_visible(!actif as i32);
    ui.fenetre.set_fullscreen(actif as i32);
    // Visible assez longtemps pour qu'une page ne puisse pas imiter le bureau en silence.
    ETAT.with_borrow_mut(|e| e.avis = None);
    statut(if actif {
        "Plein écran : Échap pour quitter"
    } else {
        ""
    });
    if actif {
        ETAT.with_borrow_mut(|e| e.avis = Some(Instant::now()));
        let mut tache = FinAvisPleinEcran::new();
        post_delayed_task(
            ThreadId::UI,
            Some(&mut tache),
            DUREE_AVIS.as_millis() as i64,
        );
    }
}

const DUREE_AVIS: Duration = Duration::from_secs(5);

wrap_task! {
    struct FinAvisPleinEcran;

    impl Task {
        fn execute(&self) {
            // La tâche d'un plein écran précédent n'abrège pas l'avis du suivant.
            let fini = ETAT.with_borrow_mut(|e| {
                let fini = e.avis.is_some_and(|debut| debut.elapsed() >= DUREE_AVIS);
                if fini {
                    e.avis = None;
                }
                fini
            });
            if fini {
                statut("");
            }
        }
    }
}

pub fn statut(message: &str) {
    let Some(ui) = interface() else { return };
    // Une page ne doit pas pouvoir effacer l'avis de plein écran.
    if ETAT.with_borrow(|e| e.avis.is_some()) {
        return;
    }
    ui.statut
        .set_text(Some(&nettoyer(message, 160).as_str().into()));
    ui.statut.set_visible(!message.is_empty() as i32);
    ui.fenetre.layout();
}

/// Décide où va une navigation avant son départ. Rend vrai si elle ne doit pas se faire ici.
/// `clic` : geste de l'utilisateur, sans redirection.
pub fn aiguiller(
    navigateur: Option<&mut Browser>,
    cible: &str,
    clic: bool,
    nouvel_onglet: bool,
) -> bool {
    let affichee = url_affichee(navigateur.as_deref());
    let indice = indice_de(navigateur);
    let (contexte, origine, voulue) = ETAT.with_borrow(|e| match indice {
        Some(i) => {
            let o = &e.onglets[i];
            (o.contexte, o.origine.clone(), o.voulue.clone())
        }
        None => (Contexte::principal(), String::new(), None),
    });
    let site_affiche = adresse::externe(&affichee).is_some();
    let source = if site_affiche { affichee } else { origine };
    let reglages = reglages::lire(&instance().racine);
    match contexte {
        Contexte::Ephemere => false,
        Contexte::Comptes => {
            let sort = voulue.is_none()
                && bascule::quitte_comptes(&source, site_affiche, cible, &reglages);
            if sort {
                ouvrir_espace(Espace::Tor, Some(cible));
            }
            sort
        }
        Contexte::Tor => {
            match bascule::depuis_tor(&source, cible, clic, voulue.as_deref(), &reglages) {
                Decision::Continuer => return false,
                Decision::Refuser => statut("Adresse refusée : elle ne passerait pas par Tor."),
                Decision::Compte => ouvrir_espace(Espace::Comptes, Some(cible)),
                Decision::Demander { toujours, site } => {
                    // Une page en arrière-plan n'interrompt pas celle qu'on regarde.
                    if indice == Some(ETAT.with_borrow(|e| e.actif)) {
                        poser(
                            Question {
                                cible: cible.into(),
                                source,
                                site,
                                nouvel_onglet,
                                posee: Instant::now(),
                            },
                            toujours,
                        );
                    }
                }
            }
            true
        }
    }
}

fn poser(question: Question, toujours: bool) {
    let Some(ui) = interface() else { return };
    let hote = |url: &str| {
        url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(String::from))
            .unwrap_or_default()
    };
    let texte = match &question.site {
        Some(site) => format!("Connexion Google : rouvrir {site} dans Comptes, sans Tor ?"),
        None => format!("Ouvrir {} dans Comptes, sans Tor ?", hote(&question.cible)),
    };
    // Le nom vient d'un site : la page ne doit pas pouvoir pousser les boutons hors de la fenêtre.
    let texte: CefString = nettoyer(&texte, 100).as_str().into();
    ui.texte_question.set_text(Some(&texte));
    ui.texte_question.set_accessible_name(Some(&texte));
    for bouton in &ui.toujours {
        bouton.set_visible(toujours as i32);
    }
    ui.question.set_visible(1);
    ui.fenetre.layout();
    ETAT.with_borrow_mut(|e| e.question = Some(question));
}

fn fermer_question() {
    if ETAT.with_borrow_mut(|e| e.question.take()).is_some()
        && let Some(ui) = interface()
    {
        ui.question.set_visible(0);
        ui.fenetre.layout();
    }
}

/// Un clic destiné à la page ne doit pas répondre à une question qui vient d'apparaître dessous.
const DELAI_REPONSE: Duration = Duration::from_millis(500);

fn repondre(compte: bool, toujours: Option<Bascule>) {
    let trop_tot = |q: &Question| q.posee.elapsed() < DELAI_REPONSE;
    if ETAT.with_borrow(|e| e.question.as_ref().is_none_or(trop_tot)) {
        return;
    }
    let question = ETAT.with_borrow_mut(|e| e.question.take());
    if let Some(ui) = interface() {
        ui.question.set_visible(0);
        ui.fenetre.layout();
    }
    let Some(question) = question else { return };
    if let Some(bascule) = toujours {
        regler_bascule(bascule);
    }
    if !compte {
        return rester_sous_tor(&question);
    }
    let Some(site) = question.site else {
        return ouvrir_espace(Espace::Comptes, Some(&question.cible));
    };
    let mut reglages = reglages::lire(&instance().racine);
    if !reglages.autorises.contains(&site) {
        reglages.autorises.push(site);
        if !enregistrer(&reglages) {
            return;
        }
    }
    ouvrir_espace(Espace::Comptes, Some(&question.source));
}

fn rester_sous_tor(question: &Question) {
    let Some(url) = adresse::depuis_lien(&question.source, &question.cible) else {
        return;
    };
    if question.nouvel_onglet {
        nouvel_onglet(Contexte::Tor, None, String::new());
    }
    vouloir(&question.cible);
    if let Some(cadre) = navigateur_actif().and_then(|n| n.main_frame()) {
        cadre.load_url(Some(&url.as_str().into()));
    }
    focus_page();
}

/// Retient que l'utilisateur veut cette adresse dans l'onglet actif, quel que soit le site affiché.
fn vouloir(url: &str) {
    ETAT.with_borrow_mut(|e| {
        let actif = e.actif;
        if let Some(onglet) = e.onglets.get_mut(actif) {
            onglet.voulue = Some(url.into());
        }
    });
}

fn autre_espace() -> Espace {
    match instance().espace {
        Espace::Comptes => Espace::Tor,
        Espace::Tor => Espace::Comptes,
    }
}

fn enregistrer(reglages: &Reglages) -> bool {
    let resultat = reglages::ecrire(&instance().racine, reglages);
    if let Err(erreur) = &resultat {
        statut(&format!("Réglage non enregistré : {erreur}"));
    }
    resultat.is_ok()
}

fn regler_bascule(bascule: Bascule) {
    let mut reglages = reglages::lire(&instance().racine);
    reglages.bascule = bascule;
    enregistrer(&reglages);
    if let Some(ui) = interface() {
        nommer_reglage(&ui.reglage);
        ui.barre_outils.layout();
    }
}

fn nommer_reglage(bouton: &LabelButton) {
    let (texte, detail) = match reglages::lire(&instance().racine).bascule {
        Bascule::Demander => (
            "demander",
            "Chaque lien vers un service Google demande où l'ouvrir.",
        ),
        Bascule::Compte => (
            "ouvrir dans Comptes",
            "Un clic vers un service Google sort de Tor sans demander. Le site d'où vient le lien peut vous reconnaître grâce à une adresse fabriquée pour vous.",
        ),
        Bascule::Tor => (
            "rester sous Tor",
            "Les services Google s'ouvrent sous Tor, sans votre compte.",
        ),
    };
    let texte = format!("Liens vers vos comptes : {texte}");
    bouton.set_text(Some(&texte.as_str().into()));
    bouton.set_accessible_name(Some(&texte.as_str().into()));
    bouton.set_tooltip_text(Some(&detail.into()));
}

pub fn etat_tor(etat: EtatTor) {
    let ecoute = etat != EtatTor::Arrete;
    if !ecoute {
        statut(
            "Tor s'est arrêté : plus aucune page ne se charge. Fermez cette fenêtre et rouvrez-la.",
        );
    }
    let premier = ETAT.with_borrow_mut(|e| {
        e.tor = Some(etat);
        // Tant qu'il n'y a pas d'onglet, c'est l'appel de `ouvrir` : le proxy n'écoute pas encore.
        if ecoute && !e.onglets.is_empty() {
            e.attendue.take()
        } else {
            None
        }
    });
    if let Some(url) = premier {
        if let Some(cadre) = navigateur_actif().and_then(|n| n.main_frame()) {
            cadre.load_url(Some(&url.as_str().into()));
        }
        focus_page();
    }
    rafraichir();
}

pub fn onglet_depuis(navigateur: Option<&mut Browser>, url: String) {
    let origine = url_affichee(navigateur.as_deref());
    let contexte = indice_de(navigateur)
        .and_then(|i| ETAT.with_borrow(|e| e.onglets.get(i).map(|o| o.contexte)));
    if let Some(contexte) = contexte {
        nouvel_onglet(contexte, Some(url), origine);
    }
}

pub fn navigateur_cree() {
    ETAT.with_borrow_mut(|e| e.navigateurs += 1);
}

pub fn navigateur_detruit() {
    let reste = ETAT.with_borrow_mut(|e| {
        e.navigateurs -= 1;
        e.navigateurs
    });
    if reste == 0 && interface().is_none() {
        quit_message_loop();
    }
}

/// Appelé quand une page accepte de se fermer. Rend 1 si l'onglet est à nous.
pub fn retirer_bientot(navigateur: Option<&mut Browser>) -> i32 {
    let Some(navigateur) = navigateur else {
        return 0;
    };
    let id = navigateur.identifier();
    if indice_de(Some(navigateur)).is_none() {
        return 0;
    }
    // Pas tout de suite : on est dans un appel de ce navigateur.
    post_task(ThreadId::UI, Some(&mut Retirer::new(id)));
    1
}

wrap_task! {
    struct Retirer {
        id: i32,
    }

    impl Task {
        fn execute(&self) {
            let mut navigateur = browser_host_get_browser_by_identifier(self.id);
            if let Some(indice) = indice_de(navigateur.as_mut()) {
                drop(navigateur);
                retirer(indice);
            }
        }
    }
}

fn retirer(indice: usize) {
    let Some(ui) = interface() else { return };
    let (onglet, actif, vide, contexte) = ETAT.with_borrow_mut(|e| {
        let onglet = e.onglets.remove(indice);
        let dernier = e.onglets.len().saturating_sub(1);
        let actif = if indice < e.actif {
            e.actif - 1
        } else {
            e.actif.min(dernier)
        };
        e.actif = actif;
        let garder = e.onglets.iter().any(|o| o.contexte != Contexte::Comptes);
        let contexte = if garder { None } else { e.memoire.take() };
        (onglet, actif, e.onglets.is_empty(), contexte)
    });
    ui.barre_onglets
        .remove_child_view(Some(&mut View::from(&onglet.bouton)));
    ui.zone
        .remove_child_view(Some(&mut View::from(&onglet.vue)));
    // Libérer la dernière référence à la vue détruit la page, puis ses données en mémoire.
    drop(onglet);
    drop(contexte);
    if vide {
        ui.fenetre.close();
    } else {
        ajuster_onglets(&ui);
        activer(actif);
        focus_page();
    }
}

// --- Construction ---

fn bouton(texte: &str, nom: &str) -> Option<LabelButton> {
    let bouton = label_button_create(Some(&mut DelegueBouton::new()), Some(&texte.into()))?;
    bouton.set_accessible_name(Some(&nom.into()));
    bouton.set_tooltip_text(Some(&nom.into()));
    bouton.set_focusable(1);
    Some(bouton)
}

fn bouton_action(texte: &str, nom: &str, action: Action) -> Option<LabelButton> {
    let bouton = bouton(texte, nom)?;
    // 0 est l'identifiant par défaut, d'où le décalage.
    bouton.set_id(action as i32 + 1);
    Some(bouton)
}

fn rangee(panneau: &Panel) -> Option<BoxLayout> {
    panneau.set_to_box_layout(Some(&BoxLayoutSettings {
        horizontal: 1,
        inside_border_insets: Insets {
            top: 4,
            left: 6,
            bottom: 4,
            right: 6,
        },
        between_child_spacing: 4,
        cross_axis_alignment: AxisAlignment::CENTER,
        ..Default::default()
    }))
}

fn construire(fenetre: &Window) -> Option<Interface> {
    let haut = panel_create(None)?;
    rangee(&haut)?;
    let barre_onglets = panel_create(None)?;
    let disposition_onglets = rangee(&barre_onglets)?;
    let tor = instance().espace == Espace::Tor;
    let ephemere = bouton_action(
        "+ Éphémère",
        "Nouvel onglet éphémère (Ctrl+Maj+N)",
        Action::NouvelEphemere,
    )?;
    // Il est en connexion directe.
    ephemere.set_visible(!tor as i32);
    for bouton in [
        bouton_action(
            "+ Onglet",
            if tor {
                "Nouvel onglet Tor (Ctrl+T)"
            } else {
                "Nouvel onglet Comptes (Ctrl+T)"
            },
            Action::NouvelOnglet,
        )?,
        ephemere,
        bouton_action(
            if tor {
                "Fenêtre Comptes"
            } else {
                "Fenêtre Tor"
            },
            if tor {
                "Ouvrir la fenêtre Comptes, en connexion directe"
            } else {
                "Ouvrir la fenêtre Tor"
            },
            Action::AutreEspace,
        )?,
        bouton_action(
            "Fermer",
            "Fermer l'onglet actif (Ctrl+W)",
            Action::FermerOnglet,
        )?,
    ] {
        barre_onglets.add_child_view(Some(&mut View::from(&bouton)));
    }

    let barre_outils = panel_create(None)?;
    let disposition_outils = rangee(&barre_outils)?;
    let retour = bouton_action("Retour", "Page précédente (Alt+Gauche)", Action::Retour)?;
    let avance = bouton_action("Suivant", "Page suivante (Alt+Droite)", Action::Avance)?;
    let recharger = bouton_action("Recharger", "Recharger la page (F5)", Action::Recharger)?;
    let espace = label_button_create(Some(&mut BoutonSite::new()), None)?;
    let adresse = textfield_create(Some(&mut DelegueAdresse::new()))?;
    adresse.set_accessible_name(Some(&"Adresse ou recherche".into()));
    adresse.set_placeholder_text(Some(&"Adresse ou recherche DuckDuckGo".into()));
    for bouton in [&retour, &avance, &recharger, &espace] {
        barre_outils.add_child_view(Some(&mut View::from(bouton)));
    }
    let mut vue_adresse = View::from(&adresse);
    barre_outils.add_child_view(Some(&mut vue_adresse));
    disposition_outils.set_flex_for_view(Some(&mut vue_adresse), 1);
    let reglage = bouton_action("", "", Action::ReglerBascule)?;
    nommer_reglage(&reglage);
    reglage.set_visible(tor as i32);
    barre_outils.add_child_view(Some(&mut View::from(&reglage)));

    let question = panel_create(None)?;
    rangee(&question)?;
    let texte_question = label_button_create(Some(&mut DelegueBouton::new()), None)?;
    question.add_child_view(Some(&mut View::from(&texte_question)));
    let toujours = [
        bouton_action(
            "Toujours Comptes",
            "Ne plus demander : ouvrir ces liens dans Comptes",
            Action::ToujoursCompte,
        )?,
        bouton_action(
            "Toujours Tor",
            "Ne plus demander : garder ces liens sous Tor",
            Action::ToujoursTor,
        )?,
    ];
    let [toujours_compte, toujours_tor] = &toujours;
    for bouton in [
        &bouton_action(
            "Rester sous Tor",
            "Continuer sous Tor, sans compte",
            Action::ResterTor,
        )?,
        &bouton_action(
            "Ouvrir dans Comptes",
            "Ouvrir dans la fenêtre Comptes, en connexion directe",
            Action::OuvrirCompte,
        )?,
        toujours_tor,
        toujours_compte,
    ] {
        question.add_child_view(Some(&mut View::from(bouton)));
    }
    question.set_visible(0);

    let demande = panel_create(None)?;
    rangee(&demande)?;
    let texte_demande = label_button_create(Some(&mut DelegueBouton::new()), None)?;
    demande.add_child_view(Some(&mut View::from(&texte_demande)));
    for (texte, reponse) in [
        ("Autoriser", Reponse::Autoriser),
        ("Bloquer", Reponse::Bloquer),
        ("Pas maintenant", Reponse::PlusTard),
    ] {
        let bouton =
            label_button_create(Some(&mut BoutonReponse::new(reponse)), Some(&texte.into()))?;
        bouton.set_focusable(1);
        demande.add_child_view(Some(&mut View::from(&bouton)));
    }
    demande.set_visible(0);

    let zone = panel_create(None)?;
    zone.set_to_fill_layout()?;
    let statut = label_button_create(Some(&mut DelegueBouton::new()), None)?;
    statut.set_visible(0);

    let colonne = fenetre.set_to_box_layout(Some(&BoxLayoutSettings {
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }))?;
    let mut vue_zone = View::from(&zone);
    fenetre.add_child_view(Some(&mut View::from(&barre_onglets)));
    fenetre.add_child_view(Some(&mut View::from(&barre_outils)));
    fenetre.add_child_view(Some(&mut View::from(&demande)));
    fenetre.add_child_view(Some(&mut View::from(&question)));
    fenetre.add_child_view(Some(&mut vue_zone));
    fenetre.add_child_view(Some(&mut View::from(&statut)));
    colonne.set_flex_for_view(Some(&mut vue_zone), 1);

    for (id, (_, touche, maj, ctrl, alt)) in RACCOURCIS.into_iter().enumerate() {
        fenetre.set_accelerator(id as i32, touche, maj as i32, ctrl as i32, alt as i32, 1);
    }
    Some(Interface {
        fenetre: fenetre.clone(),
        barre_onglets,
        disposition_onglets,
        barre_outils,
        retour,
        avance,
        espace,
        adresse,
        demande,
        texte_demande,
        reglage,
        question,
        texte_question,
        toujours,
        zone,
        statut,
    })
}

wrap_window_delegate! {
    struct DelegueFenetre {}

    impl ViewDelegate {
        fn preferred_size(&self, _vue: Option<&mut View>) -> Size {
            Size { width: 1200, height: 800 }
        }

        fn minimum_size(&self, _vue: Option<&mut View>) -> Size {
            Size { width: 480, height: 320 }
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, fenetre: Option<&mut Window>) {
            let Some(fenetre) = fenetre else { return };
            let Some(ui) = construire(fenetre) else {
                eprintln!("Impossible de construire l'interface.");
                std::process::exit(1);
            };
            let titre = match instance().espace {
                Espace::Comptes => "Naviguateur",
                Espace::Tor => "Naviguateur : Tor",
            };
            fenetre.set_title(Some(&titre.into()));
            ETAT.with_borrow_mut(|e| e.interface = Some(ui));
            fenetre.center_window(Some(&Size { width: 1200, height: 800 }));
            fenetre.show();
        }

        fn on_window_destroyed(&self, _fenetre: Option<&mut Window>) {
            // Toutes les références CEF doivent être rendues avant shutdown().
            let ancien = ETAT.with_borrow_mut(|e| {
                let navigateurs = e.navigateurs;
                std::mem::replace(e, Etat { navigateurs, ..Default::default() })
            });
            let vide = ancien.navigateurs == 0;
            drop(ancien);
            if vide {
                quit_message_loop();
            }
        }

        // Le crate `cef` répond non par défaut à ces trois questions.
        fn can_resize(&self, _fenetre: Option<&mut Window>) -> i32 {
            1
        }

        fn can_maximize(&self, _fenetre: Option<&mut Window>) -> i32 {
            1
        }

        fn can_minimize(&self, _fenetre: Option<&mut Window>) -> i32 {
            1
        }

        fn can_close(&self, _fenetre: Option<&mut Window>) -> i32 {
            // Chaque page peut demander confirmation. La fenêtre se ferme avec le dernier onglet.
            let hotes: Vec<_> = ETAT.with_borrow(|e| {
                e.onglets.iter().filter_map(|o| o.vue.browser()?.host()).collect()
            });
            for hote in &hotes {
                hote.close_browser(0);
            }
            hotes.is_empty() as i32
        }

        fn on_accelerator(&self, _fenetre: Option<&mut Window>, id: i32) -> i32 {
            let Some((action, ..)) = RACCOURCIS.get(id as usize) else { return 0 };
            agir(*action);
            1
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
    }
}

wrap_browser_view_delegate! {
    struct DelegueVue {}

    impl ViewDelegate {}

    impl BrowserViewDelegate {
        // Sans ceci, la pop-up d'une pop-up s'ouvrirait dans une fenêtre nue, sans adresse.
        fn delegate_for_popup_browser_view(
            &self,
            _vue: Option<&mut BrowserView>,
            _reglages: Option<&BrowserSettings>,
            _client: Option<&mut Client>,
            _devtools: i32,
        ) -> Option<BrowserViewDelegate> {
            Some(DelegueVue::new())
        }

        fn on_popup_browser_view_created(
            &self,
            parent: Option<&mut BrowserView>,
            popup: Option<&mut BrowserView>,
            _devtools: i32,
        ) -> i32 {
            // Une pop-up devient un onglet, dans le contexte de la page qui l'a ouverte : son
            // adresse reste toujours visible. Rendre 0 ouvrirait une fenêtre nue : sans parent connu,
            // on abandonne la vue, ce qui ferme la pop-up.
            let (Some(parent), Some(popup)) = (parent, popup) else { return 1 };
            let mut navigateur = parent.browser();
            let origine = url_affichee(navigateur.as_ref());
            let contexte = indice_de(navigateur.as_mut())
                .and_then(|i| ETAT.with_borrow(|e| e.onglets.get(i).map(|o| o.contexte)));
            let Some(contexte) = contexte else { return 1 };
            ajouter(popup.clone(), contexte, origine);
            focus_page();
            1
        }

        fn browser_runtime_style(&self) -> RuntimeStyle {
            // Une fenêtre CEF n'accepte qu'une seule vue de style Chrome, donc un seul onglet.
            RuntimeStyle::ALLOY
        }
    }
}

wrap_button_delegate! {
    struct DelegueBouton {}

    impl ViewDelegate {}

    impl ButtonDelegate {
        fn on_button_pressed(&self, bouton: Option<&mut Button>) {
            let Some(bouton) = bouton else { return };
            let id = bouton.id();
            if let Some(action) = TOUTES.iter().find(|a| **a as i32 + 1 == id) {
                return agir(*action);
            }
            let mut vue = View::from(&*bouton);
            let indice = ETAT.with_borrow(|e| {
                e.onglets.iter().position(|o| o.bouton.is_same(Some(&mut vue)) == 1)
            });
            if let Some(indice) = indice {
                activer(indice);
                focus_page();
            }
        }
    }
}

wrap_button_delegate! {
    struct BoutonReponse {
        reponse: Reponse,
    }

    impl ViewDelegate {}

    impl ButtonDelegate {
        fn on_button_pressed(&self, _bouton: Option<&mut Button>) {
            permissions::repondre(self.reponse);
        }
    }
}

wrap_button_delegate! {
    struct BoutonSite {}

    impl ViewDelegate {}

    impl ButtonDelegate {
        fn on_button_pressed(&self, bouton: Option<&mut Button>) {
            let (Some(ui), Some(bouton)) = (interface(), bouton) else { return };
            let cadre = bouton.bounds_in_screen();
            let coin = Point { x: cadre.x, y: cadre.y + cadre.height };
            if let Some(mut menu) = permissions::menu_du_site() {
                ui.fenetre.show_menu(Some(&mut menu), Some(&coin), MenuAnchorPosition::TOPLEFT);
            }
        }
    }
}

wrap_textfield_delegate! {
    struct DelegueAdresse {}

    impl ViewDelegate {
        fn on_blur(&self, _vue: Option<&mut View>) {
            // Une saisie abandonnée ne doit pas passer pour l'adresse de la page.
            rafraichir();
        }
    }

    impl TextfieldDelegate {
        fn on_key_event(&self, _champ: Option<&mut Textfield>, touche: Option<&KeyEvent>) -> i32 {
            let Some(touche) = touche else { return 0 };
            if touche.type_ != KeyEventType::RAWKEYDOWN {
                return 0;
            }
            match touche.windows_key_code {
                ENTREE => valider_adresse(),
                ECHAP => {
                    if let Some((vue, _)) = vue_active() {
                        vue.request_focus();
                        rafraichir();
                    }
                }
                _ => return 0,
            }
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::nettoyer;

    #[test]
    fn texte_des_sites_nettoye() {
        assert_eq!(nettoyer("facture\u{202E}fdp.exe\n", 50), "facturefdp.exe");
        assert_eq!(nettoyer("abcdef", 3), "abc…");
        assert_eq!(nettoyer("abc", 3), "abc");
    }
}
