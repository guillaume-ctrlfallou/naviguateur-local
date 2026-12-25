//! Relie la passerelle MCP aux onglets. Elle décide de tout dans `naviguateur_mcp` ; ici, on ne fait
//! qu'exécuter et afficher ses questions.
//!
//! Les pages se lisent par le protocole DevTools interne au processus : aucun port n'est ouvert.

use super::fenetre;
use super::instance::instance;
use crate::adresse::nettoyer;
use crate::pages;
use cef::*;
use naviguateur_mcp::canal;
use naviguateur_mcp::garde::{Arret, Garde, Question};
use naviguateur_mcp::page::Page;
use naviguateur_mcp::session::Navigateur;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{JoinHandle, sleep};
use std::time::{Duration, Instant};
use url::Url;

/// Sans réponse de l'utilisateur, c'est non.
const DELAI_QUESTION: Duration = Duration::from_secs(120);
const DELAI_MOTEUR: Duration = Duration::from_secs(15);
const DELAI_CHARGEMENT: Duration = Duration::from_secs(20);
/// Le temps qu'un clic ou une adresse lance son chargement.
const DEPART: Duration = Duration::from_millis(300);
const PAS: Duration = Duration::from_millis(100);
/// Un clic destiné à la page ne doit pas répondre à une question qui vient d'apparaître.
const DELAI_ANTI_PIEGE: Duration = Duration::from_millis(500);

struct Acces {
    arret: Arc<Arret>,
    fil: JoinHandle<()>,
}

struct Posee {
    depuis: Instant,
    reponse: Sender<bool>,
}

static ACCES: Mutex<Option<Acces>> = Mutex::new(None);
/// Faux dès que CEF s'arrête : lui confier une tâche ensuite ferait planter.
static MOTEUR_OUVERT: Mutex<bool> = Mutex::new(true);
/// Appels au moteur qui attendent leur résultat, par numéro de message.
static ATTENTES: Mutex<Vec<(i32, Sender<Option<String>>)>> = Mutex::new(Vec::new());

thread_local! {
    /// Session en cours. N'existe que sur le fil d'interface.
    static GARDE: RefCell<Option<Arc<Garde>>> = RefCell::default();
    static QUESTION: RefCell<Option<Posee>> = RefCell::default();
    /// Écoute des réponses du moteur, par onglet.
    static ECOUTES: RefCell<HashMap<i32, Registration>> = RefCell::default();
}

fn verrou<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

// --- Accès ---

/// Ouvre l'accès jusqu'à l'arrêt du navigateur ou de l'assistant. Jamais au démarrage : c'est un
/// choix à refaire chaque fois.
pub fn ouvrir_acces() {
    let mut acces = verrou(&ACCES);
    if acces.as_ref().is_some_and(|a| !a.arret.est_arrete()) {
        return;
    }
    let ancien = acces.take();
    let arret = Arc::new(Arret::default());
    let service = arret.clone();
    let fil = std::thread::spawn(move || {
        // Il retire son fichier d'accès en finissant : le nouveau doit venir après.
        if let Some(ancien) = ancien {
            let _ = ancien.fil.join();
        }
        let resultat = canal::servir(&instance().racine, service.clone(), |garde| {
            Box::new(Pilote { garde })
        });
        service.arreter();
        confier(move || {
            if let Err(erreur) = resultat {
                fenetre::statut(&format!("Accès de Claude impossible : {erreur}"));
            }
            finir();
        });
    });
    pages::ACCES_ASSISTANT.store(true, SeqCst);
    *acces = Some(Acces { arret, fil });
}

/// Bouton d'arrêt. Rien de ce qui est en cours ne continue.
pub fn couper_acces() {
    if let Some(acces) = verrou(&ACCES).as_ref() {
        acces.arret.arreter();
    }
    pages::ACCES_ASSISTANT.store(false, SeqCst);
    confier(finir);
}

/// La fenêtre se ferme : toutes les références CEF doivent être rendues.
pub fn fenetre_fermee() {
    *verrou(&MOTEUR_OUVERT) = false;
    drop(GARDE.take());
    drop(QUESTION.take());
    let ecoutes = ECOUTES.take();
    drop(ecoutes);
}

/// À appeler avant la fin du processus, pour que le fichier d'accès disparaisse.
pub fn arreter() {
    if let Some(acces) = verrou(&ACCES).take() {
        acces.arret.arreter();
        let _ = acces.fil.join();
    }
}

