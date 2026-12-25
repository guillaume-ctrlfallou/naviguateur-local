//! Fenêtre et page WebView2. Tout se passe sur le fil principal, comme WebView2 l'exige.
#![allow(unsafe_code)] // Win32 et COM n'ont pas d'interface sûre.

use crate::video::{Service, pour_edge};
use crate::{Ordre, dire, lire, raccourci};
use std::cell::RefCell;
use std::sync::mpsc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PWSTR, w};

/// « Un ordre attend », envoyé par le fil qui lit l'entrée.
const ORDRE: u32 = WM_APP;
/// L'entrée est fermée : la fenêtre commune n'existe plus.
const FIN: u32 = WM_APP + 1;

struct Page {
    controleur: ICoreWebView2Controller,
    page: ICoreWebView2,
    ordres: mpsc::Receiver<Ordre>,
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

/// Lit une chaîne rendue par WebView2, et la libère.
fn texte(
    lire: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>,
) -> windows::core::Result<String> {
    let mut chaine = PWSTR::null();
    lire(&mut chaine)?;
    Ok(take_pwstr(chaine))
}

fn booleen(lire: impl FnOnce(*mut BOOL) -> windows::core::Result<()>) -> bool {
    let mut valeur = BOOL::default();
    lire(&mut valeur).is_ok() && valeur.as_bool()
}

pub fn lancer() -> Result<()> {
    let mut donnees = None;
    let mut adresse = None;
    for argument in std::env::args().skip(1) {
        match argument.strip_prefix("--donnees=") {
            Some(dossier) => donnees = Some(dossier.to_string()),
            None => adresse = Some(argument),
        }
    }
    let service = adresse.as_deref().and_then(pour_edge);
    let (Some(donnees), Some(adresse), Some(service)) = (donnees, adresse, service) else {
        return Err(Error::CallbackError("dossier ou adresse refusé".into()));
    };

    let fenetre = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        creer_fenetre(service)?
    };
    let (envoi, ordres) = mpsc::channel();
    let numero = fenetre.0 as isize;
    std::thread::spawn(move || {
        let prevenir = |message| unsafe {
            let _ = PostMessageW(Some(HWND(numero as _)), message, WPARAM(0), LPARAM(0));
        };
        for ligne in std::io::stdin().lines().map_while(std::result::Result::ok) {
            if let Some(ordre) = lire(service, &ligne)
                && envoi.send(ordre).is_ok()
            {
                prevenir(ORDRE);
            }
        }
        prevenir(FIN);
        // Une page bloquée ou une fenêtre déjà détruite ne doit pas laisser de processus derrière.
        std::thread::sleep(std::time::Duration::from_secs(5));
        std::process::exit(0);
    });

    let environnement = creer_environnement(&donnees)?;
    let controleur = creer_controleur(&environnement, fenetre)?;
    let page = unsafe { controleur.CoreWebView2()? };
    unsafe {
        regler(&page)?;
        surveiller(service, &controleur, &page, fenetre)?;
    }
    PAGE.set(Some(Page {
        controleur,
        page: page.clone(),
        ordres,
    }));
    ajuster(fenetre);
    unsafe { page.Navigate(&HSTRING::from(adresse))? };
    dire("fenetre", &numero.to_string());

    let mut message = MSG::default();
    unsafe {
        // Un ordre a pu arriver pendant la création, avant que la page puisse le suivre.
        let _ = PostMessageW(Some(fenetre), ORDRE, WPARAM(0), LPARAM(0));
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

unsafe fn creer_fenetre(service: &Service) -> windows::core::Result<HWND> {
    let classe = w!("NaviguateurEdge");
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let description = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: classe,
            ..Default::default()
        };
        if RegisterClassW(&description) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        CreateWindowExW(
            // Pas d'entrée à part dans la barre des tâches.
            WS_EX_TOOLWINDOW,
            classe,
            &HSTRING::from(service.affiche),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            800,
            600,
            None,
            None,
            Some(instance),
            None,
        )
    }
}

fn creer_environnement(donnees: &str) -> Result<ICoreWebView2Environment> {
    let options = CoreWebView2EnvironmentOptions::default();
    // Les rapports de plantage restent sur le PC au lieu de partir chez Microsoft.
    unsafe { options.set_is_custom_crash_reporting_enabled(true) };
    let options = ICoreWebView2EnvironmentOptions::from(options);
    let donnees = HSTRING::from(donnees);
    let (envoi, recu) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |suite| unsafe {
            CreateCoreWebView2EnvironmentWithOptions(None, &donnees, &options, &suite)
                .map_err(Error::WindowsError)
        }),
        Box::new(move |resultat, environnement| {
            resultat?;
            let _ = envoi.send(environnement);
            Ok(())
        }),
    )?;
    recu.recv().ok().flatten().ok_or(Error::SendError)
}

