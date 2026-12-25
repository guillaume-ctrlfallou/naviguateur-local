//! Réactions aux événements des pages. Les gestionnaires n'ont pas d'état : CEF peut les libérer
//! sur un autre fil que celui de l'interface.

use super::instance::{Espace, instance};
use super::telechargements::{self, Telechargements};
use super::{assistant, danger, fenetre, permissions};
use crate::adresse;
use cef::*;

fn texte(chaine: Option<&CefString>) -> String {
    chaine.map(CefString::to_string).unwrap_or_default()
}

fn est_principal(cadre: Option<&mut Frame>) -> bool {
    cadre.is_some_and(|cadre| cadre.is_main() == 1)
}

wrap_client! {
    pub struct ClientOnglet {
        // Onglet piloté par Claude : ni fichier, ni autorisation, ni fenêtre du système.
        assistant: bool,
    }

    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(Affichage::new())
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            // Sans gestionnaire, CEF annule tout téléchargement.
            (!self.assistant).then(Telechargements::new)
        }

        fn dialog_handler(&self) -> Option<DialogHandler> {
            self.assistant.then(SansFichier::new)
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            self.assistant.then(SansDialogue::new)
        }

        fn find_handler(&self) -> Option<FindHandler> {
            Some(Recherche::new())
        }

        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(Focus::new())
        }

        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(Clavier::new())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(CycleDeVie::new(self.assistant))
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(Chargement::new())
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            // Sous Tor, rien n'est demandé : sans gestionnaire, le style Alloy refuse tout.
            (instance().espace != Espace::Tor && !self.assistant).then(permissions::Permissions::new)
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(Requetes::new(self.assistant))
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

        fn on_favicon_urlchange(
            &self,
            navigateur: Option<&mut Browser>,
            icones: Option<&mut CefStringList>,
        ) {
            let url = icones.and_then(|i| std::mem::take(i).into_iter().next());
            let (Some(url), Some(navigateur)) = (url, navigateur) else { return };
            telecharger_icone(navigateur, &url, false);
            fenetre::icone_annoncee(navigateur, url);
        }

        fn on_media_access_change(
            &self,
            navigateur: Option<&mut Browser>,
            video: i32,
            audio: i32,
        ) {
            fenetre::capture(navigateur, video == 1 || audio == 1);
        }

        fn on_fullscreen_mode_change(&self, navigateur: Option<&mut Browser>, plein_ecran: i32) {
            fenetre::plein_ecran(navigateur, plein_ecran == 1);
        }
    }
}

/// `site` : en plus grand, pour le tableau de bord, plutôt que pour l'onglet.
pub fn telecharger_icone(navigateur: &Browser, url: &str, site: bool) {
    if let Some(hote) = navigateur.host() {
        let taille = if site { 64 } else { 16 };
        let mut suite = Icone::new(navigateur.identifier(), site);
        hote.download_image(Some(&url.into()), 1, taille, 0, Some(&mut suite));
    }
}

wrap_download_image_callback! {
    struct Icone {
        navigateur: i32,
        site: bool,
    }

    impl DownloadImageCallback {
        fn on_download_image_finished(
            &self,
            _url: Option<&CefString>,
            _statut: i32,
            image: Option<&mut Image>,
        ) {
            if self.site {
                fenetre::icone_du_site(self.navigateur, image);
            } else {
                fenetre::icone(self.navigateur, image);
            }
        }
    }
}

wrap_find_handler! {
    struct Recherche;

    impl FindHandler {
        fn on_find_result(
            &self,
            navigateur: Option<&mut Browser>,
            _id: i32,
            total: i32,
            _cadre: Option<&Rect>,
            rang: i32,
            _fini: i32,
        ) {
            fenetre::resultat_recherche(navigateur, rang, total);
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
    struct CycleDeVie {
        assistant: bool,
    }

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
            if self.assistant {
                if clic {
                    assistant::meme_onglet(navigateur.as_mut(), &texte(url));
                }
                return 1;
            }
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
                telechargements::onglet_ferme(navigateur.identifier());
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
    struct Requetes {
        assistant: bool,
    }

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
            if self.assistant {
                let envoi = CefString::from(&requete.method()).to_string() != "GET";
                return !assistant::navigation(navigateur, &cible, envoi) as i32;
            }
            // L'espace d'abord : accepter un danger n'est pas accepter la connexion directe.
            let mut navigateur = navigateur.cloned();
            let clic = geste == 1 && redirection == 0;
            if fenetre::aiguiller(navigateur.as_mut(), &cible, clic, false) {
                return 1;
            }
            let Some(url) = danger::detour(&cible) else { return 0 };
            if let Some(cadre) = navigateur.and_then(|n| n.main_frame()) {
                cadre.load_url(Some(&url.as_str().into()));
            }
            1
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
            if self.assistant {
                if geste == 1 {
                    assistant::meme_onglet(navigateur.as_mut(), &cible);
                }
                return 1;
            }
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

wrap_dialog_handler! {
    struct SansFichier;

    impl DialogHandler {
        fn on_file_dialog(
            &self,
            _navigateur: Option<&mut Browser>,
            _mode: FileDialogMode,
            _titre: Option<&CefString>,
            _chemin: Option<&CefString>,
            _filtres: Option<&mut CefStringList>,
            _extensions: Option<&mut CefStringList>,
            _descriptions: Option<&mut CefStringList>,
            suite: Option<&mut FileDialogCallback>,
        ) -> i32 {
            if let Some(suite) = suite {
                suite.cancel();
            }
            1
        }
    }
}

wrap_jsdialog_handler! {
    // Une page ne peut ni bloquer Claude, ni montrer une fenêtre à l'utilisateur.
    struct SansDialogue;

    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            _navigateur: Option<&mut Browser>,
            _origine: Option<&CefString>,
            _genre: JsdialogType,
            _message: Option<&CefString>,
            _defaut: Option<&CefString>,
            _suite: Option<&mut JsdialogCallback>,
            supprimer: Option<&mut i32>,
        ) -> i32 {
            if let Some(supprimer) = supprimer {
                *supprimer = 1;
            }
            0
        }

        fn on_before_unload_dialog(
            &self,
            _navigateur: Option<&mut Browser>,
            _message: Option<&CefString>,
            _recharge: i32,
            suite: Option<&mut JsdialogCallback>,
        ) -> i32 {
            if let Some(suite) = suite {
                suite.cont(1, None);
            }
            1
        }
    }
}
