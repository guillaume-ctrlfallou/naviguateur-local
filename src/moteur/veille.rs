//! Mise en veille des onglets inactifs : la page est détruite, l'onglet reste et se recharge quand
//! on y revient. Le style Alloy n'a pas l'équivalent de Chrome, qui garde aussi l'historique : la
//! position dans la page et les pages d'avant et d'après sont donc gardées ici, en mémoire seulement.

use super::fenetre;
use super::instance::instance;
use crate::reglages;
use cef::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

/// Onglets gardés éveillés, celui affiché compris. Les autres s'endorment après `DELAI_SURPLUS`.
// shortcut: l'instance Tor a ses propres onglets, donc son propre compte. À réunir si l'usage montre
// beaucoup d'onglets dans les deux espaces à la fois.
const EVEILLES: usize = 3;
const DELAI_SURPLUS: Duration = Duration::from_secs(5 * 60);
/// Quand le PC manque de mémoire. Pas zéro : passer d'un onglet à l'autre ne doit pas tout recharger.
const DELAI_MANQUE: Duration = Duration::from_secs(60);

/// Position dans la page si elle peut disparaître sans rien interrompre, sinon `false`. Un site qui mentirait ne ferait
/// qu'empêcher ou permettre sa propre veille.
/// Une page qui écoute `beforeunload` veut prévenir d'une perte : elle ne dort pas.
// shortcut: ne voit ni les cadres d'un autre site, ni le son d'une page qui ne déclare rien, ni une
// saisie cachée dans un composant, ni la position dans un cadre ou un bloc qui défile. À revoir si quelque chose se perd à l'usage.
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
  return libre(window) && Math.round(scrollY);
})()";

thread_local! {
    /// Pages interrogées, tant que leur réponse n'est pas arrivée.
    static SONDES: RefCell<HashMap<i32, Registration>> = RefCell::default();
}

/// Pour les essais, en secondes : le délai général, et celui des onglets en trop (« 1800,2 »).
#[cfg(feature = "essais")]
fn delais_imposes() -> Option<(Duration, Duration)> {
    let valeur = std::env::var("NAVIGUATEUR_ESSAI_VEILLE").ok()?;
    let (general, surplus) = valeur.split_once(',').unwrap_or((&valeur, &valeur));
    let duree = |v: &str| v.parse().ok().map(Duration::from_secs);
    Some((duree(general)?, duree(surplus)?))
}

#[cfg(not(feature = "essais"))]
fn delais_imposes() -> Option<(Duration, Duration)> {
    None
}

/// Temps sans être regardé avant la veille. `rang` : 0 pour l'onglet caché vu en dernier.
/// `None` si l'utilisateur ne veut jamais de veille.
fn delai(rang: usize, general: Duration, surplus: Duration, manque: bool) -> Option<Duration> {
    let voulu = if manque {
        DELAI_MANQUE.min(surplus)
    } else if rang + 1 >= EVEILLES {
        surplus
    } else {
        general
    };
    (!general.is_zero()).then_some(voulu.min(general))
}

/// Vrai s'il reste moins d'un dixième de la mémoire du PC.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn memoire_manque() -> bool {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut etat = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `etat` est à nous, et `dwLength` annonce sa vraie taille.
    unsafe { GlobalMemoryStatusEx(&mut etat) != 0 && etat.dwMemoryLoad >= 90 }
}

#[cfg(not(target_os = "windows"))]
fn memoire_manque() -> bool {
    std::fs::read_to_string("/proc/meminfo").is_ok_and(|m| presque_pleine(&m))
}

#[cfg(any(test, not(target_os = "windows")))]
fn presque_pleine(meminfo: &str) -> bool {
    let valeur = |nom: &str| -> Option<u64> {
        let ligne = meminfo.lines().find_map(|l| l.strip_prefix(nom))?;
        ligne.split_whitespace().next()?.parse().ok()
    };
    matches!((valeur("MemTotal:"), valeur("MemAvailable:")), (Some(t), Some(d)) if d < t / 10)
}

/// Prochaine ronde. Aucune minuterie par onglet : une par minute pour toute la fenêtre.
pub fn programmer() {
    let periode = delais_imposes().map_or(60_000, |_| 500);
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
            let (general, surplus) = delais_imposes().unwrap_or_else(|| {
                let minutes = reglages::lire(&instance().racine).veille;
                (Duration::from_secs(u64::from(minutes) * 60), DELAI_SURPLUS)
            });
            let manque = memoire_manque();
            for navigateur in fenetre::inactifs(|rang| delai(rang, general, surplus, manque)) {
                sonder(&navigateur);
            }
            programmer();
        }
    }
}

