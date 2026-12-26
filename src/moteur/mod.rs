//! Seul point de contact avec CEF.

mod assistant;
mod clients;
mod coffre;
mod danger;
pub(crate) mod dessin;
mod donnees;
mod edge;
mod extensions;
mod fenetre;
mod filtre;
mod greffe;
mod habillage;
mod instance;
mod maj;
#[cfg(any(target_os = "windows", feature = "essais"))]
mod passkey;
mod permissions;
mod telechargements;
mod veille;
#[cfg(target_os = "windows")]
mod windows;

use crate::adresse;
use cef::*;
use instance::{Espace, instance};
use std::path::PathBuf;

const WINDOWS: bool = cfg!(target_os = "windows");
const SCHEMA: &str = "naviguateur";
const HUB: &str = "naviguateur://hub/";
const HUB_EPHEMERE: &str = "naviguateur://ephemere/";
const HUB_TOR: &str = "naviguateur://tor/";

/// Connexions de fond vers Google sans utilité ici : heure du réseau et mode IA de la recherche.
/// L'inventaire complet est dans docs/architecture.md.
const FONCTIONS_COUPEES: &str = "NetworkTimeServiceQuerying,AimEnabled,AimServerEligibilityEnabled";

/// Sous Tor en plus : la recherche d'écrans et d'enceintes interroge le réseau local.
const FONCTIONS_COUPEES_TOR: &str = "MediaRouter,DialMediaRouteProvider,CastMediaRouteProvider";

/// Un contexte est immuable : un onglet garde le sien jusqu'à sa fermeture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Contexte {
    /// Direct, conservé sur disque.
    Comptes,
    /// Direct, en mémoire seulement.
    Ephemere,
    /// Par Tor, en mémoire seulement. N'existe que dans l'instance Tor, où il est le seul.
    Tor,
    /// Direct, en mémoire seulement, piloté par Claude. Sans rien des autres espaces.
    Assistant,
}

impl Contexte {
    /// Contexte habituel de cette instance.
    fn principal() -> Self {
        match instance().espace {
            Espace::Comptes => Contexte::Comptes,
            Espace::Tor => Contexte::Tor,
        }
    }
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
    if let Err(erreur) = instance::fixer(racine) {
        eprintln!("Démarrage impossible (dossier de données ou port local) : {erreur}");
        return 1;
    }
    let tor = instance().espace == Espace::Tor;
    let donnees = instance().dossier_moteur();
    if let Err(erreur) = creer_dossier_prive(&donnees) {
        eprintln!("Impossible de créer {} : {erreur}", donnees.display());
        return 1;
    }

