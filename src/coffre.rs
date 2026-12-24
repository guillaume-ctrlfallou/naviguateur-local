//! Coffre de mots de passe, côté navigateur : dialogue avec le processus `naviguateur-coffre`, page
//! « Mots de passe » et script de remplissage. Expérimental : le coffre n'a pas été audité.

use std::io::{self, BufRead, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use naviguateur_coffre::Erreur;
pub use naviguateur_coffre::{Commande, Entree, Etat, Reponse, Secret};
use url::Url;
use url::form_urlencoded::parse;
use zeroize::Zeroizing;

use crate::adresse::nettoyer;
use crate::pages::echapper;

pub const PAGE: &str = "naviguateur://motsdepasse/";
/// Le coffre se referme seul après ce temps sans servir.
const DELAI: u32 = 600;
/// Au-delà, le programme est tenu pour bloqué et arrêté. Un coffre venu d'ailleurs peut demander
/// quelques dizaines de secondes de calcul.
const PATIENCE: Duration = Duration::from_secs(120);

/// Lancé à la première demande. Il s'arrête avec le navigateur, quand son entrée se ferme.
static PROGRAMME: Mutex<Option<Programme>> = Mutex::new(None);

struct Programme {
    processus: Child,
    entree: ChildStdin,
    reponses: Receiver<Zeroizing<Vec<u8>>>,
}

impl Programme {
    fn lancer(racine: &Path) -> io::Result<Self> {
        let nom = format!("naviguateur-coffre{}", std::env::consts::EXE_SUFFIX);
        let exe = std::env::current_exe()?;
        let mut fichier = std::ffi::OsString::from("--fichier=");
        fichier.push(racine.join("coffre.kdbx"));
        let mut commande = Command::new(exe.parent().unwrap_or(Path::new(".")).join(nom));
        commande
            .arg(fichier)
            .arg(format!("--delai={DELAI}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::os::windows::process::CommandExt::creation_flags(&mut commande, CREATE_NO_WINDOW);
        }
        let mut processus = commande.spawn()?;
        let mut sortie = BufReader::new(processus.stdout.take().expect("demandée ci-dessus"));
        let (envoi, reponses) = channel();
        std::thread::spawn(move || {
            loop {
                let mut ligne = Zeroizing::new(Vec::new());
                let lus = sortie.read_until(b'\n', &mut ligne);
                if !matches!(lus, Ok(1..)) || envoi.send(ligne).is_err() {
                    return;
                }
            }
        });
        Ok(Self {
            entree: processus.stdin.take().expect("demandée ci-dessus"),
            reponses,
            processus,
        })
    }

    fn echanger(&mut self, commande: &Commande) -> io::Result<Reponse> {
        let mut demande = Zeroizing::new(serde_json::to_vec(commande)?);
        demande.push(b'\n');
        self.entree.write_all(&demande)?;
        let ligne = self.reponses.recv_timeout(PATIENCE);
        let ligne = ligne.map_err(io::Error::other)?;
        Ok(serde_json::from_slice(&ligne)?)
    }
}

impl Drop for Programme {
    fn drop(&mut self) {
        let _ = self.processus.kill();
        let _ = self.processus.wait();
    }
}

/// Peut prendre une seconde ou plus, donc jamais sur le fil d'interface ni sur le fil réseau de CEF :
/// ouvrir ou enregistrer dérive la clé du coffre. L'erreur est une phrase
/// à montrer.
pub fn demander(racine: &Path, commande: &Commande) -> Result<Reponse, &'static str> {
    const PANNE: &str = "Le coffre ne répond pas. Recommencez.";
    let mut place = PROGRAMME.lock().map_err(|_| PANNE)?;
    let mut programme = match place.take() {
        Some(programme) => programme,
        None => Programme::lancer(racine).map_err(|erreur| {
            eprintln!("Coffre : {erreur}");
            "Le programme du coffre est introuvable ou refuse de démarrer."
        })?,
    };
    // L'erreur n'est pas écrite : elle pourrait citer un secret. Le programme fautif est jeté.
    let reponse = programme.echanger(commande).map_err(|_| PANNE)?;
    *place = Some(programme);
    match reponse {
        Reponse::Erreur(erreur) => Err(phrase(erreur)),
        reponse => Ok(reponse),
    }
}

fn phrase(erreur: Erreur) -> &'static str {
    match erreur {
        Erreur::Illisible => "Demande refusée par le coffre.",
        Erreur::Absent => "Il n'y a pas encore de coffre.",
        Erreur::DejaCree => "Un coffre existe déjà.",
        Erreur::Verrouille => "Le coffre s'est refermé. Recommencez.",
        Erreur::MaitreTropCourt => "Il faut au moins 12 caractères.",
        Erreur::MauvaisMotDePasse => "Ce mot de passe n'ouvre pas le coffre.",
        Erreur::Abime => "Le fichier du coffre est abîmé ou demande trop de mémoire.",
        Erreur::AncienFormat => "Ce coffre est d'un format trop ancien : il faut KDBX 4.",
        Erreur::ModifieAilleurs => {
            "Un autre programme a modifié le coffre. Il est refermé : rouvrez-le et recommencez."
        }
        Erreur::Origine => "Le coffre ne sert qu'au site enregistré, en HTTPS.",
        Erreur::Introuvable => "Ce compte n'est plus dans le coffre.",
        Erreur::Renvoi => "Ce compte renvoie à un autre : ouvrez-le avec KeePassXC.",
        Erreur::NonEnregistre => "Rien n'a été enregistré : le disque a refusé l'écriture.",
    }
}

