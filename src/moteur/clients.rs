//! Réactions aux événements des pages. Les gestionnaires n'ont pas d'état : CEF peut les libérer
//! sur un autre fil que celui de l'interface.

use super::{fenetre, permissions};
use crate::adresse;
use cef::*;

fn texte(chaine: Option<&CefString>) -> String {
    chaine.map(CefString::to_string).unwrap_or_default()
}

fn est_principal(cadre: Option<&mut Frame>) -> bool {
    cadre.is_some_and(|cadre| cadre.is_main() == 1)
}

wrap_client! {
    pub struct ClientOnglet;

    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(Affichage::new())
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(Telechargements::new())
        }

        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(Focus::new())
        }

        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(Clavier::new())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(CycleDeVie::new())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(Chargement::new())
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(permissions::Permissions::new())
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(Requetes::new())
        }
    }
}

wrap_display_handler! {
    struct Affichage;

    impl DisplayHandler {
        fn on_address_change(
            &self,
            navigateur: Option<&mut Browser>,
            cadre: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if est_principal(cadre) {
                let url = texte(url);
                if let Some(n) = &navigateur {
                    permissions::oublier(n.identifier(), Some(&url));
                }
                fenetre::adresse_changee(navigateur, url);
            }
        }

        fn on_title_change(&self, navigateur: Option<&mut Browser>, titre: Option<&CefString>) {
            fenetre::titre_change(navigateur, texte(titre));
        }

        fn on_fullscreen_mode_change(&self, navigateur: Option<&mut Browser>, plein_ecran: i32) {
            fenetre::plein_ecran(navigateur, plein_ecran == 1);
        }
    }
}

wrap_download_handler! {
    struct Telechargements;

    impl DownloadHandler {
        // Le crate `cef` répond non par défaut : sans ceci, tout téléchargement est annulé.
        fn can_download(
            &self,
            _navigateur: Option<&mut Browser>,
            _url: Option<&CefString>,
            _methode: Option<&CefString>,
        ) -> i32 {
            1
        }

        fn on_before_download(
            &self,
            _navigateur: Option<&mut Browser>,
            _element: Option<&mut DownloadItem>,
            _nom: Option<&CefString>,
            suite: Option<&mut BeforeDownloadCallback>,
        ) -> i32 {
            // Toujours demander où enregistrer : aucun site ne dépose un fichier en silence.
            if let Some(suite) = suite {
                suite.cont(None, 1);
            }
            1
        }

        fn on_download_updated(
            &self,
            _navigateur: Option<&mut Browser>,
            element: Option<&mut DownloadItem>,
            _suite: Option<&mut DownloadItemCallback>,
        ) {
            let Some(element) = element else { return };
            let chemin = CefString::from(&element.full_path()).to_string();
            if chemin.is_empty() {
                return;
            }
            let nom = chemin.rsplit(['/', '\\']).next().unwrap_or_default();
            let etat = if element.is_complete() == 1 {
                format!("Téléchargé : {chemin}")
            } else if element.is_canceled() == 1 || element.is_interrupted() == 1 {
                format!("Téléchargement interrompu : {nom}")
            } else {
                match element.percent_complete() {
                    ..0 => format!("Téléchargement : {nom}"),
                    pourcent => format!("Téléchargement : {nom} ({pourcent} %)"),
                }
            };
            fenetre::statut(&etat);
        }
    }
}

wrap_focus_handler! {
    struct Focus;

    impl FocusHandler {
        fn on_set_focus(&self, _navigateur: Option<&mut Browser>, source: FocusSource) -> i32 {
            // Une page qui se charge ne prend pas le clavier à la barre d'adresse.
            (source == FocusSource::NAVIGATION) as i32
        }
    }
}

#[cfg(target_os = "linux")]
type EvenementSysteme = sys::XEvent;
#[cfg(target_os = "windows")]
type EvenementSysteme = sys::MSG;

