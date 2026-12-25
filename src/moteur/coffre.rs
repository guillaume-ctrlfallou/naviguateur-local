//! Coffre de mots de passe dans la fenêtre : enregistrer, remplir, et les petites fenêtres natives
//! qui demandent les secrets. Le mot de passe maître n'est jamais tapé dans une page.
//!
//! Même règle que `fenetre` : ne jamais appeler CEF pendant que `DIALOGUE` est emprunté.

use super::instance::instance;
use super::{Contexte, fenetre};
use crate::adresse::nettoyer;
use crate::coffre::{self, Commande, Demande, Entree, Etat, Reponse, Secret};
use cef::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

type Resultat = Result<Reponse, &'static str>;

/// Ce que l'utilisateur a demandé sur une page, retenu tant que le coffre n'est pas ouvert.
#[derive(Clone)]
struct Geste {
    remplir: bool,
    onglet: i32,
    origine: String,
}

#[derive(Clone)]
enum Sujet {
    Creer(Option<Geste>),
    Ouvrir(Option<Geste>),
    Enregistrer(Geste),
    /// Plusieurs comptes pour ce site : un bouton pour chacun.
    Choisir(Geste, Vec<String>),
}

#[derive(Clone)]
struct Dialogue {
    numero: u32,
    fenetre: Window,
    sujet: Sujet,
    champs: Vec<Textfield>,
    message: LabelButton,
}

thread_local! {
    static NUMERO: Cell<u32> = const { Cell::new(0) };
    static DIALOGUE: RefCell<Option<Dialogue>> = const { RefCell::new(None) };
}

/// (onglet, origine) où s'est affiché un document isolé par `CSP: sandbox` : il a l'adresse du site
/// sans être le site, et le script de remplissage ne peut pas s'en assurer face à une page hostile.
// shortcut: le refus dure autant que l'onglet, même sur les autres pages du site. À affiner si un site
// courant isole une de ses pages.
static ISOLES: Mutex<BTreeSet<(i32, String)>> = Mutex::new(BTreeSet::new());

/// Appelé sur le fil réseau de CEF, pour chaque document principal.
pub fn noter_reponse(onglet: i32, url: &str, reponse: &Response) {
    let mut entetes = CefStringMultimap::new();
    reponse.header_map(Some(&mut entetes));
    let isole = entetes.into_iter().any(|(nom, valeurs)| {
        nom.eq_ignore_ascii_case("content-security-policy")
            && valeurs.iter().any(|v| coffre::csp_isole(v))
    });
    if isole
        && let Some(origine) = coffre::origine(url)
        && let Ok(mut isoles) = ISOLES.lock()
    {
        isoles.insert((onglet, origine));
    }
}

fn isole(geste: &Geste) -> bool {
    let cle = (geste.onglet, geste.origine.clone());
    ISOLES.lock().map_or(true, |isoles| isoles.contains(&cle))
}

// --- Demandes de l'utilisateur ---

/// Depuis le menu ou le clavier : le seul moyen de sortir un mot de passe du coffre.
pub fn demander(remplir: bool) {
    let mut navigateur = fenetre::navigateur_actif();
    if fenetre::contexte_de(navigateur.as_mut()) != Some(Contexte::Comptes) {
        return fenetre::statut("Les mots de passe ne servent que dans un onglet Comptes.");
    }
    let Some(navigateur) = navigateur else { return };
    let Some(origine) = coffre::origine(&url(&navigateur)) else {
        return fenetre::statut("Le coffre ne sert que sur un site en HTTPS.");
    };
    preparer(Some(Geste {
        remplir,
        onglet: navigateur.identifier(),
        origine,
    }));
}

/// Formulaire de la page « Mots de passe ». Appelable de tout fil.
pub fn traiter(demande: Demande) {
    let commande = match demande {
        Demande::Ouvrir => return sur_interface(|| preparer(None)),
        Demande::Verrouiller => Commande::Verrouiller,
        Demande::Supprimer(id) => Commande::Supprimer { id },
    };
    envoyer(commande, |resultat| {
        if let Err(erreur) = resultat {
            fenetre::statut(erreur);
        }
        actualiser_page();
    });
}

/// À appeler avant la fin de CEF : toutes ses références doivent être rendues.
pub fn arreter() {
    fermer();
}

fn url(navigateur: &Browser) -> String {
    navigateur
        .main_frame()
        .map(|c| CefString::from(&c.url()).to_string())
        .unwrap_or_default()
}