fn creer_controleur(
    environnement: &ICoreWebView2Environment,
    fenetre: HWND,
) -> Result<ICoreWebView2Controller> {
    let environnement = environnement.clone();
    let (envoi, recu) = mpsc::channel();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |suite| unsafe {
            environnement
                .CreateCoreWebView2Controller(fenetre, &suite)
                .map_err(Error::WindowsError)
        }),
        Box::new(move |resultat, controleur| {
            resultat?;
            let _ = envoi.send(controleur);
            Ok(())
        }),
    )?;
    recu.recv().ok().flatten().ok_or(Error::SendError)
}

/// Un réglage absent est une erreur : mieux vaut ne pas ouvrir la page que l'ouvrir moins protégée.
unsafe fn regler(page: &ICoreWebView2) -> windows::core::Result<()> {
    unsafe {
        let reglages: ICoreWebView2Settings8 = page.Settings()?.cast()?;
        reglages.SetAreDevToolsEnabled(false)?;
        reglages.SetAreBrowserAcceleratorKeysEnabled(false)?;
        reglages.SetAreHostObjectsAllowed(false)?;
        reglages.SetIsWebMessageEnabled(false)?;
        reglages.SetIsStatusBarEnabled(false)?;
        reglages.SetIsGeneralAutofillEnabled(false)?;
        reglages.SetIsPasswordAutosaveEnabled(false)?;
        // SmartScreen enverrait les adresses à Microsoft. Seuls les services de `video.rs` s'affichent ici.
        reglages.SetIsReputationCheckingRequired(false)
    }
}

unsafe fn surveiller(
    service: &'static Service,
    controleur: &ICoreWebView2Controller,
    page: &ICoreWebView2,
    fenetre: HWND,
) -> windows::core::Result<()> {
    let mut jeton = 0;
    unsafe {
        page.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, details| {
                let Some(details) = details else {
                    return Ok(());
                };
                // Refuser d'abord : une erreur de lecture ne doit rien laisser passer.
                details.SetCancel(true)?;
                let cible = texte(|t| details.Uri(t))?;
                if service.permet(&cible) {
                    details.SetCancel(false)?;
                } else if booleen(|b| details.IsUserInitiated(b)) && cible.starts_with("http") {
                    dire("comptes", &cible);
                }
                Ok(())
            })),
            &mut jeton,
        )?;
        page.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, details| {
                let Some(details) = details else {
                    return Ok(());
                };
                details.SetHandled(true)?;
                let cible = texte(|t| details.Uri(t))?;
                if booleen(|b| details.IsUserInitiated(b)) && cible.starts_with("http") {
                    dire("comptes", &cible);
                }
                Ok(())
            })),
            &mut jeton,
        )?;
        page.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, details| {
                details.map_or(Ok(()), |d| d.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY))
            })),
            &mut jeton,
        )?;
        page.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, details| {
                details.map_or(Ok(()), |d| d.SetCancel(true))
            })),
            &mut jeton,
        )?;
        // `mailto:` et autres lancent une application : rien de tel ici.
        page.cast::<ICoreWebView2_18>()?
            .add_LaunchingExternalUriScheme(
                &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, details| {
                    details.map_or(Ok(()), |d| d.SetCancel(true))
                })),
                &mut jeton,
            )?;
        page.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(|page, _| {
                if let Some(page) = page {
                    dire("adresse", &texte(|t| page.Source(t))?);
                }
                Ok(())
            })),
            &mut jeton,
        )?;
        page.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(|page, _| {
                if let Some(page) = page {
                    dire("titre", &texte(|t| page.DocumentTitle(t))?);
                }
                Ok(())
            })),
            &mut jeton,
        )?;
        page.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(|page, _| {
                if let Some(page) = page {
                    let retour = booleen(|b| page.CanGoBack(b)) as i32;
                    let avance = booleen(|b| page.CanGoForward(b)) as i32;
                    dire("historique", &format!("{retour}{avance}"));
                }
                Ok(())
            })),
            &mut jeton,
        )?;
        page.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(|page, _| {
                if let Some(page) = page {
                    let plein = booleen(|b| page.ContainsFullScreenElement(b));
                    dire("plein", if plein { "1" } else { "0" });
                }
                Ok(())
            })),
            &mut jeton,
        )?;
        page.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(|_, details| {
                let mut sorte = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(details) = details {
                    details.ProcessFailedKind(&mut sorte)?;
                }
                // Edge relance lui-même les autres, comme le processus graphique.
                if sorte == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                    || sorte == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                {
                    dire("echec", "la page s'est arrêtée");
                }
                Ok(())
            })),
            &mut jeton,
        )?;
        // Ctrl+T, Ctrl+W… appartiennent à la fenêtre commune.
        controleur.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, details| {
                let Some(details) = details else {
                    return Ok(());
                };
                let (mut sorte, mut touche) = (COREWEBVIEW2_KEY_EVENT_KIND::default(), 0);
                details.KeyEventKind(&mut sorte)?;
                details.VirtualKey(&mut touche)?;
                let enfoncee = |t: VIRTUAL_KEY| GetKeyState(i32::from(t.0)) < 0;
                let (maj, ctrl, alt) =
                    (enfoncee(VK_SHIFT), enfoncee(VK_CONTROL), enfoncee(VK_MENU));
                if (sorte == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    || sorte == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN)
                    && raccourci(touche, maj, ctrl, alt)
                {
                    details.SetHandled(true)?;
                    // Seule l'application au premier plan peut y mettre la fenêtre commune.
                    if let Ok(commune) = GetWindow(fenetre, GW_OWNER) {
                        let _ = SetForegroundWindow(commune);
                    }
                    let (maj, ctrl, alt) = (maj as u8, ctrl as u8, alt as u8);
                    dire("touche", &format!("{maj}{ctrl}{alt}{touche}"));
                }
                Ok(())
            })),
            &mut jeton,
        )
    }
}

