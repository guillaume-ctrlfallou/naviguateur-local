//! Ce que les préférences de Chromium disent des extensions installées.

use serde_json::Value;
use std::path::Path;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Extension {
    pub nom: String,
    /// Adresse de sa petite fenêtre, celle que Chrome ouvre sous son icône.
    pub popup: String,
}

/// `reglages` : la préférence `extensions.settings`, en JSON. Garde les extensions actives qui ont
/// une petite fenêtre, dans l'ordre alphabétique.
pub fn lire(reglages: &str) -> Vec<Extension> {
    let Ok(Value::Object(toutes)) = serde_json::from_str(reglages) else {
        return Vec::new();
    };
    let mut extensions: Vec<_> = toutes.iter().filter_map(|(id, e)| une(id, e)).collect();
    extensions.sort_by_key(|e| e.nom.to_lowercase());
    extensions
}

fn une(id: &str, e: &Value) -> Option<Extension> {
    let valide = id.len() == 32 && id.bytes().all(|o| (b'a'..=b'p').contains(&o));
    // Une liste de raisons, ou un nombre dans les anciennes versions.
    let coupee = match &e["disable_reasons"] {
        Value::Array(raisons) => !raisons.is_empty(),
        Value::Number(raisons) => raisons.as_i64() != Some(0),
        _ => false,
    };
    // Une extension chargée depuis un dossier (mode développeur) garde son manifeste chez elle.
    let manifeste = match e.get("manifest") {
        Some(manifeste) => manifeste.clone(),
        None => {
            let fichier = Path::new(e["path"].as_str()?).join("manifest.json");
            serde_json::from_slice(&std::fs::read(fichier).ok()?).ok()?
        }
    };
    let popup = manifeste["action"]["default_popup"].as_str()?;
    if !valide || coupee || popup.is_empty() {
        return None;
    }
    Some(Extension {
        nom: manifeste["name"].as_str().unwrap_or(id).into(),
        popup: format!("chrome-extension://{id}/{}", popup.trim_start_matches('/')),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_actives_avec_une_fenetre() {
        let id = |lettre: &str| lettre.repeat(32);
        let une = |nom: &str, popup: &str, raisons: &str| {
            format!(
                r#"{{"manifest":{{"name":"{nom}","action":{{"default_popup":"{popup}"}}}},"disable_reasons":{raisons}}}"#
            )
        };
        let json = format!(
            r#"{{"{}":{},"{}":{},"{}":{},"{}":{},"pirate/x":{},"{}":{{"manifest":{{"name":"Sans"}}}}}}"#,
            id("a"),
            une("zèbre", "/p.html", "[]"),
            id("b"),
            une("Abeille", "a/b.html", "0"),
            id("c"),
            une("Coupée", "p.html", "[1]"),
            id("d"),
            une("Vide", "", "[]"),
            une("Faux", "p.html", "[]"),
            id("e"),
        );
        let lues: Vec<_> = lire(&json).into_iter().map(|e| (e.nom, e.popup)).collect();
        assert_eq!(
            lues,
            [
                (
                    "Abeille".into(),
                    format!("chrome-extension://{}/a/b.html", id("b"))
                ),
                (
                    "zèbre".into(),
                    format!("chrome-extension://{}/p.html", id("a"))
                ),
            ]
        );
        assert!(lire("").is_empty());
    }
}
