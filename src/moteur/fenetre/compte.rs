//! Compte Google de l'espace Comptes : le hub montre « Se connecter », ou un avatar et son menu.
//!
//! On regarde seulement si un cookie de session existe. Le nom et la photo demanderaient de lire les
//! pages de Google, ou de l'interroger en plus : l'avatar est donc le même pour tous.

use super::*;
use crate::pages::COMPTE_CONNECTE;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// Présents tant qu'une session Google est ouverte.
const SESSION: [&str; 2] = ["SID", "__Secure-1PSID"];
/// Se connecter ou se déconnecter passe toujours par une page de Google.
pub fn adresse_changee(url: &str) {
    let google = url::Url::parse(url).is_ok_and(|u| {
        u.host_str()
            .is_some_and(|h| h.ends_with(".google.com") || h.ends_with(".youtube.com"))
    });
    if google {
        verifier();
    }
}

pub fn verifier() {
    if instance().espace == Espace::Tor {
        return;
    }
    let gestionnaire = request_context_get_global_context().and_then(|c| c.cookie_manager(None));
    let Some(gestionnaire) = gestionnaire else {
        return;
    };
    let resultat = Arc::new(Resultat(AtomicBool::new(false)));
    gestionnaire.visit_url_cookies(
        Some(&"https://accounts.google.com/".into()),
        1,
        Some(&mut Visite::new(resultat)),
    );
}

/// CEF ne prévient pas quand il n'y a aucun cookie. Il libère alors le visiteur, et ceci avec lui.
struct Resultat(AtomicBool);

impl Drop for Resultat {
    fn drop(&mut self) {
        let connecte = self.0.load(SeqCst);
        post_task(ThreadId::UI, Some(&mut Connecte::new(connecte)));
    }
}

wrap_cookie_visitor! {
    struct Visite {
        resultat: Arc<Resultat>,
    }

    impl CookieVisitor {
        fn visit(
            &self,
            cookie: Option<&Cookie>,
            _rang: i32,
            _total: i32,
            _effacer: Option<&mut i32>,
        ) -> i32 {
            let session = cookie.is_some_and(|c| {
                SESSION.contains(&c.name.to_string().as_str()) && !c.value.to_string().is_empty()
            });
            if session {
                self.resultat.0.store(true, SeqCst);
            }
            !session as i32
        }
    }
}

wrap_task! {
    struct Connecte {
        connecte: bool,
    }

    impl Task {
        fn execute(&self) {
            if COMPTE_CONNECTE.swap(self.connecte, SeqCst) == self.connecte {
                return;
            }
            let hubs: Vec<_> = ETAT.with_borrow(|e| {
                e.onglets.iter().filter_map(Onglet::navigateur).collect()
            });
            for hub in hubs.iter().filter(|n| url_affichee(Some(n)) == HUB) {
                hub.reload();
            }
        }
    }
}
