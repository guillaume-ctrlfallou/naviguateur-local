//! Compte Google de l'espace Comptes, en haut à droite : « Se connecter », ou un avatar et son menu.
//!
//! On regarde seulement si un cookie de session existe. Le nom et la photo demanderaient de lire les
//! pages de Google, ou de l'interroger en plus : l'avatar est donc le même pour tous.

use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// Présents tant qu'une session Google est ouverte.
const SESSION: [&str; 2] = ["SID", "__Secure-1PSID"];
/// Sous cette largeur, « Se connecter » laisse la place aux onglets.
const FENETRE_ETROITE: i32 = 800;

#[derive(Clone)]
pub struct Bouton {
    connexion: Panel,
    avatar: LabelButton,
}

impl Bouton {
    pub fn construire(h: &mut Habillage, barre: &Panel) -> Option<Self> {
        let connexion = pastille_action(
            h,
            (
                "Se connecter",
                "Se connecter à Google, en connexion directe",
                Action::Compte,
            ),
            30,
            [Teinte::Direct, Teinte::SurDirect, Teinte::Cadre],
            false,
        )?;
        let avatar = bouton_action("", "Compte Google", Action::Compte)?;
        habillage::dimensionner(&avatar, ICONE.0, ICONE.1);
        for vue in [View::from(&connexion), View::from(&avatar)] {
            vue.set_visible(0);
            barre.add_child_view(Some(&mut vue.clone()));
        }
        Some(Self { connexion, avatar })
    }

    pub fn largeur(&self) -> i32 {
        [View::from(&self.connexion), View::from(&self.avatar)]
            .iter()
            .filter(|v| v.is_visible() == 1)
            .map(|v| v.preferred_size().width)
            .sum()
    }

    pub fn montrer(&self, fenetre: &Window) {
        if instance().espace == Espace::Tor {
            return;
        }
        let connecte = ETAT.with_borrow(|e| e.connecte);
        let avatar = connecte || fenetre.bounds().width < FENETRE_ETROITE;
        self.connexion.set_visible(!avatar as i32);
        self.avatar.set_visible(avatar as i32);
        let nom: CefString = match (connecte, &instance().profil) {
            (true, Some(profil)) => format!("Compte Google connecté, profil {profil}"),
            (true, None) => "Compte Google connecté".into(),
            (false, _) => "Se connecter à Google, en connexion directe".into(),
        }
        .as_str()
        .into();
        self.avatar.set_accessible_name(Some(&nom));
        self.avatar.set_tooltip_text(Some(&nom));
    }

    pub fn colorer(&self) {
        let (rond, encre) = if ETAT.with_borrow(|e| e.connecte) {
            (Teinte::Direct, Teinte::SurDirect)
        } else {
            (Teinte::Survol, Teinte::Encre)
        };
        let (rond, encre) = (THEME[rond as usize], THEME[encre as usize]);
        let (l, h) = ICONE;
        let fond = THEME[Teinte::Cadre as usize];
        habillage::peindre(&self.avatar, l, h, fond, &dessin::personne(rond, encre));
        let clair = dessin::melanger(rond, THEME[Teinte::Encre as usize], 0.25);
        let mut survol = dessin::image(l, h, fond, &dessin::personne(clair, encre));
        for etat in [ButtonState::HOVERED, ButtonState::PRESSED] {
            self.avatar.set_image(etat, survol.as_mut());
        }
    }
}

pub fn ouvrir() {
    let Some(ui) = interface() else { return };
    if !ETAT.with_borrow(|e| e.connecte) {
        return aller("https://accounts.google.com/");
    }
    let Some(menu) = habillage::menu(&mut MenuPrincipal::new()) else {
        return;
    };
    ajouter_au_menu(&menu, "Gérer le compte Google", Action::CompteGoogle);
    ajouter_au_menu(&menu, "Ajouter un autre compte", Action::AjouterCompte);
    ajouter_au_menu(&menu, "Profils", Action::Profils);
    menu.add_separator();
    ajouter_au_menu(&menu, "Se déconnecter de Google", Action::Deconnexion);
    deplier_menu(&ui, menu, &View::from(&ui.compte.avatar), true);
}

pub fn aller(url: &str) {
    nouvel_onglet(Contexte::Comptes, Some(url.into()), String::new());
}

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
            let avant = ETAT.with_borrow_mut(|e| std::mem::replace(&mut e.connecte, self.connecte));
            if avant != self.connecte {
                ranger();
                colorer();
            }
        }
    }
}