/// Fin d'une session ou de l'accès.
fn finir() {
    let ouvert = verrou(&ACCES)
        .as_ref()
        .is_some_and(|a| !a.arret.est_arrete());
    pages::ACCES_ASSISTANT.store(ouvert, SeqCst);
    drop(GARDE.take());
    drop(QUESTION.take());
    fenetre::fermer_assistant(None);
    fenetre::montrer_assistant(None, None);
}

// --- Fil d'interface ---

type Travail = Box<dyn FnOnce() + Send>;

wrap_task! {
    struct Tache {
        travail: Arc<Mutex<Option<Travail>>>,
    }

    impl Task {
        fn execute(&self) {
            let travail = verrou(&self.travail).take();
            if let Some(travail) = travail {
                travail();
            }
        }
    }
}

/// Fait faire ce travail au fil d'interface, sans attendre. Rend faux si CEF s'arrête.
fn confier(travail: impl FnOnce() + Send + 'static) -> bool {
    let ouvert = verrou(&MOTEUR_OUVERT);
    let travail: Travail = Box::new(travail);
    *ouvert
        && post_task(
            ThreadId::UI,
            Some(&mut Tache::new(Arc::new(Mutex::new(Some(travail))))),
        ) == 1
}

/// Pareil, et attend le résultat. Jamais depuis le fil d'interface.
fn sur_ui<T: Send + 'static>(travail: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let (envoi, recu) = channel();
    confier(move || _ = envoi.send(travail()));
    recu.recv_timeout(DELAI_MOTEUR)
        .map_err(|_| "Le navigateur ne répond pas.".into())
}

/// Vrai si cet onglet de l'assistant peut charger cette adresse. Appelé avant chaque chargement.
pub fn navigation(navigateur: Option<&mut Browser>, cible: &str, envoi: bool) -> bool {
    // Page vide d'un onglet tout neuf.
    if cible == "about:blank" {
        return true;
    }
    let onglet = fenetre::numero_assistant(navigateur);
    let garde = GARDE.with_borrow(Clone::clone);
    let (Some(onglet), Some(garde), Ok(url)) = (onglet, garde, Url::parse(cible)) else {
        return false;
    };
    garde.navigation(onglet, &url, envoi) && super::danger::detour(cible).is_none()
}

/// Une pop-up s'ouvre dans le même onglet, donc passe par `navigation`.
pub fn meme_onglet(navigateur: Option<&mut Browser>, cible: &str) {
    if let Some(cadre) = navigateur.and_then(|n| n.main_frame()) {
        cadre.load_url(Some(&cible.into()));
    }
}

/// Réponse de l'utilisateur à la question affichée.
pub fn repondre(accord: bool) {
    let prete = |q: &mut Posee| q.depuis.elapsed() >= DELAI_ANTI_PIEGE;
    let posee = QUESTION.with_borrow_mut(|q| q.take_if(prete));
    if let Some(posee) = posee {
        let _ = posee.reponse.send(accord);
        fenetre::montrer_assistant(Some(EN_COURS), None);
    }
}

const EN_COURS: &str = "Claude navigue dans les onglets [Claude], sans vos comptes.";

/// La fin d'un nom de site est ce qui compte : c'est elle qu'on garde quand il est trop long.
fn court(site: &str) -> String {
    const MAX: usize = 70;
    let total = site.chars().count();
    if total <= MAX {
        return site.into();
    }
    format!("…{}", site.chars().skip(total - MAX).collect::<String>())
}

/// Question, puis texte entier à vérifier.
fn formuler(question: &Question) -> (String, Option<String>) {
    match question {
        Question::Session => (
            "Claude, ou un autre programme de ce PC, demande à naviguer ici. Il aura ses propres onglets, sans vos comptes.".into(),
            None,
        ),
        Question::Site { site, url } => (
            format!("Claude veut ouvrir {}", court(site)),
            Some(url.clone()),
        ),
        Question::Adresse { site, url } => (
            format!(
                "Claude veut envoyer cette adresse de {} caractères à {}",
                url.chars().count(),
                court(site)
            ),
            Some(url.clone()),
        ),
        Question::Saisie { site, champ, texte } => (
            format!(
                "Claude veut écrire {} caractères sur {}, champ {}",
                texte.chars().count(),
                court(site),
                nettoyer(champ, 60)
            ),
            Some(texte.replace('\n', " ⏎ ")),
        ),
        Question::Clic { site, bouton } => (
            format!("Claude veut cliquer sur {}", court(site)),
            Some(bouton.clone()),
        ),
    }
}