/// Lit la réponse de la sonde. `None` si la page doit rester éveillée.
fn position(reponse: &[u8]) -> Option<u32> {
    let reponse = std::str::from_utf8(reponse).ok()?;
    let (_, valeur) = reponse.split_once(r#""type":"number","value":"#)?;
    valeur
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// Ramène la page à sa position. Elle peut grandir après son chargement : on insiste cinq secondes,
/// sauf si l'utilisateur s'en occupe.
pub fn defiler(navigateur: &Browser, position: u32) {
    let code = format!(
        "(() => {{
          const fin = Date.now() + 5000;
          let libre = true;
          for (const geste of ['wheel', 'touchstart', 'pointerdown', 'keydown'])
            addEventListener(geste, () => {{ libre = false }}, {{ once: true, capture: true, passive: true }});
          (function aller() {{
            if (!libre) return;
            scrollTo({{ top: {position}, behavior: 'instant' }});
            if (Math.abs(scrollY - {position}) > 1 && Date.now() < fin) setTimeout(aller, 200);
          }})();
        }})()"
    );
    if let Some(cadre) = navigateur.main_frame() {
        cadre.execute_java_script(Some(&code.as_str().into()), None, 0);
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
            let position = resultat.filter(|_| succes == 1).and_then(position);
            // Pas tout de suite : on est dans un appel de ce navigateur.
            post_task(ThreadId::UI, Some(&mut Endormir::new(navigateur.identifier(), position)));
        }
    }
}

wrap_task! {
    struct Endormir {
        id: i32,
        position: Option<u32>,
    }

    impl Task {
        fn execute(&self) {
            let sonde = SONDES.with_borrow_mut(|s| s.remove(&self.id));
            if let (Some(_), Some(position)) = (&sonde, self.position) {
                fenetre::endormir(self.id, position);
            }
            drop(sonde);
        }
    }
}

/// Adresses web autour de la page affichée, dans l'ordre de l'historique.
#[derive(Default)]
pub struct Autour {
    pub avant: Vec<String>,
    pub apres: Vec<String>,
    pub total: i32,
    passee: bool,
}

wrap_navigation_entry_visitor! {
    pub struct Releve {
        autour: std::rc::Rc<RefCell<Autour>>,
    }

    impl NavigationEntryVisitor {
        fn visit(
            &self,
            entree: Option<&mut NavigationEntry>,
            actuelle: i32,
            _indice: i32,
            total: i32,
        ) -> i32 {
            let mut autour = self.autour.borrow_mut();
            autour.total = total;
            if actuelle == 1 {
                autour.passee = true;
                return 1;
            }
            let url = entree.map(|e| CefString::from(&e.url()).to_string()).unwrap_or_default();
            if let Some(url) = crate::adresse::externe(&url) {
                if autour.passee {
                    autour.apres.push(url);
                } else {
                    autour.avant.push(url);
                }
            }
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trois_onglets_restent_eveilles() {
        let minutes = |m: u64| Duration::from_secs(m * 60);
        let voulu = |rang, general, manque| delai(rang, minutes(general), DELAI_SURPLUS, manque);
        // Avec l'onglet affiché, les deux derniers vus suivent le réglage.
        assert_eq!(voulu(0, 30, false), Some(minutes(30)));
        assert_eq!(voulu(1, 30, false), Some(minutes(30)));
        assert_eq!(voulu(2, 30, false), Some(DELAI_SURPLUS));
        assert_eq!(voulu(0, 30, true), Some(DELAI_MANQUE));
        // « Jamais » l'emporte sur tout.
        assert_eq!(voulu(9, 0, true), None);
    }

    #[test]
    fn memoire_presque_pleine() {
        let meminfo = |d| format!("MemTotal:  1000 kB\nMemFree:  1 kB\nMemAvailable:  {d} kB\n");
        assert!(presque_pleine(&meminfo(99)));
        assert!(!presque_pleine(&meminfo(100)));
        assert!(!presque_pleine(""));
    }

    #[test]
    fn reponse_de_la_sonde() {
        let lue = |valeur: &str| position(format!(r#"{{"result":{{{valeur}}}}}"#).as_bytes());
        assert_eq!(
            lue(r#""type":"number","value":1234,"description":"1234""#),
            Some(1234)
        );
        assert_eq!(
            lue(r#""type":"number","value":0,"description":"0""#),
            Some(0)
        );
        assert_eq!(lue(r#""type":"boolean","value":false"#), None);
    }
}
