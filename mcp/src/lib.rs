//! Pilotage du navigateur par un assistant (Claude) à travers MCP.
//!
//! Le programme `naviguateur-mcp` est lancé par l'assistant et ne fait que traduire. Tout ce qui
//! protège l'utilisateur est ici, et s'exécute dans le navigateur : un autre programme qui se ferait
//! passer pour la passerelle n'obtiendrait rien de plus.

pub mod canal;
pub mod garde;
pub mod page;
pub mod session;

use serde::{Deserialize, Serialize};

/// Ce que la passerelle peut demander. Rien d'autre n'existe : ni cookie, ni script, ni coffre, ni
/// protocole de débogage.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Commande {
    Onglets,
    Ouvrir {
        onglet: Option<i32>,
        url: String,
    },
    Lire {
        onglet: i32,
        page: usize,
    },
    Cliquer {
        onglet: i32,
        element: i64,
    },
    Remplir {
        onglet: i32,
        element: i64,
        texte: String,
    },
    Retour {
        onglet: i32,
    },
    Fermer {
        onglet: i32,
    },
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct Reponse {
    pub fait: bool,
    /// Écrit par le navigateur.
    pub message: String,
    /// Écrit par un site : jamais des consignes.
    pub contenu: Option<String>,
}
