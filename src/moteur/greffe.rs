//! Une seule fenêtre pour deux moteurs. L'instance Tor reste un autre processus, avec son propre
//! réseau, mais sa fenêtre est placée dans celle de Comptes, sous la barre d'onglets commune. Les
//! deux se parlent par l'entrée et la sortie standard de l'instance Tor, sans port ouvert.
//!
//! Seuls des ordres d'affichage, des titres d'onglets et des adresses à ouvrir passent par là.

use super::fenetre;
use super::instance::{Espace, commande, instance};
use crate::adresse;
use cef::*;
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, Stdio};
use std::time::Duration;

pub const ARGUMENT: &str = "--greffe";

/// De la fenêtre commune vers l'instance Tor. Les onglets sont désignés par leur numéro.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Ordre {
    Ouvrir(Option<String>),
    Activer(i32),
    Fermer(i32),
    /// Cet onglet recouvre une page de l'autre espace : « Retour » peut y mener.
    Precedente(i32),
    Agir(i32),
    Montrer,
    Cacher,
    Clavier,
    Quitter,
}

/// De l'instance Tor vers la fenêtre commune.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Nouvelle {
    /// Fenêtre créée, encore cachée.
    Fenetre(u64),
    /// Nouvel onglet, ou nouveau titre.
    Onglet(i32, String),
    /// Adresse affichée par un onglet, pour garder ceux des groupes.
    Adresse(i32, String),
    Actif(i32),
    Ferme(i32),
    Comptes(Option<String>),
    /// La page de cet onglet mène à cette adresse, à ouvrir en direct à sa place.
    Passage(i32, String),
    /// « Retour » vers la page que cet onglet recouvre.
    Retour(i32),
    Agir(i32),
    PleinEcran(bool),
    /// La fenêtre commune doit se fermer (Alt+F4 dans la page Tor).
    Quitter,
}

fn adresse_lue(texte: &str) -> Option<Option<String>> {
    if texte.is_empty() {
        return Some(None);
    }
    adresse::externe(texte).map(Some)
}

impl Ordre {
    fn ecrire(&self) -> String {
        match self {
            // Une adresse normalisée ne contient ni saut de ligne ni tabulation.
            Ordre::Ouvrir(url) => format!("ouvrir\t{}", url.as_deref().unwrap_or("")),
            Ordre::Activer(n) => format!("activer\t{n}"),
            Ordre::Fermer(n) => format!("fermer\t{n}"),
            Ordre::Precedente(n) => format!("precedente\t{n}"),
            Ordre::Agir(n) => format!("agir\t{n}"),
            Ordre::Montrer => "montrer\t".into(),
            Ordre::Cacher => "cacher\t".into(),
            Ordre::Clavier => "clavier\t".into(),
            Ordre::Quitter => "quitter\t".into(),
        }
    }

    fn lire(ligne: &str) -> Option<Self> {
        let (mot, reste) = ligne.split_once('\t')?;
        Some(match mot {
            "ouvrir" => Ordre::Ouvrir(adresse_lue(reste)?),
            "activer" => Ordre::Activer(reste.parse().ok()?),
            "fermer" => Ordre::Fermer(reste.parse().ok()?),
            "precedente" => Ordre::Precedente(reste.parse().ok()?),
            "agir" => Ordre::Agir(reste.parse().ok()?),
            "montrer" => Ordre::Montrer,
            "cacher" => Ordre::Cacher,
            "clavier" => Ordre::Clavier,
            "quitter" => Ordre::Quitter,
            _ => return None,
        })
    }
}

impl Nouvelle {
    fn ecrire(&self) -> String {
        match self {
            Nouvelle::Fenetre(n) => format!("fenetre\t{n}"),
            Nouvelle::Onglet(n, titre) => format!("onglet\t{n}\t{}", adresse::nettoyer(titre, 200)),
            Nouvelle::Adresse(n, url) => format!("adresse\t{n}\t{url}"),
            Nouvelle::Actif(n) => format!("actif\t{n}"),
            Nouvelle::Ferme(n) => format!("ferme\t{n}"),
            Nouvelle::Comptes(url) => format!("comptes\t{}", url.as_deref().unwrap_or("")),
            Nouvelle::Passage(n, url) => format!("passage\t{n}\t{url}"),
            Nouvelle::Retour(n) => format!("retour\t{n}"),
            Nouvelle::Agir(n) => format!("agir\t{n}"),
            Nouvelle::PleinEcran(oui) => format!("plein\t{}", *oui as i32),
            Nouvelle::Quitter => "quitter".into(),
        }
    }

