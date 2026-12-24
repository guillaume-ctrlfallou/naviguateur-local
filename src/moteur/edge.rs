//! Netflix dans le moteur d'Edge, pour un onglet de Comptes sous Windows. Le nôtre n'a ni H.264, ni
//! AAC, ni Widevine signé. Un processus par onglet, `naviguateur-edge`, dont la fenêtre est posée
//! sur la page comme celle de Tor. Il s'arrête quand son entrée se ferme, donc avec l'onglet.

use super::greffe::natif;
use super::instance::instance;
use super::{WINDOWS, danger, fenetre};
use crate::{adresse, pages, reglages};
use cef::*;
use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use url::Url;

/// Avis avant le premier démarrage : rien de ce moteur ne tourne sans accord.
pub const PAGE: &str = "naviguateur://edge/";

pub struct Edge {
    /// Une nouvelle d'un processus déjà remplacé ne doit pas toucher au suivant.
    pub serie: u32,
    entree: ChildStdin,
    fenetre: Option<u64>,
    pub url: String,
    pub retour: bool,
    pub avance: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Nouvelle {
    Fenetre(u64),
    Adresse(String),
    Titre(String),
    Historique {
        retour: bool,
        avance: bool,
    },
    PleinEcran(bool),
    /// Lien vers un autre site : il s'ouvre dans notre moteur.
    Comptes(String),
    Touche {
        touche: i32,
        maj: bool,
        ctrl: bool,
        alt: bool,
    },
    Echec(String),
}

impl Nouvelle {
    fn lire(ligne: &str) -> Option<Self> {
        let (mot, reste) = ligne.split_once('\t')?;
        let drapeaux = |n: usize| {
            let lus: Vec<bool> = reste.chars().take(n).map(|c| c == '1').collect();
            (lus.len() == n).then_some(lus)
        };
        Some(match mot {
            "fenetre" => Nouvelle::Fenetre(reste.parse().ok()?),
            "adresse" => Nouvelle::Adresse(Some(reste).filter(|u| pour_edge(u))?.into()),
            "titre" => Nouvelle::Titre(reste.into()),
            "historique" => {
                let lus = drapeaux(2)?;
                Nouvelle::Historique {
                    retour: lus[0],
                    avance: lus[1],
                }
            }
            "plein" => Nouvelle::PleinEcran(reste == "1"),
            "comptes" => Nouvelle::Comptes(adresse::externe(reste)?),
            "touche" => {
                let lus = drapeaux(3)?;
                Nouvelle::Touche {
                    touche: reste.get(3..)?.parse().ok()?,
                    maj: lus[0],
                    ctrl: lus[1],
                    alt: lus[2],
                }
            }
            "echec" => Nouvelle::Echec(reste.into()),
            _ => return None,
        })
    }
}

/// Même règle que `naviguateur-edge`, qui la vérifie aussi.
fn pour_edge(url: &str) -> bool {
    Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.port().is_none()
            && u.host_str()
                .and_then(|h| h.strip_suffix("netflix.com"))
                .is_some_and(|debut| debut.is_empty() || debut.ends_with('.'))
    })
}

pub fn concerne(url: &str) -> bool {
    WINDOWS && pour_edge(url)
}

pub fn avis(url: &str) -> String {
    danger::adresse(PAGE, "", url)
}

pub fn page(adresse_page: &str) -> String {
    let (_, url) = danger::lire(adresse_page.trim_start_matches(PAGE));
    pages::avis_edge(&danger::adresse(PAGE, &danger::JETON, &url))
}

pub fn accepte() -> bool {
    reglages::lire(&instance().racine).edge
}

/// Page à ouvrir si `cible` est le lien d'accord de l'avis. Un site ne connaît pas son jeton.
pub fn accord(cible: &str) -> Option<String> {
    let (jeton, url) = danger::lire(cible.strip_prefix(PAGE)?);
    (jeton == *danger::JETON && concerne(&url)).then_some(url)
}

