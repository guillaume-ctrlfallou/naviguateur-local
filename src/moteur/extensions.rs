//! Extensions de Chromium, dans les onglets en connexion directe seulement.
//!
//! Elles vivent dans le profil de l'espace Comptes : ni les onglets Tor (un autre processus, un
//! autre dossier), ni les onglets éphémères, ni ceux de Claude ne les chargent. Installer, mettre à
//! jour, régler et retirer se fait avec les écrans de Chromium, qui demandent une fenêtre de style
//! Chrome : elle est à part, sans barre d'adresse, et ne sort pas de la boutique.

use super::fenetre;
use crate::extensions::{self, Extension};
use cef::*;
use std::cell::RefCell;

const GESTION: &str = "chrome://extensions/";
const BOUTIQUE: &str = "https://chromewebstore.google.com/";
const PREFERENCE: &str = "extensions.settings";
const TAILLE_MAX: Size = Size {
    width: 800,
    height: 600,
};

/// À quoi sert un navigateur dont ce module s'occupe.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Gestion,
    Popup,
    /// Ouvert par Chromium lui-même, par exemple pour une extension qui demande une fenêtre. Il se
    /// ferme aussitôt et son adresse part dans un onglet.
    Passage,
}

#[derive(Default)]
struct Etat {
    /// Tenu : le rendre arrête l'annonce des changements.
    veilleur: Option<Registration>,
    gestion: Option<BrowserView>,
    /// La petite fenêtre ouverte, et son coin haut droit.
    popup: Option<(BrowserView, Window, (i32, i32))>,
}

thread_local! {
    static ETAT: RefCell<Etat> = RefCell::default();
}

/// La fenêtre principale se ferme : celles des extensions aussi, sinon elles tiendraient le
/// navigateur ouvert. Toutes les références CEF doivent être rendues avant `shutdown()`.
pub fn arreter() {
    fermer_popup();
    let gestion = ETAT.take().gestion;
    if let Some(fenetre) = gestion.and_then(|vue| vue.window()) {
        fenetre.close();
    }
}

/// Suit les extensions installées, activées ou retirées.
pub fn suivre() {
    let Some(contexte) = fenetre::contexte_comptes() else {
        return;
    };
    let veilleur =
        contexte.add_preference_observer(Some(&PREFERENCE.into()), Some(&mut Veilleur::new()));
    ETAT.with_borrow_mut(|e| e.veilleur = veilleur);
    fenetre::extensions_changees();
}

wrap_preference_observer! {
    struct Veilleur {}

    impl PreferenceObserver {
        fn on_preference_changed(&self, _nom: Option<&CefString>) {
            fenetre::extensions_changees();
        }
    }
}

/// Extensions actives qui ont une petite fenêtre, dans l'ordre alphabétique.
pub fn a_montrer() -> Vec<Extension> {
    let Some(contexte) = fenetre::contexte_comptes() else {
        return Vec::new();
    };
    let Some(mut valeur) = contexte.preference(Some(&PREFERENCE.into())) else {
        return Vec::new();
    };
    let json = write_json(Some(&mut valeur), JsonWriterOptions::default());
    extensions::lire(&CefString::from(&json).to_string())
}

/// Écran de Chromium pour régler et retirer les extensions. Il mène à la boutique.
pub fn gerer() {
    ouvrir(GESTION);
}

pub fn ouvrir(url: &str) {
    if let Some(vue) = ETAT.with_borrow(|e| e.gestion.clone()) {
        if let Some(cadre) = vue.browser().and_then(|n| n.main_frame()) {
            cadre.load_url(Some(&url.into()));
        }
        if let Some(fenetre) = vue.window() {
            fenetre.activate();
        }
        return;
    }
    let Some(vue) = creer(url, Role::Gestion) else {
        return;
    };
    ETAT.with_borrow_mut(|e| e.gestion = Some(vue.clone()));
    window_create_top_level(Some(&mut FenetreGestion::new(vue)));
}

/// Petite fenêtre d'une extension, sous `ancre`.
pub fn montrer(url: &str, ancre: Point) {
    fermer_popup();
    let Some(vue) = creer(url, Role::Popup) else {
        return;
    };
    window_create_top_level(Some(&mut FenetrePopup::new(vue, ancre.x, ancre.y)));
}

fn fermer_popup() {
    if let Some((_, fenetre, _)) = ETAT.with_borrow_mut(|e| e.popup.take()) {
        fenetre.close();
    }
}

fn creer(url: &str, role: Role) -> Option<BrowserView> {
    let mut contexte = fenetre::contexte_comptes()?;
    // Reçu par `ProcessusPages` dans le processus de la page.
    let mut infos = dictionary_value_create();
    if let Some(infos) = &infos {
        infos.set_bool(Some(&PETITE.into()), (role == Role::Popup) as i32);
    }
    browser_view_create(
        Some(&mut ClientExtension::new(role)),
        Some(&url.into()),
        Some(&BrowserSettings::default()),
        infos.as_mut(),
        Some(&mut contexte),
        Some(&mut VueExtension::new(role)),
    )
}