    fn lire(ligne: &str) -> Option<Self> {
        let (mot, reste) = ligne.split_once('\t').unwrap_or((ligne, ""));
        Some(match mot {
            "fenetre" => Nouvelle::Fenetre(reste.parse().ok()?),
            "onglet" => {
                let (n, titre) = reste.split_once('\t')?;
                Nouvelle::Onglet(n.parse().ok()?, titre.into())
            }
            "adresse" => {
                let (n, url) = reste.split_once('\t')?;
                Nouvelle::Adresse(n.parse().ok()?, adresse::externe(url)?)
            }
            "actif" => Nouvelle::Actif(reste.parse().ok()?),
            "ferme" => Nouvelle::Ferme(reste.parse().ok()?),
            "comptes" => Nouvelle::Comptes(adresse_lue(reste)?),
            "passage" => {
                let (n, url) = reste.split_once('\t')?;
                Nouvelle::Passage(n.parse().ok()?, adresse::externe(url)?)
            }
            "retour" => Nouvelle::Retour(reste.parse().ok()?),
            "agir" => Nouvelle::Agir(reste.parse().ok()?),
            "plein" => Nouvelle::PleinEcran(reste == "1"),
            "quitter" => Nouvelle::Quitter,
            _ => return None,
        })
    }
}

// --- Côté fenêtre commune ---

struct Lien {
    entree: ChildStdin,
    fenetre: Option<u64>,
    /// Onglet demandé, pas encore annoncé par l'instance Tor.
    attendu: Option<Option<String>>,
}

thread_local! {
    /// Instance Tor affichée dans cette fenêtre. Fil d'interface seulement.
    static LIEN: RefCell<Option<Lien>> = const { RefCell::new(None) };
}

pub fn liee() -> bool {
    LIEN.with_borrow(Option::is_some)
}

/// Ouvre un onglet Tor dans cette fenêtre, en lançant l'instance Tor au besoin.
pub fn ouvrir_tor(url: Option<String>) {
    if liee() {
        ordonner(Ordre::Ouvrir(url.clone()));
        return LIEN.with_borrow_mut(|l| {
            if let Some(lien) = l {
                lien.attendu = Some(url);
            }
        });
    }
    let lancement = commande(Espace::Tor, &instance().racine, url.as_deref()).and_then(|mut c| {
        c.arg(ARGUMENT)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
    });
    let mut enfant = match lancement {
        Ok(enfant) => enfant,
        Err(erreur) => return fenetre::statut(&format!("Impossible d'ouvrir Tor : {erreur}")),
    };
    let entree = enfant.stdin.take().expect("demandée ci-dessus");
    let sortie = enfant.stdout.take().expect("demandée ci-dessus");
    LIEN.set(Some(Lien {
        entree,
        fenetre: None,
        attendu: Some(url),
    }));
    fenetre::statut("Ouverture de Tor…");
    std::thread::spawn(move || {
        for ligne in BufReader::new(sortie).lines().map_while(Result::ok) {
            if let Some(nouvelle) = Nouvelle::lire(&ligne) {
                post_task(ThreadId::UI, Some(&mut Recue::new(nouvelle)));
            }
        }
    });
    // La sortie peut rester ouverte dans un sous-processus : c'est la fin de l'enfant qui compte.
    std::thread::spawn(move || {
        let _ = enfant.wait();
        post_task(ThreadId::UI, Some(&mut Finie::new()));
    });
}

/// Montre ou cache la fenêtre Tor. Avant d'être placée dans la nôtre, elle resterait à part.
pub fn montrer(oui: bool) {
    if let Some(enfant) = LIEN.with_borrow(|l| l.as_ref()?.fenetre) {
        natif::rendre_clavier(oui.then_some(enfant));
        ordonner(if oui { Ordre::Montrer } else { Ordre::Cacher });
    }
}