wrap_keyboard_handler! {
    struct Clavier;

    impl KeyboardHandler {
        fn on_pre_key_event(
            &self,
            navigateur: Option<&mut Browser>,
            touche: Option<&KeyEvent>,
            _systeme: Option<&mut EvenementSysteme>,
            _raccourci: Option<&mut i32>,
        ) -> i32 {
            // Échap quitte toujours le plein écran, sans que la page puisse s'y opposer.
            let echap = touche.is_some_and(|t| t.windows_key_code == fenetre::ECHAP);
            let Some(hote) = navigateur.and_then(|n| n.host()) else { return 0 };
            if !echap || hote.is_fullscreen() == 0 {
                return 0;
            }
            hote.exit_fullscreen(1);
            1
        }
    }
}

wrap_life_span_handler! {
    struct CycleDeVie;

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            navigateur: Option<&mut Browser>,
            _cadre: Option<&mut Frame>,
            _id: i32,
            url: Option<&CefString>,
            _nom: Option<&CefString>,
            _disposition: WindowOpenDisposition,
            geste: i32,
            _aspect: Option<&PopupFeatures>,
            _fenetre: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _reglages: Option<&mut BrowserSettings>,
            _extra: Option<&mut Option<DictionaryValue>>,
            _sans_js: Option<&mut i32>,
        ) -> i32 {
            // Sans clic de l'utilisateur, pas de pop-up, sauf site autorisé. Les autres deviennent
            // des onglets. Celle qui doit s'ouvrir dans l'autre espace ne s'ouvre pas ici.
            let mut navigateur = navigateur.cloned();
            let clic = geste == 1;
            if !clic && !permissions::popup_permise(navigateur.as_mut()) {
                fenetre::statut("Pop-up bloquée. Pour l'autoriser, ouvrez le menu à gauche de l'adresse.");
                return 1;
            }
            fenetre::aiguiller(navigateur.as_mut(), &texte(url), clic, true) as i32
        }

        fn on_after_created(&self, _navigateur: Option<&mut Browser>) {
            fenetre::navigateur_cree();
        }

        fn do_close(&self, navigateur: Option<&mut Browser>) -> i32 {
            // Par défaut CEF fermerait toute la fenêtre ; on ne retire que l'onglet.
            fenetre::retirer_bientot(navigateur)
        }

        fn on_before_close(&self, navigateur: Option<&mut Browser>) {
            if let Some(navigateur) = navigateur {
                permissions::oublier(navigateur.identifier(), None);
            }
            fenetre::navigateur_detruit();
        }
    }
}

wrap_load_handler! {
    struct Chargement;

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            navigateur: Option<&mut Browser>,
            _en_cours: i32,
            _retour: i32,
            _avance: i32,
        ) {
            fenetre::chargement_change(navigateur);
        }
    }
}

wrap_request_handler! {
    struct Requetes;

    impl RequestHandler {
        fn on_before_browse(
            &self,
            navigateur: Option<&mut Browser>,
            cadre: Option<&mut Frame>,
            requete: Option<&mut Request>,
            geste: i32,
            redirection: i32,
        ) -> i32 {
            let Some(requete) = requete else { return 0 };
            if !est_principal(cadre) {
                return 0;
            }
            let cible = CefString::from(&requete.url()).to_string();
            fenetre::aiguiller(navigateur, &cible, geste == 1 && redirection == 0, false) as i32
        }

        fn on_open_urlfrom_tab(
            &self,
            navigateur: Option<&mut Browser>,
            cadre: Option<&mut Frame>,
            url: Option<&CefString>,
            _disposition: WindowOpenDisposition,
            geste: i32,
        ) -> i32 {
            // Ctrl+clic ou clic du milieu : nouvel onglet dans le même contexte.
            let source = cadre.map(|c| CefString::from(&c.url()).to_string()).unwrap_or_default();
            let cible = texte(url);
            let mut navigateur = navigateur.cloned();
            if geste == 1
                && !fenetre::aiguiller(navigateur.as_mut(), &cible, true, true)
                && let Some(url) = adresse::depuis_lien(&source, &cible)
            {
                fenetre::onglet_depuis(navigateur.as_mut(), url);
            }
            1
        }

        fn on_render_process_terminated(
            &self,
            _navigateur: Option<&mut Browser>,
            _etat: TerminationStatus,
            _code: i32,
            _detail: Option<&CefString>,
        ) {
            fenetre::statut("La page a planté. Rechargez-la pour continuer.");
        }
    }
}