fn actualiser_page() {
    if let Some(navigateur) = fenetre::navigateur_actif()
        && url(&navigateur) == coffre::PAGE
    {
        navigateur.reload();
    }
}

/// Crée ou ouvre le coffre s'il le faut, puis reprend le geste.
fn preparer(geste: Option<Geste>) {
    envoyer(Commande::Etat, |resultat| match resultat {
        Ok(Reponse::Etat(Etat::Absent)) => montrer(Sujet::Creer(geste), &[]),
        Ok(Reponse::Etat(Etat::Verrouille)) => montrer(Sujet::Ouvrir(geste), &[]),
        Ok(_) => poursuivre(geste),
        Err(erreur) => fenetre::statut(erreur),
    });
}

fn poursuivre(geste: Option<Geste>) {
    match geste {
        None => actualiser_page(),
        Some(geste) if geste.remplir => proposer(geste),
        Some(geste) => montrer(Sujet::Enregistrer(geste), &[]),
    }
}

fn proposer(geste: Geste) {
    let origine = geste.origine.clone();
    envoyer(Commande::Correspondances { origine }, |resultat| {
        let entrees = match resultat {
            Ok(Reponse::Entrees(entrees)) => entrees,
            Ok(_) => return,
            Err(erreur) => return fenetre::statut(erreur),
        };
        match entrees.as_slice() {
            [] => fenetre::statut(&format!(
                "Aucun mot de passe enregistré pour {}.",
                geste.origine
            )),
            [seule] => remplir(geste, seule.id.clone(), false),
            _ => {
                let ids = entrees.iter().map(|e| e.id.clone()).collect();
                montrer(Sujet::Choisir(geste, ids), &entrees);
            }
        }
    });
}

fn remplir(geste: Geste, id: String, nouveau: bool) {
    let origine = geste.origine.clone();
    envoyer(Commande::Remplir { id, origine }, move |resultat| {
        let (identifiant, secret) = match resultat {
            Ok(Reponse::Identifiants {
                identifiant,
                mot_de_passe,
            }) => (identifiant, mot_de_passe),
            Ok(_) => return,
            Err(erreur) => return fenetre::statut(erreur),
        };
        let mut navigateur = browser_host_get_browser_by_identifier(geste.onglet);
        let la_meme = navigateur
            .as_ref()
            .is_some_and(|n| coffre::origine(&url(n)).as_ref() == Some(&geste.origine))
            && fenetre::contexte_de(navigateur.as_mut()) == Some(Contexte::Comptes);
        let cadre = navigateur.and_then(|n| n.main_frame()).filter(|_| la_meme);
        let Some(cadre) = cadre else {
            return fenetre::statut("La page a changé : rien n'a été rempli.");
        };
        if isole(&geste) {
            return fenetre::statut(
                "Ce site a affiché ici une page isolée. Ouvrez-le dans un nouvel onglet.",
            );
        }
        let code = coffre::script(&geste.origine, &identifiant, &secret, nouveau);
        cadre.execute_java_script(Some(&code.as_str().into()), None, 0);
        fenetre::statut(
            "Compte envoyé à la page. Si rien n'apparaît, cliquez dans le champ et recommencez.",
        );
    });
}

/// Ajoute le compte, ou change le mot de passe d'un compte déjà connu. Sans mot de passe, le coffre
/// en crée un et la page le reçoit. Rend l'identifiant de l'entrée à remplir, s'il y a lieu.
fn enregistrer(
    origine: String,
    identifiant: String,
    secret: Secret,
) -> Result<Option<String>, &'static str> {
    let racine = &instance().racine;
    let cherche = || {
        let commande = Commande::Correspondances {
            origine: origine.clone(),
        };
        Ok(match coffre::demander(racine, &commande)? {
            Reponse::Entrees(entrees) => entrees
                .into_iter()
                .find(|e| e.identifiant == identifiant)
                .map(|e| e.id),
            _ => None,
        })
    };
    let vide = secret.is_empty();
    let commande = match cherche()? {
        Some(_) if vide => return Err("Ce compte existe déjà : tapez son nouveau mot de passe."),
        Some(id) => Commande::Modifier {
            id,
            identifiant: None,
            mot_de_passe: Some(secret),
        },
        None => Commande::Ajouter {
            origine: origine.clone(),
            identifiant: identifiant.clone(),
            mot_de_passe: (!vide).then_some(secret),
        },
    };
    coffre::demander(racine, &commande)?;
    if vide { cherche() } else { Ok(None) }
}