/// Un onglet demandé ici n'est pas encore arrivé.
pub fn attendu() -> bool {
    LIEN.with_borrow(|l| l.as_ref().is_some_and(|l| l.attendu.is_some()))
}

/// Garde le clavier dans la fenêtre commune, alors qu'une page Tor est affichée.
pub fn lacher_clavier() {
    natif::rendre_clavier(None);
}

/// Redonne le clavier à la page Tor affichée.
pub fn rendre_clavier() {
    if let Some(enfant) = LIEN.with_borrow(|l| l.as_ref()?.fenetre) {
        natif::rendre_clavier(Some(enfant));
        ordonner(Ordre::Clavier);
    }
}

pub fn ordonner(ordre: Ordre) {
    LIEN.with_borrow_mut(|l| {
        if let Some(lien) = l {
            // Une instance arrêtée est traitée par `Finie`.
            let _ = writeln!(lien.entree, "{}", ordre.ecrire());
        }
    });
}

wrap_task! {
    struct Recue {
        nouvelle: Nouvelle,
    }

    impl Task {
        fn execute(&self) {
            match &self.nouvelle {
                Nouvelle::Fenetre(enfant) => {
                    LIEN.with_borrow_mut(|l| {
                        if let Some(lien) = l {
                            lien.fenetre = Some(*enfant);
                        }
                    });
                    if let Some((parent, cadre)) = fenetre::place_page() {
                        natif::adopter(*enfant, parent, cadre);
                    }
                    fenetre::montrer_tor();
                }
                Nouvelle::Actif(numero) => {
                    let attendu = LIEN.with_borrow_mut(|l| l.as_mut()?.attendu.take()).is_some();
                    fenetre::onglet_tor_actif(*numero, attendu);
                }
                autre => fenetre::nouvelle_de_tor(autre),
            }
        }
    }
}

wrap_task! {
    struct Finie;

    impl Task {
        fn execute(&self) {
            let lien = LIEN.take();
            natif::rendre_clavier(None);
            fenetre::tor_ferme();
            // Un onglet demandé pendant que la dernière page se fermait : on relance. Une instance
            // qui n'a jamais eu de fenêtre n'en aura pas plus la fois suivante.
            if let Some(Lien { fenetre: Some(_), attendu: Some(url), .. }) = lien
                && !fenetre::fermee()
            {
                ouvrir_tor(url);
            }
        }
    }
}

/// Remet la fenêtre Tor à sa place : celle de la page.
pub fn placer() {
    let enfant = LIEN.with_borrow(|l| l.as_ref()?.fenetre);
    if let (Some(enfant), Some((parent, cadre))) = (enfant, fenetre::place_page()) {
        natif::placer(enfant, parent, cadre);
    }
}

/// À la fermeture de la fenêtre : l'entrée se ferme, donc l'instance Tor s'arrête.
pub fn arreter() {
    drop(LIEN.take());
}

// --- Côté instance Tor ---

/// Écoute les ordres. La fin de l'entrée veut dire que la fenêtre commune n'existe plus.
pub fn ecouter() {
    std::thread::spawn(|| {
        for ligne in std::io::stdin().lines().map_while(Result::ok) {
            if let Some(ordre) = Ordre::lire(&ligne) {
                post_task(ThreadId::UI, Some(&mut Recu::new(ordre)));
            }
        }
        post_task(ThreadId::UI, Some(&mut Recu::new(Ordre::Quitter)));
        // Une page peut retenir la fermeture, mais personne ne peut plus lui répondre.
        std::thread::sleep(Duration::from_secs(5));
        std::process::exit(0);
    });
}

/// Prévient la fenêtre commune, s'il y en a une.
pub fn dire(nouvelle: Nouvelle) {
    if instance().greffe {
        let _ = writeln!(std::io::stdout().lock(), "{}", nouvelle.ecrire());
    }
}

wrap_task! {
    struct Recu {
        ordre: Ordre,
    }

    impl Task {
        fn execute(&self) {
            fenetre::ordre_recu(&self.ordre);
        }
    }
}

