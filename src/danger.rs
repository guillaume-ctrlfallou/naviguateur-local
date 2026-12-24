//! Sites d'hameçonnage et de logiciels malveillants : une liste publique gardée sur le PC. Aucune
//! adresse visitée n'est envoyée à personne pour la vérifier.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Une liste plus courte est tronquée ou n'est pas la bonne : on garde la précédente.
const MINIMUM: usize = 100_000;
/// Un faux site vit souvent quelques heures. La liste est refaite plusieurs fois par jour.
const VALIDITE: Duration = Duration::from_secs(12 * 3600);

/// Empreintes triées des noms de domaine : 7 Mo en mémoire pour 870 000 noms.
pub struct Liste(Vec<u64>);

fn empreinte(nom: &str) -> u64 {
    let mut calcul = DefaultHasher::new();
    nom.hash(&mut calcul);
    calcul.finish()
}

impl Liste {
    /// Un nom de domaine par ligne, `#` pour les commentaires.
    pub fn lire(texte: &str) -> Option<Self> {
        let noms = texte.lines().map(str::trim);
        let mut empreintes: Vec<u64> = noms
            .filter(|l| l.contains('.') && !l.contains(['#', '<', ' ']))
            .map(empreinte)
            .collect();
        empreintes.sort_unstable();
        (empreintes.len() >= MINIMUM).then_some(Self(empreintes))
    }

    pub fn ouvrir(racine: &Path) -> Option<Self> {
        Self::lire(&fs::read_to_string(fichier(racine)).ok()?)
    }

    /// Un domaine de la liste vaut aussi pour ses sous-domaines.
    pub fn contient(&self, hote: &str) -> bool {
        let mut reste = hote;
        loop {
            if self.0.binary_search(&empreinte(reste)).is_ok() {
                return true;
            }
            match reste.split_once('.') {
                Some((_, parent)) => reste = parent,
                None => return false,
            }
        }
    }
}

/// Nom d'hôte d'une adresse web. `site.fr.` et `site.fr` désignent le même site.
pub fn hote(url: &str) -> Option<String> {
    let url = url::Url::parse(url)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))?;
    Some(url.host_str()?.trim_end_matches('.').to_string())
}

/// Commun à tous les profils : la liste ne dit rien de ce qui est visité.
fn fichier(racine: &Path) -> PathBuf {
    crate::profils::base(racine).join("danger.txt")
}

pub fn date(racine: &Path) -> Option<SystemTime> {
    fs::metadata(fichier(racine)).ok()?.modified().ok()
}

/// Vrai s'il faut télécharger la liste. Une date dans le futur ne compte pas comme récente.
pub fn perimee(racine: &Path) -> bool {
    date(racine)
        .and_then(|d| d.elapsed().ok())
        .is_none_or(|age| age > VALIDITE)
}

/// Garde une liste téléchargée, si elle est valable.
pub fn remplacer(racine: &Path, contenu: Vec<u8>) -> io::Result<Liste> {
    let refus = || io::Error::other("liste illisible ou trop courte");
    let texte = String::from_utf8(contenu).map_err(|_| refus())?;
    let liste = Liste::lire(&texte).ok_or_else(refus)?;
    let fichier = fichier(racine);
    // Un arrêt au milieu de l'écriture laisse l'ancienne liste en place.
    let provisoire = fichier.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&provisoire, texte)?;
    fs::rename(&provisoire, fichier)?;
    Ok(liste)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stockage::tests::dossier;

    fn texte(noms: &str, combien: usize) -> String {
        let suite = (0..combien).fold(String::new(), |t, i| t + &format!("n{i}.invalid\n"));
        format!("# Titre: a.b\n{noms}\n{suite}")
    }

    #[test]
    fn domaines_et_sous_domaines() {
        let liste = Liste::lire(&texte("piege.fr\r\nfaux.site.com", MINIMUM)).unwrap();
        for (nom, attendu) in [
            ("piege.fr", true),
            ("www.piege.fr", true),
            ("monpiege.fr", false),
            ("fr", false),
            ("site.com", false),
            ("a.faux.site.com", true),
            ("", false),
        ] {
            assert_eq!(liste.contient(nom), attendu, "{nom}");
        }
    }

    #[test]
    fn hote_d_une_adresse() {
        for (url, attendu) in [
            ("https://PIEGE.fr./x", Some("piege.fr")),
            ("http://a@piege.fr:81/", Some("piege.fr")),
            ("https://pi\u{e9}ge.fr/", Some("xn--pige-cpa.fr")),
            ("naviguateur://danger/?url=https://piege.fr", None),
            ("data:text/html,a", None),
        ] {
            assert_eq!(hote(url).as_deref(), attendu, "{url}");
        }
    }

    #[test]
    fn mauvaise_liste_refusee() {
        let d = dossier("danger");
        assert!(perimee(&d));
        let bonne = texte("piege.fr", MINIMUM).into_bytes();
        remplacer(&d, bonne).unwrap();
        assert!(!perimee(&d));
        for mauvaise in ["", "<html>erreur</html>", &texte("autre.fr", 10)] {
            assert!(remplacer(&d, mauvaise.into()).is_err());
        }
        assert!(Liste::ouvrir(&d).unwrap().contient("piege.fr"));
        fs::remove_dir_all(d).unwrap();
    }

    /// Avec la vraie liste : `LISTE=<fichier> cargo test --release --lib vraie_liste -- --ignored --nocapture`.
    #[test]
    #[ignore = "mesure à la demande, avec la vraie liste"]
    fn vraie_liste() {
        let texte = fs::read_to_string(std::env::var("LISTE").unwrap()).unwrap();
        let debut = std::time::Instant::now();
        let liste = Liste::lire(&texte).unwrap();
        println!("{} noms lus en {:?}", liste.0.len(), debut.elapsed());
        let debut = std::time::Instant::now();
        assert!((0..100_000).all(|i| !liste.contient(&format!("www.site{i}.test"))));
        println!("100 000 recherches en {:?}", debut.elapsed());
        for sur in [
            "google.com",
            "www.youtube.com",
            "impots.gouv.fr",
            "github.com",
        ] {
            assert!(!liste.contient(sur), "{sur}");
        }
    }
}