fn poser(question: &Question, garde: &Arc<Garde>, reponse: Sender<bool>) {
    GARDE.set(Some(garde.clone()));
    let (texte, detail) = formuler(question);
    fenetre::montrer_assistant(Some(&texte), Some(detail.as_deref()));
    QUESTION.set(Some(Posee {
        depuis: Instant::now(),
        reponse,
    }));
    #[cfg(feature = "essais")]
    if let Ok(reponse) = std::env::var("NAVIGUATEUR_ESSAI_ASSISTANT")
        && reponse != "manuel"
    {
        eprintln!("question assistant : {question:?}");
        QUESTION.with_borrow_mut(|q| {
            if let Some(q) = q {
                q.depuis -= DELAI_ANTI_PIEGE;
            }
        });
        // « session » : accepte la session, puis refuse tout.
        repondre(
            reponse == "autoriser" || (reponse == "session" && *question == Question::Session),
        );
    }
}

// --- DevTools interne ---

wrap_dev_tools_message_observer! {
    struct Ecoute;

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            _navigateur: Option<&mut Browser>,
            message: i32,
            succes: i32,
            resultat: Option<&[u8]>,
        ) {
            let mut attentes = verrou(&ATTENTES);
            if let Some(i) = attentes.iter().position(|a| a.0 == message) {
                let texte = String::from_utf8_lossy(resultat.unwrap_or(b"{}")).into_owned();
                let _ = attentes.swap_remove(i).1.send((succes == 1).then_some(texte));
            }
        }
    }
}

fn envoyer(onglet: i32, message: &str) -> bool {
    let Some(hote) = fenetre::navigateur_assistant(onglet).and_then(|n| n.host()) else {
        return false;
    };
    if !ECOUTES.with_borrow(|e| e.contains_key(&onglet)) {
        let Some(ecoute) = hote.add_dev_tools_message_observer(Some(&mut Ecoute::new())) else {
            return false;
        };
        ECOUTES.with_borrow_mut(|e| e.insert(onglet, ecoute));
    }
    hote.send_dev_tools_message(Some(message.as_bytes())) == 1
}

/// L'onglet n'existe plus.
pub fn oublier(onglet: i32) {
    let ecoute = ECOUTES.with_borrow_mut(|e| e.remove(&onglet));
    drop(ecoute);
}

// --- Actions demandées par la session ---

/// Ces fonctions s'exécutent dans un monde isolé : la page ne peut pas en changer le comportement.
/// La vérification et le clic se font d'un trait, sans que la page puisse glisser autre chose dessous.
const CLIQUER: &str = r"function () {
  const e = this;
  if (e.nodeType !== 1 || !e.isConnected) return 'absent';
  if (e.disabled) return 'verrouille';
  e.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
  const r = [...e.getClientRects()].find((r) => r.width > 1 && r.height > 1);
  if (!r) return 'couvert';
  const x = (Math.max(r.left, 0) + Math.min(r.right, innerWidth)) / 2;
  const y = (Math.max(r.top, 0) + Math.min(r.bottom, innerHeight)) / 2;
  let vu = document.elementFromPoint(x, y);
  while (vu?.shadowRoot) {
    const dedans = vu.shadowRoot.elementFromPoint(x, y);
    if (!dedans || dedans === vu) break;
    vu = dedans;
  }
  while (vu && vu !== e) vu = vu.parentNode ?? vu.host;
  if (!vu) return 'couvert';
  const o = { bubbles: true, cancelable: true, composed: true, view: window, clientX: x, clientY: y, button: 0, detail: 1 };
  e.dispatchEvent(new PointerEvent('pointerdown', { ...o, buttons: 1, isPrimary: true }));
  e.dispatchEvent(new MouseEvent('mousedown', { ...o, buttons: 1 }));
  e.focus?.({ preventScroll: true });
  e.dispatchEvent(new PointerEvent('pointerup', { ...o, isPrimary: true }));
  e.dispatchEvent(new MouseEvent('mouseup', o));
  if (e.click) e.click(); else e.dispatchEvent(new MouseEvent('click', o));
  return '';
}";