fn ajuster(fenetre: HWND) {
    PAGE.with_borrow(|p| {
        if let Some(p) = p {
            let mut cadre = RECT::default();
            unsafe {
                let _ = GetClientRect(fenetre, &mut cadre);
                let _ = p.controleur.SetBounds(cadre);
            }
        }
    });
}

/// Donne le clavier à la page. Copié hors de PAGE : l'appel peut rappeler la procédure.
fn prendre_clavier() {
    if let Some(controleur) = PAGE.with_borrow(|p| p.as_ref().map(|p| p.controleur.clone())) {
        let _ = unsafe { controleur.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
    }
}

/// La barre de titre de la fenêtre commune reste celle d'une fenêtre active.
fn suivre_activation(fenetre: HWND, active: bool) {
    unsafe {
        if let Ok(commune) = GetWindow(fenetre, GW_OWNER)
            && (active || GetForegroundWindow() != commune)
        {
            let active = WPARAM(active as usize);
            let _ = PostMessageW(Some(commune), WM_NCACTIVATE, active, LPARAM(0));
        }
    }
}

fn suivre_ordres(fenetre: HWND) {
    // Copié hors de PAGE : une commande peut rappeler la procédure de la fenêtre.
    let Some((page, ordres)) = PAGE.with_borrow(|p| {
        let p = p.as_ref()?;
        let ordres: Vec<_> = p.ordres.try_iter().collect();
        Some((p.page.clone(), ordres))
    }) else {
        return;
    };
    for ordre in ordres {
        let _ = unsafe {
            match ordre {
                Ordre::Ouvrir(url) => page.Navigate(&HSTRING::from(url)),
                Ordre::Retour => page.GoBack(),
                Ordre::Avance => page.GoForward(),
                Ordre::Recharger => page.Reload(),
                Ordre::Clavier => {
                    let _ = SetForegroundWindow(fenetre);
                    prendre_clavier();
                    Ok(())
                }
                Ordre::Reduire => page.ExecuteScript(w!("document.exitFullscreen()"), None),
            }
        };
    }
}

extern "system" fn procedure(fenetre: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_SIZE => ajuster(fenetre),
        WM_SHOWWINDOW => {
            // Cachée, la page ne dessine plus.
            let page = PAGE.with_borrow(|p| p.as_ref().map(|p| p.controleur.clone()));
            if let Some(controleur) = page {
                let _ = unsafe { controleur.SetIsVisible(w.0 != 0) };
            }
        }
        WM_MOVE => PAGE.with_borrow(|p| {
            if let Some(p) = p {
                let _ = unsafe { p.controleur.NotifyParentWindowPositionChanged() };
            }
        }),
        WM_ACTIVATE => {
            suivre_activation(fenetre, w.0 & 0xFFFF != 0);
            return unsafe { DefWindowProcW(fenetre, message, w, l) };
        }
        WM_SETFOCUS => prendre_clavier(),
        ORDRE => suivre_ordres(fenetre),
        // Windows détruit cette fenêtre avec la fenêtre commune, qui la possède.
        FIN | WM_CLOSE | WM_DESTROY => {
            if let Some(p) = PAGE.take() {
                let _ = unsafe { p.controleur.Close() };
            }
            unsafe { PostQuitMessage(0) };
        }
        _ => return unsafe { DefWindowProcW(fenetre, message, w, l) },
    }
    LRESULT(0)
}
