//! Mise en veille des onglets inactifs : la page est détruite, l'onglet reste et se recharge quand
//! on y revient. Le style Alloy n'a pas l'équivalent de Chrome, qui garde aussi l'historique.

use super::fenetre;
use super::instance::instance;
use crate::reglages;
use cef::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

/// Vrai si la page peut disparaître sans rien interrompre. Un site qui mentirait ne ferait
/// qu'empêcher ou permettre sa propre veille.
/// Une page qui écoute `beforeunload` veut prévenir d'une perte : elle ne dort pas.
// shortcut: ne voit ni les cadres d'un autre site, ni le son d'une page qui ne déclare rien, ni une
// saisie cachée dans un composant. À revoir si quelque chose se perd à l'usage.
const SONDE: &str = "(() => {
  const libre = (f) => {
    const d = f.document, tous = (s) => [...d.querySelectorAll(s)];
    return !f.onbeforeunload && !getEventListeners(f).beforeunload
      && f.navigator.mediaSession?.playbackState !== 'playing' && d.designMode !== 'on'
      && !tous('audio, video').some((m) => !m.paused && !m.ended)
      && !tous('input, textarea').some((c) =>
        c.type === 'checkbox' || c.type === 'radio' ? c.checked !== c.defaultChecked
          : c.type !== 'hidden' && c.value !== c.defaultValue)
      && !tous('select').some((s) => [...s.options].some((o) => o.defaultSelected && !o.selected))
      && !tous('[contenteditable]:not([contenteditable=false])').some((e) => e.textContent.trim())
      && [...Array(f.length).keys()].every((i) => {
        try { f[i].document } catch { return true }
        return libre(f[i]);
      });
  };
  return libre(window);
})()";

thread_local! {
    /// Pages interrogées, tant que leur réponse n'est pas arrivée.
    static SONDES: RefCell<HashMap<i32, Registration>> = RefCell::default();
}

#[cfg(feature = "essais")]
fn delai_impose() -> Option<Duration> {
    let secondes = std::env::var("NAVIGUATEUR_ESSAI_VEILLE")
        .ok()?
        .parse()
        .ok()?;
    Some(Duration::from_secs(secondes))
}

#[cfg(not(feature = "essais"))]
fn delai_impose() -> Option<Duration> {
    None
}

/// Prochaine ronde. Aucune minuterie par onglet : une par minute pour toute la fenêtre.
pub fn programmer() {
    let periode = delai_impose().map_or(60_000, |_| 500);
    post_delayed_task(ThreadId::UI, Some(&mut Ronde::new()), periode);
}

/// À appeler avant la fin de CEF : toutes ses références doivent être rendues.
pub fn arreter() {
    let sondes = SONDES.take();
    drop(sondes);
}

fn sonder(navigateur: &Browser) {
    let id = navigateur.identifier();
    let Some(hote) = navigateur.host() else {
        return;
    };
    let Some(parametres) = dictionary_value_create() else {
        return;
    };
    parametres.set_string(Some(&"expression".into()), Some(&SONDE.into()));
    // Donne accès à `getEventListeners`.
    parametres.set_bool(Some(&"includeCommandLineAPI".into()), 1);
    let Some(inscription) = hote.add_dev_tools_message_observer(Some(&mut Reponse::new())) else {
        return;
    };
    let ancienne = SONDES.with_borrow_mut(|s| s.insert(id, inscription));
    drop(ancienne);
    hote.execute_dev_tools_method(
        0,
        Some(&"Runtime.evaluate".into()),
        Some(&mut parametres.clone()),
    );
}

wrap_task! {
    struct Ronde;

    impl Task {
        fn execute(&self) {
            if fenetre::fermee() {
                return;
            }
            let minutes = reglages::lire(&instance().racine).veille;
            let delai = delai_impose().unwrap_or(Duration::from_secs(u64::from(minutes) * 60));
            if !delai.is_zero() {
                for navigateur in fenetre::inactifs(delai) {
                    sonder(&navigateur);
                }
            }
            programmer();
        }
    }
}

wrap_dev_tools_message_observer! {
    struct Reponse;

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            navigateur: Option<&mut Browser>,
            _message: i32,
            succes: i32,
            resultat: Option<&[u8]>,
        ) {
            let Some(navigateur) = navigateur else { return };
            let accord = succes == 1
                && resultat.is_some_and(|r| {
                    String::from_utf8_lossy(r).contains(r#""type":"boolean","value":true"#)
                });
            // Pas tout de suite : on est dans un appel de ce navigateur.
            post_task(ThreadId::UI, Some(&mut Endormir::new(navigateur.identifier(), accord)));
        }
    }
}

wrap_task! {
    struct Endormir {
        id: i32,
        accord: bool,
    }

    impl Task {
        fn execute(&self) {
            let sonde = SONDES.with_borrow_mut(|s| s.remove(&self.id));
            if sonde.is_some() && self.accord {
                fenetre::endormir(self.id);
            }
            drop(sonde);
        }
    }
}

wrap_navigation_entry_visitor! {
    // Relève les adresses web visitées avant la page affichée.
    pub struct Precedentes {
        adresses: std::rc::Rc<RefCell<Vec<String>>>,
    }

    impl NavigationEntryVisitor {
        fn visit(
            &self,
            entree: Option<&mut NavigationEntry>,
            actuelle: i32,
            _indice: i32,
            _total: i32,
        ) -> i32 {
            if actuelle == 1 {
                return 0;
            }
            let url = entree.map(|e| CefString::from(&e.url()).to_string()).unwrap_or_default();
            if let Some(url) = crate::adresse::externe(&url) {
                self.adresses.borrow_mut().push(url);
            }
            1
        }
    }
}
