//! La base de l'espace Comptes, partagée entre l'interface et les pages internes. Elle n'est jamais
//! ouverte dans l'instance Tor : rien de ce qui s'y visite ne peut donc y être écrit.

use super::instance::{Espace, instance, lancer};
use super::{HUB, HUB_EPHEMERE, HUB_TOR, assistant, coffre, danger, edge, maj};
use crate::pages::{self, Reponse};
use crate::stockage::Stockage;
use cef::*;
use std::sync::{Arc, Mutex};
use wrapper::stream_resource_handler::StreamResourceHandler;

static STOCKAGE: Mutex<Option<Stockage>> = Mutex::new(None);

/// Sans base, le navigateur marche encore, mais sans historique ni favoris. Rend l'erreur.
pub fn ouvrir() -> Option<String> {
    if instance().espace == Espace::Tor {
        return None;
    }
    match Stockage::ouvrir(&instance().racine) {
        Ok(stockage) => {
            *STOCKAGE.lock().expect("aucun fil ne panique ici") = Some(stockage);
            None
        }
        Err(erreur) => Some(erreur.to_string()),
    }
}

pub fn avec<T>(action: impl FnOnce(&Stockage) -> rusqlite::Result<T>) -> Option<T> {
    let garde = STOCKAGE.lock().ok()?;
    action(garde.as_ref()?)
        .inspect_err(|erreur| eprintln!("Base de navigation : {erreur}"))
        .ok()
}

fn corps(requete: &Request) -> Vec<u8> {
    let Some(donnees) = requete.post_data() else {
        return Vec::new();
    };
    let mut elements = vec![None; donnees.element_count()];
    donnees.elements(Some(&mut elements));
    let mut corps = Vec::new();
    for element in elements.into_iter().flatten() {
        let mut morceau = vec![0; element.bytes_count()];
        let lus = element.bytes(morceau.len(), morceau.as_mut_ptr());
        corps.extend_from_slice(&morceau[..lus]);
    }
    corps
}

fn reponse(statut: i32, corps: &[u8], vers: Option<String>) -> Option<ResourceHandler> {
    // CEF copie les octets.
    let flux = stream_reader_create_for_data(corps.as_ptr().cast_mut(), corps.len())?;
    let page =
        StreamResourceHandler::new(statut, String::new(), "text/html".into(), None, Some(flux));
    Some(PageInterne::new(page, vers))
}

wrap_resource_handler! {
    // Ajoute les en-têtes : `StreamResourceHandler` les perd, car la table de chaînes du crate
    // `cef` est vide une fois copiée.
    struct PageInterne {
        page: ResourceHandler,
        vers: Option<String>,
    }

    impl ResourceHandler {
        fn open(
            &self,
            requete: Option<&mut Request>,
            repondre: Option<&mut i32>,
            suite: Option<&mut Callback>,
        ) -> i32 {
            self.page.open(requete, repondre, suite)
        }

        fn response_headers(
            &self,
            reponse: Option<&mut Response>,
            longueur: Option<&mut i64>,
            redirection: Option<&mut CefString>,
        ) {
            let Some(reponse) = reponse else { return };
            self.page.response_headers(Some(reponse), longueur, redirection);
            let entete = |nom: &str, valeur: &str| {
                reponse.set_header_by_name(Some(&nom.into()), Some(&valeur.into()), 1);
            };
            // Un site ne doit pas pouvoir afficher ces pages dans les siennes. Ignoré en balise `meta`.
            entete("Content-Security-Policy", "frame-ancestors 'none'");
            if let Some(vers) = &self.vers {
                entete("Location", vers);
            }
        }

        fn read(
            &self,
            sortie: *mut u8,
            taille: i32,
            lus: Option<&mut i32>,
            suite: Option<&mut ResourceReadCallback>,
        ) -> i32 {
            self.page.read(sortie, taille, lus, suite)
        }
    }
}

