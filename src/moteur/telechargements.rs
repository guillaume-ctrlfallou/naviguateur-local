//! Téléchargements en cours. Ceux qui sont finis vont dans la base, seulement pour Comptes.

use super::{Contexte, donnees, fenetre};
use crate::stockage::Etat;
use cef::*;
use std::cell::RefCell;

struct Telechargement {
    /// Les identifiants de CEF sont propres à chaque espace.
    cle: (Option<Contexte>, u32),
    navigateur: i32,
    chemin: String,
    url: String,
    /// `None` quand il est fini : on garde la ligne pour ne pas le noter deux fois.
    en_cours: Option<DownloadItemCallback>,
}

thread_local! {
    static LISTE: RefCell<Vec<Telechargement>> = RefCell::default();
}

pub fn en_cours() -> bool {
    LISTE.with_borrow(|l| l.iter().any(|t| t.en_cours.is_some()))
}

pub fn en_cours_dans(navigateur: i32) -> bool {
    LISTE.with_borrow(|l| {
        l.iter()
            .any(|t| t.navigateur == navigateur && t.en_cours.is_some())
    })
}

/// Annule le dernier commencé.
pub fn annuler() {
    let suite = LISTE.with_borrow(|l| l.iter().rev().find_map(|t| t.en_cours.clone()));
    if let Some(suite) = suite {
        suite.cancel();
    }
}

/// CEF ne suit plus les téléchargements d'un onglet fermé. Les annuler évite qu'un fichier arrive
/// sans que rien ne le montre.
pub fn onglet_ferme(navigateur: i32) {
    let perdus: Vec<_> = LISTE.with_borrow_mut(|l| {
        l.iter_mut()
            .filter(|t| t.navigateur == navigateur)
            .filter_map(|t| {
                let suite = t.en_cours.take()?;
                Some((suite, t.cle.0, t.chemin.clone(), t.url.clone()))
            })
            .collect()
    });
    for (suite, contexte, chemin, url) in &perdus {
        suite.cancel();
        if *contexte == Some(Contexte::Comptes) {
            donnees::avec(|s| s.noter_telechargement(chemin, url, Etat::Interrompu));
        }
    }
    if !perdus.is_empty() {
        fenetre::statut("Téléchargement interrompu : son onglet est fermé.");
    }
}

/// À appeler avant la fin de CEF : toutes ses références doivent être rendues.
pub fn arreter() {
    drop(LISTE.take());
}

/// Dossier imposé par les essais, à la place de la fenêtre « Enregistrer sous ».
#[cfg(feature = "essais")]
fn dossier_impose() -> Option<String> {
    std::env::var("NAVIGUATEUR_ESSAI_TELECHARGEMENTS").ok()
}

#[cfg(not(feature = "essais"))]
fn dossier_impose() -> Option<String> {
    None
}

fn avancement(navigateur: &mut Browser, element: &DownloadItem, suite: &DownloadItemCallback) {
    let chemin = CefString::from(&element.full_path()).to_string();
    if chemin.is_empty() {
        return;
    }
    let id = navigateur.identifier();
    let contexte = fenetre::contexte_de(Some(navigateur));
    let cle = (contexte, element.id());
    let fini = element.is_complete() == 1;
    let interrompu = element.is_canceled() == 1 || element.is_interrupted() == 1;
    let deja_fini = LISTE.with_borrow_mut(|l| {
        let ligne = match l.iter().position(|t| t.cle == cle) {
            Some(i) => &mut l[i],
            None => {
                l.push(Telechargement {
                    cle,
                    navigateur: id,
                    chemin: chemin.clone(),
                    url: CefString::from(&element.url()).to_string(),
                    en_cours: Some(suite.clone()),
                });
                l.last_mut().expect("ajouté ci-dessus")
            }
        };
        let deja_fini = ligne.en_cours.is_none();
        if fini || interrompu {
            ligne.en_cours = None;
        }
        deja_fini
    });
    if deja_fini {
        return;
    }
    let nom = chemin.rsplit(['/', '\\']).next().unwrap_or_default();
    if !fini && !interrompu && fenetre::fermeture_annoncee() {
        return;
    }
    let message = if fini {
        format!("Téléchargé : {chemin}")
    } else if interrompu {
        format!("Téléchargement interrompu : {nom}")
    } else {
        match element.percent_complete() {
            ..0 => format!("Téléchargement : {nom}"),
            pourcent => format!("Téléchargement : {pourcent} % de {nom}"),
        }
    };
    if (fini || interrompu) && contexte == Some(Contexte::Comptes) {
        let url = CefString::from(&element.url()).to_string();
        let etat = if fini {
            Etat::Termine
        } else {
            Etat::Interrompu
        };
        donnees::avec(|s| s.noter_telechargement(&chemin, &url, etat));
    }
    fenetre::statut(&message);
}

wrap_download_handler! {
    pub struct Telechargements;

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
            nom: Option<&CefString>,
            suite: Option<&mut BeforeDownloadCallback>,
        ) -> i32 {
            let Some(suite) = suite else { return 1 };
            if let (Some(dossier), Some(nom)) = (dossier_impose(), nom) {
                suite.cont(Some(&format!("{dossier}/{nom}").as_str().into()), 0);
                return 1;
            }
            // Toujours demander où enregistrer : aucun site ne dépose un fichier en silence.
            suite.cont(None, 1);
            1
        }

        fn on_download_updated(
            &self,
            navigateur: Option<&mut Browser>,
            element: Option<&mut DownloadItem>,
            suite: Option<&mut DownloadItemCallback>,
        ) {
            if let (Some(navigateur), Some(element), Some(suite)) = (navigateur, element, suite) {
                avancement(navigateur, element, suite);
            }
        }
    }
}
