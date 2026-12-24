//! Faut-il bloquer une requête ? Moteur d'adblock-rust avec EasyList et EasyPrivacy.

use std::fs;
use std::path::Path;

use adblock::Engine;
use adblock::lists::{FilterSet, ParseOptions, RuleTypes};
use adblock::request::Request;

const LISTES: [&str; 2] = ["easylist.txt", "easyprivacy.txt"];

pub struct Bloqueur(Engine);

/// Charge les listes de `dossier`. Une liste absente ou sans règle est une erreur : mieux vaut le
/// dire que de laisser croire qu'on bloque.
pub fn charger(dossier: &Path) -> Result<Bloqueur, String> {
    let mut filtres = FilterSet::new(false);
    for nom in LISTES {
        let chemin = dossier.join(nom);
        let texte = fs::read_to_string(&chemin)
            .map_err(|e| format!("liste de blocage illisible {} : {e}", chemin.display()))?;
        if texte
            .lines()
            .all(|l| l.trim().is_empty() || l.starts_with(['!', '[']))
        {
            return Err(format!("liste de blocage vide : {}", chemin.display()));
        }
        let reseau = ParseOptions {
            rule_types: RuleTypes::NetworkOnly,
            ..ParseOptions::default()
        };
        filtres.add_filter_list(texte, reseau);
    }
    Ok(Bloqueur(Engine::new_with_filter_set(filtres)))
}

impl Bloqueur {
    /// `source` est l'adresse de la page qui demande `url`, `genre` un type de requête
    /// d'adblock-rust (`script`, `image`, `sub_frame`…).
    pub fn bloque(&self, url: &str, source: &str, genre: &str) -> bool {
        // La page que l'on demande soi-même s'affiche toujours.
        if matches!(genre, "main_frame" | "document") {
            return false;
        }
        // Source illisible (vide, `null`, `about:blank`) : la requête compte comme tierce, pour
        // qu'un cadre sans adresse n'échappe pas au blocage. URL illisible : sans nom d'hôte,
        // aucune règle ne peut la juger (`data:`, `about:`), on la laisse au moteur web.
        let Ok(requete) =
            Request::new(url, source, genre, "").or_else(|_| Request::new(url, "", genre, ""))
        else {
            return false;
        };
        self.0.check_network_request(&requete).should_block()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Dossier neuf contenant les listes données.
    fn dossier(nom: &str, listes: &[(&str, &str)]) -> PathBuf {
        let chemin = std::env::temp_dir().join(format!("blocage-{nom}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&chemin);
        fs::create_dir_all(&chemin).unwrap();
        for (fichier, texte) in listes {
            fs::write(chemin.join(fichier), texte).unwrap();
        }
        chemin
    }

    #[test]
    fn decisions() {
        let chemin = dossier(
            "decisions",
            &[
                (
                    "easylist.txt",
                    "[Adblock Plus 2.0]\n||traqueur.example^$third-party\n\
                     @@||traqueur.example/permis.js\n||force.example^$important\n\
                     @@||force.example^\n",
                ),
                ("easyprivacy.txt", "||mesure.example^\n"),
            ],
        );
        let b = charger(&chemin).unwrap();
        fs::remove_dir_all(chemin).unwrap();
        let page = "https://site.example/";
        let script = |url, source| b.bloque(url, source, "script");

        assert!(script("https://traqueur.example/t.js", page));
        assert!(script("https://mesure.example/m.js", page));
        assert!(!script(
            "https://traqueur.example/t.js",
            "https://www.traqueur.example/"
        ));
        assert!(!script("https://site.example/app.js", page));
        assert!(!script("https://traqueur.example/permis.js", page));
        assert!(script("https://force.example/f.js", page));
        assert!(!b.bloque("https://mesure.example/", page, "main_frame"));
        assert!(!b.bloque("https://mesure.example/", "", "document"));
        for source in ["", "null", "about:blank"] {
            assert!(script("https://traqueur.example/t.js", source));
        }
        assert!(!script("data:text/plain,a", page));
        assert!(!script("pas une adresse", page));
    }

    #[test]
    fn liste_absente_ou_vide_refusee() {
        for (nom, listes) in [
            ("absente", vec![("easylist.txt", "||a.example^\n")]),
            (
                "vide",
                vec![("easylist.txt", "||a.example^\n"), ("easyprivacy.txt", "")],
            ),
            (
                "commentaires",
                vec![
                    ("easylist.txt", "||a.example^\n"),
                    ("easyprivacy.txt", "! rien\n\n"),
                ],
            ),
        ] {
            let chemin = dossier(nom, &listes);
            assert!(charger(&chemin).is_err(), "{nom}");
            fs::remove_dir_all(chemin).unwrap();
        }
    }

    #[test]
    fn partageable_entre_fils() {
        const fn exige<T: Send + Sync>() {}
        const { exige::<Bloqueur>() }
    }

    /// Mesure avec les vraies listes (Linux) : `LISTES=<dossier> cargo test --release --lib
    /// mesure -- --ignored --nocapture`.
    #[test]
    #[ignore = "mesure à la demande, avec les vraies listes"]
    fn mesure() {
        let memoire = || {
            let etat = fs::read_to_string("/proc/self/status").unwrap_or_default();
            let lignes = etat
                .lines()
                .filter(|l| l.starts_with("VmRSS") || l.starts_with("VmHWM"));
            lignes.collect::<Vec<_>>().join(", ")
        };
        println!("avant : {}", memoire());
        let debut = std::time::Instant::now();
        let b = charger(Path::new(&std::env::var("LISTES").expect("LISTES"))).unwrap();
        println!("chargement : {:?}", debut.elapsed());
        println!("après : {}", memoire());
        let urls = [
            ("https://www.google-analytics.com/analytics.js", "script"),
            (
                "https://securepubads.g.doubleclick.net/tag/js/gpt.js",
                "script",
            ),
            ("https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg", "image"),
            (
                "https://www.youtube.com/youtubei/v1/player?prettyPrint=false",
                "xmlhttprequest",
            ),
            ("https://fonts.gstatic.com/s/roboto/v30/a.woff2", "font"),
            (
                "https://cdn.jsdelivr.net/npm/vue@3/dist/vue.global.js",
                "script",
            ),
            (
                "https://example.org/assets/app.0123456789.css",
                "stylesheet",
            ),
            (
                "https://example.org/api/v2/items?page=3&sort=date",
                "xmlhttprequest",
            ),
        ];
        const TOURS: u32 = 5_000;
        let mut bloquees = 0;
        let debut = std::time::Instant::now();
        for tour in 0..TOURS {
            for (url, genre) in urls {
                let url = format!("{url}#{tour}");
                bloquees += u32::from(b.bloque(&url, "https://example.org/", genre));
            }
        }
        let total = TOURS * urls.len() as u32;
        println!(
            "{total} décisions ({bloquees} blocages) : {:?} chacune",
            debut.elapsed() / total
        );
        println!("après décisions : {}", memoire());
    }
}