/// Une extension ou l'écran de gestion restent ici. Tout autre site s'ouvre dans un onglet, avec les
/// règles habituelles : cette fenêtre n'a pas d'adresse affichée, et la boutique est la seule
/// exception.
fn reste_ici(url: &str) -> bool {
    [GESTION, BOUTIQUE, "chrome-extension://"]
        .iter()
        .any(|debut| url.starts_with(debut))
}

fn ailleurs(url: &str) {
    if url.starts_with("chrome-extension://") {
        fenetre::page_d_extension(url);
    } else if let Some(url) = crate::adresse::externe(url) {
        fenetre::onglet_demande(Some(url));
    }
}

wrap_client! {
    pub struct ClientExtension {
        role: Role,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(Vie::new(self.role))
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(Requetes::new(self.role))
        }

        fn command_handler(&self) -> Option<CommandHandler> {
            Some(Commandes::new())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            (self.role == Role::Popup).then(Taille::new)
        }
    }
}

wrap_life_span_handler! {
    struct Vie {
        role: Role,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _navigateur: Option<&mut Browser>,
            _cadre: Option<&mut Frame>,
            _id: i32,
            url: Option<&CefString>,
            _nom: Option<&CefString>,
            _disposition: WindowOpenDisposition,
            _geste: i32,
            _aspect: Option<&PopupFeatures>,
            _fenetre: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _reglages: Option<&mut BrowserSettings>,
            _extra: Option<&mut Option<DictionaryValue>>,
            _sans_js: Option<&mut i32>,
        ) -> i32 {
            let url = url.map(CefString::to_string).unwrap_or_default();
            if self.role == Role::Gestion && url.starts_with(BOUTIQUE) {
                ouvrir(&url);
            } else {
                ailleurs(&url);
            }
            1
        }

        fn on_after_created(&self, _navigateur: Option<&mut Browser>) {
            fenetre::navigateur_cree();
        }

        fn on_before_close(&self, _navigateur: Option<&mut Browser>) {
            if self.role == Role::Gestion {
                drop(ETAT.with_borrow_mut(|e| e.gestion.take()));
            }
            fenetre::navigateur_detruit();
        }
    }
}

wrap_request_handler! {
    struct Requetes {
        role: Role,
    }

    impl RequestHandler {
        fn on_before_browse(
            &self,
            navigateur: Option<&mut Browser>,
            cadre: Option<&mut Frame>,
            requete: Option<&mut Request>,
            _geste: i32,
            _redirection: i32,
        ) -> i32 {
            let (Some(cadre), Some(requete)) = (cadre, requete) else { return 0 };
            let url = CefString::from(&requete.url()).to_string();
            let passage = self.role == Role::Passage;
            if cadre.is_main() == 0 || (reste_ici(&url) && !passage) {
                return 0;
            }
            ailleurs(&url);
            // Pas tout de suite : Chromium s'en sert encore, par exemple après une installation.
            if let Some(hote) = navigateur.and_then(|n| n.host()).filter(|_| passage) {
                post_task(ThreadId::UI, Some(&mut Fermer::new(hote)));
            }
            1
        }
    }
}

wrap_task! {
    struct Fermer {
        hote: BrowserHost,
    }

    impl Task {
        fn execute(&self) {
            self.hote.close_browser(1);
        }
    }
}

wrap_command_handler! {
    struct Commandes {}

    impl CommandHandler {
        /// Garde de Chromium les commandes de la page. Les autres ouvriraient ses propres fenêtres,
        /// sans nos règles : nouvel onglet, navigation privée, historique, outils de développement.
        fn on_chrome_command(
            &self,
            _navigateur: Option<&mut Browser>,
            commande: i32,
            _disposition: WindowOpenDisposition,
        ) -> i32 {
            // Numéros de `cef_command_ids.h` : navigation, fermeture, presse-papiers, recherche, zoom.
            let permise = matches!(
                commande,
                33000..=33009 | 34012 | 34015 | 36000..=36003 | 37000..=37003 | 38001..=38003
            );
            !permise as i32
        }
    }
}

wrap_display_handler! {
    struct Taille {}

    impl DisplayHandler {
        /// La fenêtre prend la taille de la page, comme dans Chrome.
        fn on_auto_resize(&self, _navigateur: Option<&mut Browser>, taille: Option<&Size>) -> i32 {
            let popup = ETAT.with_borrow(|e| e.popup.as_ref().map(|p| (p.1.clone(), p.2)));
            if let (Some((fenetre, (droite, haut))), Some(taille)) = (popup, taille) {
                fenetre.set_bounds(Some(&Rect {
                    x: droite - taille.width,
                    y: haut,
                    width: taille.width,
                    height: taille.height,
                }));
                fenetre.layout();
            }
            1
        }
    }
}

