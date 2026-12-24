//! Réglages partagés par les deux instances du navigateur : un petit fichier texte, relu à chaque
//! décision pour qu'un choix fait dans une fenêtre vaille aussitôt dans l'autre.

use std::path::Path;

const FICHIER: &str = "reglages.txt";

/// Que faire quand un clic sous Tor mène à un service où l'on a un compte.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Bascule {
    #[default]
    Demander,
    Compte,
    Tor,
}

/// Durées de mise en veille proposées, en minutes. 0 : jamais.
pub const VEILLES: [u32; 5] = [0, 15, 30, 60, 120];

#[derive(PartialEq, Eq, Debug)]
pub struct Reglages {
    pub bascule: Bascule,
    /// Minutes avant de mettre en veille un onglet inactif.
    pub veille: u32,
    /// Sites rouverts dans Comptes avec l'accord de l'utilisateur (« Se connecter avec Google »).
    pub autorises: Vec<String>,
}

impl Default for Reglages {
    fn default() -> Self {
        Self {
            bascule: Bascule::default(),
            veille: 30,
            autorises: Vec::new(),
        }
    }
}

pub fn veille_valide(valeur: &str) -> Option<u32> {
    valeur.parse().ok().filter(|v| VEILLES.contains(v))
}

/// Fichier absent, illisible ou valeur inconnue : on retombe sur « demander », le plus prudent.
pub fn lire(racine: &Path) -> Reglages {
    let texte = std::fs::read_to_string(racine.join(FICHIER)).unwrap_or_default();
    let mut reglages = Reglages::default();
    for ligne in texte.lines() {
        match ligne.split_once('=') {
            Some(("bascule", "compte")) => reglages.bascule = Bascule::Compte,
            Some(("bascule", "tor")) => reglages.bascule = Bascule::Tor,
            Some(("veille", valeur)) => {
                reglages.veille = veille_valide(valeur).unwrap_or(reglages.veille);
            }
            Some(("autorise", site)) => reglages.autorises.push(site.into()),
            _ => {}
        }
    }
    reglages
}

pub fn ecrire(racine: &Path, reglages: &Reglages) -> std::io::Result<()> {
    let bascule = match reglages.bascule {
        Bascule::Demander => "demander",
        Bascule::Compte => "compte",
        Bascule::Tor => "tor",
    };
    let mut texte = format!("bascule={bascule}\nveille={}\n", reglages.veille);
    for site in &reglages.autorises {
        texte.push_str(&format!("autorise={site}\n"));
    }
    // Renommer est atomique : l'autre instance ne lit jamais un fichier à moitié écrit.
    let partiel = racine.join(format!("{FICHIER}.{}", std::process::id()));
    std::fs::write(&partiel, texte)?;
    std::fs::rename(partiel, racine.join(FICHIER))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour_et_valeurs_inconnues() {
        let dossier = std::env::temp_dir().join(format!("reglages-{}", std::process::id()));
        std::fs::create_dir_all(&dossier).unwrap();
        assert_eq!(lire(&dossier), Reglages::default());
        let voulu = Reglages {
            bascule: Bascule::Compte,
            veille: 0,
            autorises: vec!["exemple.fr".into()],
        };
        ecrire(&dossier, &voulu).unwrap();
        assert_eq!(lire(&dossier), voulu);
        std::fs::write(
            dossier.join(FICHIER),
            "bascule=direct\nveille=7\nn'importe quoi",
        )
        .unwrap();
        assert_eq!(lire(&dossier), Reglages::default());
        std::fs::remove_dir_all(dossier).unwrap();
    }
}