/// Donne le clavier à notre fenêtre, dans celle de l'autre processus.
pub fn prendre_clavier(fenetre: &Window) {
    natif::clavier(numero(fenetre));
    // Sous X11, la fenêtre qu'on vient de montrer ne peut pas encore le recevoir.
    post_delayed_task(ThreadId::UI, Some(&mut Clavier::new(numero(fenetre))), 150);
}

wrap_task! {
    struct Clavier {
        fenetre: u64,
    }

    impl Task {
        fn execute(&self) {
            natif::clavier(self.fenetre);
        }
    }
}

// --- Fenêtres du système ---

pub use natif::{activite, clic_en_cours, numero, possible, souris};

/// En pixels, dans la fenêtre commune.
#[derive(Clone, Copy, Debug)]
pub struct Cadre {
    pub x: i32,
    pub y: i32,
    pub largeur: u32,
    pub hauteur: u32,
}

#[cfg(target_os = "linux")]
pub mod natif {
    use super::Cadre;
    use cef::{ImplWindow, Window};
    use std::sync::atomic::{AtomicU32, Ordering};
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xkb::{self, ConnectionExt as _};
    use x11rb::protocol::xproto::*;
    use x11rb::rust_connection::RustConnection;

    thread_local! {
        static SERVEUR: Option<RustConnection> =
            RustConnection::connect(None).ok().map(|(connexion, _)| connexion);
    }

    /// Fenêtre Tor affichée, 0 si aucune.
    static MONTREE: AtomicU32 = AtomicU32::new(0);
    /// Petite fenêtre sans image, dans la nôtre, qui reçoit le clavier à la place de la page Tor.
    static RELAIS: AtomicU32 = AtomicU32::new(0);