/// Origine d'une page où le coffre peut servir : HTTPS seulement.
pub fn origine(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    (url.scheme() == "https").then(|| url.origin().ascii_serialization())
}

/// Vrai si cette règle `Content-Security-Policy` prive le document de l'origine de son adresse.
pub fn csp_isole(valeur: &str) -> bool {
    valeur.to_ascii_lowercase().split([';', ',']).any(|regle| {
        let mut mots = regle.split_ascii_whitespace();
        mots.next() == Some("sandbox") && !mots.any(|m| m == "allow-same-origin")
    })
}

/// Ce que demande un formulaire de la page.
pub enum Demande {
    Ouvrir,
    Verrouiller,
    Supprimer(String),
}

pub fn lire_formulaire(corps: &[u8]) -> Option<Demande> {
    let champ = |nom: &str| parse(corps).find(|p| p.0 == nom).map(|p| p.1.into_owned());
    match champ("action")?.as_str() {
        "ouvrir" => Some(Demande::Ouvrir),
        "verrouiller" => Some(Demande::Verrouiller),
        "supprimer" => champ("id").map(Demande::Supprimer),
        _ => None,
    }
}

pub fn page(racine: &Path) -> String {
    let etat = demander(racine, &Commande::Etat);
    let liste = match etat {
        Ok(Reponse::Etat(Etat::Ouvert)) => demander(racine, &Commande::Lister),
        _ => Ok(Reponse::Fait),
    };
    let contenu = match (etat, liste) {
        (Err(erreur), _) | (_, Err(erreur)) => format!("<p>{}</p>\n", echapper(erreur)),
        (Ok(Reponse::Etat(Etat::Absent)), _) => "<p>Vous n'avez pas encore de coffre.</p>\n<form method=\"post\"><button name=\"action\" value=\"ouvrir\">Créer le coffre</button></form>\n".into(),
        (_, Ok(Reponse::Entrees(entrees))) => tableau(&entrees),
        _ => "<p>Le coffre est fermé.</p>\n<form method=\"post\"><button name=\"action\" value=\"ouvrir\">Ouvrir le coffre</button></form>\n".into(),
    };
    format!(
        "<p><strong>Expérimental :</strong> ce coffre n'a pas été audité par des spécialistes. N'y mettez pas encore vos mots de passe importants.</p>\n{contenu}<p>Sur un site en HTTPS, dans un onglet Comptes, le menu propose « Enregistrer un mot de passe » (Ctrl+Maj+S) et « Remplir le mot de passe » (Ctrl+Maj+L). Le fichier <code>coffre.kdbx</code>, dans le dossier de ce profil, s'ouvre aussi avec KeePassXC : c'est là que vous pouvez lire un mot de passe ou changer le mot de passe maître.</p>\n"
    )
}

