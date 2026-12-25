//! Autorisations par site : caméra, micro, notifications, etc.
//!
//! Le réglage enregistré par Chromium dans le profil est la seule source de vérité : on le lit et
//! on l'écrit, sans en garder de copie. Dans un espace en mémoire, il disparaît avec lui.
//! Tout ce qui n'est pas dans `AUTORISATIONS` est refusé, dont le partage d'écran : CEF n'offre pas
//! de choix de la fenêtre à montrer. La position aussi : sous Linux, Chromium la demande à un
//! service de Google, qui refuse sans clé et recevrait les réseaux Wi-Fi voisins.

use super::instance::{Espace, instance};
use super::{fenetre, habillage};
use cef::*;
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};
use url::Url;

type Bit = PermissionRequestTypes;

#[derive(Clone, Copy)]
struct Autorisation {
    nom: &'static str,
    reglage: ContentSettingTypes,
    /// Ce que Chromium demande par `on_show_permission_prompt`.
    invite: Bit,
}

const AUTORISATIONS: [Autorisation; 6] = [
    Autorisation {
        nom: "Caméra",
        reglage: ContentSettingTypes::MEDIASTREAM_CAMERA,
        invite: Bit::CAMERA_STREAM,
    },
    Autorisation {
        nom: "Micro",
        reglage: ContentSettingTypes::MEDIASTREAM_MIC,
        invite: Bit::MIC_STREAM,
    },
    Autorisation {
        nom: "Notifications",
        reglage: ContentSettingTypes::NOTIFICATIONS,
        invite: Bit::NOTIFICATIONS,
    },
    Autorisation {
        nom: "Lecture du presse-papiers",
        reglage: ContentSettingTypes::CLIPBOARD_READ_WRITE,
        invite: Bit::CLIPBOARD,
    },
    Autorisation {
        nom: "Téléchargements multiples",
        reglage: ContentSettingTypes::AUTOMATIC_DOWNLOADS,
        invite: Bit::MULTIPLE_DOWNLOADS,
    },
    Autorisation {
        nom: "Pop-ups",
        reglage: ContentSettingTypes::POPUPS,
        invite: Bit::NONE,
    },
];

const CAMERA: Autorisation = AUTORISATIONS[0];
const MICRO: Autorisation = AUTORISATIONS[1];
const POPUPS: Autorisation = AUTORISATIONS[5];

#[derive(Clone)]
enum Suite {
    /// Chromium enregistre lui-même la réponse.
    Invite(u64, PermissionPromptCallback),
    /// CEF n'enregistre rien : c'est à nous de le faire.
    Media(u32, MediaAccessCallback),
}