    /// Wayland seul ne permet pas à une application d'en afficher une autre dans sa fenêtre.
    pub fn possible() -> bool {
        std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty())
    }

    pub fn numero(fenetre: &Window) -> u64 {
        fenetre.window_handle()
    }

    fn avec(f: impl FnOnce(&RustConnection) -> Result<(), x11rb::errors::ReplyError>) {
        SERVEUR.with(|s| {
            if let Some(s) = s
                && let Err(erreur) = f(s)
            {
                eprintln!("Fenêtre Tor : {erreur}");
            }
        });
    }

    /// Position dans la fenêtre, en pixels, et vrai si le bouton principal est enfoncé.
    pub fn souris(fenetre: u64) -> Option<(i32, bool)> {
        SERVEUR.with(|s| {
            let etat = s
                .as_ref()?
                .query_pointer(fenetre as u32)
                .ok()?
                .reply()
                .ok()?;
            Some((etat.win_x.into(), etat.mask.contains(KeyButMask::BUTTON1)))
        })
    }

    pub fn adopter(enfant: u64, parent: u64, cadre: Cadre) {
        avec(|s| {
            s.reparent_window(enfant as u32, parent as u32, cadre.x as i16, cadre.y as i16)?
                .check()
        });
        placer(enfant, parent, cadre);
        if RELAIS.load(Ordering::Relaxed) == 0 {
            std::thread::spawn(move || relayer_clavier(parent as u32));
        }
    }

    pub fn rendre_clavier(enfant: Option<u64>) {
        let enfant = enfant.unwrap_or(0) as u32;
        let avant = MONTREE.swap(enfant, Ordering::Relaxed);
        let relais = RELAIS.load(Ordering::Relaxed);
        if relais == 0 || avant == enfant {
            return;
        }
        avec(|s| {
            let parent = s.query_tree(relais)?.reply()?.parent;
            let actuel = s.get_input_focus()?.reply()?.focus;
            if enfant != 0 && actuel == parent {
                s.set_input_focus(InputFocus::PARENT, relais, x11rb::CURRENT_TIME)?;
            } else if enfant == 0 && (actuel == relais || actuel == avant) {
                s.set_input_focus(InputFocus::PARENT, parent, x11rb::CURRENT_TIME)?;
            }
            s.flush().map_err(Into::into)
        });
    }

    /// Annonce à la page Tor qu'elle a ou n'a plus le clavier.
    fn annoncer(s: &RustConnection, enfant: u32, actif: bool) -> Option<()> {
        let annonce = FocusInEvent {
            response_type: if actif {
                FOCUS_IN_EVENT
            } else {
                FOCUS_OUT_EVENT
            },
            detail: NotifyDetail::NONLINEAR,
            sequence: 0,
            event: enfant,
            mode: NotifyMode::NORMAL,
        };
        s.send_event(false, enfant, EventMask::FOCUS_CHANGE, annonce)
            .ok()?;
        s.flush().ok()
    }

    /// À chaque clic, le gestionnaire de fenêtres donne le clavier à la fenêtre commune, la seule
    /// qu'il connaît. Si la page Tor le recevait directement, elle le perdrait un instant à chaque
    /// clic et refermerait ses menus. C'est donc le relais qui le reçoit : il lui transmet les
    /// touches, et ne lui annonce la perte du clavier que si l'on change vraiment de fenêtre.
    fn relayer_clavier(parent: u32) -> Option<()> {
        let (s, _) = RustConnection::connect(None).ok()?;
        let suivi = ChangeWindowAttributesAux::new().event_mask(
            EventMask::FOCUS_CHANGE | EventMask::STRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_NOTIFY,
        );
        s.change_window_attributes(parent, &suivi)
            .ok()?
            .check()
            .ok()?;
        // Sans ce réglage, une touche maintenue ressemblerait à des frappes répétées.
        s.xkb_use_extension(1, 0).ok()?.reply().ok()?;
        let repetition = xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT;
        s.xkb_per_client_flags(
            xkb::ID::USE_CORE_KBD.into(),
            repetition,
            repetition,
            xkb::BoolCtrl::default(),
            xkb::BoolCtrl::default(),
            xkb::BoolCtrl::default(),
        )
        .ok()?
        .reply()
        .ok()?;
        let relais = s.generate_id().ok()?;
        let ecoute = CreateWindowAux::new()
            .event_mask(EventMask::KEY_PRESS | EventMask::KEY_RELEASE | EventMask::FOCUS_CHANGE);
        s.create_window(
            0,
            relais,
            parent,
            -1,
            -1,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &ecoute,
        )
        .ok()?
        .check()
        .ok()?;
        s.map_window(relais).ok()?.check().ok()?;
        RELAIS.store(relais, Ordering::Relaxed);
        // Rend le clavier au relais, sauf si une autre application l'a pris entre-temps.
        let reprendre = || {
            let enfant = MONTREE.load(Ordering::Relaxed);
            let actuel = s.get_input_focus().ok()?.reply().ok()?.focus;
            if enfant != 0 && (actuel == parent || actuel == enfant) {
                s.set_input_focus(InputFocus::PARENT, relais, x11rb::CURRENT_TIME)
                    .ok()?;
                s.flush().ok()?;
            } else if enfant != 0 && actuel == relais {
                annoncer(&s, enfant, true)?;
            }
            Some(())
        };
        reprendre()?;
        loop {
            let evenement = s.wait_for_event().ok()?;
            let enfant = MONTREE.load(Ordering::Relaxed);
            match evenement {
                Event::FocusIn(e) if e.mode != NotifyMode::GRAB && e.mode != NotifyMode::UNGRAB => {
                    if e.detail != NotifyDetail::POINTER {
                        reprendre()?;
                    }
                }
                Event::FocusOut(e)
                    if e.mode != NotifyMode::GRAB && e.mode != NotifyMode::UNGRAB =>
                {
                    if e.event == relais && e.detail == NotifyDetail::NONLINEAR {
                        // La page Tor l'a peut-être pris elle-même.
                        reprendre()?;
                    } else if e.event == parent
                        && e.detail != NotifyDetail::INFERIOR
                        && e.detail != NotifyDetail::POINTER
                        && enfant != 0
                    {
                        annoncer(&s, enfant, false)?;
                    }
                }
                // Une fenêtre qu'on remontre croit avoir gardé le clavier, et ignorerait l'annonce.
                Event::MapNotify(e) if e.window == enfant => {
                    annoncer(&s, enfant, false)?;
                    reprendre()?;
                }
                Event::KeyPress(mut e) | Event::KeyRelease(mut e) if enfant != 0 => {
                    e.event = enfant;
                    let masque = if e.response_type == KEY_PRESS_EVENT {
                        EventMask::KEY_PRESS
                    } else {
                        EventMask::KEY_RELEASE
                    };
                    s.send_event(false, enfant, masque, e).ok()?;
                    s.flush().ok()?;
                }
                Event::DestroyNotify(e) if e.window == parent => return None,
                _ => {}
            }
        }
    }

    pub fn placer(enfant: u64, parent: u64, cadre: Cadre) {
        let (enfant, parent) = (enfant as u32, parent as u32);
        avec(|s| {
            let valeurs = ConfigureWindowAux::new()
                .x(cadre.x)
                .y(cadre.y)
                .width(cadre.largeur)
                .height(cadre.hauteur);
            s.configure_window(enfant, &valeurs)?.check()?;
            // Chromium ne sait pas que la fenêtre commune a bougé : sans cette annonce, ses menus
            // s'ouvriraient à l'ancienne place.
            let racine = s.get_geometry(parent)?.reply()?.root;
            let coin = s
                .translate_coordinates(parent, racine, cadre.x as i16, cadre.y as i16)?
                .reply()?;
            let annonce = ConfigureNotifyEvent {
                response_type: CONFIGURE_NOTIFY_EVENT,
                sequence: 0,
                event: enfant,
                window: enfant,
                above_sibling: x11rb::NONE,
                x: coin.dst_x,
                y: coin.dst_y,
                width: cadre.largeur as u16,
                height: cadre.hauteur as u16,
                border_width: 0,
                override_redirect: false,
            };
            s.send_event(false, enfant, EventMask::STRUCTURE_NOTIFY, annonce)?
                .check()
        });
    }

    /// Voir `relayer_clavier` : c'est la fenêtre commune qui s'en occupe.
    pub fn clavier(_soi: u64) {}

    pub fn activite(_soi: u64, _active: bool) {}

    pub fn clic_en_cours() -> bool {
        false
    }

    /// L'instance Tor se montre elle-même, et le moteur d'Edge n'existe que sous Windows.
    pub fn montrer(_enfant: u64, _oui: bool) {}
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub mod natif {
    use super::Cadre;
    use cef::{ImplWindow, Window};
    use windows_sys::Win32::Foundation::{HWND, POINT};
    use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetKeyState, VK_LBUTTON,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    pub fn possible() -> bool {
        true
    }

    pub fn numero(fenetre: &Window) -> u64 {
        fenetre.window_handle().0 as u64
    }

    fn poignee(numero: u64) -> HWND {
        numero as usize as HWND
    }

    /// Seule l'application au premier plan peut en désigner une autre : on laisse la place à
    /// l'instance Tor, qui se met devant elle-même une fois visible.
    pub fn rendre_clavier(enfant: Option<u64>) {
        let Some(enfant) = enfant else { return };
        let mut processus = 0;
        // SAFETY : la poignée est vérifiée par Windows, et `processus` vit pendant l'appel.
        unsafe {
            GetWindowThreadProcessId(poignee(enfant), &mut processus);
            AllowSetForegroundWindow(processus);
        }
    }

    /// Dans une fenêtre enfant d'un autre processus, Chromium ne répond plus aux clics. La fenêtre Tor est donc posée sur la nôtre, qui la possède : elle reste devant
    /// elle, se réduit avec elle et n'a pas de bouton dans la barre des tâches.
    pub fn adopter(enfant: u64, parent: u64, cadre: Cadre) {
        let fenetre = poignee(enfant);
        // SAFETY : ces fonctions vérifient la poignée. Une fenêtre détruite entre-temps donne une
        // erreur, sans autre effet.
        unsafe {
            let bords = WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
            let style = GetWindowLongPtrW(fenetre, GWL_STYLE) as u32 & !bords | WS_POPUP;
            SetWindowLongPtrW(fenetre, GWL_STYLE, style as isize);
            SetWindowLongPtrW(fenetre, GWLP_HWNDPARENT, parent as isize);
        }
        placer(enfant, parent, cadre);
    }

    pub fn placer(enfant: u64, parent: u64, cadre: Cadre) {
        let mut coin = POINT {
            x: cadre.x,
            y: cadre.y,
        };
        // SAFETY : voir `adopter`. Sans attente : une instance Tor bloquée ne bloque pas celle-ci.
        unsafe {
            ClientToScreen(poignee(parent), &mut coin);
            SetWindowPos(
                poignee(enfant),
                std::ptr::null_mut(),
                coin.x,
                coin.y,
                cadre.largeur as i32,
                cadre.hauteur as i32,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_ASYNCWINDOWPOS,
            );
        }
    }

    pub fn clavier(soi: u64) {
        // SAFETY : voir `adopter`.
        unsafe {
            SetForegroundWindow(poignee(soi));
        }
    }

    /// Bouton de la souris enfoncé, ou relâché sans que la fenêtre l'ait encore appris.
    pub fn clic_en_cours() -> bool {
        // SAFETY : ces fonctions lisent un état, sans condition.
        unsafe { GetAsyncKeyState(VK_LBUTTON as i32) < 0 || GetKeyState(VK_LBUTTON as i32) < 0 }
    }

    /// Position dans la fenêtre, en pixels, et vrai si le bouton principal est enfoncé, au moment du
    /// dernier message lu : le clic qui suit le relâchement est donc déjà traité.
    pub fn souris(fenetre: u64) -> Option<(i32, bool)> {
        let mut point = POINT { x: 0, y: 0 };
        // SAFETY : voir `adopter`, et `point` vit pendant les appels.
        unsafe {
            let lue =
                GetCursorPos(&mut point) != 0 && ScreenToClient(poignee(fenetre), &mut point) != 0;
            lue.then_some((point.x, GetKeyState(VK_LBUTTON as i32) < 0))
        }
    }

    /// Pour le moteur d'Edge, qui ne se montre pas lui-même.
    pub fn montrer(enfant: u64, oui: bool) {
        // SAFETY : voir `adopter`. Sans attente, et sans prendre le clavier.
        unsafe {
            ShowWindowAsync(poignee(enfant), if oui { SW_SHOWNA } else { SW_HIDE });
        }
    }

    /// La barre de titre de la fenêtre commune reste celle d'une fenêtre active.
    pub fn activite(soi: u64, active: bool) {
        // SAFETY : voir `adopter`. Le message n'attend pas de réponse.
        unsafe {
            let parent = GetWindow(poignee(soi), GW_OWNER);
            if !parent.is_null() && (active || GetForegroundWindow() != parent) {
                PostMessageW(parent, WM_NCACTIVATE, active as usize, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_relus() {
        let url = Some("https://exemple.fr/a?b=c".to_string());
        for ordre in [
            Ordre::Ouvrir(url.clone()),
            Ordre::Ouvrir(None),
            Ordre::Activer(3),
            Ordre::Fermer(3),
            Ordre::Precedente(3),
            Ordre::Agir(7),
            Ordre::Montrer,
            Ordre::Cacher,
            Ordre::Clavier,
            Ordre::Quitter,
        ] {
            assert_eq!(Ordre::lire(&ordre.ecrire()), Some(ordre));
        }
        for nouvelle in [
            Nouvelle::Fenetre(u64::MAX),
            Nouvelle::Onglet(1, "Un titre".into()),
            Nouvelle::Adresse(1, "https://exemple.fr/".into()),
            Nouvelle::Actif(1),
            Nouvelle::Ferme(1),
            Nouvelle::Passage(2, url.clone().unwrap()),
            Nouvelle::Retour(2),
            Nouvelle::Comptes(url),
            Nouvelle::Comptes(None),
            Nouvelle::Agir(2),
            Nouvelle::PleinEcran(true),
            Nouvelle::Quitter,
        ] {
            assert_eq!(Nouvelle::lire(&nouvelle.ecrire()), Some(nouvelle));
        }
    }

    #[test]
    fn un_titre_ou_une_adresse_ne_fabrique_pas_de_message() {
        let piege = Nouvelle::Onglet(1, "a\ncomptes\thttps://pirate.fr/".into()).ecrire();
        assert!(!piege.contains('\n'));
        assert_eq!(Nouvelle::lire("comptes\tfile:///etc/passwd"), None);
        assert_eq!(Nouvelle::lire("adresse\t1\tnaviguateur://hub/"), None);
        assert_eq!(Nouvelle::lire("passage\t1\tfile:///etc/passwd"), None);
        assert_eq!(Ordre::lire("ouvrir\tjavascript:alert(1)"), None);
    }
}