    let reglages = Settings {
        no_sandbox: 0,
        // Ignore les options Chromium de la ligne de commande : ni --no-sandbox ni
        // --remote-debugging-port ne peuvent affaiblir le navigateur.
        command_line_args_disabled: 1,
        root_cache_path: chemin(&donnees),
        // L'espace Comptes est le contexte global, dans le profil « Default » de Chromium.
        cache_path: chemin(&donnees),
        locale: "fr".into(),
        accept_language_list: "fr-FR,fr,en-US,en".into(),
        // Un journal pourrait garder des adresses visitées sous Tor.
        log_severity: if tor {
            LogSeverity::DISABLE
        } else {
            LogSeverity::ERROR
        },
        log_file: chemin(&donnees.join("moteur.log")),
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
    danger::arreter();
    assistant::arreter();
    shutdown();
    // Historique propre à Chromium. Le nôtre fait foi, et « Effacer » ne toucherait pas celui-ci,
    // où les téléchargements s'écrivent malgré le réglage. Un arrêt brutal le laisse jusqu'au
    // prochain arrêt normal.
    for nom in ["History", "History-journal"] {
        let _ = std::fs::remove_file(donnees.join("Default").join(nom));
    }
    maj::installer();
    0
}

#[cfg(feature = "essais")]
fn port_essais() -> i32 {
    let variable = match instance().espace {
        Espace::Comptes => "NAVIGUATEUR_PORT_ESSAIS",
        Espace::Tor => "NAVIGUATEUR_PORT_ESSAIS_TOR",
    };
    std::env::var(variable)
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

/// Fait passer tout le réseau du moteur par Tor, trafic de fond compris.
fn router_par_tor(ligne: &mut CommandLine) {
    let proxy = format!("socks5://127.0.0.1:{}", instance().port_tor);
    for (nom, valeur) in [
        ("proxy-server", proxy.as_str()),
        // Chromium sort les adresses locales du proxy, sauf avec cette règle.
        ("proxy-bypass-list", "<-loopback>"),
        // Les noms sont résolus par Tor. Une résolution directe, même par erreur, échoue.
        ("host-resolver-rules", "MAP * ~NOTFOUND , EXCLUDE 127.0.0.1"),
    ] {
        ligne.append_switch_with_value(Some(&nom.into()), Some(&valeur.into()));
    }
    for nom in ["disable-quic", "disable-background-networking"] {
        ligne.append_switch(Some(&nom.into()));
    }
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
            let mut toutes = format!("{FONCTIONS_COUPEES},{deja}");
            if instance().espace == Espace::Tor {
                router_par_tor(ligne);
                toutes = format!("{FONCTIONS_COUPEES_TOR},{toutes}");
            }
            ligne.append_switch_with_value(Some(&nom), Some(&toutes.trim_end_matches(',').into()));
            // Sans cela, le tour des menus suit le thème du système. Les sites voient aussi « sombre ».
            ligne.append_switch(Some(&"force-dark-mode".into()));
            // Sous Wayland, la fenêtre commune passe par XWayland : voir greffe.rs.
            if cfg!(target_os = "linux") && greffe::possible() {
                ligne.append_switch_with_value(Some(&"ozone-platform".into()), Some(&"x11".into()));
            }
            #[cfg(feature = "essais")]
            if let Ok(journal) = std::env::var("NAVIGUATEUR_ESSAI_JOURNAL") {
                ligne.append_switch_with_value(
                    Some(&"log-net-log".into()),
                    Some(&journal.as_str().into()),
                );
            }
            #[cfg(feature = "essais")]
            if let Ok(hotes) = std::env::var("NAVIGUATEUR_ESSAI_HOTES") {
                ligne.append_switch_with_value(
                    Some(&"host-resolver-rules".into()),
                    Some(&hotes.as_str().into()),
                );
            }
            // Laisse un essai installer une extension par le port de débogage.
            #[cfg(feature = "essais")]
            ligne.append_switch(Some(&"enable-unsafe-extension-debugging".into()));
            // `command_line_args_disabled` a vidé la ligne de commande. On y remet la seule adresse
            // à ouvrir, pour qu'une deuxième instance la transmette à la première.
            if let Some(url) = instance::adresse_demandee() {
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

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(ProcessusPages::new())
        }
    }
}

wrap_render_process_handler! {
    struct ProcessusPages;

    impl RenderProcessHandler {
        fn on_browser_created(
            &self,
            navigateur: Option<&mut Browser>,
            infos: Option<&mut DictionaryValue>,
        ) {
            extensions::page_creee(navigateur, infos);
        }

        // Avant tout script de la page, dans chaque cadre.
        fn on_context_created(
            &self,
            navigateur: Option<&mut Browser>,
            _cadre: Option<&mut Frame>,
            contexte: Option<&mut V8Context>,
        ) {
            let Some(contexte) = contexte else { return };
            #[cfg(any(target_os = "windows", feature = "essais"))]
            passkey::contexte_cree(contexte);
            extensions::contexte_cree(navigateur, contexte);
        }
    }
}

wrap_browser_process_handler! {
    struct ProcessusPrincipal;

    impl BrowserProcessHandler {
        fn default_client(&self) -> Option<Client> {
            Some(extensions::client_de_passage())
        }

        fn on_context_initialized(&self) {
            let erreur = donnees::ouvrir();
            danger::programmer();
            fenetre::ouvrir(instance::adresse_demandee());
            if let Some(erreur) = erreur {
                fenetre::statut(&format!("Historique et favoris indisponibles : {erreur}"));
            }
            if instance().espace == Espace::Tor {
                if instance().greffe {
                    greffe::ecouter();
                }
                return instance::lancer_tor();
            }
            maj::programmer();
            extensions::suivre();
            #[cfg(feature = "essais")]
            if let Ok(url) = std::env::var("NAVIGUATEUR_ESSAI_EXTENSIONS_URL") {
                extensions::ouvrir(&url);
            }
            #[cfg(feature = "essais")]
            if std::env::var_os("NAVIGUATEUR_ESSAI_ASSISTANT").is_some() {
                assistant::ouvrir_acces();
            }
            #[cfg(feature = "essais")]
            if let Ok(url) = std::env::var("NAVIGUATEUR_ESSAI_EPHEMERE") {
                fenetre::nouvel_onglet(Contexte::Ephemere, Some(url), String::new());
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
            let url = arguments.into_iter().find_map(|a| adresse::externe(&a));
            fenetre::onglet_demande(url);
            1
        }
    }
}