wrap_resource_handler! {
    // `open` ne tourne pas sur le fil réseau : attendre le coffre n'y bloque que cette page.
    struct PageDuCoffre {
        jeton: String,
        page: Arc<Mutex<Option<ResourceHandler>>>,
    }

    impl ResourceHandler {
        fn open(
            &self,
            requete: Option<&mut Request>,
            repondre: Option<&mut i32>,
            suite: Option<&mut Callback>,
        ) -> i32 {
            let html = pages::mots_de_passe(&instance().racine, &self.jeton);
            let page = reponse(200, html.as_bytes(), None);
            if let Ok(mut place) = self.page.lock() {
                place.clone_from(&page);
            }
            page.map_or(0, |p| p.open(requete, repondre, suite))
        }

        fn response_headers(
            &self,
            reponse: Option<&mut Response>,
            longueur: Option<&mut i64>,
            redirection: Option<&mut CefString>,
        ) {
            if let Some(page) = self.page.lock().ok().and_then(|p| p.clone()) {
                page.response_headers(reponse, longueur, redirection);
            }
        }

        fn read(
            &self,
            sortie: *mut u8,
            taille: i32,
            lus: Option<&mut i32>,
            suite: Option<&mut ResourceReadCallback>,
        ) -> i32 {
            let page = self.page.lock().ok().and_then(|p| p.clone());
            page.map_or(0, |p| p.read(sortie, taille, lus, suite))
        }
    }
}

wrap_scheme_handler_factory! {
    // `comptes` : seuls les onglets de cet espace voient les favoris, l'historique et les réglages.
    pub struct PagesInternes {
        comptes: bool,
    }

    impl SchemeHandlerFactory {
        // shortcut: les requêtes SQL courtes se font sur le fil réseau de CEF. Les déplacer dans
        // `ResourceHandler::open` si une page met du temps à s'ouvrir avec un gros historique.
        fn create(
            &self,
            _navigateur: Option<&mut Browser>,
            _cadre: Option<&mut Frame>,
            _schema: Option<&CefString>,
            requete: Option<&mut Request>,
        ) -> Option<ResourceHandler> {
            let requete = requete?;
            let url = CefString::from(&requete.url()).to_string();
            match url.as_str() {
                HUB => {
                    let favoris = self.comptes.then(|| avec(pages::favoris_du_hub)).flatten();
                    let liste = favoris
                        .filter(|liste| !liste.is_empty())
                        .map(|liste| format!("<h2>Favoris</h2>\n<ul class=\"pastilles\">\n{liste}</ul>"))
                        .unwrap_or_default();
                    let hub = include_str!("hub.html")
                        .replace("/*commun*/", pages::STYLE)
                        .replace("<!--favoris-->", &liste);
                    return reponse(200, hub.as_bytes(), None);
                }
                HUB_EPHEMERE => {
                    let page = include_str!("ephemere.html").replace("/*commun*/", pages::STYLE);
                    return reponse(200, page.as_bytes(), None);
                }
                HUB_TOR => {
                    let page = include_str!("tor.html").replace("/*commun*/", pages::STYLE);
                    return reponse(200, page.as_bytes(), None);
                }
                _ if url.starts_with(danger::PAGE) => {
                    let accueil = match (self.comptes, instance().espace) {
                        (true, _) => HUB,
                        (false, Espace::Comptes) => HUB_EPHEMERE,
                        (false, Espace::Tor) => HUB_TOR,
                    };
                    return reponse(200, danger::page(&url, accueil).as_bytes(), None);
                }
                _ if self.comptes
 && requete.resource_type() == ResourceType::MAIN_FRAME
 && url.starts_with(edge::PAGE) => {
                    return reponse(200, edge::page(&url).as_bytes(), None);
                }
                _ => {}
            }
            // Un site peut rediriger un de ses cadres jusqu'ici.
            if !self.comptes || requete.resource_type() != ResourceType::MAIN_FRAME {
                return None;
            }
            let methode = CefString::from(&requete.method()).to_string();
            let corps = corps(requete);
            let vers = match avec(|s| pages::repondre(s, &instance().racine, &methode, &url, &corps))?? {
                Reponse::Page(html) => return reponse(200, html.as_bytes(), None),
                Reponse::Redirection(vers) => vers,
                Reponse::MotsDePasse { jeton } => {
                    return Some(PageDuCoffre::new(jeton, Arc::default()));
                }
                Reponse::Coffre(demande) => {
                    coffre::traiter(demande);
                    url
                }
                Reponse::Profil(dossier) => {
                    if let Err(erreur) = lancer(Espace::Comptes, &dossier, None) {
                        eprintln!("Profil non ouvert : {erreur}");
                    }
                    url
                }
                Reponse::Assistant(ouvrir) => {
                    if ouvrir {
                        assistant::ouvrir_acces();
                    } else {
                        assistant::couper_acces();
                    }
                    url
                }
                Reponse::MiseAJour => {
                    maj::redemarrer();
                    url
                }
            };
            reponse(303, b" ", Some(vers))
        }
    }
}
