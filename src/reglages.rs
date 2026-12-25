//! Réglages partagés par les deux instances du navigateur : un petit fichier texte, relu à chaque
//! décision pour qu'un choix fait dans une fenêtre vaille aussitôt dans l'autre.

use std::path::Path;

const FICHIER: &str = "reglages.txt";

/// Que faire quand un clic sous Tor mène à un service qui s'ouvre en connexion directe.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Bascule {
    Demander,
    #[default]
    Compte,
    Tor,
}

/// Nom de chaque choix, dans le fichier et dans les formulaires.
const BASCULES: [(&str, Bascule); 3] = [
    ("demander", Bascule::Demander),
    ("compte", Bascule::Compte),
    ("tor", Bascule::Tor),
];

impl Bascule {
    pub fn lire(nom: &str) -> Option<Self> {
        BASCULES.iter().find(|b| b.0 == nom).map(|b| b.1)
    }

    pub fn nom(self) -> &'static str {
        BASCULES[self as usize].0
    }
}

/// Durées de mise en veille proposées, en minutes. 0 : jamais.
pub const VEILLES: [u32; 5] = [0, 15, 30, 60, 120];

#[derive(PartialEq, Eq, Debug)]
pub struct Reglages {
    pub bascule: Bascule,
    /// Services qui ne suivent pas `bascule`, nommés comme dans `bascule::services`.
    pub services: Vec<(String, Bascule)>,
    /// Minutes avant de mettre en veille un onglet inactif.
    pub veille: u32,
    /// Sites que l'utilisateur ouvre en connexion directe, ajoutés dans la page Réglages ou en
    /// acceptant « Se connecter avec Google ».
    pub autorises: Vec<String>,
    /// Services acceptés dans le moteur d'Edge, qui envoie des données à Microsoft.
    pub edge: Vec<String>,
}

impl Default for Reglages {
    fn default() -> Self {
        Self {
            bascule: Bascule::default(),
            services: Vec::new(),
            veille: 30,
            autorises: Vec::new(),
            edge: Vec::new(),
        }
    }
}

impl Reglages {
    pub fn propre(&self, service: &str) -> Option<Bascule> {
        self.services.iter().find(|s| s.0 == service).map(|s| s.1)
    }

    /// `None` : ce service suit de nouveau le réglage général.
    pub fn regler(&mut self, service: &str, choix: Option<Bascule>) {
        self.services.retain(|s| s.0 != service);
        self.services.extend(choix.map(|c| (service.into(), c)));
    }
}

pub fn veille_valide(valeur: &str) -> Option<u32> {
    valeur.parse().ok().filter(|v| VEILLES.contains(v))
}

/// Fichier illisible ou valeur inconnue : on retombe sur « demander », le plus prudent.
pub fn lire(racine: &Path) -> Reglages {
    let mut reglages = Reglages::default();
    let texte = std::fs::read_to_string(racine.join(FICHIER)).unwrap_or_else(|erreur| {
        if erreur.kind() != std::io::ErrorKind::NotFound {
            reglages.bascule = Bascule::Demander;
        }
        String::new()
    });
    for ligne in texte.lines() {
        match ligne.split_once('=') {
            // Ancien nom. « demander » y était écrit d'office, sans que personne l'ait choisi.
            Some(("bascule", "demander")) => {}
            Some(("bascule" | "passage", choix)) => {
                reglages.bascule = Bascule::lire(choix).unwrap_or(Bascule::Demander);
            }
            // Un choix inconnu demande : il ne doit pas suivre un réglage général plus permissif.
            Some(("service", valeur)) => {
                if let Some((service, choix)) = valeur.split_once(':') {
                    reglages.regler(
                        service,
                        Some(Bascule::lire(choix).unwrap_or(Bascule::Demander)),
                    );
                }
            }
            Some(("veille", valeur)) => {
                reglages.veille = veille_valide(valeur).unwrap_or(reglages.veille);
            }
            Some(("edge", valeur)) => reglages.edge.push(valeur.into()),
            Some(("autorise", site)) => reglages.autorises.push(site.into()),
            _ => {}
        }
    }
    reglages
}

pub fn ecrire(racine: &Path, reglages: &Reglages) -> std::io::Result<()> {
    let mut texte = format!(
        "passage={}\nveille={}\n",
        reglages.bascule.nom(),
        reglages.veille
    );
    for (service, choix) in &reglages.services {
        texte.push_str(&format!("service={service}:{}\n", choix.nom()));
    }
    for service in &reglages.edge {
        texte.push_str(&format!("edge={service}\n"));
    }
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
            services: vec![("youtube".into(), Bascule::Tor)],
            veille: 0,
            autorises: vec!["exemple.fr".into()],
            edge: vec!["netflix".into()],
        };
        ecrire(&dossier, &voulu).unwrap();
        assert_eq!(lire(&dossier), voulu);
        std::fs::write(
            dossier.join(FICHIER),
            "bascule=direct\nveille=7\nn'importe quoi",
        )
        .unwrap();
        let prudent = Reglages {
            bascule: Bascule::Demander,
            ..Reglages::default()
        };
        assert_eq!(lire(&dossier), prudent);
        for (ligne, attendu) in [
            ("bascule=demander", Bascule::Compte),
            ("bascule=tor", Bascule::Tor),
            ("passage=demander", Bascule::Demander),
        ] {
            std::fs::write(dossier.join(FICHIER), ligne).unwrap();
            assert_eq!(lire(&dossier).bascule, attendu, "{ligne}");
        }
        std::fs::write(
            dossier.join(FICHIER),
            "bascule=compte\nservice=google:direct",
        )
        .unwrap();
        assert_eq!(lire(&dossier).propre("google"), Some(Bascule::Demander));
        std::fs::remove_dir_all(dossier).unwrap();
    }
}