#[derive(Clone)]
struct Demande {
    navigateur: i32,
    /// Site qui demande, puis site de la page. Ils diffèrent dans un cadre intégré.
    demandeur: String,
    page: String,
    voulues: Vec<Autorisation>,
    suite: Suite,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Reponse {
    Autoriser,
    Bloquer,
    PlusTard,
}

thread_local! {
    static DEMANDES: RefCell<Vec<Demande>> = RefCell::default();
    /// Demande affichée et moment où elle est apparue.
    static AFFICHEE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Un site peut faire surgir la demande sous un clic déjà parti : on ignore les premiers instants.
const DELAI_ANTI_PIEGE: Duration = Duration::from_millis(500);

// Ces énumérations sont signées sous Windows et non signées sous Linux.
#[allow(clippy::unnecessary_cast)]
fn bits_media() -> (u32, u32) {
    (
        MediaAccessPermissionTypes::DEVICE_AUDIO_CAPTURE.get_raw() as u32,
        MediaAccessPermissionTypes::DEVICE_VIDEO_CAPTURE.get_raw() as u32,
    )
}

impl Autorisation {
    #[allow(clippy::unnecessary_cast)]
    fn bit(&self) -> u32 {
        self.invite.get_raw() as u32
    }
}

fn origine(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

fn page_de(navigateur: &Browser) -> Option<String> {
    origine(&CefString::from(&navigateur.main_frame()?.url()).to_string())
}

fn lire(
    contexte: &RequestContext,
    demandeur: &str,
    page: &str,
    quoi: Autorisation,
) -> ContentSettingValues {
    contexte.content_setting(Some(&demandeur.into()), Some(&page.into()), quoi.reglage)
}

pub fn popup_permise(navigateur: Option<&mut Browser>) -> bool {
    let Some(navigateur) = navigateur else {
        return false;
    };
    let contexte = navigateur.host().and_then(|h| h.request_context());
    let (Some(contexte), Some(page)) = (contexte, page_de(navigateur)) else {
        return false;
    };
    lire(&contexte, &page, &page, POPUPS) == ContentSettingValues::ALLOW
}

/// Affiche la première demande de l'onglet actif, ou retire le bandeau.
pub fn montrer() {
    let id = fenetre::identifiant_actif();
    let texte = DEMANDES.with_borrow(|d| {
        d.iter()
            .find(|d| Some(d.navigateur) == id)
            .map(Demande::question)
    });
    AFFICHEE.set(texte.as_ref().map(|_| Instant::now()));
    fenetre::montrer_demande(texte.as_deref());
    #[cfg(feature = "essais")]
    if texte.is_some()
        && let Ok(reponse) = std::env::var("NAVIGUATEUR_ESSAI_AUTORISATION")
    {
        AFFICHEE.set(Instant::now().checked_sub(DELAI_ANTI_PIEGE));
        repondre(match reponse.as_str() {
            "autoriser" => Reponse::Autoriser,
            _ => Reponse::Bloquer,
        });
    }
}

impl Demande {
    fn question(&self) -> String {
        let noms: Vec<_> = self.voulues.iter().map(|a| a.nom.to_lowercase()).collect();
        let site = if self.demandeur == self.page {
            self.page.clone()
        } else {
            format!("{} (intégré dans {})", self.demandeur, self.page)
        };
        format!("{site} demande : {}", noms.join(", "))
    }

    fn conclure(&self, reponse: Reponse) {
        match &self.suite {
            Suite::Invite(_, suite) => suite.cont(match reponse {
                Reponse::Autoriser => PermissionRequestResult::ACCEPT,
                Reponse::Bloquer => PermissionRequestResult::DENY,
                Reponse::PlusTard => PermissionRequestResult::DISMISS,
            }),
            Suite::Media(bits, suite) if reponse == Reponse::Autoriser => suite.cont(*bits),
            Suite::Media(_, suite) => suite.cancel(),
        }
    }
}

/// Réponse de l'utilisateur à la demande affichée.
pub fn repondre(reponse: Reponse) {
    let prete = AFFICHEE
        .get()
        .is_some_and(|debut| debut.elapsed() >= DELAI_ANTI_PIEGE);
    if !prete {
        return;
    }
    let id = fenetre::identifiant_actif();
    let demande = DEMANDES.with_borrow_mut(|d| {
        let indice = d.iter().position(|d| Some(d.navigateur) == id)?;
        Some(d.remove(indice))
    });
    if let Some(demande) = demande {
        if let (Suite::Media(..), Reponse::Autoriser | Reponse::Bloquer) = (&demande.suite, reponse)
            && demande.demandeur == demande.page
            && let Some(contexte) = fenetre::contexte_actif()
        {
            let valeur = if reponse == Reponse::Autoriser {
                ContentSettingValues::ALLOW
            } else {
                ContentSettingValues::BLOCK
            };
            for quoi in &demande.voulues {
                contexte.set_content_setting(
                    Some(&demande.demandeur.as_str().into()),
                    Some(&demande.page.as_str().into()),
                    quoi.reglage,
                    valeur,
                );
            }
        }
        demande.conclure(reponse);
    }
    montrer();
}

/// L'onglet affiche `url`, ou se ferme (`None`) : les demandes d'un autre site ne valent plus.
pub fn oublier(navigateur: i32, url: Option<&str>) {
    let page = url.and_then(origine);
    let perimees: Vec<_> = DEMANDES.with_borrow_mut(|d| {
        d.extract_if(.., |d| {
            d.navigateur == navigateur && page.as_ref() != Some(&d.page)
        })
        .collect()
    });
    for demande in &perimees {
        demande.conclure(Reponse::PlusTard);
    }
    if !perimees.is_empty() {
        montrer();
    }
}

fn ajouter(demande: Demande) {
    DEMANDES.with_borrow_mut(|d| d.push(demande));
    // Une seconde demande ne remplace pas celle que l'utilisateur est en train de lire.
    if AFFICHEE.get().is_none() {
        montrer();
    }
}

wrap_permission_handler! {
    pub struct Permissions;

    impl PermissionHandler {
        fn on_request_media_access_permission(
            &self,
            navigateur: Option<&mut Browser>,
            _cadre: Option<&mut Frame>,
            demandeur: Option<&CefString>,
            bits: u32,
            suite: Option<&mut MediaAccessCallback>,
        ) -> i32 {
            let (micro, camera) = bits_media();
            let (Some(navigateur), Some(suite)) = (navigateur, suite) else { return 0 };
            let contexte = navigateur.host().and_then(|h| h.request_context());
            let demandeur = demandeur.and_then(|d| origine(&d.to_string()));
            let (Some(contexte), Some(demandeur), Some(page)) =
                (contexte, demandeur, page_de(navigateur))
            else {
                return 0;
            };
            if bits == 0 || bits & !(micro | camera) != 0 {
                return 0;
            }
            let mut voulues = Vec::new();
            if bits & camera != 0 {
                voulues.push(CAMERA);
            }
            if bits & micro != 0 {
                voulues.push(MICRO);
            }
            let etats: Vec<_> =
                voulues.iter().map(|q| lire(&contexte, &demandeur, &page, *q)).collect();
            // Chromium retient ce choix pour le site, quelle que soit la page qui l'intègre : un
            // cadre d'un autre site redemande donc à chaque fois.
            let integre = demandeur != page;
            if etats.contains(&ContentSettingValues::BLOCK) {
                return 0;
            }
            if !integre && etats.iter().all(|e| *e == ContentSettingValues::ALLOW) {
                suite.cont(bits);
                return 1;
            }
            ajouter(Demande {
                navigateur: navigateur.identifier(),
                demandeur,
                page,
                voulues,
                suite: Suite::Media(bits, suite.clone()),
            });
            1
        }

        fn on_show_permission_prompt(
            &self,
            navigateur: Option<&mut Browser>,
            id: u64,
            demandeur: Option<&CefString>,
            bits: u32,
            suite: Option<&mut PermissionPromptCallback>,
        ) -> i32 {
            let (Some(navigateur), Some(suite)) = (navigateur, suite) else { return 0 };
            let demandeur = demandeur.and_then(|d| origine(&d.to_string()));
            let (Some(demandeur), Some(page)) = (demandeur, page_de(navigateur)) else { return 0 };
            let voulues: Vec<_> = AUTORISATIONS
                .into_iter()
                .filter(|a| bits & a.bit() != 0)
                .collect();
            // Une demande groupée avec un droit que nous ne savons pas nommer est refusée en bloc.
            if bits == 0 || voulues.iter().fold(0, |b, a| b | a.bit()) != bits {
                return 0;
            }
            ajouter(Demande {
                navigateur: navigateur.identifier(),
                demandeur,
                page,
                voulues,
                suite: Suite::Invite(id, suite.clone()),
            });
            1
        }

        fn on_dismiss_permission_prompt(
            &self,
            _navigateur: Option<&mut Browser>,
            id: u64,
            _resultat: PermissionRequestResult,
        ) {
            let retiree = DEMANDES.with_borrow_mut(|d| {
                let avant = d.len();
                d.retain(|d| !matches!(d.suite, Suite::Invite(i, _) if i == id));
                d.len() != avant
            });
            if retiree {
                montrer();
            }
        }
    }
}

// --- Menu du site ---

const CHOIX: [(&str, ContentSettingValues); 3] = [
    ("Demander", ContentSettingValues::ASK),
    ("Autoriser", ContentSettingValues::ALLOW),
    ("Bloquer", ContentSettingValues::BLOCK),
];

/// Menu des autorisations du site affiché, ou `None` pour une page interne.
pub fn menu_du_site() -> Option<MenuModel> {
    let contexte = fenetre::contexte_actif()?;
    let page = fenetre::navigateur_actif().as_ref().and_then(page_de)?;
    let menu = habillage::menu(&mut MenuSite::new(page.clone()))?;
    menu.add_item(-1, Some(&page.as_str().into()));
    menu.set_enabled(-1, 0);
    menu.add_separator();
    for (i, quoi) in AUTORISATIONS.into_iter().enumerate() {
        let i = i as i32;
        // Sous Tor, tout le reste est refusé sans demander.
        if instance().espace == Espace::Tor && quoi.reglage != POPUPS.reglage {
            continue;
        }
        let actuel = lire(&contexte, &page, &page, quoi);
        let sous_menu = menu.add_sub_menu(100 + i, Some(&quoi.nom.into()))?;
        habillage::colorer_menu(&sous_menu);
        for (j, (nom, valeur)) in CHOIX.into_iter().enumerate() {
            // Une pop-up est bloquée ou permise, jamais demandée.
            if quoi.reglage == POPUPS.reglage && valeur == ContentSettingValues::ASK {
                continue;
            }
            let commande = 1000 + i * 10 + j as i32;
            sous_menu.add_radio_item(commande, Some(&nom.into()), i);
            sous_menu.set_checked(commande, (valeur == actuel) as i32);
        }
    }
    Some(menu)
}

wrap_menu_model_delegate! {
    struct MenuSite {
        page: String,
    }

    impl MenuModelDelegate {
        fn execute_command(
            &self,
            _menu: Option<&mut MenuModel>,
            commande: i32,
            _drapeaux: EventFlags,
        ) {
            let commande = commande - 1000;
            let quoi = AUTORISATIONS.get((commande / 10) as usize);
            let choix = CHOIX.get((commande % 10) as usize);
            let (Some(quoi), Some((_, valeur)), Some(contexte)) =
                (quoi, choix, fenetre::contexte_actif())
            else {
                return;
            };
            let page = self.page.as_str().into();
            contexte.set_content_setting(Some(&page), Some(&page), quoi.reglage, *valeur);
            fenetre::statut("Autorisation modifiée. Rechargez la page pour l'appliquer.");
        }
    }
}

/// À appeler avant la fin de CEF : toutes ses références doivent être rendues.
pub fn arreter() {
    drop(DEMANDES.take());
}
