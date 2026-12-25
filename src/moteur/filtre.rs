//! Blocage des traqueurs, branché sur chaque contexte plutôt que sur chaque onglet : c'est le seul
//! endroit où CEF montre aussi les requêtes des service workers.

use super::coffre;
use crate::blocage::{self, Bloqueur};
use cef::*;
use std::sync::LazyLock;

/// Chargées au démarrage par `pret`, puis lues depuis le fil réseau de CEF.
static BLOQUEUR: LazyLock<Result<Bloqueur, String>> = LazyLock::new(|| {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    blocage::charger(&exe.with_file_name("listes"))
});

/// Rend l'erreur à montrer si le blocage ne fonctionne pas.
pub fn pret() -> Option<&'static str> {
    BLOQUEUR.as_ref().err().map(String::as_str)
}

fn texte(chaine: &CefStringUserfree) -> String {
    CefString::from(chaine).to_string()
}

fn genre(ressource: ResourceType) -> &'static str {
    match ressource {
        ResourceType::MAIN_FRAME | ResourceType::NAVIGATION_PRELOAD_MAIN_FRAME => "main_frame",
        ResourceType::SUB_FRAME | ResourceType::NAVIGATION_PRELOAD_SUB_FRAME => "sub_frame",
        ResourceType::STYLESHEET => "stylesheet",
        ResourceType::SCRIPT
        | ResourceType::WORKER
        | ResourceType::SHARED_WORKER
        | ResourceType::SERVICE_WORKER => "script",
        ResourceType::IMAGE | ResourceType::FAVICON => "image",
        ResourceType::FONT_RESOURCE => "font",
        ResourceType::OBJECT | ResourceType::PLUGIN_RESOURCE => "object",
        ResourceType::MEDIA => "media",
        ResourceType::XHR => "xmlhttprequest",
        ResourceType::PING => "ping",
        ResourceType::CSP_REPORT => "csp_report",
        _ => "other",
    }
}

wrap_request_context_handler! {
    pub struct Filtre;

    impl RequestContextHandler {
        fn resource_request_handler(
            &self,
            _navigateur: Option<&mut Browser>,
            _cadre: Option<&mut Frame>,
            requete: Option<&mut Request>,
            _navigation: i32,
            _telechargement: i32,
            origine: Option<&CefString>,
            _refuser: Option<&mut i32>,
        ) -> Option<ResourceRequestHandler> {
            let requete = requete?;
            let origine = origine.map(CefString::to_string).filter(|o| !o.is_empty() && o != "null");
            let source = origine.unwrap_or_else(|| texte(&requete.first_party_for_cookies()));
            Some(Requete::new(source))
        }
    }
}

wrap_resource_request_handler! {
    struct Requete {
        source: String,
    }

    impl ResourceRequestHandler {
        fn on_before_resource_load(
            &self,
            _navigateur: Option<&mut Browser>,
            _cadre: Option<&mut Frame>,
            requete: Option<&mut Request>,
            _suite: Option<&mut Callback>,
        ) -> ReturnValue {
            let bloquee = requete.is_some_and(|r| {
                BLOQUEUR.as_ref().is_ok_and(|b| {
                    b.bloque(&texte(&r.url()), &self.source, genre(r.resource_type()))
                })
            });
            if bloquee { ReturnValue::CANCEL } else { ReturnValue::CONTINUE }
        }

        fn on_resource_response(
            &self,
            navigateur: Option<&mut Browser>,
            _cadre: Option<&mut Frame>,
            requete: Option<&mut Request>,
            reponse: Option<&mut Response>,
        ) -> i32 {
            if let (Some(navigateur), Some(requete), Some(reponse)) = (navigateur, requete, reponse)
                && requete.resource_type() == ResourceType::MAIN_FRAME
            {
                coffre::noter_reponse(navigateur.identifier(), &texte(&requete.url()), reponse);
            }
            0
        }
    }
}