pub fn lancer(url: &str) -> std::io::Result<Edge> {
    static SERIE: AtomicU32 = AtomicU32::new(0);
    let serie = SERIE.fetch_add(1, Ordering::Relaxed);
    let exe = std::env::current_exe()?.with_file_name("naviguateur-edge.exe");
    let mut donnees = std::ffi::OsString::from("--donnees=");
    donnees.push(instance().racine.join("edge"));
    let mut commande = Command::new(exe);
    if !cfg!(feature = "essais") {
        // Elle pourrait ouvrir un port de débogage.
        commande.env_remove("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
    }
    let mut enfant = commande
        .arg(donnees)
        .arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let entree = enfant.stdin.take().expect("demandée ci-dessus");
    let sortie = enfant.stdout.take().expect("demandée ci-dessus");
    std::thread::spawn(move || {
        for ligne in BufReader::new(sortie).lines().map_while(Result::ok) {
            if let Some(nouvelle) = Nouvelle::lire(&ligne) {
                post_task(ThreadId::UI, Some(&mut Recue::new(serie, Some(nouvelle))));
            }
        }
    });
    // La sortie peut rester ouverte dans un sous-processus : c'est la fin de l'enfant qui compte.
    std::thread::spawn(move || {
        let _ = enfant.wait();
        post_task(ThreadId::UI, Some(&mut Recue::new(serie, None)));
    });
    Ok(Edge {
        serie,
        entree,
        fenetre: None,
        url: url.into(),
        retour: false,
        avance: false,
    })
}

wrap_task! {
    struct Recue {
        serie: u32,
        // `None` : le processus s'est arrêté.
        nouvelle: Option<Nouvelle>,
    }

    impl Task {
        fn execute(&self) {
            fenetre::nouvelle_d_edge(self.serie, self.nouvelle.as_ref());
        }
    }
}

impl Edge {
    pub fn ordonner(&mut self, ordre: &str) {
        // Un processus arrêté est traité par `Recue`.
        let _ = writeln!(self.entree, "{ordre}");
    }

    pub fn ouvrir(&mut self, url: &str) {
        // Une adresse normalisée ne contient ni saut de ligne ni tabulation.
        self.ordonner(&format!("ouvrir\t{url}"));
    }

    pub fn adopter(&mut self, enfant: u64) {
        self.fenetre = Some(enfant);
        if let Some((parent, cadre)) = fenetre::place_page() {
            natif::adopter(enfant, parent, cadre);
        }
    }

    pub fn placer(&self) {
        if let (Some(enfant), Some((parent, cadre))) = (self.fenetre, fenetre::place_page()) {
            natif::placer(enfant, parent, cadre);
        }
    }

    pub fn montrer(&self, oui: bool) {
        if let Some(enfant) = self.fenetre {
            natif::montrer(enfant, oui);
        }
    }

    pub fn rendre_clavier(&mut self) {
        if self.fenetre.is_some() {
            natif::rendre_clavier(self.fenetre);
            self.ordonner("clavier");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nouvelles_verifiees() {
        let lire = Nouvelle::lire;
        assert_eq!(lire("fenetre\t42"), Some(Nouvelle::Fenetre(42)));
        assert_eq!(lire("adresse\thttps://pirate.fr/"), None);
        assert_eq!(lire("adresse\thttps://fauxnetflix.com/"), None);
        assert!(lire("adresse\thttps://www.netflix.com/browse").is_some());
        assert_eq!(lire("comptes\tjavascript:alert(1)"), None);
        assert_eq!(
            lire("touche\t01084"),
            Some(Nouvelle::Touche {
                touche: 84,
                maj: false,
                ctrl: true,
                alt: false
            })
        );
        assert_eq!(lire("touche\t01"), None);
        assert_eq!(lire("historique\t1"), None);
    }
}