// --- Travail hors du fil d'interface ---

type Suite = Box<dyn FnOnce() + Send>;

wrap_task! {
    struct SurInterface {
        suite: Arc<Mutex<Option<Suite>>>,
    }

    impl Task {
        fn execute(&self) {
            let suite = self.suite.lock().ok().and_then(|mut s| s.take());
            if let Some(suite) = suite {
                suite();
            }
        }
    }
}

fn sur_interface(suite: impl FnOnce() + Send + 'static) {
    let suite: Suite = Box::new(suite);
    let mut tache = SurInterface::new(Arc::new(Mutex::new(Some(suite))));
    post_task(ThreadId::UI, Some(&mut tache));
}

/// La clé du coffre prend jusqu'à une seconde à dériver : la fenêtre ne doit pas se figer.
fn en_fond<T: Send + 'static>(
    travail: impl FnOnce() -> T + Send + 'static,
    suite: impl FnOnce(T) + Send + 'static,
) {
    std::thread::spawn(|| {
        let resultat = travail();
        sur_interface(|| suite(resultat));
    });
}

fn envoyer(commande: Commande, suite: impl FnOnce(Resultat) + Send + 'static) {
    en_fond(
        move || coffre::demander(&instance().racine, &commande),
        suite,
    );
}

// --- Fenêtres natives ---

const LARGEUR: i32 = 520;
const VALIDER: i32 = 1;
const ANNULER: i32 = 2;
/// Identifiant du premier compte proposé.
const COMPTES: i32 = 3;
/// shortcut: les comptes suivants ne sont pas proposés. Une liste déroulante si le cas se présente.
const COMPTES_MAX: usize = 8;

fn montrer(sujet: Sujet, entrees: &[Entree]) {
    // Le coffre peut répondre après la fermeture de la fenêtre principale.
    if fenetre::fermee() {
        return;
    }
    // Une seule à la fois : la nouvelle demande remplace l'ancienne.
    fermer();
    let (titre, lignes, champs, valider) = match &sujet {
        Sujet::Creer(_) => (
            "Créer le coffre de mots de passe",
            vec![
                "Choisissez un mot de passe maître, 12 caractères au moins.".into(),
                "Personne ne pourra le retrouver si vous l'oubliez.".into(),
                "Coffre expérimental : pas de mot de passe important pour l'instant.".into(),
            ],
            vec![
                ("Mot de passe maître", true),
                ("Le même, encore une fois", true),
            ],
            Some("Créer"),
        ),
        Sujet::Ouvrir(_) => (
            "Ouvrir le coffre de mots de passe",
            vec![],
            vec![("Mot de passe maître", true)],
            Some("Ouvrir"),
        ),
        Sujet::Enregistrer(geste) => (
            "Enregistrer un mot de passe",
            vec![
                format!("Pour {}", geste.origine),
                "Laissez le mot de passe vide pour en créer un et le mettre dans la page.".into(),
            ],
            vec![
                ("Identifiant ou adresse mail", false),
                ("Mot de passe", true),
            ],
            Some("Enregistrer"),
        ),
        Sujet::Choisir(geste, _) => (
            "Choisir le compte",
            vec![format!("Pour {}", geste.origine)],
            vec![],
            None,
        ),
    };
    let comptes: Vec<_> = entrees
        .iter()
        .take(COMPTES_MAX)
        .map(|e| match e.identifiant.trim() {
            "" => "(sans identifiant)".into(),
            nom => nettoyer(nom, 60),
        })
        .collect();
    let hauteur = 90 + 40 * (lignes.len() + champs.len() + comptes.len()) as i32;
    let taille = Size {
        width: LARGEUR,
        height: hauteur,
    };
    let Some(fenetre) = window_create_top_level(Some(&mut DelegueDialogue::new(taille.clone())))
    else {
        return;
    };
    let construit = (|| {
        fenetre.set_to_box_layout(Some(&BoxLayoutSettings {
            inside_border_insets: Insets {
                top: 12,
                left: 16,
                bottom: 12,
                right: 16,
            },
            between_child_spacing: 8,
            cross_axis_alignment: AxisAlignment::STRETCH,
            ..Default::default()
        }))?;
        for ligne in &lignes {
            fenetre.add_child_view(Some(&mut View::from(&texte(&nettoyer(ligne, 100))?)));
        }
        let mut saisies = Vec::new();
        for (nom, secret) in champs {
            let champ = textfield_create(Some(&mut Saisie::new()))?;
            champ.set_password_input(secret as i32);
            champ.set_accessible_name(Some(&nom.into()));
            champ.set_placeholder_text(Some(&nom.into()));
            fenetre.add_child_view(Some(&mut View::from(&champ)));
            saisies.push(champ);
        }
        for (rang, nom) in comptes.iter().enumerate() {
            let bouton = bouton(nom, COMPTES + rang as i32)?;
            fenetre.add_child_view(Some(&mut View::from(&bouton)));
        }
        let message = texte("")?;
        fenetre.add_child_view(Some(&mut View::from(&message)));
        let rangee = panel_create(None)?;
        rangee.set_to_box_layout(Some(&BoxLayoutSettings {
            horizontal: 1,
            between_child_spacing: 8,
            main_axis_alignment: AxisAlignment::END,
            ..Default::default()
        }))?;
        rangee.add_child_view(Some(&mut View::from(&bouton("Annuler", ANNULER)?)));
        if let Some(valider) = valider {
            rangee.add_child_view(Some(&mut View::from(&bouton(valider, VALIDER)?)));
        }
        fenetre.add_child_view(Some(&mut View::from(&rangee)));
        Some((saisies, message))
    })();
    let Some((champs, message)) = construit else {
        return fenetre.close();
    };
    fenetre.set_title(Some(&titre.into()));
    fenetre.set_accelerator(ANNULER, fenetre::ECHAP, 0, 0, 0, 1);
    fenetre.center_window(Some(&taille));
    // Sous Windows, la barre de titre est prise sur cette taille et couperait les boutons.
    let manque = taille.height - fenetre.client_area_bounds_in_screen().height;
    if manque > 0 {
        fenetre.center_window(Some(&Size {
            width: taille.width,
            height: taille.height + manque,
        }));
    }
    let premier = champs.first().cloned();
    NUMERO.set(NUMERO.get() + 1);
    DIALOGUE.set(Some(Dialogue {
        numero: NUMERO.get(),
        fenetre: fenetre.clone(),
        sujet,
        champs,
        message,
    }));
    fenetre.show();
    if let Some(champ) = premier {
        champ.request_focus();
    }
}