fn tableau(entrees: &[Entree]) -> String {
    let mut html = String::from(
        "<form method=\"post\"><button name=\"action\" value=\"verrouiller\">Fermer le coffre</button></form>\n",
    );
    if entrees.is_empty() {
        return html + "<p>Le coffre est vide.</p>\n";
    }
    html += "<ul class=\"liste\">\n";
    for e in entrees {
        let montrer = |texte: &str| echapper(&nettoyer(texte, 200));
        let titre = montrer(if e.titre.trim().is_empty() {
            &e.adresse
        } else {
            &e.titre
        });
        html += &format!(
            r#"<li><div><strong>{titre}</strong><small>{}</small><small>{}</small><details><summary>Supprimer<span class="cache"> {titre}</span></summary><p>Le compte ira dans la corbeille du coffre, visible dans KeePassXC.</p><form method="post"><input type="hidden" name="id" value="{}"><button name="action" value="supprimer">Confirmer</button></form></details></div></li>
"#,
            montrer(&e.identifiant),
            montrer(&e.adresse),
            echapper(&e.id),
        );
    }
    html + "</ul>\n"
}

/// Remplit la page affichée. `nouveau` : inscription ou changement, tous les champs sauf l'ancien.
///
/// La page a pu changer depuis la demande : l'origine est vérifiée dans la page même, où un site ne
/// peut pas remplacer `location`. Un document isolé (`CSP: sandbox`) garde l'adresse du site sans en
/// avoir l'origine : `self.origin` le dit s'il n'est pas hostile, et `moteur::coffre` refuse les autres.
// shortcut: ne voit ni les champs d'un cadre, ni ceux d'un composant fermé (shadow DOM). À revoir si
// des sites courants ne se remplissent pas.
pub fn script(origine: &str, identifiant: &str, secret: &Secret, nouveau: bool) -> Secret {
    const REMPLIR: &str = "((origine, identifiant, secret, nouveau) => {
  if (location.origin !== origine || self.origin !== origine) return;
  const champs = [...document.querySelectorAll('input')].filter((c) => !c.disabled && !c.readOnly
    && c.getClientRects().length && getComputedStyle(c).visibility === 'visible');
  const actif = document.activeElement;
  const secrets = champs.filter((c) => c.type === 'password');
  const cibles = nouveau ? secrets.filter((c) => c.autocomplete !== 'current-password')
    : secrets.includes(actif) ? [actif] : secrets.slice(0, 1);
  const noms = champs.filter((c) => ['text', 'email', 'tel'].includes(c.type));
  const nom = cibles.length
    ? noms.filter((c) => c.form === cibles[0].form && champs.indexOf(c) < champs.indexOf(cibles[0])).pop()
    : noms.includes(actif) ? actif
    : noms.find((c) => c.type === 'email' || /username|email/.test(c.autocomplete));
  const ecrire = (champ, valeur) => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(champ, valeur);
    for (const type of ['input', 'change']) champ.dispatchEvent(new Event(type, { bubbles: true }));
  };
  if (nom && identifiant) ecrire(nom, identifiant);
  for (const cible of cibles) ecrire(cible, secret);
})";
    let texte = |t: &str| Zeroizing::new(serde_json::Value::from(t).to_string());
    Zeroizing::new(format!(
        "{REMPLIR}({}, {}, {}, {nouveau})",
        *texte(origine),
        *texte(identifiant),
        *texte(secret)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origine_https_seulement() {
        assert_eq!(
            origine("https://a.fr:8443/x?y").as_deref(),
            Some("https://a.fr:8443")
        );
        for refusee in ["http://a.fr/", "naviguateur://hub/", "about:blank", ""] {
            assert_eq!(origine(refusee), None, "{refusee}");
        }
    }

    #[test]
    fn document_isole() {
        assert!(csp_isole("default-src 'self'; Sandbox allow-scripts"));
        assert!(csp_isole("img-src *, sandbox"));
        assert!(!csp_isole("sandbox allow-scripts allow-same-origin"));
        assert!(!csp_isole("frame-src https://sandbox.paiement.fr"));
    }

    #[test]
    fn page_sans_code_venu_du_coffre() {
        let piege = "\"><script>alert('x')</script>";
        let html = tableau(&[Entree {
            id: piege.into(),
            titre: piege.into(),
            adresse: piege.into(),
            identifiant: piege.into(),
        }]);
        assert!(!html.contains("<script"), "{html}");
        assert!(html.contains("&quot;&gt;&lt;script&gt;"));
    }

    #[test]
    fn script_sans_echappement_possible() {
        let secret = Zeroizing::new("a\"); alert(1); (\"\\\n".to_string());
        let code = script("https://a.fr", "moi", &secret, false);
        assert!(code.ends_with(r#"("https://a.fr", "moi", "a\"); alert(1); (\"\\\n", false)"#));
    }
}
