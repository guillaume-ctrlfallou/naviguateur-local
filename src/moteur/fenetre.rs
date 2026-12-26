//! Fenêtre, onglets et barre d'adresse, en contrôles natifs CEF Views : clavier, haute résolution
//! et lecteurs d'écran sont pris en charge par Chromium, et aucune page n'a accès à l'interface.
//!
//! Règle : ne jamais appeler une méthode CEF qui peut rappeler ce module pendant que `ETAT` est
//! emprunté. On copie d'abord les poignées (ce sont des références comptées), puis on agit.

use super::dessin::{self, Icone, THEME, Teinte};
use super::edge::{self, Edge};
use super::filtre::{self, Filtre};
use super::greffe::{self, Cadre, Nouvelle, Ordre};
use super::habillage::{self, Habillage, police};
use super::instance::{Espace, EtatTor, instance, ouvrir_espace};
use super::permissions::{self, Reponse};
use super::{
    Contexte, HUB, HUB_EPHEMERE, HUB_TOR, SCHEMA, assistant,
    clients::{ClientOnglet, telecharger_icone},
    coffre, donnees,
    donnees::PagesInternes,
    extensions, telechargements, veille,
};
use crate::adresse::{self, nettoyer};
use crate::bascule::{self, Decision};
use crate::extensions::Extension;
use crate::reglages::{self, Bascule, Reglages};
use crate::video;
use cef::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

mod compte;
mod glisser;
mod groupes;

struct Onglet {
    /// Désigne l'onglet dans les échanges avec l'instance Tor.
    numero: i32,
    /// `None` : en veille, la page est détruite. Ou bien elle est dans l'instance Tor.
    vue: Option<BrowserView>,
    /// L'onglet dans la barre : ses deux bouts ronds, son titre et sa croix.
    cadre: Panel,
    /// Trait de la couleur du groupe, au-dessus de l'onglet.
    trait_groupe: Panel,
    fond: Panel,
    bouts: [LabelButton; 2],
    bouton: LabelButton,
    fermer: LabelButton,
    titre: String,
    contexte: Contexte,
    groupe: Option<i32>,
    /// Page qui a ouvert l'onglet : elle compte comme source tant qu'aucun site n'est affiché.
    origine: String,
    /// Adresse voulue par l'utilisateur ici, jusqu'à ce qu'un site s'affiche.
    voulue: Option<String>,
    /// Site affiché : l'icône d'un autre ne doit pas lui rester.
    hote: Option<String>,
    /// Adresse de son icône, pour le tableau de bord.
    icone: String,
    /// Dernier moment où l'onglet était affiché.
    vu: Instant,
    /// Ouvert par une autre page ou en ayant ouvert une : la veille couperait leur lien.
    lie: bool,
    /// Ouvert en connexion directe exprès : une adresse tapée ici ne part pas sous Tor.
    direct: bool,
    /// Se sert de la caméra ou du micro.
    capture: bool,
    /// Adresse affichée par un onglet de l'instance Tor.
    adresse_tor: String,
    /// Adresse à recharger au réveil, et position dans cette page.
    veille: String,
    position: u32,
    /// Pages d'avant et d'après la veille, que « Retour » et « Suivant » doivent encore atteindre.
    /// La plus proche est la dernière.
    avant: Vec<String>,
    apres: Vec<String>,
    /// Service vidéo affiché par le moteur d'Edge au-dessus de `vue`, qui garde les pages d'avant.
    edge: Option<Edge>,
    /// Page d'avant, dans l'autre espace : un onglet caché, que « Retour » remet à la place de
    /// celui-ci et qui se ferme avec lui.
    dessous: Option<Cle>,
    /// Sous un autre onglet, donc absent de la barre.
    cache: bool,
}

/// Désigne un onglet de la fenêtre commune : ceux de l'instance Tor ont leur propre numérotation.
type Cle = (bool, i32);

impl Onglet {
    fn cle(&self) -> Cle {
        (self.distant(), self.numero)
    }

    fn navigateur(&self) -> Option<Browser> {
        self.vue.as_ref()?.browser()
    }

    /// Onglet de l'instance Tor : ici, il n'y a que son bouton. Un onglet Tor gardé, pas encore
    /// rouvert, a une adresse en veille et n'est pas dans l'instance Tor.
    fn distant(&self) -> bool {
        self.contexte == Contexte::Tor
            && instance().espace == Espace::Comptes
            && self.veille.is_empty()
    }
}

/// « Ouvrir ce lien dans Comptes ? », en attente de réponse.
struct Question {
    cible: String,
    source: String,
    /// Site à rouvrir en entier dans Comptes (« Se connecter avec Google »).
    site: Option<String>,
    nouvel_onglet: bool,
    posee: Instant,
    /// « Toujours faire ce choix » est coché.
    toujours: bool,
}

#[derive(Clone)]
struct Interface {
    fenetre: Window,
    habillage: Rc<Habillage>,
    barre_onglets: Panel,
    /// Onglets et boutons « + ».
    onglets: Panel,
    /// Place vide entre les onglets et les boutons de la fenêtre, pour la déplacer.
    vide: Panel,
    maximiser: LabelButton,
    /// Tout ce qui est sous les onglets.
    corps: Panel,
    barre_outils: Panel,
    retour: LabelButton,
    avance: LabelButton,
    espace: LabelButton,
    adresse: Textfield,
    favori: LabelButton,
    /// Absent de la barre tant qu'aucune extension n'est installée.
    extensions: LabelButton,
    regler: LabelButton,
    menu: LabelButton,
    recherche: Panel,
    texte_recherche: Textfield,
    resultat: LabelButton,
    /// Demande d'autorisation du site : question et réponses.
    demande: Panel,
    texte_demande: LabelButton,
    reglage: LabelButton,
    question: Panel,
    texte_question: LabelButton,
    /// Avec le compte, sous Tor.
    cartes: [Carte; 2],
    toujours: LabelButton,
    /// Session de Claude : ce qu'il fait ou demande, et le bouton d'arrêt.
    assistant: Panel,
    texte_assistant: LabelButton,
    detail_assistant: Textfield,
    accords_assistant: Panel,
    edition: groupes::Edition,
    zone: Panel,
    pied: Panel,
    statut: LabelButton,
    annuler: Panel,
}

/// Une réponse à la question, avec ce qu'elle change.
#[derive(Clone)]
struct Carte {
    marque: LabelButton,
    textes: [LabelButton; 2],
    /// Espace au-dessus de la réponse.
    air: Panel,
}

#[derive(Default)]
struct Etat {
    interface: Option<Interface>,
    onglets: Vec<Onglet>,
    actif: usize,
    groupes: groupes::Groupes,
    /// Onglet ou groupe que la souris est en train de déplacer.
    glisse: Option<glisser::Glisse>,
    /// Un menu de la barre est ouvert.
    menu: bool,
    comptes: Option<RequestContext>,
    /// Contexte gardé en mémoire : celui des onglets éphémères, ou de toute la fenêtre Tor.
    memoire: Option<RequestContext>,
    /// À part : Claude ne doit pas trouver une connexion faite dans un onglet éphémère.
    assistant: Option<RequestContext>,
    navigateurs: usize,
    /// Nombre d'onglets déjà numérotés.
    numerotes: i32,
    /// Dernière adresse écrite par nous dans la barre : si le texte diffère, l'utilisateur tape.
    affichee: String,
    /// Début de l'avis de plein écran, tant qu'il est visible.
    avis: Option<Instant>,
    question: Option<Question>,
    tor: Option<EtatTor>,
    /// Première adresse de la fenêtre Tor, retenue jusqu'à ce que le proxy écoute.
    attendue: Option<String>,
    /// Onglet où l'onglet Tor a été demandé, et l'adresse qu'il affichait : le nouveau prend sa place.
    remplace: Option<(i32, String)>,
    /// La fenêtre se ferme : ne réveiller aucun onglet.
    fermeture: bool,
    /// La fenêtre commune a demandé à l'instance Tor de s'arrêter.
    quitter: bool,
    /// Quand l'utilisateur a été prévenu que fermer interrompt un téléchargement.
    prevenu: Option<Instant>,
}

impl Etat {
    fn dans_la_barre(&self, onglet: &Onglet) -> bool {
        !onglet.cache && !self.groupes.cache(onglet.groupe)
    }

    fn place(&self, cle: Cle) -> Option<usize> {
        self.onglets.iter().position(|o| o.cle() == cle)
    }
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
    OngletComptes,
    ReglerBascule,
    OuvrirCompte,
    ResterTor,
    Toujours,
    AnnulerQuestion,
    Favori,
    Historique,
    Telechargements,
    MotsDePasse,
    EnregistrerMotDePasse,
    RemplirMotDePasse,
    Profils,
    Reglages,
    MenuReglages,
    Groupes,
    FinGroupe,
    Menu,
    Chercher,
    ChercherSuivant,
    ChercherPrecedent,
    FinRecherche,
    Agrandir,
    Reduire,
    TailleNormale,
    Imprimer,
    AnnulerTelechargement,
    Assistant,
    AssistantAutoriser,
    AssistantRefuser,
    AssistantArreter,
    Minimiser,
    Maximiser,
    FermerFenetre,
    /// Écran de Chromium qui règle les extensions.
    Extensions,
    /// Menu des extensions installées.
    MenuExtensions,
}

const TOUTES: [Action; 46] = [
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
    Action::OngletComptes,
    Action::ReglerBascule,
    Action::OuvrirCompte,
    Action::ResterTor,
    Action::Toujours,
    Action::AnnulerQuestion,
    Action::Favori,
    Action::Historique,
    Action::Telechargements,
    Action::MotsDePasse,
    Action::EnregistrerMotDePasse,
    Action::RemplirMotDePasse,
    Action::Profils,
    Action::Reglages,
    Action::MenuReglages,
    Action::Groupes,
    Action::FinGroupe,
    Action::Menu,
    Action::Chercher,
    Action::ChercherSuivant,
    Action::ChercherPrecedent,
    Action::FinRecherche,
    Action::Agrandir,
    Action::Reduire,
    Action::TailleNormale,
    Action::Imprimer,
    Action::AnnulerTelechargement,
    Action::Assistant,
    Action::AssistantAutoriser,
    Action::AssistantRefuser,
    Action::AssistantArreter,
    Action::Minimiser,
    Action::Maximiser,
    Action::FermerFenetre,
    Action::Extensions,
    Action::MenuExtensions,
];

/// (action, touche Windows, maj, ctrl, alt). L'indice sert d'identifiant de commande.
const RACCOURCIS: [(Action, i32, bool, bool, bool); 25] = [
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
    (Action::Favori, b'D' as i32, false, true, false),
    (Action::Historique, b'H' as i32, false, true, false),
    (Action::Telechargements, b'J' as i32, false, true, false),
    (Action::RemplirMotDePasse, b'L' as i32, true, true, false),
    (
        Action::EnregistrerMotDePasse,
        b'S' as i32,
        true,
        true,
        false,
    ),
    (Action::Chercher, b'F' as i32, false, true, false),
    (Action::ChercherSuivant, 0x72, false, false, false),
    (Action::ChercherPrecedent, 0x72, true, false, false),
    (Action::Imprimer, b'P' as i32, false, true, false),
    // Touche « + », puis pavé numérique. De même pour « - ».
    (Action::Agrandir, 0xBB, false, true, false),
    (Action::Agrandir, 0x6B, false, true, false),
    (Action::Reduire, 0xBD, false, true, false),
    (Action::Reduire, 0x6D, false, true, false),
    (Action::TailleNormale, b'0' as i32, false, true, false),
];

/// Numéro du raccourci qui ferme la fenêtre, après ceux de `RACCOURCIS`.
const ALT_F4: i32 = RACCOURCIS.len() as i32;

pub const ENTREE: i32 = 0x0D;
pub const ECHAP: i32 = 0x1B;

/// Ouvre la fenêtre principale avec un premier onglet.
pub fn ouvrir(url: Option<String>) {
    regler(
        request_context_get_global_context(),
        instance().espace == Espace::Comptes,
    );
    window_create_top_level(Some(&mut DelegueFenetre::new()));
    veille::programmer();
    if let Some(erreur) = filtre::pret() {
        statut(&format!("Traqueurs non bloqués : {erreur}"));
    }
    if instance().espace == Espace::Tor {
        ETAT.with_borrow_mut(|e| e.attendue = url.and_then(|u| adresse::depuis_lien("", &u)));
        etat_tor(EtatTor::Connexion(0));
        return nouvel_onglet(Contexte::Tor, None, String::new());
    }
    onglet_demande(url);
    groupes::rouvrir();
    compte::verifier();
}

/// Au lancement, ou demandé par un autre programme : Tor, sauf pour un service.
pub fn onglet_demande(url: Option<String>) {
    let tor = url.as_deref().is_some_and(|u| part_sous_tor(u, ""));
    if !tor {
        return onglet_externe(url);
    }
    if let Some(ui) = interface()
        && ETAT.with_borrow(|e| !e.onglets.is_empty())
    {
        ouvrir_espace(Espace::Tor, url.as_deref());
        return ui.fenetre.activate();
    }
    // La fenêtre a besoin d'un onglet en attendant celui de Tor.
    nouvel_onglet(Contexte::Comptes, None, String::new());
    partir_sous_tor(url.as_deref().unwrap_or_default());
}

fn part_sous_tor(url: &str, affichee: &str) -> bool {
    instance().espace == Espace::Comptes
        && bascule::tapee_sous_tor(url, affichee, &reglages::lire(&instance().racine))
}

/// Ouvre l'adresse dans un onglet Tor, qui prend la place de l'onglet actif.
fn partir_sous_tor(url: &str) {
    let affichee = url_active();
    ETAT.with_borrow_mut(|e| {
        e.remplace = e.onglets.get(e.actif).map(|o| (o.numero, affichee));
    });
    ouvrir_espace(Espace::Tor, Some(url));
}

/// Onglet demandé par l'autre espace, avec ou sans adresse.
pub fn onglet_externe(url: Option<String>) {
    // Comme un lien venu d'un autre site, pas comme une adresse tapée. L'adresse est sa propre
    // origine : un service qui redirige aussitôt vers un site quelconque ne l'ouvre pas en direct.
    let lien = url.as_deref().and_then(|u| adresse::depuis_lien("", u));
    let origine = match instance().espace {
        Espace::Comptes => url.unwrap_or_default(),
        Espace::Tor => String::new(),
    };
    nouvel_onglet(Contexte::principal(), lien, origine);
    if let Some(ui) = interface()
        && !instance().greffe
    {
        ui.fenetre.activate();
    }
}