fn texte(contenu: &str) -> Option<LabelButton> {
    let ligne = label_button_create(Some(&mut BoutonDialogue::new()), Some(&contenu.into()))?;
    ligne.set_accessible_name(Some(&contenu.into()));
    Some(ligne)
}

fn bouton(nom: &str, id: i32) -> Option<LabelButton> {
    let bouton = texte(nom)?;
    bouton.set_id(id);
    bouton.set_focusable(1);
    Some(bouton)
}

fn ouvert() -> Option<Dialogue> {
    DIALOGUE.with_borrow(Clone::clone)
}

fn fermer() {
    if let Some(dialogue) = DIALOGUE.take() {
        effacer(&dialogue);
        dialogue.fenetre.close();
    }
}

fn effacer(dialogue: &Dialogue) {
    for champ in &dialogue.champs {
        if champ.is_password_input() == 1 {
            champ.set_text(Some(&"".into()));
            champ.clear_edit_history();
        }
    }
}

fn avertir(dialogue: &Dialogue, message: &str) {
    dialogue.message.set_text(Some(&message.into()));
    dialogue.message.set_accessible_name(Some(&message.into()));
    dialogue.fenetre.layout();
}

/// Dit pourquoi et fait retaper le secret.
fn refuser(dialogue: &Dialogue, erreur: &str) {
    effacer(dialogue);
    avertir(dialogue, erreur);
    let secret = dialogue.champs.iter().find(|c| c.is_password_input() == 1);
    if let Some(champ) = secret {
        champ.request_focus();
    }
}

fn appuyer(id: i32) {
    let Some(dialogue) = ouvert() else { return };
    match id {
        VALIDER => valider(dialogue),
        ANNULER => fermer(),
        COMPTES.. => {
            if let Sujet::Choisir(geste, ids) = dialogue.sujet
                && let Some(id) = ids.get((id - COMPTES) as usize)
            {
                fermer();
                remplir(geste, id.clone(), false);
            }
        }
        _ => {}
    }
}

