//! Messages échangés avec le navigateur : une ligne JSON par demande, une ligne par réponse.
//!
//! Aucun type ne dérive `Debug` : un secret ne doit pas pouvoir finir dans un journal.

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub type Secret = Zeroizing<String>;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Commande {
    Etat,
    Creer {
        maitre: Secret,
    },
    Ouvrir {
        maitre: Secret,
    },
    Verrouiller,
    Lister,
    /// Comptes enregistrés pour l'origine affichée, sans mot de passe.
    Correspondances {
        origine: String,
    },
    /// Seule commande qui rend un mot de passe. À n'envoyer que sur un geste de l'utilisateur.
    Remplir {
        id: String,
        origine: String,
    },
    Ajouter {
        origine: String,
        identifiant: String,
        /// `None` : le coffre en crée un.
        mot_de_passe: Option<Secret>,
    },
    Modifier {
        id: String,
        identifiant: Option<String>,
        mot_de_passe: Option<Secret>,
    },
    Supprimer {
        id: String,
    },
}

impl Commande {
    /// Demandes que le navigateur envoie de lui-même : elles ne retardent pas le verrouillage.
    pub fn passive(&self) -> bool {
        matches!(
            self,
            Self::Etat | Self::Lister | Self::Correspondances { .. }
        )
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reponse {
    Etat(Etat),
    Fait,
    Entrees(Vec<Entree>),
    Identifiants {
        identifiant: String,
        mot_de_passe: Secret,
    },
    Erreur(Erreur),
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Etat {
    Absent,
    Verrouille,
    Ouvert,
}

#[derive(Serialize, Deserialize)]
pub struct Entree {
    pub id: String,
    pub titre: String,
    pub adresse: String,
    pub identifiant: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Erreur {
    /// Demande inconnue, mal formée ou trop longue.
    Illisible,
    Absent,
    DejaCree,
    Verrouille,
    MaitreTropCourt,
    MauvaisMotDePasse,
    /// Fichier abîmé, ou dont les réglages de clé demanderaient une mémoire ou un temps démesurés.
    Abime,
    /// Fichier KeePass sain, mais d'un format antérieur à KDBX 4.
    AncienFormat,
    /// Un autre programme a changé le fichier : le rouvrir avant de recommencer.
    ModifieAilleurs,
    /// Autre site que celui de l'entrée, ou page sans HTTPS.
    Origine,
    Introuvable,
    /// L'entrée renvoie à une autre (`{REF:…}`), ce que le coffre ne sait pas suivre.
    Renvoi,
    /// Rien n'a été changé sur le disque.
    NonEnregistre,
}
