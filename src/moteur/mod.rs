//! Seul point de contact avec CEF.

mod clients;
mod fenetre;
mod permissions;
#[cfg(target_os = "windows")]
mod windows;

use crate::adresse;
use cef::*;
use std::path::PathBuf;

const SCHEMA: &str = "naviguateur";
const HUB: &str = "naviguateur://hub/";
const HUB_EPHEMERE: &str = "naviguateur://ephemere/";

/// Connexions de fond vers Google sans utilité ici : heure du réseau et mode IA de la recherche.
/// L'inventaire complet est dans docs/architecture.md.
const FONCTIONS_COUPEES: &str = "NetworkTimeServiceQuerying,AimEnabled,AimServerEligibilityEnabled";

/// Un contexte est immuable : un onglet garde le sien jusqu'à sa fermeture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Contexte {
    /// Direct, conservé sur disque.
    Comptes,
    /// Direct, en mémoire seulement.
    Ephemere,
}

/// Lance le processus courant : navigateur ou sous-processus de Chromium. Rend le code de sortie.
pub fn lancer(main_args: &MainArgs, sandbox_info: *mut u8) -> i32 {
    // Déclare la version de l'API avec laquelle on a compilé : un moteur plus récent de la même
    // branche reste compatible, un moteur qui ne la connaît pas est refusé.
    if api_hash(sys::CEF_API_VERSION_LAST, 0).is_null() {
        eprintln!("Ce moteur CEF est incompatible avec le navigateur.");
        return 1;
    }

    let mut app = Application::new();
    let code = execute_process(Some(main_args), Some(&mut app), sandbox_info);
    if code >= 0 {
        return code;
    }

    // Sous Linux, Chromium s'arrête de lui-même s'il ne trouve pas de sandbox utilisable.
    if cfg!(target_os = "windows") && sandbox_info.is_null() {
        eprintln!("Sandbox indisponible : le navigateur refuse de démarrer.");
        return 1;
    }

    let Some(racine) = dossier_donnees() else {
        eprintln!("Dossier de données introuvable.");
        return 1;
    };
    if let Err(erreur) = creer_dossier_prive(&racine) {
        eprintln!("Impossible de créer {} : {erreur}", racine.display());
        return 1;
    }

    let reglages = Settings {
        no_sandbox: 0,
        // Ignore les options Chromium de la ligne de commande : ni --no-sandbox ni
        // --remote-debugging-port ne peuvent affaiblir le navigateur.
        command_line_args_disabled: 1,
        root_cache_path: chemin(&racine),
        // L'espace Comptes est le contexte global, dans le profil « Default » de Chromium.
        cache_path: chemin(&racine),
        locale: "fr".into(),
        accept_language_list: "fr-FR,fr,en-US,en".into(),
        log_severity: LogSeverity::ERROR,
        log_file: chemin(&racine.join("moteur.log")),
        remote_debugging_port: port_essais(),
        ..Default::default()
    };
    if initialize(
        Some(main_args),
        Some(&reglages),
        Some(&mut app),
        sandbox_info,
    ) != 1
    {
        // Cas normal d'une deuxième instance : la première a reçu l'adresse à ouvrir.
        return get_exit_code();
    }
    run_message_loop();
    shutdown();
    0
}

#[cfg(feature = "essais")]
fn port_essais() -> i32 {
    std::env::var("NAVIGUATEUR_PORT_ESSAIS")
        .ok()
        .and_then(|port| port.parse().ok())
        .unwrap_or(0)
}

#[cfg(not(feature = "essais"))]
fn port_essais() -> i32 {
    0
}

fn chemin(chemin: &std::path::Path) -> CefString {
    chemin.to_string_lossy().as_ref().into()
}

/// `--donnees=DOSSIER`, sinon l'emplacement habituel du système.
fn dossier_donnees() -> Option<PathBuf> {
    if let Some(dossier) = std::env::args().find_map(|a| Some(a.strip_prefix("--donnees=")?.into()))
    {
        return std::path::absolute::<PathBuf>(dossier).ok();
    }
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    Some(base?.join("naviguateur"))
}