fn valider(dialogue: Dialogue) {
    let saisies: Vec<Secret> = dialogue
        .champs
        .iter()
        .map(|c| Zeroizing::new(CefString::from(&c.text()).to_string()))
        .collect();
    let (commande, geste) = match (&dialogue.sujet, saisies.as_slice()) {
        (Sujet::Creer(_), [maitre, encore]) if maitre != encore => {
            return refuser(&dialogue, "Les deux mots de passe sont différents.");
        }
        (Sujet::Creer(geste), [maitre, _]) => (
            Commande::Creer {
                maitre: maitre.clone(),
            },
            geste.clone(),
        ),
        (Sujet::Ouvrir(geste), [maitre]) => (
            Commande::Ouvrir {
                maitre: maitre.clone(),
            },
            geste.clone(),
        ),
        (Sujet::Enregistrer(geste), [identifiant, secret]) => {
            let (geste, origine) = (geste.clone(), geste.origine.clone());
            let (identifiant, secret) = (identifiant.trim().to_string(), secret.clone());
            return soumettre(
                dialogue,
                move || enregistrer(origine, identifiant, secret),
                |cree| match cree {
                    Some(id) => remplir(geste, id, true),
                    None => fenetre::statut("Mot de passe enregistré."),
                },
            );
        }
        _ => return,
    };
    soumettre(
        dialogue,
        move || coffre::demander(&instance().racine, &commande),
        |_| {
            actualiser_page();
            if geste.is_some() {
                poursuivre(geste);
            }
        },
    );
}

/// Envoie la saisie au coffre. En cas de refus, la fenêtre reste ouverte et dit pourquoi.
fn soumettre<T: Send + 'static>(
    dialogue: Dialogue,
    travail: impl FnOnce() -> Result<T, &'static str> + Send + 'static,
    suite: impl FnOnce(T) + Send + 'static,
) {
    avertir(&dialogue, "Un instant…");
    // Une seconde validation pendant l'attente partirait en double.
    dialogue.fenetre.set_enabled(0);
    let numero = dialogue.numero;
    en_fond(travail, move |resultat| {
        // Fermée ou remplacée entre-temps : l'utilisateur a renoncé à la suite.
        let Some(dialogue) = ouvert().filter(|d| d.numero == numero) else {
            return;
        };
        match resultat {
            Ok(valeur) => {
                fermer();
                suite(valeur);
            }
            Err(erreur) => {
                dialogue.fenetre.set_enabled(1);
                refuser(&dialogue, erreur);
            }
        }
    });
}

wrap_window_delegate! {
    struct DelegueDialogue {
        taille: Size,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _vue: Option<&mut View>) -> Size {
            self.taille.clone()
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn parent_window(
            &self,
            _fenetre: Option<&mut Window>,
            _menu: Option<&mut i32>,
            _activer: Option<&mut i32>,
        ) -> Option<Window> {
            fenetre::principale()
        }

        fn is_window_modal_dialog(&self, _fenetre: Option<&mut Window>) -> i32 {
            1
        }

        fn can_close(&self, _fenetre: Option<&mut Window>) -> i32 {
            1
        }

        fn on_accelerator(&self, _fenetre: Option<&mut Window>, id: i32) -> i32 {
            appuyer(id);
            1
        }

        fn on_window_destroyed(&self, fenetre: Option<&mut Window>) {
            let courante = ouvert().zip(fenetre).is_some_and(|(d, f)| {
                d.fenetre.is_same(Some(&mut View::from(&*f))) == 1
            });
            if courante {
                drop(DIALOGUE.take());
            }
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
    }
}

wrap_button_delegate! {
    struct BoutonDialogue {}

    impl ViewDelegate {}

    impl ButtonDelegate {
        fn on_button_pressed(&self, bouton: Option<&mut Button>) {
            if let Some(bouton) = bouton {
                appuyer(bouton.id());
            }
        }
    }
}

wrap_textfield_delegate! {
    struct Saisie {}

    impl ViewDelegate {}

    impl TextfieldDelegate {
        fn on_key_event(&self, _champ: Option<&mut Textfield>, touche: Option<&KeyEvent>) -> i32 {
            let valide = touche.is_some_and(|t| {
                t.type_ == KeyEventType::RAWKEYDOWN && t.windows_key_code == fenetre::ENTREE
            });
            if valide {
                appuyer(VALIDER);
            }
            valide as i32
        }
    }
}