// shortcut: aucune touche n'est simulée. À revoir si des champs à suggestions ne réagissent pas.
const REMPLIR: &str = r"function (texte) {
  const e = this;
  if (e.nodeType !== 1 || !e.isConnected) return 'absent';
  if (e.disabled || e.readOnly) return 'verrouille';
  if (e instanceof HTMLSelectElement) {
    const voulu = texte.trim();
    const o = [...e.options].find((o) => o.text.trim() === voulu || o.label.trim() === voulu);
    if (!o || o.disabled) return 'option';
    e.selectedIndex = o.index;
  } else if (e instanceof HTMLTextAreaElement || (e instanceof HTMLInputElement
      && !['password', 'file', 'hidden', 'checkbox', 'radio', 'submit', 'button', 'image', 'reset'].includes(e.type))) {
    e.focus();
    e.value = texte;
    if (texte && !e.value) return 'format';
  } else if (e.isContentEditable) {
    e.focus();
    getSelection().selectAllChildren(e);
    if (!document.execCommand('insertText', false, texte)) e.textContent = texte;
  } else return 'verrouille';
  for (const nom of ['input', 'change']) e.dispatchEvent(new Event(nom, { bubbles: true, composed: true }));
  return '';
}";

struct Pilote {
    garde: Arc<Garde>,
}