wrap_browser_view_delegate! {
    struct VueExtension {
        role: Role,
    }

    impl ViewDelegate {}

    impl BrowserViewDelegate {
        fn browser_runtime_style(&self) -> RuntimeStyle {
            if self.role == Role::Gestion { RuntimeStyle::CHROME } else { RuntimeStyle::ALLOY }
        }

        fn on_browser_created(
            &self,
            _vue: Option<&mut BrowserView>,
            navigateur: Option<&mut Browser>,
        ) {
            if let Some(hote) = navigateur.and_then(|n| n.host())
                && self.role == Role::Popup
            {
                // Une page large de « 100 % » se réduirait à presque rien : Bitwarden le fait.
                let min = Size { width: 320, height: 25 };
                hote.set_auto_resize_enabled(1, Some(&min), Some(&TAILLE_MAX));
            }
        }
    }
}

wrap_window_delegate! {
    struct FenetreGestion {
        vue: BrowserView,
    }

    impl ViewDelegate {}

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, fenetre: Option<&mut Window>) {
            let Some(fenetre) = fenetre else { return };
            fenetre.set_to_fill_layout();
            fenetre.add_child_view(Some(&mut View::from(&self.vue)));
            fenetre.set_title(Some(&"Extensions".into()));
            fenetre.center_window(Some(&Size { width: 1100, height: 760 }));
            fenetre.show();
        }

        // Le crate `cef` répond non par défaut à ces questions.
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
            peut_fermer(&self.vue)
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::CHROME
        }
    }
}

/// Pour les fenêtres que Chromium ouvre de lui-même.
pub fn client_de_passage() -> Client {
    ClientExtension::new(Role::Passage)
}

fn peut_fermer(vue: &BrowserView) -> i32 {
    let hote = vue.browser().and_then(|n| n.host());
    hote.map_or(1, |h| h.try_close_browser())
}

wrap_window_delegate! {
    struct FenetrePopup {
        vue: BrowserView,
        droite: i32,
        haut: i32,
    }

    impl ViewDelegate {}

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, fenetre: Option<&mut Window>) {
            let Some(fenetre) = fenetre else { return };
            fenetre.set_to_fill_layout();
            fenetre.add_child_view(Some(&mut View::from(&self.vue)));
            ETAT.with_borrow_mut(|e| e.popup = Some((self.vue.clone(), fenetre.clone(), (self.droite, self.haut))));
            fenetre.show();
            self.vue.request_focus();
        }

        fn initial_bounds(&self, _fenetre: Option<&mut Window>) -> Rect {
            Rect { x: self.droite - 320, y: self.haut, width: 320, height: 200 }
        }

        fn parent_window(
            &self,
            _fenetre: Option<&mut Window>,
            _menu: Option<&mut i32>,
            _activer: Option<&mut i32>,
        ) -> Option<Window> {
            fenetre::principale()
        }

        // Sans cela, elle garde sa première taille au lieu de prendre celle de la page.
        fn can_resize(&self, _fenetre: Option<&mut Window>) -> i32 {
            1
        }

        fn is_frameless(&self, _fenetre: Option<&mut Window>) -> i32 {
            1
        }

        fn on_window_activation_changed(&self, _fenetre: Option<&mut Window>, active: i32) {
            if active == 0 {
                fermer_popup();
            }
        }

        fn on_window_destroyed(&self, _fenetre: Option<&mut Window>) {
            let mut vue = View::from(&self.vue);
            let ancienne = ETAT.with_borrow_mut(|e| {
                e.popup.take_if(|p| View::from(&p.0).is_same(Some(&mut vue)) == 1)
            });
            drop(ancienne);
        }

        fn can_close(&self, _fenetre: Option<&mut Window>) -> i32 {
            peut_fermer(&self.vue)
        }

        fn on_key_event(&self, fenetre: Option<&mut Window>, touche: Option<&KeyEvent>) -> i32 {
            let echap = touche.is_some_and(|t| t.windows_key_code == fenetre::ECHAP);
            if let Some(fenetre) = fenetre.filter(|_| echap) {
                fenetre.close();
            }
            echap as i32
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
    }
}

/// Dit à la page qu'elle est la petite fenêtre d'une extension.
const PETITE: &str = "petite";

thread_local! {
    /// Dans le processus d'une page : les navigateurs qui sont de petites fenêtres.
    static PETITES: RefCell<Vec<i32>> = RefCell::default();
}

pub fn page_creee(navigateur: Option<&mut Browser>, infos: Option<&mut DictionaryValue>) {
    if let (Some(navigateur), Some(infos)) = (navigateur, infos)
        && infos.bool(Some(&PETITE.into())) == 1
    {
        PETITES.with_borrow_mut(|p| p.push(navigateur.identifier()));
    }
}

pub fn contexte_cree(navigateur: Option<&mut Browser>, contexte: &V8Context) {
    let Some(id) = navigateur.map(|n| n.identifier()) else {
        return;
    };
    if PETITES.with_borrow(|p| p.contains(&id)) {
        let script = include_str!("fenetre_extension.js").into();
        contexte.eval(Some(&script), None, 0, Some(&mut None), Some(&mut None));
    }
}