/// Réglages communs à tous les contextes.
fn regler(contexte: Option<RequestContext>, comptes: bool) {
    let Some(contexte) = contexte else { return };
    contexte.register_scheme_handler_factory(
        Some(&SCHEMA.into()),
        None,
        Some(&mut PagesInternes::new(comptes)),
    );
    // Pas de connexion vers une page que l'utilisateur n'a pas ouverte (2 = jamais).
    preference(&contexte, "net.network_prediction_options", |v| {
        v.set_int(2)
    });
    // Notre base fait foi : sinon Chromium garde sa propre copie, que « Effacer » ne toucherait pas.
    preference(&contexte, "history.saving_disabled", |v| v.set_bool(1));
    // Le correcteur télécharge ses dictionnaires chez Google.
    preference(&contexte, "browser.enable_spellchecking", |v| v.set_bool(0));
    // Safe Browsing ne marche pas sans clé Google. Il enverrait quand même à Google l'adresse et
    // l'empreinte des fichiers téléchargés.
    preference(&contexte, "safebrowsing.enabled", |v| v.set_bool(0));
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

fn creer_vue(contexte: Contexte, url: &str) -> Option<BrowserView> {
    let contexte_cef = match (instance().espace, contexte) {
        (Espace::Comptes, Contexte::Comptes) => contexte_comptes(),
        // Le contexte global écrit toujours sur le disque : Tor ne s'en sert pas.
        (Espace::Comptes, Contexte::Ephemere) | (Espace::Tor, Contexte::Tor) => {
            contexte_memoire(|e| &mut e.memoire)
        }
        (Espace::Comptes, Contexte::Assistant) => contexte_memoire(|e| &mut e.assistant),
        _ => None,
    };
    let Some(mut contexte_cef) = contexte_cef else {
        // Ne jamais ouvrir l'onglet dans un autre contexte que celui demandé.
        statut("Impossible de créer l'espace demandé.");
        return None;
    };
    browser_view_create(
        Some(&mut ClientOnglet::new(contexte == Contexte::Assistant)),
        Some(&url.into()),
        Some(&BrowserSettings::default()),
        None,
        Some(&mut contexte_cef),
        Some(&mut DelegueVue::new()),
    )
}

pub fn nouvel_onglet(contexte: Contexte, url: Option<String>, origine: String) {
    let hub = match contexte {
        Contexte::Comptes => HUB,
        Contexte::Ephemere => HUB_EPHEMERE,
        Contexte::Tor => HUB_TOR,
        Contexte::Assistant => return,
    };
    if let Some(vue) = creer_vue(contexte, url.as_deref().unwrap_or(hub)) {
        ajouter(vue, contexte, origine);
        if url.is_none() {
            agir(Action::Adresse);
        } else {
            focus_page();
        }
    }
}

/// Complète l'onglet qui vient d'être ajouté.
fn marquer_dernier(changer: impl FnOnce(&mut Onglet)) {
    ETAT.with_borrow_mut(|e| e.onglets.last_mut().map(changer));
}

/// Même stockage que le contexte global, qui n'accepte pas de filtre lui-même.
pub fn contexte_comptes() -> Option<RequestContext> {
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

fn contexte_memoire(place: fn(&mut Etat) -> &mut Option<RequestContext>) -> Option<RequestContext> {
    if let Some(existant) = ETAT.with_borrow_mut(|e| place(e).clone()) {
        return Some(existant);
    }
    // Sans cache_path, tout reste en mémoire.
    let nouveau = request_context_create_context(
        Some(&RequestContextSettings::default()),
        Some(&mut Filtre::new()),
    );
    regler(nouveau.clone(), false);
    ETAT.with_borrow_mut(|e| place(e).clone_from(&nouveau));
    nouveau
}

fn interface() -> Option<Interface> {
    ETAT.with_borrow(|e| e.interface.clone())
}

fn ajouter(vue: BrowserView, contexte: Contexte, origine: String) {
    let numero = ETAT.with_borrow_mut(|e| {
        e.numerotes += 1;
        e.numerotes
    });
    if let Some(indice) = inserer(numero, Some(vue), contexte, origine) {
        greffe::dire(Nouvelle::Onglet(numero, "Chargement…".into()));
        greffe::dire(Nouvelle::Actif(numero));
        activer(indice);
    }
}

fn inserer(
    numero: i32,
    vue: Option<BrowserView>,
    contexte: Contexte,
    origine: String,
) -> Option<usize> {
    let ui = interface()?;
    let construit = (|| {
        let cadre = panel_create(Some(&mut CadreOnglet::new()))?;
        let colonne = cadre.set_to_box_layout(Some(&BoxLayoutSettings {
            cross_axis_alignment: AxisAlignment::STRETCH,
            ..Default::default()
        }))?;
        let trait_groupe = panel_create(Some(&mut Vide::new(1, 2)))?;
        let fond = panel_create(None)?;
        let disposition = rangee(&fond, Insets::default(), 0)?;
        let bouton = bouton("Chargement…", "Chargement…")?;
        bouton.set_horizontal_alignment(HorizontalAlignment::LEFT);
        bouton.set_insets(Some(&Insets::default()));
        bouton.set_font_list(Some(&police(false, 13)));
        let fermer = bouton_onglet_fermer()?;
        let bouts = [
            embout(DelegueBouton::new(), "", 0)?,
            embout(DelegueBouton::new(), "", 0)?,
        ];
        let mut vue_bouton = View::from(&bouton);
        for vue in [&bouts[0], &bouton, &fermer, &bouts[1]] {
            fond.add_child_view(Some(&mut View::from(vue)));
        }
        // Quand la place manque, le titre rétrécit et la croix reste.
        disposition.set_flex_for_view(Some(&mut vue_bouton), 1);
        cadre.add_child_view(Some(&mut View::from(&trait_groupe)));
        cadre.add_child_view(Some(&mut View::from(&fond)));
        colonne.set_flex_for_view(Some(&mut View::from(&fond)), 1);
        Some((cadre, trait_groupe, fond, bouts, bouton, fermer))
    })();
    let (cadre, trait_groupe, fond, bouts, bouton, fermer) = construit?;
    let place = ETAT.with_borrow(|e| e.onglets.len() + e.groupes.len()) as i32;
    ui.onglets
        .add_child_view_at(Some(&mut View::from(&cadre)), place);
    if let Some(vue) = &vue {
        ui.zone.add_child_view(Some(&mut View::from(vue)));
    }
    let indice = ETAT.with_borrow_mut(|e| {
        e.onglets.push(Onglet {
            numero,
            vue,
            cadre,
            trait_groupe,
            fond,
            bouts,
            bouton,
            fermer,
            titre: String::new(),
            contexte,
            groupe: None,
            origine,
            voulue: None,
            hote: None,
            icone: String::new(),
            vu: Instant::now(),
            lie: false,
            direct: false,
            capture: false,
            adresse_tor: String::new(),
            veille: String::new(),
            position: 0,
            avant: Vec::new(),
            apres: Vec::new(),
            edge: None,
            dessous: None,
            cache: false,
        });
        e.onglets.len() - 1
    });
    ajuster_onglets(&ui);
    Some(indice)
}

/// Entre deux éléments d'une barre.
const ESPACE: i32 = 4;
const HAUTEUR_ONGLETS: i32 = 44;
/// Place des boutons « + » et « groupes », de ceux de la fenêtre et du vide qui sert à la déplacer.
const RESERVE_ONGLETS: i32 = 290;
/// Sous cette largeur, un onglet perd sa croix.
const ONGLET_MINIMAL: i32 = 72;

/// Largeur des onglets : 232, ou moins pour que tous tiennent à côté des boutons.
fn largeur_onglet() -> i32 {
    let (nombre, puces, ui) = ETAT.with_borrow(|e| {
        let visibles = e.onglets.iter().filter(|o| e.dans_la_barre(o));
        (
            visibles.count() as i32,
            e.groupes.puces(),
            e.interface.clone(),
        )
    });
    let Some(ui) = ui else { return 32 };
    let puces: i32 = puces
        .iter()
        .map(|p| p.preferred_size().width + ESPACE)
        .sum();
    let place = ui.fenetre.bounds().width - RESERVE_ONGLETS - puces;
    (place / nombre.max(1) - ESPACE).clamp(32, 232)
}

/// Remet tout en place, page Tor comprise.
fn disposer(ui: &Interface) {
    // La bordure laisse la souris attraper le bord de la fenêtre, que la page Tor recouvrirait.
    let entiere = ui.fenetre.is_maximized() == 1 || ui.fenetre.is_fullscreen() == 1;
    let bord = if entiere || instance().greffe { 0 } else { 4 };
    ui.corps.set_insets(Some(&Insets {
        top: 0,
        left: bord,
        bottom: bord,
        right: bord,
    }));
    if ui.question.is_visible() == 1 {
        disposer_question(ui);
    }
    ui.fenetre.layout();
    if !instance().greffe {
        ui.fenetre
            .set_draggable_regions(Some(&[zone_de_deplacement(ui)]));
    }
    greffe::placer();
    ETAT.with_borrow(|e| {
        e.onglets
            .iter()
            .filter_map(|o| o.edge.as_ref())
            .for_each(Edge::placer)
    });
}

/// Du dernier bouton « + » aux boutons de la fenêtre.
fn zone_de_deplacement(ui: &Interface) -> DraggableRegion {
    let (onglets, vide) = (ui.onglets.bounds(), ui.vide.bounds());
    let dernier = ui
        .onglets
        .child_view_at(ui.onglets.child_view_count() as i32 - 1)
        .map_or(0, |v| v.bounds().x + v.bounds().width);
    let debut = (onglets.x + dernier).min(vide.x);
    DraggableRegion {
        bounds: Rect {
            x: debut,
            y: 0,
            width: vide.x + vide.width - debut,
            height: if ui.barre_onglets.is_visible() == 1 {
                HAUTEUR_ONGLETS
            } else {
                0
            },
        },
        draggable: 1,
    }
}

fn ajuster_onglets(ui: &Interface) {
    groupes::ranger(ui);
    let cadres: Vec<_> = ETAT.with_borrow(|e| e.onglets.iter().map(|o| o.cadre.clone()).collect());
    for cadre in &cadres {
        cadre.invalidate_layout();
    }
    colorer_onglets();
    disposer(ui);
}

fn activer(indice: usize) {
    let Some(ui) = interface() else { return };
    fermer_question();
    fermer_recherche();
    groupes::finir_edition();
    groupes::deplier_pour(&ui, indice);
    reveiller(&ui, indice);
    let vues: Vec<_> = ETAT.with_borrow_mut(|e| {
        let ancien = e.actif;
        if let Some(onglet) = e.onglets.get_mut(ancien) {
            onglet.vu = Instant::now();
        }
        e.actif = indice;
        e.onglets.iter().map(|o| o.vue.clone()).collect()
    });
    // Le plein écran d'un onglet ne doit jamais masquer l'adresse d'un autre.
    quitter_plein_ecran(&ui);
    if onglet_tor().is_some() {
        // La page qui a le clavier va être cachée. Chromium le passerait au premier bouton de la
        // barre d'onglets, entouré d'un cadre.
        ui.zone.set_focusable(1);
        ui.zone.request_focus();
    }
    for (i, vue) in vues.iter().enumerate() {
        if let Some(vue) = vue {
            vue.set_visible((i == indice) as i32);
        }
    }
    ui.zone.layout();
    // Une saisie commencée dans l'ancien onglet n'a pas à s'afficher au-dessus du nouveau.
    ETAT.with_borrow_mut(|e| e.affichee.clear());
    ui.adresse.set_text(Some(&"".into()));
    rafraichir();
    permissions::montrer();
    let distant = onglet_tor();
    // L'onglet Tor a sa propre barre d'outils, dessinée par son instance.
    ui.barre_outils.set_visible(distant.is_none() as i32);
    disposer(&ui);
    if let Some(numero) = distant {
        greffe::ordonner(Ordre::Activer(numero));
    }
    montrer_tor();
    montrer_edge();
}

// --- Services vidéo, dans le moteur d'Edge ---

fn montrer_edge() {
    ETAT.with_borrow(|e| {
        for (i, onglet) in e.onglets.iter().enumerate() {
            if let Some(edge) = &onglet.edge {
                edge.montrer(i == e.actif);
            }
        }
    });
}

/// Agit sur le moteur d'Edge de l'onglet affiché. `None` s'il n'en a pas.
fn avec_edge<T>(f: impl FnOnce(&mut Edge) -> T) -> Option<T> {
    ETAT.with_borrow_mut(|e| {
        let actif = e.actif;
        Some(f(e.onglets.get_mut(actif)?.edge.as_mut()?))
    })
}

/// Retire le moteur d'Edge de l'onglet : la page d'avant, restée dessous, réapparaît.
fn quitter_edge(indice: usize) {
    let edge = ETAT.with_borrow_mut(|e| e.onglets.get_mut(indice)?.edge.take());
    let Some(edge) = edge else { return };
    if let Some(ui) = interface()
        && ETAT.with_borrow(|e| e.actif) == indice
    {
        quitter_plein_ecran(&ui);
    }
    drop(edge);
    let navigateur = ETAT.with_borrow(|e| e.onglets.get(indice)?.navigateur());
    // Un onglet ouvert directement sur un tel service n'a pas de page d'avant.
    if let Some(navigateur) = navigateur
        && ["", "about:blank"].contains(&url_affichee(Some(&navigateur)).as_str())
        && let Some(cadre) = navigateur.main_frame()
    {
        cadre.load_url(Some(&HUB.into()));
    }
    rafraichir();
}

wrap_task! {
    // Pas pendant la décision de navigation : l'onglet peut ne pas encore exister.
    struct OuvrirEdge {
        id: i32,
        url: String,
    }

    impl Task {
        fn execute(&self) {
            let mut navigateur = browser_host_get_browser_by_identifier(self.id);
            let Some(indice) = indice_de(navigateur.as_mut()) else { return };
            let Some(service) = video::pour_edge(&self.url) else { return };
            let autre = ETAT.with_borrow(|e| {
                e.onglets[indice].edge.as_ref().is_some_and(|edge| edge.service != service)
            });
            if autre {
                quitter_edge(indice);
            }
            if !edge::accepte(service) {
                if let Some(cadre) = navigateur.and_then(|n| n.main_frame()) {
                    cadre.load_url(Some(&edge::avis(&self.url).as_str().into()));
                }
                return;
            }
            let ouvert = ETAT.with_borrow_mut(|e| {
                let onglet = &mut e.onglets[indice];
                onglet.voulue = None;
                onglet.edge.as_mut().map(|edge| edge.ouvrir(&self.url)).is_some()
            });
            if ouvert {
                if ETAT.with_borrow(|e| e.actif) == indice {
                    focus_page();
                }
                return;
            }
            match edge::lancer(service, &self.url) {
                Ok(edge) => {
                    ETAT.with_borrow_mut(|e| e.onglets[indice].edge = Some(edge));
                    statut(&format!("Ouverture de {}…", service.affiche));
                    rafraichir();
                }
                Err(erreur) => statut(&format!("Impossible d'ouvrir {} : {erreur}", service.affiche)),
            }
        }
    }
}

/// `None` : le processus s'est arrêté.
pub fn nouvelle_d_edge(serie: u32, nouvelle: Option<&edge::Nouvelle>) {
    use edge::Nouvelle::*;
    let place = ETAT.with_borrow(|e| {
        let indice = e
            .onglets
            .iter()
            .position(|o| o.edge.as_ref().is_some_and(|x| x.serie == serie))?;
        let nom = e.onglets[indice].edge.as_ref()?.service.affiche;
        Some((indice, indice == e.actif, nom))
    });
    let Some((indice, actif, nom)) = place else {
        return;
    };
    let changer = |f: &dyn Fn(&mut Edge)| {
        ETAT.with_borrow_mut(|e| {
            if let Some(edge) = &mut e.onglets[indice].edge {
                f(edge);
            }
        });
    };
    match nouvelle {
        None => {
            quitter_edge(indice);
            statut(&format!(
                "{nom} s'est arrêté. Rouvrez-le, ou installez WebView2 de Microsoft s'il manque."
            ));
        }
        Some(Echec(message)) => {
            eprintln!("Moteur d'Edge : {message}");
            quitter_edge(indice);
            statut(&format!("{nom} n'a pas pu s'ouvrir : {message}"));
        }
        Some(Fenetre(numero)) => {
            // `place_page` lit l'état : l'emprunter en écriture ici ferait échouer l'appel.
            let edge = ETAT.with_borrow_mut(|e| e.onglets[indice].edge.take());
            if let Some(mut edge) = edge {
                edge.adopter(*numero);
                ETAT.with_borrow_mut(|e| e.onglets[indice].edge = Some(edge));
            }
            montrer_edge();
            if actif {
                statut("");
                focus_page();
            }
        }
        Some(Adresse(url)) => {
            changer(&|edge| edge.url.clone_from(url));
            changer_hote(indice, url);
            donnees::avec(|s| s.visiter(url, ""));
            if actif {
                rafraichir();
            }
        }
        Some(Titre(titre)) => {
            let url = ETAT.with_borrow_mut(|e| {
                let onglet = &mut e.onglets[indice];
                onglet.titre.clone_from(titre);
                onglet.edge.as_ref().map(|x| x.url.clone())
            });
            if let Some(url) = url {
                donnees::avec(|s| s.titrer(&url, titre));
            }
            etiqueter(indice);
        }
        Some(Historique { retour, avance }) => {
            changer(&|edge| (edge.retour, edge.avance) = (*retour, *avance));
            if actif {
                rafraichir();
            }
        }
        Some(PleinEcran(plein)) => {
            let mut navigateur = ETAT.with_borrow(|e| e.onglets[indice].navigateur());
            if actif {
                plein_ecran(navigateur.as_mut(), *plein);
                if let Some(ui) = interface() {
                    disposer(&ui);
                }
            }
        }
        Some(Comptes(url)) => {
            let origine = ETAT.with_borrow(|e| Some(e.onglets[indice].edge.as_ref()?.url.clone()));
            let origine = origine.unwrap_or_default();
            nouvel_onglet(
                Contexte::Comptes,
                adresse::depuis_lien(&origine, url),
                origine,
            );
        }
        Some(Touche {
            touche,
            maj,
            ctrl,
            alt,
        }) => {
            let voulu = (*touche, *maj, *ctrl, *alt);
            if actif
                && let Some((action, ..)) =
                    RACCOURCIS.iter().find(|r| (r.1, r.2, r.3, r.4) == voulu)
            {
                agir(*action);
                // Le processus d'Edge nous a donné le premier plan pour ce raccourci.
                if !matches!(action, Action::Adresse) && avec_edge(|edge| edge.serie) == Some(serie)
                {
                    focus_page();
                }
            }
        }
    }
}

// --- Onglets de l'instance Tor, vus de la fenêtre commune ---

/// Numéro de l'onglet actif, s'il appartient à l'instance Tor.
fn onglet_tor() -> Option<i32> {
    ETAT.with_borrow(|e| {
        let onglet = e.onglets.get(e.actif)?;
        onglet.distant().then_some(onglet.numero)
    })
}

pub fn montrer_tor() {
    greffe::montrer(onglet_tor().is_some());
}

/// Où afficher la page d'un autre processus : notre fenêtre, et la place de la page dedans.
pub fn place_page() -> Option<(u64, Cadre)> {
    let ui = interface()?;
    let (corps, zone) = (ui.corps.bounds(), ui.zone.bounds());
    let echelle = ui.fenetre.display()?.device_scale_factor();
    let pixels = |v: i32| (v as f32 * echelle).round() as i32;
    let cadre = Cadre {
        x: pixels(corps.x + zone.x),
        y: pixels(corps.y + zone.y),
        largeur: pixels(zone.width).max(1) as u32,
        hauteur: pixels(zone.height).max(1) as u32,
    };
    Some((greffe::numero(&ui.fenetre), cadre))
}

fn indice_tor(numero: i32) -> Option<usize> {
    ETAT.with_borrow(|e| {
        e.onglets
            .iter()
            .position(|o| o.distant() && o.numero == numero)
    })
}

/// `attendu` : l'utilisateur vient de demander cet onglet. Sinon, un onglet ouvert en arrière-plan
/// ne prend pas la place de la page affichée.
pub fn onglet_tor_actif(numero: i32, attendu: bool) {
    if let Some(indice) = indice_tor(numero)
        && (attendu || onglet_tor().is_some())
    {
        statut("");
        activer(indice);
        let demande = ETAT.with_borrow_mut(|e| {
            let (bas, affichee) = e.remplace.take_if(|_| attendu)?;
            let onglet = &e.onglets[e.place((false, bas))?];
            let edge = onglet.edge.as_ref().map(|edge| edge.url.clone());
            Some((bas, affichee, edge, onglet.navigateur()))
        });
        let Some((bas, affichee, edge, page)) = demande else {
            return;
        };
        let url = edge.unwrap_or_else(|| url_affichee(page.as_ref()));
        drop(page);
        if adresse::externe(&url).is_none() {
            // Un accueil, ou une page qui n'a rien affiché avant de sortir d'ici.
            remplacer(bas, numero);
        } else if url == affichee {
            // Sinon, l'utilisateur y a ouvert une autre page entre-temps : elle garde sa place.
            superposer((true, numero), (false, bas));
        }
    }
}

pub fn nouvelle_de_tor(nouvelle: &Nouvelle) {
    match nouvelle {
        Nouvelle::Onglet(numero, titre) => {
            let indice = indice_tor(*numero).or_else(|| {
                // Un lien ouvert depuis la page Tor affichée reste dans son groupe.
                let groupe = onglet_tor()
                    .filter(|_| !greffe::attendu())
                    .and_then(|_| groupes::actuel());
                inserer(*numero, None, Contexte::Tor, String::new())?;
                marquer_dernier(|onglet| onglet.groupe = groupe);
                groupes::ranger(&interface()?);
                indice_tor(*numero)
            });
            if let Some(indice) = indice {
                ETAT.with_borrow_mut(|e| e.onglets[indice].titre.clone_from(titre));
                etiqueter(indice);
            }
        }
        Nouvelle::Adresse(numero, url) => {
            if let Some(indice) = indice_tor(*numero) {
                ETAT.with_borrow_mut(|e| e.onglets[indice].adresse_tor.clone_from(url));
                groupes::garder();
            }
        }
        Nouvelle::Ferme(numero) => {
            if let Some(indice) = indice_tor(*numero) {
                retirer(indice);
            }
        }
        // Sans adresse, l'utilisateur a demandé un onglet Comptes : il est donc direct.
        Nouvelle::Comptes(None) => agir(Action::OngletComptes),
        // Vérifié ici aussi : l'instance Tor ne doit pas pouvoir ouvrir n'importe quoi en direct.
        Nouvelle::Comptes(Some(url)) if part_sous_tor(url, "") => {
            ouvrir_espace(Espace::Tor, Some(url));
        }
        Nouvelle::Comptes(url) => onglet_externe(url.clone()),
        Nouvelle::Passage(numero, url) => {
            let affiche = onglet_tor() == Some(*numero);
            nouvelle_de_tor(&Nouvelle::Comptes(Some(url.clone())));
            // Refusé, ou parti d'une page qu'on ne regarde plus : elle garde sa place.
            let ouvert = ETAT.with_borrow(|e| e.onglets.get(e.actif).map(Onglet::cle));
            if let Some(haut @ (false, _)) = ouvert.filter(|_| affiche) {
                superposer(haut, (true, *numero));
            }
        }
        Nouvelle::Retour(numero) => revenir((true, *numero)),
        Nouvelle::Agir(action) => {
            if let Some(action) = TOUTES.get(*action as usize)
                && de_la_fenetre(*action)
            {
                agir(*action);
            }
        }
        Nouvelle::PleinEcran(actif) => {
            if let Some(ui) = interface()
                && onglet_tor().is_some()
            {
                ui.barre_onglets.set_visible(!actif as i32);
                ui.fenetre.set_fullscreen(*actif as i32);
                disposer(&ui);
            }
        }
        Nouvelle::Quitter => {
            if let Some(ui) = interface() {
                ui.fenetre.close();
            }
        }
        Nouvelle::Fenetre(_) | Nouvelle::Actif(_) => {}
    }
}

/// L'instance Tor s'est arrêtée, normalement ou non : ses onglets partent avec elle. Ceux d'un
/// groupe restent, en veille : si Tor plante, le groupe n'est pas perdu.
pub fn tor_ferme() {
    let endormis: Vec<_> = ETAT.with_borrow_mut(|e| {
        let fermeture = e.fermeture;
        let onglets = e.onglets.iter_mut().enumerate();
        onglets
            .filter(|(_, o)| {
                !fermeture
                    && o.distant()
                    && !o.cache
                    && o.groupe.is_some()
                    && !o.adresse_tor.is_empty()
            })
            .map(|(i, o)| {
                // Le numéro venait de l'instance Tor.
                e.numerotes += 1;
                o.numero = e.numerotes;
                o.veille = std::mem::take(&mut o.adresse_tor);
                i
            })
            .collect()
    });
    endormis.into_iter().for_each(etiqueter);
    // Les pages de Comptes qu'ils recouvraient restent.
    ETAT.with_borrow_mut(|e| {
        for i in 0..e.onglets.len() {
            let visible = e.onglets[i].distant() && !e.onglets[i].cache;
            if let Some(bas) = e.onglets[i].dessous.take_if(|_| visible)
                && let Some(bas) = e.place(bas)
            {
                e.onglets[bas].cache = false;
            }
        }
    });
    while let Some(indice) = ETAT.with_borrow(|e| e.onglets.iter().position(Onglet::distant)) {
        retirer(indice);
        statut("Tor s'est arrêté.");
    }
}

// --- La même chose, vue de l'instance Tor ---

pub fn ordre_recu(ordre: &Ordre) {
    let Some(ui) = interface() else { return };
    let indice =
        |numero: i32| ETAT.with_borrow(|e| e.onglets.iter().position(|o| o.numero == numero));
    match ordre {
        Ordre::Ouvrir(url) => onglet_externe(url.clone()),
        Ordre::Precedente(numero) => {
            if let Some(indice) = indice(*numero) {
                // Ici, seul compte le fait qu'il y en ait une.
                ETAT.with_borrow_mut(|e| e.onglets[indice].dessous = Some((false, 0)));
                rafraichir();
            }
        }
        Ordre::Activer(numero) => {
            if let Some(indice) = indice(*numero) {
                taire(indice, false);
            }
            if let Some(indice) = indice(*numero)
                && ETAT.with_borrow(|e| e.actif) != indice
            {
                activer(indice);
            }
        }
        Ordre::Fermer(numero) => {
            if let Some(indice) = indice(*numero) {
                let page = ETAT.with_borrow(|e| {
                    let onglet = &e.onglets[indice];
                    Some((onglet.navigateur()?, onglet.cache))
                });
                match page {
                    Some((navigateur, cache)) => fermer_page(&navigateur, cache),
                    None => retirer(indice),
                }
            }
        }
        Ordre::Agir(action) => {
            if let Some(action) = TOUTES.get(*action as usize) {
                agir(*action);
            }
        }
        Ordre::Montrer => {
            ui.fenetre.show();
            greffe::prendre_clavier(&ui.fenetre);
        }
        Ordre::Cacher => {
            quitter_plein_ecran(&ui);
            ui.fenetre.hide();
        }
        Ordre::Clavier => greffe::prendre_clavier(&ui.fenetre),
        Ordre::Quitter => {
            ETAT.with_borrow_mut(|e| e.quitter = true);
            ui.fenetre.close();
        }
    }
}

fn quitter_plein_ecran(ui: &Interface) {
    if ui.barre_outils.is_visible() == 1 {
        return;
    }
    let navigateurs: Vec<_> =
        ETAT.with_borrow(|e| e.onglets.iter().filter_map(Onglet::navigateur).collect());
    for hote in navigateurs.iter().filter_map(ImplBrowser::host) {
        if hote.is_fullscreen() == 1 {
            hote.exit_fullscreen(1);
        }
    }
    // L'onglet qui était en plein écran n'est déjà plus l'onglet actif si on vient d'en changer.
    ETAT.with_borrow_mut(|e| {
        for edge in e.onglets.iter_mut().filter_map(|o| o.edge.as_mut()) {
            edge.ordonner("reduire");
        }
    });
    plein_ecran(None, false);
}

/// Recrée la page d'un onglet en veille, dans le même contexte.
fn reveiller(ui: &Interface, indice: usize) {
    let endormi = ETAT.with_borrow(|e| {
        let o = e.onglets.get(indice)?;
        (o.vue.is_none() && !o.distant()).then(|| (o.contexte, o.veille.clone()))
    });
    let Some((contexte, url)) = endormi else {
        return;
    };
    if contexte == Contexte::Tor && instance().espace == Espace::Comptes {
        // Sa page s'ouvre dans l'instance Tor, et prendra cette place : voir `onglet_tor_actif`.
        if !greffe::attendu() {
            ETAT.with_borrow_mut(|e| e.remplace = Some((e.onglets[indice].numero, url.clone())));
            ouvrir_espace(Espace::Tor, Some(&url));
        }
        return;
    }
    // L'utilisateur avait déjà cette page ici : elle ne change pas d'espace au réveil.
    ETAT.with_borrow_mut(|e| e.onglets[indice].voulue = Some(url.clone()));
    let Some(vue) = creer_vue(contexte, &url) else {
        return;
    };
    ETAT.with_borrow_mut(|e| e.onglets[indice].vue = Some(vue.clone()));
    ui.zone.add_child_view(Some(&mut View::from(&vue)));
    etiqueter(indice);
}

/// Pages en arrière-plan à endormir. `delai` : temps permis selon le rang de l'onglet parmi ceux qui
/// sont éveillés et cachés, du dernier vu au plus ancien.
pub fn inactifs(delai: impl Fn(usize) -> Option<Duration>) -> Vec<Browser> {
    let candidats: Vec<_> = ETAT.with_borrow(|e| {
        let caches = e.onglets.iter().enumerate();
        let mut caches: Vec<_> = caches
            .filter(|(i, o)| *i != e.actif && o.vue.is_some())
            .map(|(_, o)| o)
            .collect();
        caches.sort_by_key(|o| std::cmp::Reverse(o.vu));
        caches
            .into_iter()
            .enumerate()
            .filter(|(rang, o)| {
                delai(*rang).is_some_and(|d| o.vu.elapsed() >= d)
                    && !o.lie
                    && !o.capture
                    && o.contexte != Contexte::Assistant
                    && o.edge.is_none()
            })
            .filter_map(|(_, o)| o.navigateur())
            .collect()
    });
    candidats
        .into_iter()
        .filter(|n| {
            adresse::externe(&url_affichee(Some(n))).is_some()
                && n.is_loading() == 0
                && !telechargements::en_cours_dans(n.identifier())
        })
        .collect()
}

pub fn endormir(id: i32, position: u32) {
    let mut navigateur = browser_host_get_browser_by_identifier(id);
    let Some(indice) = indice_de(navigateur.as_mut()) else {
        return;
    };
    // L'utilisateur a pu revenir sur l'onglet pendant la sonde.
    if ETAT.with_borrow(|e| e.actif == indice) {
        return;
    }
    let Some(url) = adresse::externe(&url_affichee(navigateur.as_ref())) else {
        return;
    };
    let autour = std::rc::Rc::new(RefCell::new(veille::Autour::default()));
    if let Some(hote) = navigateur.as_ref().and_then(|n| n.host()) {
        hote.navigation_entries(Some(&mut veille::Releve::new(autour.clone())), 0);
    }
    let vue = ETAT.with_borrow_mut(|e| {
        let onglet = &mut e.onglets[indice];
        onglet.veille = url;
        onglet.position = position;
        let mut autour = autour.borrow_mut();
        onglet.avant.append(&mut autour.avant);
        // Une page ouverte depuis le réveil a effacé celles d'après, comme dans tout navigateur.
        if autour.total > 1 {
            onglet.apres = autour.apres.drain(..).rev().collect();
        }
        onglet.vue.take()
    });
    permissions::oublier(id, None);
    drop(navigateur);
    if let (Some(ui), Some(vue)) = (interface(), vue) {
        ui.zone.remove_child_view(Some(&mut View::from(&vue)));
    }
    etiqueter(indice);
}

pub fn principale() -> Option<Window> {
    Some(interface()?.fenetre)
}

pub fn fermee() -> bool {
    interface().is_none()
}

/// CEF donne le focus à la page plus tard, après les appels en cours : ne pas demander ensuite
/// le focus pour la barre d'adresse, il serait repris.
fn focus_page() {
    if avec_edge(Edge::rendre_clavier).is_some() {
        return;
    }
    if let Some((vue, _)) = vue_active() {
        vue.request_focus();
        if let Some(ui) = interface() {
            ui.zone.set_focusable(0);
        }
    } else if onglet_tor().is_some() {
        greffe::rendre_clavier();
    }
}

fn vue_active() -> Option<(BrowserView, Contexte)> {
    ETAT.with_borrow(|e| {
        let onglet = e.onglets.get(e.actif)?;
        Some((onglet.vue.clone()?, onglet.contexte))
    })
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
    disposer(&ui);
}

fn url_affichee(navigateur: Option<&Browser>) -> String {
    navigateur
        .and_then(|n| n.main_frame())
        .map(|cadre| CefString::from(&cadre.url()).to_string())
        .unwrap_or_default()
}

/// Adresse de l'onglet affiché, quel que soit son moteur.
fn url_active() -> String {
    avec_edge(|edge| edge.url.clone()).unwrap_or_else(|| url_affichee(navigateur_actif().as_ref()))
}

/// Indice de l'onglet qui affiche ce navigateur.
fn indice_de(navigateur: Option<&mut Browser>) -> Option<usize> {
    let id = navigateur?.identifier();
    ETAT.with_borrow(|e| {
        e.onglets
            .iter()
            .position(|o| o.navigateur().is_some_and(|b| b.identifier() == id))
    })
}

pub fn contexte_de(navigateur: Option<&mut Browser>) -> Option<Contexte> {
    let indice = indice_de(navigateur)?;
    ETAT.with_borrow(|e| e.onglets.get(indice).map(|o| o.contexte))
}

pub fn capture(navigateur: Option<&mut Browser>, active: bool) {
    if let Some(indice) = indice_de(navigateur) {
        ETAT.with_borrow_mut(|e| e.onglets[indice].capture = active);
    }
}

pub fn icone(navigateur: i32, image: Option<&mut Image>) {
    let mut navigateur = browser_host_get_browser_by_identifier(navigateur);
    if let Some(indice) = indice_de(navigateur.as_mut()) {
        let bouton = ETAT.with_borrow(|e| e.onglets[indice].bouton.clone());
        bouton.set_image(ButtonState::NORMAL, image);
    }
}

pub fn icone_annoncee(navigateur: &mut Browser, url: String) {
    if let Some(indice) = indice_de(Some(navigateur)) {
        ETAT.with_borrow_mut(|e| e.onglets[indice].icone = url);
        garder_icone(indice);
    }
}

/// Demande l'icône du site affiché s'il est au tableau de bord et n'en a pas encore.
fn garder_icone(indice: usize) {
    let trouve = ETAT.with_borrow(|e| {
        let onglet = e.onglets.get(indice)?;
        let voulue = onglet.contexte == Contexte::Comptes && !onglet.icone.is_empty();
        voulue.then(|| Some((onglet.navigateur()?, onglet.icone.clone())))?
    });
    if let Some((navigateur, icone)) = trouve
        && donnees::avec(|s| s.sans_icone(&url_affichee(Some(&navigateur)))) == Some(true)
    {
        telecharger_icone(&navigateur, &icone, true);
    }
}

pub fn icone_du_site(navigateur: i32, image: Option<&mut Image>) {
    let mut navigateur = browser_host_get_browser_by_identifier(navigateur);
    let (Some(image), Some(Contexte::Comptes)) = (image, contexte_de(navigateur.as_mut())) else {
        return;
    };
    let (mut l, mut h) = (0, 0);
    let Some(png) = image.as_png(1., 1, Some(&mut l), Some(&mut h)) else {
        return;
    };
    let mut octets = vec![0; png.size()];
    png.data(Some(&mut octets), 0);
    donnees::avec(|s| s.garder_icone(&url_affichee(navigateur.as_ref()), &octets));
}

/// Retire l'icône si l'onglet change de site. Le nouveau n'en a pas forcément une.
fn changer_hote(indice: usize, url: &str) {
    let hote = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(String::from));
    let bouton = ETAT.with_borrow_mut(|e| {
        let onglet = &mut e.onglets[indice];
        let change = std::mem::replace(&mut onglet.hote, hote.clone()) != hote;
        change.then(|| {
            onglet.icone.clear();
            onglet.bouton.clone()
        })
    });
    if let Some(bouton) = bouton {
        bouton.set_image(ButtonState::NORMAL, None);
    }
}

/// Remet nos couleurs partout.
fn colorer() {
    let Some(ui) = interface() else { return };
    ui.fenetre
        .set_background_color(THEME[Teinte::Cadre as usize]);
    ui.habillage.appliquer();
    let icone = if ui.fenetre.is_maximized() == 1 {
        Icone::Restaurer
    } else {
        Icone::Agrandir
    };
    let (cadre, encre) = (Teinte::Cadre, Teinte::Encre);
    let peinture = habillage::peinture_icone(&ui.maximiser, icone, CONTROLE, cadre, encre);
    habillage::animer(std::slice::from_ref(&ui.maximiser), Rc::new(peinture));
    colorer_toujours(&ui);
    colorer_onglets();
}

/// Largeur d'un bout rond d'onglet.
const BOUT: i32 = 10;

/// L'onglet actif se fond dans la barre d'outils. Tor ou direct se lit seulement dans la barre
/// d'adresse, à la demande de Guillaume.
fn colorer_onglets() {
    let Some(ui) = interface() else { return };
    ui.edition.colorer();
    let largeur = largeur_onglet();
    let (actif, onglets, groupes) = ETAT.with_borrow(|e| {
        let onglets: Vec<_> = e
            .onglets
            .iter()
            .map(|o| {
                let boutons = (o.bouts.clone(), o.bouton.clone(), o.fermer.clone());
                let groupe = (o.trait_groupe.clone(), e.groupes.couleur(o.groupe));
                let panneaux = (o.cadre.clone(), o.fond.clone(), groupe);
                (panneaux, boutons, o.contexte)
            })
            .collect();
        (e.actif, onglets, e.groupes.poignees())
    });
    groupes.iter().for_each(groupes::Poignees::colorer);
    let couleur = |teinte: Teinte| THEME[teinte as usize];
    for (i, (panneaux, boutons, contexte)) in onglets.iter().enumerate() {
        let (cadre, panneau, (trait_groupe, groupe)) = panneaux;
        let ([gauche, droite], bouton, fermer) = boutons;
        let actif = i == actif;
        let (teinte, encre) = match (actif, *contexte == Contexte::Assistant) {
            (true, true) => (Teinte::FondDirect, Teinte::Encre),
            (false, true) => (Teinte::FondDirect, Teinte::Discret),
            (true, _) => (Teinte::Barre, Teinte::Encre),
            (false, _) => (Teinte::Onglet, Teinte::Discret),
        };
        let fond = couleur(teinte);
        cadre.set_background_color(couleur(Teinte::Cadre));
        cadre.set_insets(Some(&Insets {
            top: 4,
            left: 0,
            bottom: if actif { 0 } else { 4 },
            right: 0,
        }));
        trait_groupe.set_background_color(groupe.unwrap_or(couleur(Teinte::Cadre)));
        bouton.set_enabled_text_colors(couleur(encre));
        let hauteur = if actif { 38 } else { 34 };
        // Le bas de l'onglet actif touche la barre : ses coins ronds sortent de l'image.
        let haute = if actif { hauteur + 20 } else { hauteur };
        habillage::dimensionner(gauche, BOUT, hauteur);
        habillage::dimensionner(droite, BOUT, hauteur);
        fermer.set_visible((actif || largeur >= ONGLET_MINIMAL) as i32);
        let parties = [
            bouton.clone(),
            gauche.clone(),
            droite.clone(),
            fermer.clone(),
        ];
        let panneau = panneau.clone();
        let peinture = move |survol: f32, _appui: f32| {
            let [bouton, gauche, droite, fermer] = &parties;
            // L'onglet actif est déjà en avant.
            let part = if actif { 0. } else { 0.5 * survol };
            let fond = dessin::melanger(fond, couleur(Teinte::Survol), part);
            panneau.set_background_color(fond);
            bouton.set_background_color(fond);
            for (bout, a_gauche) in [(gauche, true), (droite, false)] {
                let forme = [(dessin::bout(a_gauche, BOUT, haute, 10.), fond)];
                habillage::peindre(bout, BOUT, hauteur, couleur(Teinte::Cadre), &forme);
            }
            habillage::peindre_icone(fermer, Icone::Croix, (24, 24), fond, encre);
        };
        let parties = [
            bouton.clone(),
            gauche.clone(),
            droite.clone(),
            fermer.clone(),
        ];
        habillage::animer(&parties, Rc::new(peinture));
    }
}

fn colorer_toujours(ui: &Interface) {
    let coche = ETAT.with_borrow(|e| e.question.as_ref().is_some_and(|q| q.toujours));
    let couleur = |teinte: Teinte| THEME[teinte as usize];
    let (page, encre) = (couleur(Teinte::Page), couleur(Teinte::Encre));
    let mut formes = vec![(dessin::Forme::Rond(1., 1., 18., 18., 5.), encre)];
    if coche {
        formes.extend(dessin::icone(Icone::Coche, (10., 10.), 16., page));
    } else {
        formes.push((dessin::Forme::Rond(2.5, 2.5, 15., 15., 3.5), page));
    }
    let mut image = dessin::image(20, 20, page, &formes);
    ui.toujours.set_image(ButtonState::NORMAL, image.as_mut());
    ui.toujours.set_background_color(page);
    ui.toujours.set_enabled_text_colors(encre);
}

/// Remet les barres en accord avec l'onglet actif.
fn rafraichir() {
    // Aussi au chargement : Chromium remet les couleurs du thème quand la fenêtre s'affiche.
    colorer();
    let (Some(ui), Some((vue, contexte))) = (interface(), vue_active()) else {
        return;
    };
    if instance().espace == Espace::Tor {
        // La page Réglages de l'autre fenêtre a pu le changer.
        nommer_reglage(&ui.reglage);
    }
    let navigateur = vue.browser();
    let edge = avec_edge(|edge| (edge.avance, edge.service.affiche));
    let url = url_active();
    let (avant, apres) = ETAT.with_borrow(|e| {
        let onglet = e.onglets.get(e.actif);
        onglet.map_or((false, false), |o| {
            let avant = !o.avant.is_empty() || o.dessous.is_some();
            (avant, !o.apres.is_empty())
        })
    });
    let etat = |possible: Option<i32>| (possible == Some(1)) as i32;
    ui.retour.set_enabled(
        etat(navigateur.as_ref().map(|n| n.can_go_back())) | (avant || edge.is_some()) as i32,
    );
    ui.avance.set_enabled(match edge {
        Some((avance, _)) => avance as i32,
        None => {
            let apres = apres && navigateur.as_ref().is_some_and(|n| n.can_go_back() == 0);
            etat(navigateur.as_ref().map(|n| n.can_go_forward())) | apres as i32
        }
    });

    // Ce qu'on tape dans une page interne part sous Tor : « Direct » y serait trompeur.
    let choisi = ETAT.with_borrow(|e| e.onglets.get(e.actif).is_some_and(|o| o.direct));
    let espace = match contexte {
        Contexte::Comptes if url.starts_with("naviguateur://") && !choisi => "Local".into(),
        Contexte::Comptes => match (edge, &instance().profil) {
            (Some((_, nom)), _) => format!("{nom}, par le moteur d'Edge"),
            (None, Some(profil)) => format!("Direct ({profil})"),
            (None, None) => "Direct".into(),
        },
        Contexte::Ephemere => "Éphémère".into(),
        Contexte::Assistant => "Claude, sans compte".into(),
        Contexte::Tor => match ETAT.with_borrow(|e| e.tor.clone()) {
            Some(EtatTor::Pret) => "Tor".into(),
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
    let web = contexte == Contexte::Comptes && adresse::externe(&url).is_some();
    let garde = web && donnees::avec(|s| s.est_favori(&url)) == Some(true);
    ui.favori.set_enabled(web as i32);
    let (etoile, encre, nom) = if garde {
        (
            Icone::EtoilePleine,
            Teinte::Direct,
            "Retirer du tableau de bord (Ctrl+D)",
        )
    } else {
        (
            Icone::Etoile,
            Teinte::Discret,
            "Ajouter au tableau de bord (Ctrl+D)",
        )
    };
    let champ = Teinte::Champ;
    let peinture = habillage::peinture_icone(&ui.favori, etoile, ICONE, champ, encre);
    habillage::animer(std::slice::from_ref(&ui.favori), Rc::new(peinture));
    ui.favori.set_accessible_name(Some(&nom.into()));
    ui.favori.set_tooltip_text(Some(&nom.into()));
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

/// Actions de la page affichée : elles vont à l'instance qui la possède.
fn de_la_page(action: Action) -> bool {
    use Action::*;
    matches!(
        action,
        FermerOnglet
            | Adresse
            | Recharger
            | Retour
            | Avance
            | Chercher
            | ChercherSuivant
            | ChercherPrecedent
            | FinRecherche
            | Agrandir
            | Reduire
            | TailleNormale
            | Imprimer
    )
}

/// Actions qui concernent toute la fenêtre, ou Comptes seul.
fn de_la_fenetre(action: Action) -> bool {
    use Action::*;
    matches!(
        action,
        Suivant
            | Precedent
            | NouvelOnglet
            | Profils
            | NouvelEphemere
            | Historique
            | Telechargements
            | MotsDePasse
            | EnregistrerMotDePasse
            | RemplirMotDePasse
            | Reglages
            | Assistant
            | Extensions
    )
}

/// Rend vrai si l'action concernait la page d'Edge affichée.
fn agir_dans_edge(action: Action) -> bool {
    let Some(retour) = avec_edge(|edge| edge.retour) else {
        return false;
    };
    match action {
        Action::Retour if retour => avec_edge(|edge| edge.ordonner("retour")),
        Action::Retour if revenir_de_l_actif() => Some(()),
        Action::Retour => {
            quitter_edge(ETAT.with_borrow(|e| e.actif));
            focus_page();
            Some(())
        }
        Action::Avance => avec_edge(|edge| edge.ordonner("avance")),
        Action::Recharger => avec_edge(|edge| edge.ordonner("recharger")),
        Action::Chercher
        | Action::ChercherSuivant
        | Action::ChercherPrecedent
        | Action::Agrandir
        | Action::Reduire
        | Action::TailleNormale
        | Action::Imprimer => {
            statut("Cette commande n'existe pas encore avec le moteur d'Edge.");
            Some(())
        }
        _ => None,
    }
    .is_some()
}

fn agir(action: Action) {
    if instance().greffe && de_la_fenetre(action) {
        return greffe::dire(Nouvelle::Agir(action as i32));
    }
    if onglet_tor().is_some() && de_la_page(action) {
        greffe::ordonner(Ordre::Agir(action as i32));
        return greffe::rendre_clavier();
    }
    if agir_dans_edge(action) {
        return;
    }
    match action {
        Action::NouvelOnglet => nouvel_onglet(Contexte::principal(), None, String::new()),
        Action::NouvelEphemere => match instance().espace {
            Espace::Comptes => nouvel_onglet(Contexte::Ephemere, None, String::new()),
            Espace::Tor => nouvel_onglet(Contexte::Tor, None, String::new()),
        },
        Action::OngletComptes => {
            nouvel_onglet(Contexte::Comptes, None, String::new());
            marquer_dernier(|onglet| onglet.direct = true);
        }
        Action::AutreEspace => ouvrir_espace(autre_espace(), None),
        Action::ReglerBascule => {
            let mut reglages = reglages::lire(&instance().racine);
            reglages.bascule = match reglages.bascule {
                Bascule::Demander => Bascule::Compte,
                Bascule::Compte => Bascule::Tor,
                Bascule::Tor => Bascule::Demander,
            };
            enregistrer(&reglages);
            if let Some(ui) = interface() {
                nommer_reglage(&ui.reglage);
                ui.barre_outils.layout();
            }
        }
        Action::OuvrirCompte => repondre(true),
        Action::ResterTor => repondre(false),
        Action::Toujours => {
            ETAT.with_borrow_mut(|e| {
                if let Some(question) = &mut e.question {
                    question.toujours = !question.toujours;
                }
            });
            if let Some(ui) = interface() {
                nommer_toujours(&ui);
                colorer_toujours(&ui);
            }
        }
        Action::AnnulerQuestion => {
            fermer_question();
            focus_page();
        }
        Action::Minimiser | Action::Maximiser | Action::FermerFenetre => {
            let Some(ui) = interface() else { return };
            match action {
                Action::Minimiser => ui.fenetre.minimize(),
                Action::FermerFenetre => ui.fenetre.close(),
                _ if ui.fenetre.is_maximized() == 1 => ui.fenetre.restore(),
                _ => ui.fenetre.maximize(),
            }
        }
        Action::FermerOnglet => {
            if let Some(navigateur) = navigateur_actif() {
                fermer_page(&navigateur, false);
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
                if navigateur.can_go_back() == 1 {
                    vouloir("");
                    navigateur.go_back();
                } else if !page_gardee(&navigateur, false) {
                    revenir_de_l_actif();
                }
            }
        }
        Action::Avance => {
            // Sans page où aller, `voulue` resterait et laisserait le lien suivant en direct.
            if let Some(navigateur) = navigateur_actif() {
                if navigateur.can_go_forward() == 1 {
                    vouloir("");
                    navigateur.go_forward();
                } else if navigateur.can_go_back() == 0 {
                    page_gardee(&navigateur, true);
                }
            }
        }
        Action::Favori => {
            let trouve = ETAT.with_borrow(|e| {
                let onglet = e.onglets.get(e.actif)?;
                (onglet.contexte == Contexte::Comptes).then(|| onglet.titre.clone())
            });
            let url = url_active();
            if let (Some(titre), Some(url)) = (trouve, adresse::externe(&url)) {
                match donnees::avec(|s| s.basculer_favori(&url, &titre)) {
                    Some(true) => {
                        statut("Ajouté au tableau de bord, sur la page de nouvel onglet.");
                        garder_icone(ETAT.with_borrow(|e| e.actif));
                    }
                    Some(false) => statut("Retiré du tableau de bord."),
                    None => statut("Site non enregistré : la base est indisponible."),
                }
                rafraichir();
            }
        }
        Action::Historique => page_interne("historique"),
        Action::Telechargements => page_interne("telechargements"),
        Action::MotsDePasse => page_interne("motsdepasse"),
        Action::EnregistrerMotDePasse => coffre::demander(false),
        Action::RemplirMotDePasse => coffre::demander(true),
        Action::Profils => page_interne("profils"),
        Action::Reglages => page_interne("reglages"),
        Action::MenuReglages => ouvrir_menu_reglages(),
        Action::Extensions => extensions::gerer(),
        Action::MenuExtensions => ouvrir_menu_extensions(),
        Action::Groupes => groupes::ouvrir_menu(),
        Action::FinGroupe => {
            groupes::finir_edition();
            focus_page();
        }
        Action::Menu => ouvrir_menu(),
        Action::Assistant => page_interne("assistant"),
        Action::AssistantAutoriser => assistant::repondre(true),
        Action::AssistantRefuser => assistant::repondre(false),
        Action::AssistantArreter => assistant::couper_acces(),
        Action::Chercher => {
            if let Some(ui) = interface() {
                ui.recherche.set_visible(1);
                disposer(&ui);
                ui.texte_recherche.request_focus();
                ui.texte_recherche.select_all(0);
            }
        }
        Action::ChercherSuivant => chercher(true, true),
        Action::ChercherPrecedent => chercher(false, true),
        Action::FinRecherche => {
            fermer_recherche();
            focus_page();
        }
        Action::Agrandir => zoomer(ZoomCommand::IN),
        Action::Reduire => zoomer(ZoomCommand::OUT),
        Action::TailleNormale => zoomer(ZoomCommand::RESET),
        Action::Imprimer => {
            if let Some(hote) = navigateur_actif().and_then(|n| n.host()) {
                hote.print();
            }
        }
        Action::AnnulerTelechargement => telechargements::annuler(),
        Action::Suivant | Action::Precedent => {
            // Les onglets d'un groupe replié sont sautés.
            let voisin = ETAT.with_borrow(|e| {
                let total = e.onglets.len();
                let pas = if matches!(action, Action::Suivant) {
                    1
                } else {
                    total.saturating_sub(1)
                };
                (1..total)
                    .map(|n| (e.actif + n * pas) % total)
                    .find(|i| e.dans_la_barre(&e.onglets[*i]))
            });
            if let Some(voisin) = voisin {
                activer(voisin);
                focus_page();
            }
        }
    }
}

/// Après un réveil, CEF ne connaît plus les pages d'avant ni d'après. `replace` évite que la page
/// quittée s'ajoute à son historique : elle passe de l'autre côté du nôtre. Rend faux sans page.
fn page_gardee(navigateur: &Browser, suivante: bool) -> bool {
    let quittee = adresse::externe(&url_affichee(Some(navigateur)));
    let url = ETAT.with_borrow_mut(|e| {
        let actif = e.actif;
        let onglet = e.onglets.get_mut(actif)?;
        let (source, autre) = if suivante {
            (&mut onglet.apres, &mut onglet.avant)
        } else {
            (&mut onglet.avant, &mut onglet.apres)
        };
        let url = source.pop()?;
        autre.extend(quittee);
        Some(url)
    });
    if let (Some(url), Some(cadre)) = (url, navigateur.main_frame()) {
        vouloir(&url);
        // Une URL normalisée ne contient pas de guillemet double.
        let code = format!("location.replace(\"{}\")", url.replace('\\', "%5C"));
        cadre.execute_java_script(Some(&code.as_str().into()), None, 0);
        return true;
    }
    false
}

fn zoomer(commande: ZoomCommand) {
    if let Some(hote) = navigateur_actif().and_then(|n| n.host()) {
        hote.zoom(commande);
    }
}

fn page_interne(nom: &str) {
    if instance().espace == Espace::Comptes {
        let url = format!("{SCHEMA}://{nom}/");
        nouvel_onglet(Contexte::Comptes, Some(url), String::new());
    }
}

// --- Recherche dans la page ---

fn chercher(avant: bool, suite: bool) {
    let Some(ui) = interface() else { return };
    let Some(hote) = navigateur_actif().and_then(|n| n.host()) else {
        return;
    };
    let texte = CefString::from(&ui.texte_recherche.text());
    if texte.to_string().is_empty() {
        hote.stop_finding(1);
        ui.resultat.set_text(Some(&"".into()));
    } else {
        hote.find(Some(&texte), avant as i32, 0, suite as i32);
    }
}

pub fn resultat_recherche(navigateur: Option<&mut Browser>, rang: i32, total: i32) {
    let Some(ui) = interface() else { return };
    if ui.recherche.is_visible() == 0
        || indice_de(navigateur) != Some(ETAT.with_borrow(|e| e.actif))
    {
        return;
    }
    let texte = match total {
        0 => "Aucun résultat".into(),
        _ if rang < 1 => format!("{total} trouvés"),
        _ => format!("{rang} sur {total}"),
    };
    ui.resultat.set_text(Some(&texte.as_str().into()));
    ui.recherche.layout();
}

fn fermer_recherche() {
    let Some(ui) = interface() else { return };
    if ui.recherche.is_visible() == 0 {
        return;
    }
    if let Some(hote) = navigateur_actif().and_then(|n| n.host()) {
        hote.stop_finding(1);
    }
    ui.recherche.set_visible(0);
    ui.resultat.set_text(Some(&"".into()));
    disposer(&ui);
}

// --- Menu principal ---

fn ouvrir_menu() {
    let Some(ui) = interface() else { return };
    let Some(menu) = habillage::menu(&mut MenuPrincipal::new()) else {
        return;
    };
    let ajouter = |nom: &str, action: Action| ajouter_au_menu(&menu, nom, action);
    ajouter("Nouvel onglet", Action::NouvelOnglet);
    // Dans la fenêtre commune, un nouvel onglet part déjà sous Tor.
    match instance().espace {
        Espace::Comptes if greffe::possible() => {}
        Espace::Comptes => ajouter("Fenêtre Tor", Action::AutreEspace),
        Espace::Tor if instance().greffe => {
            ajouter("Nouvel onglet en connexion directe", Action::AutreEspace);
        }
        Espace::Tor => ajouter("Fenêtre Comptes", Action::AutreEspace),
    }
    if instance().espace == Espace::Comptes {
        ajouter("Nouvel onglet en connexion directe", Action::OngletComptes);
    }
    // Dans la fenêtre commune, le menu est le même quel que soit l'onglet affiché.
    let complet = instance().espace == Espace::Comptes || instance().greffe;
    if complet {
        ajouter("Nouvel onglet éphémère", Action::NouvelEphemere);
        menu.add_separator();
        ajouter(
            "Enregistrer un mot de passe pour ce site",
            Action::EnregistrerMotDePasse,
        );
        ajouter("Remplir le mot de passe", Action::RemplirMotDePasse);
    }
    menu.add_separator();
    ajouter("Rechercher dans la page", Action::Chercher);
    ajouter("Agrandir", Action::Agrandir);
    ajouter("Réduire", Action::Reduire);
    ajouter("Taille normale", Action::TailleNormale);
    ajouter("Imprimer", Action::Imprimer);
    deplier_menu(&ui, menu, &View::from(&ui.menu), true);
}

fn ouvrir_menu_reglages() {
    let Some(ui) = interface() else { return };
    let Some(menu) = habillage::menu(&mut MenuPrincipal::new()) else {
        return;
    };
    for (nom, action) in [
        ("Historique", Action::Historique),
        ("Téléchargements", Action::Telechargements),
        ("Mots de passe (expérimental)", Action::MotsDePasse),
        ("Extensions", Action::Extensions),
        ("Profils", Action::Profils),
        ("Claude", Action::Assistant),
    ] {
        ajouter_au_menu(&menu, nom, action);
    }
    menu.add_separator();
    ajouter_au_menu(&menu, "Tous les réglages", Action::Reglages);
    deplier_menu(&ui, menu, &View::from(&ui.regler), true);
}

/// Les extensions installées, chacune avec sa petite fenêtre.
fn ouvrir_menu_extensions() {
    let Some(ui) = interface() else { return };
    let liste = extensions::a_montrer();
    let Some(menu) = habillage::menu(&mut MenuExtensions::new(liste.clone())) else {
        return;
    };
    for (rang, extension) in liste.iter().enumerate() {
        menu.add_item(
            rang as i32 + 1,
            Some(&nettoyer(&extension.nom, 60).as_str().into()),
        );
    }
    menu.add_separator();
    menu.add_item(liste.len() as i32 + 1, Some(&"Gérer les extensions".into()));
    deplier_menu(&ui, menu, &View::from(&ui.extensions), true);
}

wrap_menu_model_delegate! {
    struct MenuExtensions {
        liste: Vec<Extension>,
    }

    impl MenuModelDelegate {
        fn execute_command(
            &self,
            _menu: Option<&mut MenuModel>,
            commande: i32,
            _drapeaux: EventFlags,
        ) {
            match self.liste.get(commande as usize - 1) {
                Some(extension) => montrer_extension(extension),
                None => extensions::gerer(),
            }
        }

        fn menu_closed(&self, _menu: Option<&mut MenuModel>) {
            menu_ferme();
        }
    }
}

fn montrer_extension(extension: &Extension) {
    let Some(ui) = interface() else { return };
    let direct = ETAT.with_borrow(|e| {
        let onglet = e.onglets.get(e.actif);
        onglet.is_some_and(|o| o.contexte == Contexte::Comptes && o.edge.is_none())
    });
    if !direct {
        return statut("Les extensions ne marchent que dans les onglets en connexion directe.");
    }
    let cadre = ui.extensions.bounds_in_screen();
    let ancre = Point {
        x: cadre.x + cadre.width,
        y: cadre.y + cadre.height + 4,
    };
    extensions::montrer(&extension.popup, ancre);
}

/// Montre le bouton des extensions s'il y en a.
pub fn extensions_changees() {
    if let Some(ui) = interface()
        && instance().espace == Espace::Comptes
    {
        let presentes = !extensions::a_montrer().is_empty();
        ui.extensions.set_visible(presentes as i32);
        ui.barre_outils.layout();
    }
}

/// Page d'une extension, comme ses réglages : seul l'espace Comptes a des extensions.
pub fn page_d_extension(url: &str) {
    if instance().espace == Espace::Comptes {
        nouvel_onglet(Contexte::Comptes, Some(url.into()), String::new());
    }
}

fn ajouter_au_menu(menu: &MenuModel, nom: &str, action: Action) {
    let id = action as i32 + 1;
    menu.add_item(id, Some(&nom.into()));
    if let Some((_, touche, maj, ctrl, alt)) =
        RACCOURCIS.into_iter().find(|r| r.0 as i32 == action as i32)
    {
        menu.set_accelerator(id, touche, maj as i32, ctrl as i32, alt as i32);
    }
}

/// Sous ce bouton, aligné à droite ou à gauche.
fn deplier_menu(ui: &Interface, mut menu: MenuModel, bouton: &View, a_droite: bool) {
    let cadre = bouton.bounds_in_screen();
    let coin = Point {
        x: cadre.x + if a_droite { cadre.width } else { 0 },
        y: cadre.y + cadre.height,
    };
    let ancre = if a_droite {
        MenuAnchorPosition::TOPRIGHT
    } else {
        MenuAnchorPosition::TOPLEFT
    };
    ETAT.with_borrow_mut(|e| e.menu = true);
    prendre_clavier_a_tor(ui);
    ui.fenetre.show_menu(Some(&mut menu), Some(&coin), ancre);
}

/// Une page Tor affichée a le clavier : un champ ou un menu de cette fenêtre-ci doit le lui prendre.
fn prendre_clavier_a_tor(ui: &Interface) {
    if onglet_tor().is_some() {
        greffe::lacher_clavier();
        ui.fenetre.activate();
    }
}

/// À appeler dans `menu_closed` des menus ouverts par `deplier_menu`.
fn menu_ferme() {
    ETAT.with_borrow_mut(|e| e.menu = false);
    // Pas tout de suite : la commande choisie peut suivre la fermeture.
    post_task(ThreadId::UI, Some(&mut RendreClavier::new()));
}

wrap_task! {
    struct RendreClavier {}

    impl Task {
        fn execute(&self) {
            // Sous Windows, le clic qui ouvre un menu active d'abord la fenêtre. Rendre le clavier
            // avant la fin du clic refermerait ce menu.
            if greffe::clic_en_cours() {
                let mut suite = RendreClavier::new();
                post_delayed_task(ThreadId::UI, Some(&mut suite), 50);
            } else if onglet_tor().is_some() && !clavier_occupe() {
                greffe::rendre_clavier();
            }
        }
    }
}

/// Un menu ou le nom d'un groupe garde le clavier, même au-dessus d'une page Tor.
fn clavier_occupe() -> bool {
    ETAT.with_borrow(|e| e.menu) || groupes::en_edition()
}

wrap_menu_model_delegate! {
    struct MenuPrincipal {}

    impl MenuModelDelegate {
        fn execute_command(
            &self,
            _menu: Option<&mut MenuModel>,
            commande: i32,
            _drapeaux: EventFlags,
        ) {
            if let Some(action) = TOUTES.iter().find(|a| **a as i32 + 1 == commande) {
                agir(*action);
            }
        }

        fn menu_closed(&self, _menu: Option<&mut MenuModel>) {
            menu_ferme();
        }
    }
}

fn valider_adresse() {
    let Some(ui) = interface() else { return };
    aller(&CefString::from(&ui.adresse.text()).to_string());
}

/// Ouvre ce que l'utilisateur a tapé, dans la barre d'adresse ou au centre d'un nouvel onglet.
fn aller(saisie: &str) {
    let Some(url) = adresse::interpreter(saisie) else {
        return;
    };
    statut("");
    if vue_active().is_some_and(|(_, contexte)| contexte == Contexte::Assistant) {
        return statut("Cet onglet est à Claude. Ouvrez le vôtre pour aller ailleurs.");
    }
    if instance().espace == Espace::Tor {
        let reglages = reglages::lire(&instance().racine);
        if bascule::service(&url, &reglages).is_some()
            && bascule::choix(&url, &reglages) != Bascule::Tor
        {
            passer_en_direct(ETAT.with_borrow(|e| e.actif), &url);
            return rafraichir();
        }
    }
    let choisi = ETAT.with_borrow(|e| {
        let onglet = e.onglets.get(e.actif);
        onglet.is_none_or(|o| o.direct || o.contexte != Contexte::Comptes)
    });
    if !choisi && part_sous_tor(&url, &url_active()) {
        partir_sous_tor(&url);
        return rafraichir();
    }
    if !edge::concerne(&url) {
        quitter_edge(ETAT.with_borrow(|e| e.actif));
    }
    vouloir(&url);
    if let Some((vue, _)) = vue_active() {
        if let Some(cadre) = vue.browser().and_then(|n| n.main_frame()) {
            cadre.load_url(Some(&url.as_str().into()));
        }
        vue.request_focus();
    }
}

// --- Onglets de Claude ---

/// En arrière-plan : la page affichée et le clavier restent à l'utilisateur. Rend son numéro.
pub fn ouvrir_assistant() -> Option<i32> {
    let ui = interface()?;
    if ETAT.with_borrow(|e| e.fermeture) {
        return None;
    }
    let vue = creer_vue(Contexte::Assistant, "about:blank")?;
    let numero = ETAT.with_borrow_mut(|e| {
        e.numerotes += 1;
        e.numerotes
    });
    // La taille d'une page visible : la garde refuse de cliquer sur ce qui n'a pas de place.
    let mut cadre = ui.zone.bounds();
    (cadre.x, cadre.y) = (0, 0);
    inserer(
        numero,
        Some(vue.clone()),
        Contexte::Assistant,
        String::new(),
    )?;
    vue.set_bounds(Some(&cadre));
    vue.set_visible(0);
    disposer(&ui);
    Some(numero)
}

fn indice_assistant(numero: i32) -> Option<usize> {
    ETAT.with_borrow(|e| {
        e.onglets
            .iter()
            .position(|o| o.contexte == Contexte::Assistant && o.numero == numero)
    })
}

pub fn navigateur_assistant(numero: i32) -> Option<Browser> {
    let indice = indice_assistant(numero)?;
    ETAT.with_borrow(|e| e.onglets[indice].navigateur())
}

pub fn numero_assistant(navigateur: Option<&mut Browser>) -> Option<i32> {
    let indice = indice_de(navigateur)?;
    ETAT.with_borrow(|e| {
        let onglet = &e.onglets[indice];
        (onglet.contexte == Contexte::Assistant).then_some(onglet.numero)
    })
}

/// Ferme cet onglet de Claude, ou tous, avec leurs cookies.
pub fn fermer_assistant(numero: Option<i32>) {
    let (seuls, fermeture) = ETAT.with_borrow(|e| {
        let seuls = e.onglets.iter().all(|o| o.contexte == Contexte::Assistant);
        (seuls && !e.onglets.is_empty(), e.fermeture)
    });
    // Sans autre onglet, la fenêtre se fermerait avec eux.
    if seuls && !fermeture {
        nouvel_onglet(Contexte::principal(), None, String::new());
    }
    while let Some(indice) = ETAT.with_borrow(|e| {
        e.onglets.iter().position(|o| {
            o.contexte == Contexte::Assistant && numero.is_none_or(|numero| o.numero == numero)
        })
    }) {
        retirer(indice);
    }
    if numero.is_none() {
        let contexte = ETAT.with_borrow_mut(|e| e.assistant.take());
        drop(contexte);
    }
}

/// `texte` : ce que Claude fait ou demande, ou `None` hors session. `question` : attend une réponse,
/// avec le texte entier à vérifier s'il y en a un.
pub fn montrer_assistant(texte: Option<&str>, question: Option<Option<&str>>) {
    let Some(ui) = interface() else { return };
    if question.is_some() {
        quitter_plein_ecran(&ui);
        // L'onglet Tor a sa propre barre : la nôtre dirait « Comptes » au-dessus de sa page.
        ui.barre_outils.set_visible(onglet_tor().is_none() as i32);
    }
    if let Some(texte) = texte {
        let texte = nettoyer(texte, 220).as_str().into();
        ui.texte_assistant.set_text(Some(&texte));
        ui.texte_assistant.set_accessible_name(Some(&texte));
    }
    let detail = question.flatten();
    ui.detail_assistant
        .set_text(Some(&detail.unwrap_or_default().into()));
    ui.detail_assistant.select_range(Some(&Range::default()));
    ui.detail_assistant.set_visible(detail.is_some() as i32);
    ui.accords_assistant.set_visible(question.is_some() as i32);
    ui.assistant.set_visible(texte.is_some() as i32);
    colorer();
    disposer(&ui);
}

// --- Événements venus des pages ---

pub fn adresse_changee(navigateur: Option<&mut Browser>, url: String) {
    let mut navigateur = navigateur.cloned();
    if let Some(indice) = indice_de(navigateur.as_mut()) {
        changer_hote(indice, &url);
    }
    // La page vide de `depuis_lien` n'est qu'une étape.
    if let Some(indice) = indice_de(navigateur.as_mut())
        && adresse::externe(&url).is_some()
    {
        let contexte = ETAT.with_borrow_mut(|e| {
            let onglet = &mut e.onglets[indice];
            onglet.voulue = None;
            onglet.contexte
        });
        if contexte == Contexte::Comptes {
            donnees::avec(|s| s.visiter(&url, ""));
            compte::adresse_changee(&url);
            groupes::garder();
        }
        if ETAT.with_borrow(|e| e.actif) == indice {
            fermer_question();
        }
    }
    chargement_change(navigateur.as_mut());
    statut("");
}

pub fn chargement_change(navigateur: Option<&mut Browser>) {
    let mut navigateur = navigateur.cloned();
    let Some(indice) = indice_de(navigateur.as_mut()) else {
        return;
    };
    let url = adresse::externe(&url_affichee(navigateur.as_ref()));
    if let (Some(url), Some(navigateur)) = (url, &navigateur)
        && navigateur.is_loading() == 0
    {
        // Ici plutôt que dans `adresse_changee` : CEF n'y donne pas l'adresse d'une page en erreur.
        let numero = ETAT.with_borrow(|e| e.onglets[indice].numero);
        greffe::dire(Nouvelle::Adresse(numero, url.clone()));
        // Une seule fois, et pas sur une autre page, comme celle d'une session expirée.
        let position = ETAT.with_borrow_mut(|e| {
            let onglet = &mut e.onglets[indice];
            let position = std::mem::take(&mut onglet.position);
            (position > 0 && onglet.veille == url).then_some(position)
        });
        if let Some(position) = position {
            veille::defiler(navigateur, position);
        }
    }
    if ETAT.with_borrow(|e| e.actif) == indice {
        rafraichir();
    }
}

pub fn titre_change(navigateur: Option<&mut Browser>, titre: String) {
    let mut navigateur = navigateur.cloned();
    let Some(indice) = indice_de(navigateur.as_mut()) else {
        return;
    };
    let contexte = ETAT.with_borrow_mut(|e| {
        e.onglets[indice].titre.clone_from(&titre);
        e.onglets[indice].contexte
    });
    if contexte == Contexte::Comptes {
        donnees::avec(|s| s.titrer(&url_affichee(navigateur.as_ref()), &titre));
    }
    etiqueter(indice);
}

/// Écrit le titre d'un onglet sur son bouton.
fn etiqueter(indice: usize) {
    let trouve = ETAT.with_borrow(|e| {
        let o = e.onglets.get(indice)?;
        let boutons = (o.bouton.clone(), o.fermer.clone());
        let veille = o.vue.is_none() && !o.distant();
        Some((boutons, o.titre.clone(), o.contexte, veille, o.numero))
    });
    let Some(((bouton, fermer), titre, contexte, veille, numero)) = trouve else {
        return;
    };
    greffe::dire(Nouvelle::Onglet(numero, titre.clone()));
    let mut prefixe = String::new();
    match contexte {
        Contexte::Ephemere => prefixe.push_str("[Éph.] "),
        Contexte::Assistant => prefixe.push_str("[Claude] "),
        _ => {}
    }
    if veille {
        prefixe.push_str("[Veille] ");
    }
    let court = format!("{prefixe}{}", nettoyer(&titre, 40));
    bouton.set_text(Some(&court.as_str().into()));
    // Le dessin du trajet ne se lit pas à voix haute.
    let tor = if contexte == Contexte::Tor {
        "Tor "
    } else {
        ""
    };
    let complet: CefString = format!("Onglet {tor}{prefixe}{}", nettoyer(&titre, 200))
        .as_str()
        .into();
    bouton.set_tooltip_text(Some(&complet));
    bouton.set_accessible_name(Some(&complet));
    let nom: CefString = format!("Fermer l'onglet {}", nettoyer(&titre, 200))
        .as_str()
        .into();
    fermer.set_accessible_name(Some(&nom));
    if let Some(ui) = interface() {
        ui.barre_onglets.layout();
    }
}

pub fn plein_ecran(navigateur: Option<&mut Browser>, actif: bool) {
    let Some(ui) = interface() else { return };
    let mut navigateur = navigateur.cloned();
    // Le bouton d'arrêt doit rester visible.
    if actif && numero_assistant(navigateur.as_mut()).is_some() {
        if let Some(hote) = navigateur.and_then(|n| n.host()) {
            hote.exit_fullscreen(1);
        }
        return;
    }
    // Un onglet en arrière-plan ne peut pas masquer l'interface.
    if actif && indice_de(navigateur.as_mut()) != Some(ETAT.with_borrow(|e| e.actif)) {
        return;
    }
    ui.barre_onglets.set_visible(!actif as i32);
    ui.barre_outils.set_visible(!actif as i32);
    if instance().greffe {
        ui.barre_onglets.set_visible(0);
        greffe::dire(Nouvelle::PleinEcran(actif));
    } else {
        ui.fenetre.set_fullscreen(actif as i32);
    }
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

/// L'avis qui précède une fermeture vaut dix secondes, et l'avancement ne doit pas le recouvrir.
pub fn fermeture_annoncee() -> bool {
    ETAT.with_borrow(|e| {
        e.prevenu
            .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
    })
}

/// Fermer interrompt un téléchargement : il faut le demander deux fois.
fn confirmer_fermeture() -> bool {
    if fermeture_annoncee() {
        return true;
    }
    ETAT.with_borrow_mut(|e| e.prevenu = Some(Instant::now()));
    statut("Un téléchargement est en cours. Fermez encore une fois pour l'interrompre.");
    false
}

/// `force` : page cachée, quittée depuis longtemps. Sa question « Quitter ce site ? » ne se verrait pas.
fn fermer_page(navigateur: &Browser, force: bool) {
    // Une fermeture de la fenêtre a pu être refusée par une page : elle ne vaut plus.
    ETAT.with_borrow_mut(|e| e.fermeture = false);
    if telechargements::en_cours_dans(navigateur.identifier()) && !confirmer_fermeture() {
        return;
    }
    if let Some(hote) = navigateur.host() {
        hote.close_browser(force as i32);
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
    ui.annuler.set_visible(telechargements::en_cours() as i32);
    ui.pied.set_visible(!message.is_empty() as i32);
    disposer(&ui);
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
    let id = navigateur.as_ref().map(|n| n.identifier());
    let indice = indice_de(navigateur);
    let (contexte, origine, voulue) = ETAT.with_borrow(|e| match indice {
        Some(i) => {
            let o = &e.onglets[i];
            (o.contexte, o.origine.clone(), o.voulue.clone())
        }
        None => (Contexte::principal(), String::new(), None),
    });
    // Un onglet tout neuf n'est pas encore dans la liste : `OuvrirEdge` revérifie.
    if contexte == Contexte::Comptes
        && !nouvel_onglet
        && let Some(id) = id
        && let accord = edge::accord(cible)
        && (accord.is_some() || edge::concerne(cible))
    {
        if accord.is_some() {
            let mut reglages = reglages::lire(&instance().racine);
            let service = video::pour_edge(accord.as_deref().unwrap_or_default());
            reglages.edge.extend(service.map(|s| s.nom.to_string()));
            enregistrer(&reglages);
        }
        let url = accord.unwrap_or_else(|| cible.into());
        post_task(ThreadId::UI, Some(&mut OuvrirEdge::new(id, url)));
        return true;
    }
    if let Some(saisie) = donnees::saisie_au_centre(&affichee, cible) {
        if indice == Some(ETAT.with_borrow(|e| e.actif)) {
            post_task(ThreadId::UI, Some(&mut Aller::new(saisie)));
        }
        return true;
    }
    // Un site du tableau de bord ou une ligne de l'historique est un choix de l'utilisateur, comme
    // une adresse tapée.
    if contexte == Contexte::Comptes && affichee.starts_with("naviguateur://") {
        let tor = part_sous_tor(cible, "") && donnees::avec(|s| s.sous_tor(cible)) == Some(true);
        if tor {
            sortir_sous_tor(cible, nouvel_onglet);
        }
        return tor;
    }
    let site_affiche = adresse::externe(&affichee).is_some();
    let source = if site_affiche { affichee } else { origine };
    let reglages = reglages::lire(&instance().racine);
    match contexte {
        // Pour Claude, `assistant::navigation` a déjà décidé.
        Contexte::Ephemere | Contexte::Assistant => false,
        Contexte::Comptes => {
            let sort = voulue.is_none()
                && bascule::quitte_comptes(&source, site_affiche, cible, &reglages);
            if sort {
                let ailleurs = indice != Some(ETAT.with_borrow(|e| e.actif));
                sortir_sous_tor(cible, nouvel_onglet || ailleurs);
            }
            sort
        }
        Contexte::Tor => {
            match bascule::depuis_tor(&source, cible, clic, voulue.as_deref(), &reglages) {
                Decision::Continuer => return false,
                Decision::Refuser => statut("Adresse refusée : elle ne passerait pas par Tor."),
                Decision::Compte => match indice.filter(|_| !nouvel_onglet) {
                    Some(indice) => passer_en_direct(indice, cible),
                    None => ouvrir_espace(Espace::Comptes, Some(cible)),
                },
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
                                toujours: false,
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

fn sortir_sous_tor(url: &str, nouvel_onglet: bool) {
    if nouvel_onglet {
        ouvrir_espace(Espace::Tor, Some(url));
    } else {
        post_task(ThreadId::UI, Some(&mut SousTor::new(url.into())));
    }
}

/// L'onglet Tor mène à un service : la page en direct prend sa place dans la fenêtre commune.
fn passer_en_direct(indice: usize, url: &str) {
    if !instance().greffe {
        return ouvrir_espace(Espace::Comptes, Some(url));
    }
    taire(indice, true);
    let numero = ETAT.with_borrow(|e| e.onglets[indice].numero);
    greffe::dire(Nouvelle::Passage(numero, url.into()));
}

/// Une page quittée ne joue plus de son. Elle reste chargée pour « Retour ».
fn taire(indice: usize, oui: bool) {
    let navigateur = ETAT.with_borrow_mut(|e| {
        let onglet = e.onglets.get_mut(indice)?;
        onglet.cache = oui;
        onglet.navigateur()
    });
    let Some(navigateur) = navigateur else { return };
    if let Some(hote) = navigateur.host() {
        hote.set_audio_muted(oui as i32);
    }
    if oui && let Some(cadre) = navigateur.main_frame() {
        let code = "document.querySelectorAll('video,audio').forEach((m) => m.pause())";
        cadre.execute_java_script(Some(&code.into()), None, 0);
    }
}

/// `haut` prend la place de `bas` dans la barre. `bas` reste caché dessous.
fn superposer(haut: Cle, bas: Cle) {
    let fait = ETAT.with_borrow_mut(|e| {
        let (de, vers) = (e.place(haut)?, e.place(bas)?);
        e.onglets[de].dessous = Some(bas);
        deplacer(e, de, vers);
        e.place(bas)
    });
    let (Some(indice), Some(ui)) = (fait, interface()) else {
        return;
    };
    taire(indice, true);
    annoncer_dessous(haut);
    groupes::replacer(&ui);
    ajuster_onglets(&ui);
}

/// Met l'onglet `de` juste avant l'onglet `vers`, dans son groupe.
fn deplacer(e: &mut Etat, de: usize, vers: usize) {
    let actif = e.onglets.get(e.actif).map(Onglet::cle);
    e.onglets[de].groupe = e.onglets[vers].groupe;
    let onglet = e.onglets.remove(de);
    e.onglets.insert(vers - (de < vers) as usize, onglet);
    e.actif = actif.and_then(|cle| e.place(cle)).unwrap_or(e.actif);
}

/// L'instance Tor doit savoir que « Retour » mène hors d'elle.
fn annoncer_dessous((distant, numero): Cle) {
    if distant {
        greffe::ordonner(Ordre::Precedente(numero));
    }
}

fn revenir_de_l_actif() -> bool {
    let cle = ETAT.with_borrow(|e| {
        let onglet = e.onglets.get(e.actif)?;
        onglet.dessous.map(|_| onglet.cle())
    });
    let Some(cle) = cle else { return false };
    if instance().greffe {
        taire(ETAT.with_borrow(|e| e.actif), true);
        greffe::dire(Nouvelle::Retour(cle.1));
    } else {
        // Pas tout de suite : le bouton ou la page qui le demande peut disparaître.
        post_task(ThreadId::UI, Some(&mut Revenir::new(cle.1)));
    }
    true
}

wrap_task! {
    struct Revenir {
        numero: i32,
    }

    impl Task {
        fn execute(&self) {
            revenir((false, self.numero));
        }
    }
}

/// « Retour » vers l'autre espace : la page d'avant reprend sa place, et `haut` se ferme.
fn revenir(haut: Cle) {
    let bas = ETAT.with_borrow_mut(|e| {
        let vers = e.place(haut)?;
        let bas = e.onglets[vers].dessous.take()?;
        let de = e.place(bas)?;
        deplacer(e, de, vers);
        Some(bas)
    });
    let (Some(bas), Some(ui)) = (bas, interface()) else {
        return;
    };
    if let Some(indice) = ETAT.with_borrow(|e| e.place(bas)) {
        taire(indice, false);
    }
    groupes::replacer(&ui);
    if let Some(indice) = ETAT.with_borrow(|e| e.place(bas)) {
        activer(indice);
        focus_page();
    }
    fermer_onglet(haut.1, haut.0, true);
}

wrap_task! {
    // Pas pendant la décision de navigation : la page affichée peut en être remplacée.
    struct Aller {
        saisie: String,
    }

    impl Task {
        fn execute(&self) {
            aller(&self.saisie);
        }
    }
}

wrap_task! {
    struct SousTor {
        url: String,
    }

    impl Task {
        fn execute(&self) {
            partir_sous_tor(&self.url);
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
    let (nom, texte) = match &question.site {
        Some(site) => (
            site.clone(),
            format!("Connexion Google : rouvrir {site} avec votre compte ?"),
        ),
        None => {
            let hote = hote(&question.cible);
            let nom = hote.strip_prefix("www.").unwrap_or(&hote).to_string();
            let texte = format!("Ouvrir {nom} avec votre compte ?");
            (nom, texte)
        }
    };
    // Le nom vient d'un site : la page ne doit pas pouvoir pousser les boutons hors de la fenêtre.
    ecrire(&ui.texte_question, &nettoyer(&texte, 100));
    let nom = nettoyer(&nom, 40);
    let [compte, tor] = &ui.cartes;
    ecrire(&compte.textes[1], &format!("{nom} voit votre adresse IP."));
    ecrire(
        &tor.textes[0],
        &format!("{nom} ne voit pas votre adresse IP."),
    );
    ETAT.with_borrow_mut(|e| e.question = Some(question));
    nommer_toujours(&ui);
    ui.toujours.set_visible(toujours as i32);
    ui.question.set_visible(1);
    colorer();
    disposer(&ui);
}

fn ecrire(bouton: &LabelButton, texte: &str) {
    let texte: CefString = texte.into();
    bouton.set_text(Some(&texte));
    bouton.set_accessible_name(Some(&texte));
}

fn nommer_toujours(ui: &Interface) {
    let (nom, coche) = ETAT.with_borrow(|e| {
        let question = e.question.as_ref();
        let maison = question.and_then(|q| bascule::maison(&q.cible));
        let nom = bascule::services()
            .find(|s| Some(s.0) == maison)
            .map_or("ce service", |s| s.1);
        (nom, question.is_some_and(|q| q.toujours))
    });
    let texte = format!("Toujours faire ce choix pour {nom}");
    ui.toujours
        .set_text(Some(&format!(" {texte}").as_str().into()));
    let etat = if coche { "coché" } else { "non coché" };
    ui.toujours
        .set_accessible_name(Some(&format!("{texte}, {etat}").as_str().into()));
}

/// Deux cartes de même largeur, centrées. Dans une petite fenêtre, il ne reste que les réponses :
/// elles doivent toujours être visibles.
fn disposer_question(ui: &Interface) {
    let cadre = ui.fenetre.bounds();
    let total = (cadre.width - 48).min(860);
    let marge = (cadre.width - total) / 2;
    let complet = cadre.width >= 720 && cadre.height >= 520;
    let vertical = if complet { 20 } else { 8 };
    ui.question.set_insets(Some(&Insets {
        top: vertical,
        left: marge,
        bottom: vertical,
        right: marge,
    }));
    let largeur = (total - ENTRE_CARTES) / 2 - 2 * COIN;
    for carte in &ui.cartes {
        carte.marque.set_visible(complet as i32);
        for texte in &carte.textes {
            texte.set_visible(complet as i32);
            habillage::dimensionner(texte, largeur, 22);
        }
        carte.air.set_visible(complet as i32);
    }
}

fn fermer_question() {
    if ETAT.with_borrow_mut(|e| e.question.take()).is_some()
        && let Some(ui) = interface()
    {
        ui.question.set_visible(0);
        disposer(&ui);
    }
}

/// Un clic destiné à la page ne doit pas répondre à une question qui vient d'apparaître dessous.
const DELAI_REPONSE: Duration = Duration::from_millis(500);

fn repondre(compte: bool) {
    let trop_tot = |q: &Question| q.posee.elapsed() < DELAI_REPONSE;
    if ETAT.with_borrow(|e| e.question.as_ref().is_none_or(trop_tot)) {
        return;
    }
    let question = ETAT.with_borrow_mut(|e| e.question.take());
    if let Some(ui) = interface() {
        ui.question.set_visible(0);
        disposer(&ui);
    }
    let Some(question) = question else { return };
    let choix = if compte {
        Bascule::Compte
    } else {
        Bascule::Tor
    };
    let toujours = question.toujours.then_some(choix);
    if let Some(service) = bascule::maison(&question.cible).filter(|_| toujours.is_some()) {
        let mut reglages = reglages::lire(&instance().racine);
        reglages.regler(service, toujours);
        enregistrer(&reglages);
    }
    if !compte {
        return rester_sous_tor(&question);
    }
    let Some(site) = question.site else {
        if question.nouvel_onglet {
            return ouvrir_espace(Espace::Comptes, Some(&question.cible));
        }
        return passer_en_direct(ETAT.with_borrow(|e| e.actif), &question.cible);
    };
    let mut reglages = reglages::lire(&instance().racine);
    if !reglages.autorises.contains(&site) {
        reglages.autorises.push(site);
        if !enregistrer(&reglages) {
            return;
        }
    }
    passer_en_direct(ETAT.with_borrow(|e| e.actif), &question.source);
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
    let detail = format!("{detail} Un service peut avoir son propre choix : page Réglages.");
    bouton.set_tooltip_text(Some(&detail.as_str().into()));
}

pub fn etat_tor(etat: EtatTor) {
    let ecoute = etat != EtatTor::Arrete;
    if !ecoute {
        statut(
            "Tor s'est arrêté : plus aucune page ne se charge. Fermez les pages Tor et rouvrez-en une.",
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
    if let Some(indice) = indice_de(navigateur) {
        let (contexte, direct, groupe) = ETAT.with_borrow(|e| {
            let onglet = &e.onglets[indice];
            (onglet.contexte, onglet.direct, onglet.groupe)
        });
        nouvel_onglet(contexte, Some(url), origine);
        marquer_dernier(|onglet| {
            onglet.direct = direct;
            onglet.groupe = groupe;
        });
        ranger();
    }
}

/// Appelée depuis le fil réseau.
pub fn rouvrir_groupe(groupe: crate::stockage::GroupeGarde) {
    post_task(ThreadId::UI, Some(&mut groupes::Rouvrir::new(groupe)));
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

/// L'onglet Tor demandé prend la place de l'onglet d'accueil où il l'a été, groupe compris.
fn remplacer(accueil: i32, numero: i32) {
    let fait = ETAT.with_borrow_mut(|e| {
        let (tor, vers) = (e.place((true, numero))?, e.place((false, accueil))?);
        // Si la page ne se charge pas, un groupe gardé ne doit pas perdre son adresse.
        if e.onglets[vers].contexte == Contexte::Tor && e.onglets[tor].adresse_tor.is_empty() {
            e.onglets[tor].adresse_tor = e.onglets[vers].veille.clone();
        }
        // L'accueil a pu être une page qui recouvrait la précédente.
        e.onglets[tor].dessous = e.onglets[vers].dessous.take();
        let dessous = e.onglets[tor].dessous.is_some();
        deplacer(e, tor, vers);
        Some(dessous)
    });
    let (Some(dessous), Some(ui)) = (fait, interface()) else {
        return;
    };
    if dessous {
        annoncer_dessous((true, numero));
    }
    groupes::replacer(&ui);
    // Son rang a pu changer avec les groupes.
    if let Some(indice) = ETAT.with_borrow(|e| e.place((false, accueil))) {
        retirer(indice);
    }
}

/// Remet la barre en ordre après avoir changé un onglet de groupe.
fn ranger() {
    if let Some(ui) = interface() {
        ajuster_onglets(&ui);
    }
}

fn retirer(indice: usize) {
    let Some(ui) = interface() else { return };
    let (onglet, actif, vide, contexte, affiche) = ETAT.with_borrow_mut(|e| {
        let affiche = indice == e.actif || e.fermeture;
        let mut onglet = e.onglets.remove(indice);
        let cle = onglet.cle();
        // Celui qui le recouvrait garde la page encore en dessous.
        if let Some(haut) = e.onglets.iter_mut().find(|o| o.dessous == Some(cle)) {
            haut.dessous = onglet.dessous.take();
        }
        let dernier = e.onglets.len().saturating_sub(1);
        let mut actif = if indice < e.actif {
            e.actif - 1
        } else {
            e.actif.min(dernier)
        };
        // Un onglet caché va se fermer avec celui qui le recouvrait.
        let visibles = (0..e.onglets.len()).filter(|i| !e.onglets[*i].cache);
        let proche = visibles.min_by_key(|i| i.abs_diff(actif));
        actif = proche.unwrap_or(actif);
        // L'instance Tor, elle, garde les siens tant que la fenêtre commune en a besoin.
        let mut vide = proche.is_none() && (!instance().greffe || e.onglets.is_empty());
        // Pendant la fermeture de la fenêtre, un onglet en veille n'a rien à confirmer.
        if e.fermeture {
            match e
                .onglets
                .iter()
                .position(|o| o.vue.is_some() || o.distant())
            {
                Some(eveille) => actif = eveille,
                None => vide = true,
            }
        }
        e.actif = actif;
        let garder = e.onglets.iter().any(|o| match o.contexte {
            Contexte::Ephemere => true,
            Contexte::Tor => instance().espace == Espace::Tor,
            _ => false,
        });
        let contexte = if garder { None } else { e.memoire.take() };
        (onglet, actif, vide, contexte, affiche)
    });
    ui.onglets
        .remove_child_view(Some(&mut View::from(&onglet.cadre)));
    if let Some(vue) = &onglet.vue {
        ui.zone.remove_child_view(Some(&mut View::from(vue)));
    }
    greffe::dire(Nouvelle::Ferme(onglet.numero));
    if onglet.contexte == Contexte::Assistant {
        assistant::oublier(onglet.numero);
    }
    let dessous = onglet.dessous.filter(|_| !instance().greffe);
    // Libérer la dernière référence à la vue détruit la page, puis ses données en mémoire.
    drop(onglet);
    drop(contexte);
    if vide {
        ui.fenetre.close();
    } else {
        ajuster_onglets(&ui);
        // Un onglet fermé en arrière-plan ne doit pas interrompre une saisie.
        if affiche {
            activer(actif);
            focus_page();
        }
    }
    if let Some((distant, numero)) = dessous {
        fermer_onglet(numero, distant, true);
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

fn bouton_onglet_fermer() -> Option<LabelButton> {
    let bouton = label_button_create(Some(&mut BoutonFermer::new()), None)?;
    bouton.set_accessible_name(Some(&"Fermer l'onglet".into()));
    bouton.set_tooltip_text(Some(&"Fermer l'onglet".into()));
    bouton.set_focusable(1);
    Some(bouton)
}

fn bouton_action(texte: &str, nom: &str, action: Action) -> Option<LabelButton> {
    let bouton = bouton(texte, nom)?;
    // 0 est l'identifiant par défaut, d'où le décalage.
    bouton.set_id(action as i32 + 1);
    Some(bouton)
}

/// Morceau arrondi d'un bouton : il répond au clic comme lui, mais le clavier l'ignore.
fn embout(mut delegue: ButtonDelegate, nom: &str, id: i32) -> Option<LabelButton> {
    let bouton = label_button_create(Some(&mut delegue), None)?;
    bouton.set_accessible_name(Some(&nom.into()));
    bouton.set_focusable(0);
    bouton.set_id(id);
    Some(bouton)
}

/// Texte seul, sans la marge d'un bouton.
fn etiquette(texte: &str, police: &CefString) -> Option<LabelButton> {
    let etiquette = label_button_create(Some(&mut DelegueBouton::new()), Some(&texte.into()))?;
    etiquette.set_accessible_name(Some(&texte.into()));
    etiquette.set_font_list(Some(police));
    etiquette.set_horizontal_alignment(HorizontalAlignment::LEFT);
    etiquette.set_insets(Some(&Insets::default()));
    Some(etiquette)
}

fn rangee(panneau: &Panel, marges: Insets, entre: i32) -> Option<BoxLayout> {
    panneau.set_to_box_layout(Some(&BoxLayoutSettings {
        horizontal: 1,
        inside_border_insets: marges,
        between_child_spacing: entre,
        cross_axis_alignment: AxisAlignment::CENTER,
        ..Default::default()
    }))
}

fn marges(vertical: i32, horizontal: i32) -> Insets {
    Insets {
        top: vertical,
        left: horizontal,
        bottom: vertical,
        right: horizontal,
    }
}

/// Bouton rond et plein. `bouton` est déjà nommé, `embouts` sont ses deux extrémités.
/// `large` : prend toute la place offerte. `teintes` : la sienne, celle de son texte, celle de ce qui l'entoure.
fn pastille(
    habillage: &mut Habillage,
    bouton: &LabelButton,
    embouts: [LabelButton; 2],
    hauteur: i32,
    teintes: [Teinte; 3],
    large: bool,
) -> Option<Panel> {
    let [plein, encre, autour] = teintes;
    let panneau = panel_create(None)?;
    let disposition = rangee(&panneau, Insets::default(), 0)?;
    let largeur = hauteur / 2;
    let [gauche, droite] = embouts;
    for bout in [&gauche, &droite] {
        habillage::dimensionner(bout, largeur, hauteur);
    }
    let parties = [bouton.clone(), gauche.clone(), droite.clone()];
    let fond = panneau.clone();
    habillage.anime(&[bouton, &gauche, &droite], move |survol, appui| {
        let [bouton, gauche, droite] = &parties;
        let couleur =
            habillage::vivante(THEME[plein as usize], THEME[encre as usize], survol, appui);
        fond.set_background_color(couleur);
        bouton.set_background_color(couleur);
        bouton.set_enabled_text_colors(THEME[encre as usize]);
        for (bout, a_gauche) in [(gauche, true), (droite, false)] {
            let forme = dessin::bout(a_gauche, largeur, hauteur, largeur as f32);
            let autour = THEME[autour as usize];
            habillage::peindre(bout, largeur, hauteur, autour, &[(forme, couleur)]);
        }
    });
    bouton.set_insets(Some(&Insets::default()));
    bouton.set_minimum_size(Some(&Size {
        width: 0,
        height: hauteur,
    }));
    bouton.set_horizontal_alignment(HorizontalAlignment::CENTER);
    for vue in [&gauche, bouton, &droite] {
        panneau.add_child_view(Some(&mut View::from(vue)));
    }
    disposition.set_flex_for_view(Some(&mut View::from(bouton)), large as i32);
    Some(panneau)
}

fn pastille_action(
    habillage: &mut Habillage,
    (texte, nom, action): (&str, &str, Action),
    hauteur: i32,
    teintes: [Teinte; 3],
    large: bool,
) -> Option<Panel> {
    let bouton = bouton_action(texte, nom, action)?;
    bouton.set_font_list(Some(&police(true, 13)));
    let bout = || embout(DelegueBouton::new(), nom, action as i32 + 1);
    pastille(
        habillage,
        &bouton,
        [bout()?, bout()?],
        hauteur,
        teintes,
        large,
    )
}

const ICONE: (i32, i32) = (36, 36);
/// Réduire, agrandir et fermer la fenêtre.
const CONTROLE: (i32, i32) = (40, 36);
const HAUTEUR_CHAMP: i32 = 40;
/// Rayon et marge des cartes de la question.
const COIN: i32 = 16;
const ENTRE_CARTES: i32 = 16;

/// Carte à coins ronds : les coins sont des images, dans une ligne en haut et une en bas.
fn carte(
    habillage: &mut Habillage,
    tor: bool,
    textes: [&str; 2],
    reponse: (&str, &str, Action),
) -> Option<(Panel, Carte)> {
    let (fond, plein, sur) = if tor {
        (Teinte::FondTor, Teinte::Tor, Teinte::SurTor)
    } else {
        (Teinte::FondDirect, Teinte::Direct, Teinte::SurDirect)
    };
    let carte = panel_create(None)?;
    carte.set_to_box_layout(Some(&BoxLayoutSettings {
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }))?;
    habillage.fond(&carte, fond);
    let mut ligne = |haut: bool| {
        let ligne = panel_create(None)?;
        let disposition = rangee(&ligne, Insets::default(), 0)?;
        habillage.fond(&ligne, fond);
        let milieu = panel_create(None)?;
        habillage.fond(&milieu, fond);
        for gauche in [true, false] {
            let coin = embout(DelegueBouton::new(), "", 0)?;
            habillage.image(&coin, (COIN, COIN), Teinte::Page, move || {
                vec![(dessin::coin(gauche, haut, COIN), THEME[fond as usize])]
            });
            ligne.add_child_view(Some(&mut View::from(&coin)));
            if gauche {
                ligne.add_child_view(Some(&mut View::from(&milieu)));
                disposition.set_flex_for_view(Some(&mut View::from(&milieu)), 1);
            }
        }
        Some(ligne)
    };
    let (haut, bas) = (ligne(true)?, ligne(false)?);
    let milieu = panel_create(None)?;
    milieu.set_to_box_layout(Some(&BoxLayoutSettings {
        inside_border_insets: marges(0, COIN),
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }))?;
    habillage.fond(&milieu, fond);
    let marque = embout(DelegueBouton::new(), "", 0)?;
    marque.set_horizontal_alignment(HorizontalAlignment::LEFT);
    habillage.image(&marque, (76, 40), fond, move || {
        dessin::trajet(tor, 1., 16., 70., THEME[plein as usize])
    });
    milieu.add_child_view(Some(&mut View::from(&marque)));
    let textes = [
        etiquette(textes[0], &police(false, 14))?,
        etiquette(textes[1], &police(false, 14))?,
    ];
    for texte in &textes {
        habillage.texte(texte, fond, Teinte::Encre);
        milieu.add_child_view(Some(&mut View::from(texte)));
    }
    let air = panel_create(Some(&mut Vide::new(1, 14)))?;
    habillage.fond(&air, fond);
    milieu.add_child_view(Some(&mut View::from(&air)));
    let reponse = pastille_action(habillage, reponse, 40, [plein, sur, fond], true)?;
    milieu.add_child_view(Some(&mut View::from(&reponse)));
    for vue in [&haut, &milieu, &bas] {
        carte.add_child_view(Some(&mut View::from(vue)));
    }
    let contenu = Carte {
        marque,
        textes,
        air,
    };
    Some((carte, contenu))
}

fn construire(fenetre: &Window) -> Option<Interface> {
    let mut habillage = Habillage::default();
    let h = &mut habillage;
    let tor = instance().espace == Espace::Tor;
    let commune = greffe::possible();
    let (barre, champ) = (Teinte::Barre, Teinte::Champ);

    // Les onglets, à la place de la barre de titre.
    let barre_onglets = panel_create(None)?;
    let disposition = rangee(&barre_onglets, marges(0, 6), 0)?;
    h.fond(&barre_onglets, Teinte::Cadre);
    let onglets = panel_create(None)?;
    rangee(&onglets, Insets::default(), ESPACE)?;
    h.fond(&onglets, Teinte::Cadre);
    let nom = if tor {
        "Nouvel onglet Tor (Ctrl+T)"
    } else {
        "Nouvel onglet (Ctrl+T)"
    };
    let nouveau = bouton_action("", nom, Action::NouvelOnglet)?;
    h.icone(&nouveau, Icone::Plus, ICONE, Teinte::Cadre);
    onglets.add_child_view(Some(&mut View::from(&nouveau)));
    let grouper = bouton_action("", "Groupes d'onglets", Action::Groupes)?;
    h.icone(&grouper, Icone::Groupe, ICONE, Teinte::Cadre);
    onglets.add_child_view(Some(&mut View::from(&grouper)));
    let vide = panel_create(Some(&mut Vide::new(24, HAUTEUR_ONGLETS)))?;
    h.fond(&vide, Teinte::Cadre);
    let mut vue_onglets = View::from(&onglets);
    barre_onglets.add_child_view(Some(&mut vue_onglets));
    barre_onglets.add_child_view(Some(&mut View::from(&vide)));
    // Trop d'onglets débordent dans leur rangée, sans pousser les boutons de la fenêtre.
    disposition.set_flex_for_view(Some(&mut vue_onglets), 1);
    let controle = |nom: &str, action| {
        let bouton = bouton_action("", nom, action)?;
        habillage::dimensionner(&bouton, CONTROLE.0, CONTROLE.1);
        // Au clavier, ces actions ont déjà les raccourcis du système.
        bouton.set_focusable(0);
        barre_onglets.add_child_view(Some(&mut View::from(&bouton)));
        Some(bouton)
    };
    let minimiser = controle("Réduire la fenêtre", Action::Minimiser)?;
    h.icone(&minimiser, Icone::Reduire, CONTROLE, Teinte::Cadre);
    let maximiser = controle("Agrandir ou rétablir la fenêtre", Action::Maximiser)?;
    let quitter = controle("Fermer la fenêtre", Action::FermerFenetre)?;
    h.icone(&quitter, Icone::Croix, CONTROLE, Teinte::Cadre);

    let barre_outils = panel_create(None)?;
    let disposition_outils = rangee(&barre_outils, marges(7, 8), ESPACE)?;
    h.fond(&barre_outils, barre);
    let mut outil = |icone, nom: &str, action| {
        let bouton = bouton_action("", nom, action)?;
        h.icone(&bouton, icone, ICONE, barre);
        Some(bouton)
    };
    let retour = outil(
        Icone::Retour,
        "Page précédente (Alt+Gauche)",
        Action::Retour,
    )?;
    let avance = outil(Icone::Avance, "Page suivante (Alt+Droite)", Action::Avance)?;
    let recharger = outil(
        Icone::Recharger,
        "Recharger la page (F5)",
        Action::Recharger,
    )?;
    let extensions = outil(Icone::Piece, "Extensions", Action::MenuExtensions)?;
    extensions.set_visible(0);
    let regler = outil(
        Icone::Reglages,
        "Réglages, historique et autres pages",
        Action::MenuReglages,
    )?;
    let menu = outil(Icone::Menu, "Menu", Action::Menu)?;
    for bouton in [&retour, &avance, &recharger] {
        barre_outils.add_child_view(Some(&mut View::from(bouton)));
    }

    // Champ rond : l'espace et ses autorisations, l'adresse, le favori.
    let cadre_adresse = panel_create(None)?;
    let disposition_adresse = rangee(&cadre_adresse, Insets::default(), 0)?;
    h.fond(&cadre_adresse, champ);
    let nom_espace = "Connexion et autorisations du site";
    let (fond_puce, encre_puce) = if tor {
        (Teinte::FondTor, Teinte::Tor)
    } else {
        (Teinte::FondDirect, Teinte::Direct)
    };
    let puce = embout(BoutonSite::new(), nom_espace, 0)?;
    let espace = label_button_create(Some(&mut BoutonSite::new()), None)?;
    espace.set_accessible_name(Some(&nom_espace.into()));
    espace.set_tooltip_text(Some(&nom_espace.into()));
    espace.set_focusable(1);
    espace.set_font_list(Some(&police(true, 13)));
    espace.set_insets(Some(&marges(0, 4)));
    let haut_puce = HAUTEUR_CHAMP - 10;
    espace.set_minimum_size(Some(&Size {
        width: 0,
        height: haut_puce,
    }));
    let bout_puce = embout(BoutonSite::new(), nom_espace, 0)?;
    habillage::dimensionner(&puce, 58, HAUTEUR_CHAMP);
    habillage::dimensionner(&bout_puce, haut_puce / 2, haut_puce);
    let parties = [espace.clone(), puce.clone(), bout_puce.clone()];
    h.anime(&[&espace, &puce, &bout_puce], move |survol, appui| {
        let [espace, puce, bout_puce] = &parties;
        let [champ, barre, encre] = [champ, barre, encre_puce].map(|t| THEME[t as usize]);
        let couleur = habillage::vivante(THEME[fond_puce as usize], encre, survol, appui);
        espace.set_background_color(couleur);
        espace.set_enabled_text_colors(encre);
        let rayon = HAUTEUR_CHAMP as f32 / 2.;
        let forme = dessin::Forme::Rond(5., 5., 200., HAUTEUR_CHAMP as f32 - 10., rayon - 5.);
        let mut formes = vec![
            (dessin::bout(true, 58, HAUTEUR_CHAMP, rayon), champ),
            (forme, couleur),
        ];
        formes.extend(dessin::trajet(tor, 15., rayon, 32., encre));
        habillage::peindre(puce, 58, HAUTEUR_CHAMP, barre, &formes);
        let (l, h) = (haut_puce / 2, haut_puce);
        let forme = dessin::bout(false, l, h, l as f32);
        habillage::peindre(bout_puce, l, h, champ, &[(forme, couleur)]);
    });
    let adresse = textfield_create(Some(&mut DelegueAdresse::new()))?;
    adresse.set_accessible_name(Some(&"Adresse ou recherche".into()));
    adresse.set_placeholder_text(Some(&"Adresse ou recherche DuckDuckGo".into()));
    adresse.set_font_list(Some(&police(false, 14)));
    adresse.set_insets(Some(&marges(4, 8)));
    let favori = bouton_action("", "Ajouter au tableau de bord (Ctrl+D)", Action::Favori)?;
    habillage::dimensionner(&favori, ICONE.0, ICONE.1);
    favori.set_visible(!tor as i32);
    let bout_champ = embout(
        DelegueBouton::new(),
        "Adresse ou recherche",
        Action::Adresse as i32 + 1,
    )?;
    h.bout(
        &bout_champ,
        false,
        (HAUTEUR_CHAMP / 2, HAUTEUR_CHAMP),
        champ,
        barre,
    );
    for bouton in [&puce, &espace, &bout_puce] {
        cadre_adresse.add_child_view(Some(&mut View::from(bouton)));
    }
    let mut vue_adresse = View::from(&adresse);
    cadre_adresse.add_child_view(Some(&mut vue_adresse));
    disposition_adresse.set_flex_for_view(Some(&mut vue_adresse), 1);
    for bouton in [&favori, &bout_champ] {
        cadre_adresse.add_child_view(Some(&mut View::from(bouton)));
    }
    let mut vue_cadre = View::from(&cadre_adresse);
    barre_outils.add_child_view(Some(&mut vue_cadre));
    disposition_outils.set_flex_for_view(Some(&mut vue_cadre), 1);

    // Dans la fenêtre commune, ce choix est dans la page Réglages.
    let reglage = bouton_action("", "", Action::ReglerBascule)?;
    nommer_reglage(&reglage);
    reglage.set_visible((tor && !instance().greffe) as i32);
    let autre = bouton_action(
        if tor { "Comptes" } else { "Tor" },
        if tor {
            "Ouvrir la fenêtre Comptes, en connexion directe"
        } else {
            "Ouvrir la fenêtre Tor"
        },
        Action::AutreEspace,
    )?;
    autre.set_visible(!commune as i32);
    regler.set_visible((!tor || instance().greffe) as i32);
    for bouton in [&reglage, &autre] {
        bouton.set_font_list(Some(&police(false, 13)));
        h.texte(bouton, barre, Teinte::Encre);
    }
    for bouton in [&reglage, &autre, &extensions, &regler, &menu] {
        barre_outils.add_child_view(Some(&mut View::from(bouton)));
    }

    let recherche = panel_create(None)?;
    rangee(&recherche, marges(6, 12), ESPACE)?;
    h.fond(&recherche, barre);
    let texte_recherche = textfield_create(Some(&mut DelegueRecherche::new()))?;
    texte_recherche.set_accessible_name(Some(&"Rechercher dans la page".into()));
    texte_recherche.set_placeholder_text(Some(&"Rechercher dans la page".into()));
    texte_recherche.set_font_list(Some(&police(false, 14)));
    texte_recherche.set_insets(Some(&marges(4, 12)));
    recherche.add_child_view(Some(&mut View::from(&texte_recherche)));
    let resultat = etiquette("", &police(false, 13))?;
    resultat.set_insets(Some(&marges(0, 8)));
    h.texte(&resultat, barre, Teinte::Encre);
    recherche.add_child_view(Some(&mut View::from(&resultat)));
    for (icone, nom, action) in [
        (
            Icone::Haut,
            "Résultat précédent (Maj+F3)",
            Action::ChercherPrecedent,
        ),
        (Icone::Bas, "Résultat suivant (F3)", Action::ChercherSuivant),
        (
            Icone::Croix,
            "Fermer la recherche (Échap)",
            Action::FinRecherche,
        ),
    ] {
        let bouton = bouton_action("", nom, action)?;
        h.icone(&bouton, icone, ICONE, barre);
        recherche.add_child_view(Some(&mut View::from(&bouton)));
    }
    recherche.set_visible(0);

    // Le texte a sa propre ligne : même long, il ne pousse pas les réponses hors de la fenêtre.
    let question = panel_create(None)?;
    question.set_to_box_layout(Some(&BoxLayoutSettings {
        between_child_spacing: 12,
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }))?;
    h.fond(&question, Teinte::Page);
    let entete = panel_create(None)?;
    let disposition = rangee(&entete, Insets::default(), ESPACE)?;
    h.fond(&entete, Teinte::Page);
    let texte_question = etiquette("", &police(true, 20))?;
    h.texte(&texte_question, Teinte::Page, Teinte::Encre);
    let mut vue_question = View::from(&texte_question);
    entete.add_child_view(Some(&mut vue_question));
    disposition.set_flex_for_view(Some(&mut vue_question), 1);
    let annuler_question = bouton_action("", "Ne pas ouvrir ce lien", Action::AnnulerQuestion)?;
    h.icone(&annuler_question, Icone::Croix, ICONE, Teinte::Page);
    entete.add_child_view(Some(&mut View::from(&annuler_question)));
    question.add_child_view(Some(&mut View::from(&entete)));
    let choix = panel_create(None)?;
    let disposition = rangee(&choix, Insets::default(), ENTRE_CARTES)?;
    h.fond(&choix, Teinte::Page);
    let (vue_compte, avec_compte) = carte(
        h,
        false,
        ["Avec le compte Google enregistré ici.", ""],
        (
            "Ouvrir avec mon compte",
            "Ouvrir dans un onglet Comptes, en connexion directe",
            Action::OuvrirCompte,
        ),
    )?;
    let (vue_tor, sous_tor) = carte(
        h,
        true,
        ["", "Votre compte n'est pas utilisé."],
        (
            "Rester sous Tor",
            "Continuer sous Tor, sans compte",
            Action::ResterTor,
        ),
    )?;
    for vue in [&vue_compte, &vue_tor] {
        choix.add_child_view(Some(&mut View::from(vue)));
        disposition.set_flex_for_view(Some(&mut View::from(vue)), 1);
    }
    question.add_child_view(Some(&mut View::from(&choix)));
    let toujours = bouton_action("", "", Action::Toujours)?;
    toujours.set_horizontal_alignment(HorizontalAlignment::LEFT);
    toujours.set_font_list(Some(&police(false, 14)));
    toujours.set_insets(Some(&marges(4, 0)));
    question.add_child_view(Some(&mut View::from(&toujours)));
    question.set_visible(0);

    let assistant = panel_create(None)?;
    assistant.set_to_box_layout(Some(&BoxLayoutSettings {
        inside_border_insets: marges(8, 14),
        between_child_spacing: 8,
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    }))?;
    h.fond(&assistant, Teinte::FondDirect);
    let ligne = panel_create(None)?;
    rangee(&ligne, Insets::default(), 8)?;
    h.fond(&ligne, Teinte::FondDirect);
    // Avant le texte : même long, il ne pousse pas l'arrêt hors de la fenêtre.
    let arreter = pastille_action(
        h,
        (
            "Arrêter Claude",
            "Arrêter Claude et fermer ses onglets",
            Action::AssistantArreter,
        ),
        34,
        [Teinte::Direct, Teinte::SurDirect, Teinte::FondDirect],
        false,
    )?;
    ligne.add_child_view(Some(&mut View::from(&arreter)));
    let texte_assistant = etiquette("", &police(true, 14))?;
    h.texte(&texte_assistant, Teinte::FondDirect, Teinte::Encre);
    ligne.add_child_view(Some(&mut View::from(&texte_assistant)));
    assistant.add_child_view(Some(&mut View::from(&ligne)));
    let detail_assistant = textfield_create(None)?;
    detail_assistant.set_read_only(1);
    detail_assistant.set_accessible_name(Some(&"Texte entier de la demande de Claude".into()));
    assistant.add_child_view(Some(&mut View::from(&detail_assistant)));
    let accords_assistant = panel_create(None)?;
    rangee(&accords_assistant, Insets::default(), 8)?;
    h.fond(&accords_assistant, Teinte::FondDirect);
    for textes in [
        (
            "Autoriser",
            "Autoriser cette demande de Claude",
            Action::AssistantAutoriser,
        ),
        (
            "Refuser",
            "Refuser cette demande de Claude",
            Action::AssistantRefuser,
        ),
    ] {
        let teintes = [Teinte::Survol, Teinte::Encre, Teinte::FondDirect];
        let bouton = pastille_action(h, textes, 34, teintes, false)?;
        accords_assistant.add_child_view(Some(&mut View::from(&bouton)));
    }
    assistant.add_child_view(Some(&mut View::from(&accords_assistant)));
    assistant.set_visible(0);

    let demande = panel_create(None)?;
    rangee(&demande, marges(8, 14), 8)?;
    h.fond(&demande, Teinte::Page);
    let texte_demande = etiquette("", &police(true, 14))?;
    h.texte(&texte_demande, Teinte::Page, Teinte::Encre);
    demande.add_child_view(Some(&mut View::from(&texte_demande)));
    for (texte, reponse) in [
        ("Autoriser", Reponse::Autoriser),
        ("Bloquer", Reponse::Bloquer),
        ("Pas maintenant", Reponse::PlusTard),
    ] {
        let delegue = || BoutonReponse::new(reponse);
        let bouton = label_button_create(Some(&mut delegue()), Some(&texte.into()))?;
        bouton.set_accessible_name(Some(&texte.into()));
        bouton.set_font_list(Some(&police(true, 13)));
        bouton.set_focusable(1);
        let bouts = [embout(delegue(), texte, 0)?, embout(delegue(), texte, 0)?];
        let teintes = [Teinte::Survol, Teinte::Encre, Teinte::Page];
        let pastille = pastille(h, &bouton, bouts, 34, teintes, false)?;
        demande.add_child_view(Some(&mut View::from(&pastille)));
    }
    demande.set_visible(0);

    let edition = groupes::Edition::construire(h)?;

    let zone = panel_create(None)?;
    zone.set_to_fill_layout()?;
    h.fond(&zone, Teinte::Page);
    let statut = etiquette("", &police(false, 13))?;
    h.texte(&statut, barre, Teinte::Encre);
    let annuler = pastille_action(
        h,
        (
            "Annuler",
            "Annuler le téléchargement en cours",
            Action::AnnulerTelechargement,
        ),
        28,
        [Teinte::Survol, Teinte::Encre, barre],
        false,
    )?;
    let pied = panel_create(None)?;
    rangee(&pied, marges(7, 14), 12)?;
    h.fond(&pied, barre);
    pied.add_child_view(Some(&mut View::from(&statut)));
    pied.add_child_view(Some(&mut View::from(&annuler)));
    pied.set_visible(0);

    let colonne = BoxLayoutSettings {
        cross_axis_alignment: AxisAlignment::STRETCH,
        ..Default::default()
    };
    let corps = panel_create(None)?;
    let disposition = corps.set_to_box_layout(Some(&colonne))?;
    h.fond(&corps, Teinte::Cadre);
    for vue in [
        &edition.panneau,
        &barre_outils,
        &recherche,
        &demande,
        &question,
        &assistant,
        &zone,
        &pied,
    ] {
        corps.add_child_view(Some(&mut View::from(vue)));
    }
    disposition.set_flex_for_view(Some(&mut View::from(&zone)), 1);
    let disposition = fenetre.set_to_box_layout(Some(&colonne))?;
    fenetre.add_child_view(Some(&mut View::from(&barre_onglets)));
    fenetre.add_child_view(Some(&mut View::from(&corps)));
    disposition.set_flex_for_view(Some(&mut View::from(&corps)), 1);

    for (id, (_, touche, maj, ctrl, alt)) in RACCOURCIS.into_iter().enumerate() {
        fenetre.set_accelerator(id as i32, touche, maj as i32, ctrl as i32, alt as i32, 1);
    }
    // Sous Windows, le moteur ne ferme pas la fenêtre quand la page a le clavier.
    fenetre.set_accelerator(ALT_F4, 0x73, 0, 0, 1, 1);
    Some(Interface {
        fenetre: fenetre.clone(),
        habillage: Rc::new(habillage),
        barre_onglets,
        onglets,
        vide,
        maximiser,
        corps,
        barre_outils,
        retour,
        avance,
        espace,
        adresse,
        favori,
        extensions,
        regler,
        menu,
        recherche,
        texte_recherche,
        resultat,
        demande,
        texte_demande,
        reglage,
        question,
        texte_question,
        cartes: [avec_compte, sous_tor],
        toujours,
        assistant,
        texte_assistant,
        detail_assistant,
        accords_assistant,
        edition,
        zone,
        pied,
        statut,
        annuler,
    })
}

wrap_panel_delegate! {

    struct Vide {
        largeur: i32,
        hauteur: i32,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _vue: Option<&mut View>) -> Size {
            Size { width: self.largeur, height: self.hauteur }
        }
    }

    impl PanelDelegate {}
}

wrap_task! {
    struct Colorer;

    impl Task {
        fn execute(&self) {
            colorer();
        }
    }
}

wrap_window_delegate! {
    struct DelegueFenetre {}

    impl ViewDelegate {
        fn preferred_size(&self, _vue: Option<&mut View>) -> Size {
            Size { width: 1200, height: 800 }
        }

        fn on_theme_changed(&self, _vue: Option<&mut View>) {
            // Après cet appel, Chromium remet la couleur de fond de chaque contrôle.
            post_task(ThreadId::UI, Some(&mut Colorer::new()));
        }

        fn minimum_size(&self, _vue: Option<&mut View>) -> Size {
            Size { width: 560, height: 400 }
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_bounds_changed(
            &self,
            _fenetre: Option<&mut Window>,
            _cadre: Option<&Rect>,
        ) {
            if let Some(ui) = interface() {
                ajuster_onglets(&ui);
                colorer();
            }
        }

        fn on_theme_colors_changed(&self, fenetre: Option<&mut Window>, _chrome: i32) {
            let Some(fenetre) = fenetre else { return };
            // Ce que le crate `cef` ne laisse pas régler sur le contrôle lui-même.
            for (id, teinte) in [
                (ColorId::COLOR_TEXTFIELD_FOREGROUND, Teinte::Encre),
                (ColorId::COLOR_TEXTFIELD_FOREGROUND_PLACEHOLDER, Teinte::Discret),
                (ColorId::COLOR_TEXTFIELD_BACKGROUND, Teinte::Champ),
                (ColorId::COLOR_MENU_BACKGROUND, Teinte::Barre),
                (ColorId::COLOR_MENU_BORDER, Teinte::Survol),
                (ColorId::COLOR_MENU_SEPARATOR, Teinte::Survol),
                (ColorId::COLOR_FOCUSABLE_BORDER_FOCUSED, Teinte::Encre),
            ] {
                fenetre.set_theme_color(id.get_raw() as i32, THEME[teinte as usize]);
            }
            fenetre.set_theme_color(ColorId::COLOR_TEXTFIELD_HOVER.get_raw() as i32, 0);
        }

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
            let titre = match &instance().profil {
                Some(profil) => format!("{titre} ({profil})"),
                None => titre.into(),
            };
            fenetre.set_title(Some(&titre.as_str().into()));
            let barre_onglets = ui.barre_onglets.clone();
            ETAT.with_borrow_mut(|e| e.interface = Some(ui));
            if instance().greffe {
                // Cachée jusqu'à ce que la fenêtre commune l'ait prise chez elle.
                barre_onglets.set_visible(0);
                return greffe::dire(Nouvelle::Fenetre(greffe::numero(fenetre)));
            }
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
            coffre::arreter();
            permissions::arreter();
            extensions::arreter();
            telechargements::arreter();
            veille::arreter();
            greffe::arreter();
            assistant::fenetre_fermee();
            habillage::oublier();
            dessin::oublier();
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
            if instance().greffe && ETAT.with_borrow(|e| !e.quitter && !e.onglets.is_empty()) {
                greffe::dire(Nouvelle::Quitter);
                return 0;
            }
            if telechargements::en_cours() && !confirmer_fermeture() {
                return 0;
            }
            // Chaque page peut demander confirmation. La fenêtre se ferme avec le dernier onglet.
            let hotes: Vec<_> = ETAT.with_borrow_mut(|e| {
                e.fermeture = true;
                e.onglets.iter().filter_map(|o| o.navigateur()?.host()).collect()
            });
            for hote in &hotes {
                hote.close_browser(0);
            }
            let tor = ETAT.with_borrow(|e| e.onglets.iter().any(Onglet::distant));
            if tor {
                greffe::ordonner(Ordre::Quitter);
            }
            (hotes.is_empty() && !tor) as i32
        }

        fn is_frameless(&self, _fenetre: Option<&mut Window>) -> i32 {
            // Les onglets prennent la place de la barre de titre.
            1
        }

        fn on_window_activation_changed(&self, fenetre: Option<&mut Window>, active: i32) {
            if instance().greffe {
                if let Some(fenetre) = fenetre {
                    greffe::activite(greffe::numero(fenetre), active == 1);
                }
                return;
            }
            // Revenir à la fenêtre redonne le clavier à la page Tor.
            if active == 1 {
                post_task(ThreadId::UI, Some(&mut RendreClavier::new()));
            }
        }

        fn on_accelerator(&self, fenetre: Option<&mut Window>, id: i32) -> i32 {
            if id == ALT_F4 {
                if let Some(fenetre) = fenetre {
                    fenetre.close();
                }
                return 1;
            }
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
            let Some(indice) = indice_de(navigateur.as_mut()) else { return 1 };
            let (contexte, direct, groupe) = ETAT.with_borrow_mut(|e| {
                let onglet = &mut e.onglets[indice];
                onglet.lie = true;
                (onglet.contexte, onglet.direct, onglet.groupe)
            });
            ajouter(popup.clone(), contexte, origine);
            marquer_dernier(|onglet| {
                onglet.lie = true;
                onglet.direct = direct;
                onglet.groupe = groupe;
            });
            ranger();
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
        fn on_button_state_changed(&self, bouton: Option<&mut Button>) {
            let Some(bouton) = bouton else { return };
            habillage::reagir(Some(&mut *bouton));
            glisser::enfonce(bouton);
        }

        fn on_button_pressed(&self, bouton: Option<&mut Button>) {
            let Some(bouton) = bouton.filter(|_| !glisser::clic_avale()) else { return };
            let id = bouton.id();
            if let Some(action) = TOUTES.iter().find(|a| **a as i32 + 1 == id) {
                return agir(*action);
            }
            let mut vue = View::from(&*bouton);
            if groupes::clic(&mut vue) {
                return;
            }
            let indice = ETAT.with_borrow(|e| onglet_du_bouton(e, &mut vue));
            if let Some(indice) = indice {
                // La fermeture de la fenêtre a été refusée par une page.
                ETAT.with_borrow_mut(|e| e.fermeture = false);
                activer(indice);
                focus_page();
            }
        }
    }
}

/// Onglet dont ce bouton est le titre ou un des bouts.
fn onglet_du_bouton(e: &Etat, vue: &mut View) -> Option<usize> {
    e.onglets.iter().position(|o| {
        let mut parties = o.bouts.iter().chain([&o.bouton]);
        parties.any(|b| b.is_same(Some(vue)) == 1)
    })
}

wrap_panel_delegate! {
    struct CadreOnglet {}

    impl ViewDelegate {
        fn preferred_size(&self, _vue: Option<&mut View>) -> Size {
            Size { width: largeur_onglet(), height: HAUTEUR_ONGLETS }
        }
    }

    impl PanelDelegate {}
}

wrap_button_delegate! {
    struct BoutonFermer {}

    impl ViewDelegate {}

    impl ButtonDelegate {
        fn on_button_state_changed(&self, bouton: Option<&mut Button>) {
            habillage::reagir(bouton);
        }

        fn on_button_pressed(&self, bouton: Option<&mut Button>) {
            let Some(bouton) = bouton else { return };
            let mut vue = View::from(&*bouton);
            let numero = ETAT.with_borrow(|e| {
                let mut onglets = e.onglets.iter();
                let onglet = onglets.find(|o| o.fermer.is_same(Some(&mut vue)) == 1)?;
                Some((onglet.numero, onglet.distant()))
            });
            if let Some((numero, distant)) = numero {
                fermer_onglet(numero, distant, false);
            }
        }
    }
}

/// Un onglet Tor et un onglet Comptes peuvent porter le même numéro.
fn fermer_onglet(numero: i32, distant: bool, force: bool) {
    if distant {
        ETAT.with_borrow_mut(|e| e.fermeture = false);
        return greffe::ordonner(Ordre::Fermer(numero));
    }
    let trouve = ETAT.with_borrow(|e| {
        let mut onglets = e.onglets.iter();
        Some(
            onglets
                .find(|o| !o.distant() && o.numero == numero)?
                .navigateur(),
        )
    });
    match trouve {
        Some(Some(navigateur)) => fermer_page(&navigateur, force),
        // En veille, il n'y a pas de page à prévenir. Pas tout de suite : le bouton qui le demande
        // va disparaître.
        Some(None) => {
            post_task(ThreadId::UI, Some(&mut RetirerEndormi::new(numero)));
        }
        None => {}
    }
}

wrap_task! {
    struct RetirerEndormi {
        numero: i32,
    }

    impl Task {
        fn execute(&self) {
            let endormi = ETAT.with_borrow(|e| {
                e.onglets
                    .iter()
                    .position(|o| o.vue.is_none() && !o.distant() && o.numero == self.numero)
            });
            if let Some(indice) = endormi {
                retirer(indice);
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
        fn on_button_state_changed(&self, bouton: Option<&mut Button>) {
            habillage::reagir(bouton);
        }

        fn on_button_pressed(&self, _bouton: Option<&mut Button>) {
            permissions::repondre(self.reponse);
        }
    }
}

wrap_button_delegate! {
    struct BoutonSite {}

    impl ViewDelegate {}

    impl ButtonDelegate {
        fn on_button_state_changed(&self, bouton: Option<&mut Button>) {
            habillage::reagir(bouton);
        }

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

/// Signé sous Windows, non signé sous Linux.
#[allow(clippy::unnecessary_cast)]
const MAJ: u32 = sys::cef_event_flags_t::EVENTFLAG_SHIFT_DOWN.0 as u32;

wrap_textfield_delegate! {
    struct DelegueRecherche {}

    impl ViewDelegate {
        fn preferred_size(&self, _vue: Option<&mut View>) -> Size {
            Size { width: 320, height: 32 }
        }
    }

    impl TextfieldDelegate {
        fn on_key_event(&self, _champ: Option<&mut Textfield>, touche: Option<&KeyEvent>) -> i32 {
            let Some(touche) = touche else { return 0 };
            if touche.type_ != KeyEventType::RAWKEYDOWN {
                return 0;
            }
            match touche.windows_key_code {
                ENTREE => {
                    let maj = touche.modifiers & MAJ != 0;
                    chercher(!maj, true);
                }
                ECHAP => agir(Action::FinRecherche),
                _ => return 0,
            }
            1
        }

        fn on_after_user_action(&self, _champ: Option<&mut Textfield>) {
            chercher(true, false);
        }
    }
}