/// Sous Windows, %LOCALAPPDATA% est déjà réservé à l'utilisateur.
fn creer_dossier_prive(dossier: &std::path::Path) -> std::io::Result<()> {
    let mut creation = std::fs::DirBuilder::new();
    creation.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut creation, 0o700);
    creation.create(dossier)
}

fn premiere_adresse(mut args: impl Iterator<Item = String>) -> Option<String> {
    args.find_map(|a| adresse::externe(&a))
}

wrap_app! {
    struct Application;

    impl App {
        fn on_before_command_line_processing(
            &self,
            processus: Option<&CefString>,
            ligne: Option<&mut CommandLine>,
        ) {
            let Some(ligne) = ligne else { return };
            if processus.is_some_and(|p| !p.to_string().is_empty()) {
                return;
            }
            let nom = "disable-features".into();
            let deja = CefString::from(&ligne.switch_value(Some(&nom))).to_string();
            let toutes = format!("{FONCTIONS_COUPEES},{deja}");
            ligne.append_switch_with_value(Some(&nom), Some(&toutes.trim_end_matches(',').into()));
            #[cfg(feature = "essais")]
            if let Ok(journal) = std::env::var("NAVIGUATEUR_ESSAI_JOURNAL") {
                ligne.append_switch_with_value(
                    Some(&"log-net-log".into()),
                    Some(&journal.as_str().into()),
                );
            }
            // `command_line_args_disabled` a vidé la ligne de commande. On y remet la seule adresse
            // à ouvrir, pour qu'une deuxième instance la transmette à la première.
            if let Some(url) = premiere_adresse(std::env::args().skip(1)) {
                ligne.append_argument(Some(&url.as_str().into()));
            }
        }

        // Appelé dans tous les processus : ils doivent s'accorder sur les schémas.
        fn on_register_custom_schemes(&self, registre: Option<&mut SchemeRegistrar>) {
            use sys::cef_scheme_options_t::*;
            if let Some(registre) = registre {
                // DISPLAY_ISOLATED : un site ne peut ni pointer vers le hub ni l'encadrer.
                let options = CEF_SCHEME_OPTION_STANDARD as i32
                    | CEF_SCHEME_OPTION_SECURE as i32
                    | CEF_SCHEME_OPTION_DISPLAY_ISOLATED as i32;
                registre.add_custom_scheme(Some(&SCHEMA.into()), options);
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(ProcessusPrincipal::new())
        }
    }
}

wrap_browser_process_handler! {
    struct ProcessusPrincipal;

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            fenetre::ouvrir(premiere_adresse(std::env::args().skip(1)));
            #[cfg(feature = "essais")]
            if let Ok(url) = std::env::var("NAVIGUATEUR_ESSAI_EPHEMERE") {
                fenetre::nouvel_onglet(Contexte::Ephemere, Some(url));
            }
        }

        fn on_already_running_app_relaunch(
            &self,
            ligne: Option<&mut CommandLine>,
            _dossier: Option<&CefString>,
        ) -> i32 {
            let mut arguments = CefStringList::new();
            if let Some(ligne) = ligne {
                ligne.arguments(Some(&mut arguments));
            }
            fenetre::nouvel_onglet(Contexte::Comptes, premiere_adresse(arguments.into_iter()));
            1
        }
    }
}

wrap_scheme_handler_factory! {
    struct PagesInternes;

    impl SchemeHandlerFactory {
        fn create(
            &self,
            _navigateur: Option<&mut Browser>,
            _cadre: Option<&mut Frame>,
            _schema: Option<&CefString>,
            requete: Option<&mut Request>,
        ) -> Option<ResourceHandler> {
            let url = CefString::from(&requete?.url()).to_string();
            let page: &'static [u8] = match url.as_str() {
                HUB => include_bytes!("hub.html"),
                HUB_EPHEMERE => include_bytes!("ephemere.html"),
                _ => return None,
            };
            let flux = stream_reader_create_for_data(page.as_ptr().cast_mut(), page.len())?;
            Some(wrapper::stream_resource_handler::StreamResourceHandler::new_with_stream(
                "text/html".into(),
                flux,
            ))
        }
    }
}