impl Pilote {
    /// Attend, sans survivre à la session.
    fn attendre<T>(&self, recu: &Receiver<T>, delai: Duration) -> Option<T> {
        let fin = Instant::now() + delai;
        while Instant::now() < fin && !self.garde.est_finie() {
            match recu.recv_timeout(PAS) {
                Ok(valeur) => return Some(valeur),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
        None
    }

    fn appeler(&self, onglet: i32, methode: &str, parametres: Value) -> Result<String, String> {
        static NUMERO: AtomicI32 = AtomicI32::new(1);
        let id = NUMERO.fetch_add(1, SeqCst);
        let message = json!({ "id": id, "method": methode, "params": parametres }).to_string();
        let (envoi, recu) = channel();
        verrou(&ATTENTES).push((id, envoi));
        let envoye = sur_ui(move || envoyer(onglet, &message));
        let resultat = match envoye {
            Ok(true) => self.attendre(&recu, DELAI_MOTEUR).flatten(),
            _ => None,
        };
        verrou(&ATTENTES).retain(|a| a.0 != id);
        resultat.ok_or_else(|| "La page ne répond pas. Relisez-la, ou ouvrez-la de nouveau.".into())
    }

    fn valeur(&self, onglet: i32, methode: &str, parametres: Value) -> Result<Value, String> {
        serde_json::from_str(&self.appeler(onglet, methode, parametres)?)
            .map_err(|_| "Réponse illisible du moteur.".into())
    }

    /// Adresse de la page, une fois chargée ou après un délai : certaines chargent sans fin.
    fn chargee(&self, onglet: i32) -> Result<String, String> {
        let fin = Instant::now() + DELAI_CHARGEMENT;
        loop {
            let etat = sur_ui(move || {
                let navigateur = fenetre::navigateur_assistant(onglet)?;
                let url = CefString::from(&navigateur.main_frame()?.url()).to_string();
                Some((navigateur.is_loading() == 1, url))
            })?;
            let (charge, url) = etat.ok_or("Cet onglet est fermé.")?;
            if self.garde.est_finie() {
                return Err("Arrêté par l'utilisateur.".into());
            }
            if !charge || Instant::now() >= fin {
                return Ok(url);
            }
            sleep(PAS);
        }
    }

    /// Laisse partir le chargement qu'une action a pu lancer, puis l'attend.
    fn suivre(&self, onglet: i32) -> Result<(), String> {
        sleep(DEPART);
        self.chargee(onglet).map(drop)
    }

    fn executer(
        &self,
        onglet: i32,
        element: i64,
        fonction: &str,
        arguments: Value,
    ) -> Result<(), String> {
        let cadres = self.valeur(onglet, "Page.getFrameTree", json!({}))?;
        let monde = self.valeur(
            onglet,
            "Page.createIsolatedWorld",
            json!({ "frameId": cadres["frameTree"]["frame"]["id"], "worldName": "naviguateur" }),
        )?;
        let objet = self
            .valeur(
                onglet,
                "DOM.resolveNode",
                json!({ "backendNodeId": element, "executionContextId": monde["executionContextId"] }),
            )
            .map_err(|_| "Cet élément n'est plus dans la page : relisez-la.")?;
        let rendu = self.valeur(
            onglet,
            "Runtime.callFunctionOn",
            json!({
                "objectId": objet["object"]["objectId"],
                "functionDeclaration": fonction,
                "arguments": arguments,
                "returnByValue": true,
                "userGesture": true,
            }),
        )?;
        let erreur = match rendu["result"]["value"].as_str() {
            Some("") => return Ok(()),
            Some("absent") => "Cet élément n'est plus dans la page : relisez-la.",
            Some("couvert") => "Cet élément est caché ou recouvert par un autre.",
            Some("verrouille") => "Cet élément ne peut pas être modifié.",
            Some("option") => "Cette option n'existe pas : reprenez le texte exact d'une option.",
            Some("format") => "Ce champ refuse ce format. Une date s'écrit AAAA-MM-JJ.",
            _ => "Action impossible sur cet élément.",
        };
        Err(erreur.into())
    }
}

impl Navigateur for Pilote {
    fn demander(&mut self, question: &Question) -> bool {
        let (envoi, recu) = channel();
        let (posee, garde) = (question.clone(), self.garde.clone());
        if sur_ui(move || poser(&posee, &garde, envoi)).is_err() {
            return false;
        }
        let accord = self.attendre(&recu, DELAI_QUESTION);
        if accord.is_none() {
            confier(|| {
                if QUESTION.take().is_some() {
                    fenetre::montrer_assistant(Some(EN_COURS), None);
                }
            });
        }
        accord == Some(true)
    }

    fn ouvrir(&mut self, onglet: Option<i32>, url: &Url) -> Result<i32, String> {
        let cible = url.to_string();
        let ouvert = sur_ui(move || {
            if super::danger::detour(&cible).is_some() {
                return Err("Ce site est signalé comme dangereux : il n'est pas ouvert.");
            }
            let onglet = match onglet {
                Some(onglet) => onglet,
                None => fenetre::ouvrir_assistant().ok_or("Impossible d'ouvrir un onglet.")?,
            };
            let mut navigateur = fenetre::navigateur_assistant(onglet);
            if navigateur.is_none() {
                return Err("Cet onglet est fermé.");
            }
            meme_onglet(navigateur.as_mut(), &cible);
            Ok(onglet)
        })??;
        self.suivre(ouvert)?;
        Ok(ouvert)
    }

    fn page(&mut self, onglet: i32) -> Result<Page, String> {
        for _ in 0..3 {
            let avant = self.chargee(onglet)?;
            let acces = self.appeler(onglet, "Accessibility.getFullAXTree", json!({}))?;
            let dom = self.appeler(
                onglet,
                "DOMSnapshot.captureSnapshot",
                json!({ "computedStyles": ["opacity"] }),
            )?;
            // Le texte d'un site ne doit pas être attribué à un autre.
            if self.chargee(onglet)? == avant {
                let url = Url::parse(&avant).map_err(|_| "Aucune page dans cet onglet.")?;
                return Page::depuis_moteur(url, &acces, &dom)
                    .map_err(|_| "Réponse illisible du moteur.".into());
            }
        }
        Err("La page change sans arrêt : réessayez.".into())
    }

    fn cliquer(&mut self, onglet: i32, element: i64) -> Result<(), String> {
        self.executer(onglet, element, CLIQUER, json!([]))?;
        self.suivre(onglet)
    }

    fn remplir(&mut self, onglet: i32, element: i64, texte: &str) -> Result<(), String> {
        self.executer(onglet, element, REMPLIR, json!([{ "value": texte }]))
    }

    fn retour(&mut self, onglet: i32) -> Result<(), String> {
        let recule = sur_ui(move || {
            let navigateur = fenetre::navigateur_assistant(onglet)?;
            (navigateur.can_go_back() == 1).then(|| navigateur.go_back())
        })?;
        recule.ok_or("Aucune page précédente.")?;
        self.suivre(onglet)
    }

    fn fermer(&mut self, onglet: i32) {
        let _ = sur_ui(move || fenetre::fermer_assistant(Some(onglet)));
    }
}

impl Drop for Pilote {
    fn drop(&mut self) {
        let garde = self.garde.clone();
        confier(move || {
            // Une session plus récente a pu commencer : ses onglets ne sont pas les nôtres.
            let actuelle =
                GARDE.with_borrow(|g| g.as_ref().is_some_and(|g| Arc::ptr_eq(g, &garde)));
            if actuelle {
                finir();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_fin_d_un_site_reste_visible() {
        let site = format!("https://banque.fr.{}.pirate.fr", "a".repeat(200));
        let (texte, detail) = formuler(&Question::Site {
            site: site.clone(),
            url: format!("{site}/"),
        });
        assert!(texte.ends_with(".pirate.fr") && texte.chars().count() < 120);
        assert_eq!(detail, Some(format!("{site}/")));
    }
}
