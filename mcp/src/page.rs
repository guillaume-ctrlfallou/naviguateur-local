//! Ce que l'assistant voit d'une page : son texte et ses éléments utilisables, numérotés.
//!
//! Tout vient de l'arbre d'accessibilité du moteur, jamais d'un script exécuté dans la page, qui
//! pourrait être trompé par elle. Seul le cadre principal est lu.

use serde::Deserialize;
use std::collections::HashMap;
use url::Url;

/// Une page plus longue est coupée ici.
const TEXTE_MAX: usize = 400_000;
const NOM_MAX: usize = 200;

/// Mots d'un bouton qui engage l'utilisateur, en français et en anglais. Un site peut les éviter :
/// l'envoi d'un formulaire POST est reconnu sans eux.
const MOTS_SENSIBLES: &[&str] = &[
    "abonner",
    "acheter",
    "buy",
    "checkout",
    "commander",
    "confirm",
    "confirmer",
    "connecter",
    "connexion",
    "delete",
    "effacer",
    "envoyer",
    "inscription",
    "inscrire",
    "login",
    "order",
    "partager",
    "pay",
    "payer",
    "post",
    "poster",
    "publier",
    "publish",
    "purchase",
    "register",
    "remove",
    "send",
    "share",
    "sign",
    "signer",
    "signup",
    "submit",
    "subscribe",
    "supprimer",
    "transfer",
    "transférer",
    "valider",
    "virement",
];

/// Noms de champs réservés à l'utilisateur, quand le site ne les déclare pas correctement.
const NOMS_SECRETS: &[&str] = &[
    "mot de passe",
    "password",
    "passwd",
    "passcode",
    "cvv",
    "cvc",
    "cryptogramme",
    "card number",
    "numéro de carte",
    "iban",
    "otp",
    "one-time",
    "code de vérification",
    "verification code",
];

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Genre {
    Lien(Url),
    Champ,
    /// Bouton, case, menu, et tout ce qui se clique sans être un lien web.
    Bouton,
    /// Mot de passe, code, carte bancaire ou fichier : l'utilisateur s'en charge lui-même.
    Reserve,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Element {
    pub id: i64,
    pub genre: Genre,
    role: String,
    /// Nom annoncé aux lecteurs d'écran. Un site peut le choisir différent du texte affiché.
    nom: String,
    texte: String,
    /// Bouton qui envoie un formulaire POST.
    envoi: bool,
}

impl Element {
    /// Nom annoncé, et texte affiché s'il diffère.
    pub fn libelle(&self) -> String {
        match (self.nom.as_str(), self.texte.as_str()) {
            ("", "") => "sans nom".into(),
            (nom, texte) if texte.is_empty() || nom == texte => format!("« {nom} »"),
            ("", texte) => format!("« {texte} »"),
            (nom, texte) => format!("« {nom} », affiché « {texte} »"),
        }
    }

    /// Le clic demande l'accord de l'utilisateur.
    pub fn sensible(&self) -> bool {
        if self.genre != Genre::Bouton {
            return false;
        }
        let libelle = format!("{} {}", self.nom, self.texte).to_lowercase();
        self.envoi
            || (self.nom.is_empty() && self.texte.is_empty())
            || libelle
                .split(|c: char| !c.is_alphanumeric())
                .any(|mot| MOTS_SENSIBLES.contains(&mot))
    }

    fn ligne(&self, valeur: &str) -> String {
        let (id, libelle) = (self.id, self.libelle());
        match &self.genre {
            Genre::Lien(url) => format!("[{id}] lien {libelle} → {url}"),
            Genre::Champ => format!("[{id}] champ {libelle} = {valeur}"),
            Genre::Bouton if valeur.is_empty() => format!("[{id}] {} {libelle}", self.role),
            Genre::Bouton => format!("[{id}] {} {libelle} : {valeur}", self.role),
            Genre::Reserve => format!("[{id}] réservé à l'utilisateur {libelle}"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Page {
    pub url: Url,
    pub titre: String,
    /// Une ligne par paragraphe ou par élément.
    pub texte: String,
    pub elements: Vec<Element>,
}

impl Page {
    pub fn element(&self, id: i64) -> Option<&Element> {
        self.elements.iter().find(|e| e.id == id)
    }

    /// `acces` : réponse de `Accessibility.getFullAXTree`. `dom` : réponse de
    /// `DOMSnapshot.captureSnapshot` avec `computedStyles: ["opacity"]`.
    pub fn depuis_moteur(url: Url, acces: &str, dom: &str) -> serde_json::Result<Self> {
        let Arbre { nodes } = serde_json::from_str(acces)?;
        let dom = Dom::lire(serde_json::from_str(dom)?);
        let racine = nodes.first().map(|n| n.node_id.clone());
        let titre = nodes.first().map(|n| n.nom()).unwrap_or_default();
        let mut lecture = Lecture {
            noeuds: nodes.into_iter().map(|n| (n.node_id.clone(), n)).collect(),
            dom,
            lignes: String::new(),
            courante: String::new(),
            elements: Vec::new(),
        };
        lecture.parcourir(racine);
        Ok(Self {
            url,
            titre,
            texte: lecture.lignes,
            elements: lecture.elements,
        })
    }
}

/// Texte venu d'un site : sans caractères de contrôle, d'inversion du sens d'écriture ni invisibles
/// (certains servent à cacher des consignes), et avec des espaces simples.
pub fn propre(texte: &str, max: usize) -> String {
    let visible = texte.chars().filter(|c| {
        !matches!(c,
            '\u{AD}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E0FFF}')
    });
    let espace: String = visible
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut court = String::new();
    for mot in espace.split_whitespace() {
        if !court.is_empty() {
            court.push(' ');
        }
        court.push_str(mot);
    }
    if let Some((fin, _)) = court.char_indices().nth(max) {
        court.truncate(fin);
        court.push('…');
    }
    court
}

struct Lecture {
    noeuds: HashMap<String, Noeud>,
    dom: Dom,
    lignes: String,
    courante: String,
    elements: Vec<Element>,
}

enum Etape {
    Entrer(String, bool),
    FinDeLigne,
}

impl Lecture {
    /// Sans récursion : une page choisit la profondeur de son arbre. Chaque nœud est retiré à son
    /// passage, donc un arbre incohérent ne boucle pas.
    fn parcourir(&mut self, racine: Option<String>) {
        let mut pile: Vec<Etape> = vec![Etape::FinDeLigne];
        pile.extend(racine.map(|r| Etape::Entrer(r, false)));
        while let Some(etape) = pile.pop() {
            if self.lignes.len() > TEXTE_MAX {
                self.lignes.push_str("(page coupée, trop longue)\n");
                return;
            }
            let (id, cache) = match etape {
                Etape::Entrer(id, cache) => (id, cache),
                Etape::FinDeLigne => {
                    self.finir_ligne();
                    continue;
                }
            };
            let Some(noeud) = self.noeuds.remove(&id) else {
                continue;
            };
            let infos = noeud
                .backend
                .and_then(|b| self.dom.noeuds.get(&b))
                .copied()
                .unwrap_or_default();
            let cache = cache || infos.invisible;
            let role = if noeud.ignored { "" } else { noeud.role() };
            if role == "StaticText" {
                if !cache {
                    self.courante.push_str(&noeud.brut());
                }
                continue;
            }
            if let Some(element) = self.element(&noeud, role) {
                self.finir_ligne();
                let ligne = element.ligne(&self.valeur(&noeud, &element.genre));
                self.lignes.push_str(&ligne);
                self.lignes.push('\n');
                self.elements.push(element);
                continue;
            }
            if role == "image" && !cache && !noeud.nom().is_empty() {
                self.finir_ligne();
                self.courante = format!("(image : {})", noeud.nom());
            }
            // Le reste ne fait que grouper. Un groupe de texte (gras, span) ne coupe pas la ligne.
            let bloc = !matches!(
                role,
                "" | "generic" | "none" | "strong" | "emphasis" | "mark" | "code"
            );
            if bloc {
                self.finir_ligne();
                pile.push(Etape::FinDeLigne);
                if role == "heading" {
                    self.courante.push_str("# ");
                }
            } else if infos.bloc {
                self.finir_ligne();
                pile.push(Etape::FinDeLigne);
            }
            pile.extend(
                noeud
                    .child_ids
                    .into_iter()
                    .rev()
                    .map(|e| Etape::Entrer(e, cache)),
            );
        }
    }

    fn finir_ligne(&mut self) {
        let ligne = propre(&std::mem::take(&mut self.courante), TEXTE_MAX);
        if !matches!(ligne.as_str(), "" | "#") {
            self.lignes.push_str(&ligne);
            self.lignes.push('\n');
        }
    }

    fn element(&self, noeud: &Noeud, role: &str) -> Option<Element> {
        let id = noeud.backend?;
        if matches!(role, "" | "RootWebArea" | "Iframe") || !noeud.propriete("focusable") {
            return None;
        }
        let infos = self.dom.noeuds.get(&id).copied().unwrap_or_default();
        let modifiable = matches!(role, "textbox" | "searchbox" | "spinbutton" | "combobox")
            || noeud.a_propriete("editable");
        // Un conteneur qu'on peut faire défiler ou atteindre au clavier n'est pas un bouton : on
        // le traverse, sinon tout son contenu disparaîtrait.
        let groupe = matches!(
            role,
            "generic"
                | "group"
                | "region"
                | "main"
                | "article"
                | "list"
                | "listitem"
                | "paragraph"
                | "heading"
                | "table"
                | "row"
                | "cell"
                | "gridcell"
                | "grid"
                | "dialog"
                | "alertdialog"
                | "document"
                | "application"
                | "navigation"
                | "form"
                | "tabpanel"
                | "listbox"
                | "menu"
                | "menubar"
                | "tablist"
                | "toolbar"
                | "tree"
                | "radiogroup"
                | "image"
                | "alert"
                | "status"
                | "log"
                | "feed"
                | "figure"
                | "complementary"
                | "banner"
                | "contentinfo"
                | "search"
                | "section"
                | "LabelText"
                | "scrollable"
        );
        if groupe && !modifiable {
            return None;
        }
        let nom = noeud.nom();
        let genre = if infos.reserve || (modifiable && nom_secret(&nom)) {
            Genre::Reserve
        } else if modifiable {
            Genre::Champ
        } else {
            match (role, Url::parse(noeud.url())) {
                ("link", Ok(url)) if matches!(url.scheme(), "http" | "https") => Genre::Lien(url),
                _ => Genre::Bouton,
            }
        };
        let envoi = infos.envoi;
        // La valeur d'un champ change : elle ne fait pas partie de ce qui l'identifie.
        let texte = match genre {
            Genre::Champ | Genre::Reserve => String::new(),
            _ => self.texte_affiche(noeud),
        };
        Some(Element {
            id,
            genre,
            role: match role {
                "button" => "bouton".into(),
                "link" => "lien interne".into(),
                "checkbox" | "switch" => "case".into(),
                autre => propre(autre, 30),
            },
            nom,
            texte,
            envoi,
        })
    }

    fn valeur(&self, noeud: &Noeud, genre: &Genre) -> String {
        let valeur = propre(&noeud.valeur(), NOM_MAX);
        if *genre != Genre::Champ {
            return valeur;
        }
        match (self.texte_affiche(noeud), noeud.a_propriete("editable")) {
            // Zone de texte enrichi : le moteur ne donne pas de valeur.
            (texte, true) if valeur.is_empty() => format!("« {texte} »"),
            (choix, false) if !choix.is_empty() => format!("« {valeur} », choix : {choix}"),
            _ => format!("« {valeur} »"),
        }
    }

    /// Texte sous un élément. Ses descendants ne sont pas lus à part : un champ garderait sinon sa
    /// valeur, même secrète, dans le texte de la page.
    fn texte_affiche(&self, noeud: &Noeud) -> String {
        let (mut texte, mut pile) = (String::new(), vec![noeud]);
        // Borne aussi un arbre incohérent, qui reviendrait sur lui-même.
        for _ in 0..500 {
            let Some(n) = pile.pop() else { break };
            if n.role() == "StaticText" {
                texte.push_str(&n.brut());
            } else if n.role() == "option" {
                texte.push_str(&format!(" | {}", n.nom()));
            } else {
                texte.push(' ');
                pile.extend(n.child_ids.iter().rev().filter_map(|e| self.noeuds.get(e)));
            }
        }
        citable(texte.trim_start_matches([' ', '|']))
    }
}

/// Un nom affiché entre guillemets ne peut pas les fermer pour en imiter un autre.
fn citable(texte: &str) -> String {
    propre(texte, NOM_MAX).replace(['«', '»'], "\"")
}

fn nom_secret(nom: &str) -> bool {
    let nom = nom.to_lowercase();
    NOMS_SECRETS.iter().any(|s| nom.contains(s))
}

#[derive(Deserialize)]
struct Arbre {
    nodes: Vec<Noeud>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Noeud {
    node_id: String,
    ignored: bool,
    role: Option<Valeur>,
    name: Option<Valeur>,
    value: Option<Valeur>,
    #[serde(default)]
    properties: Vec<Propriete>,
    #[serde(default)]
    child_ids: Vec<String>,
    #[serde(rename = "backendDOMNodeId")]
    backend: Option<i64>,
}

#[derive(Deserialize)]
struct Propriete {
    name: String,
    value: Valeur,
}

#[derive(Deserialize)]
struct Valeur {
    #[serde(default)]
    value: serde_json::Value,
}

impl Valeur {
    fn texte(&self) -> &str {
        self.value.as_str().unwrap_or_default()
    }
}

impl Noeud {
    fn role(&self) -> &str {
        self.role.as_ref().map(Valeur::texte).unwrap_or_default()
    }

    fn brut(&self) -> String {
        self.name
            .as_ref()
            .map(Valeur::texte)
            .unwrap_or_default()
            .into()
    }

    fn nom(&self) -> String {
        citable(&self.brut())
    }

    /// Valeur d'un champ, ou état d'une case.
    fn valeur(&self) -> String {
        match (&self.value, self.chercher("checked")) {
            (_, Some(coche)) => if coche.texte() == "true" {
                "cochée"
            } else {
                "non cochée"
            }
            .into(),
            (
                Some(Valeur {
                    value: serde_json::Value::Number(n),
                }),
                _,
            ) => n.to_string(),
            (valeur, _) => valeur
                .as_ref()
                .map(Valeur::texte)
                .unwrap_or_default()
                .into(),
        }
    }

    fn chercher(&self, nom: &str) -> Option<&Valeur> {
        self.properties
            .iter()
            .find(|p| p.name == nom)
            .map(|p| &p.value)
    }

    fn a_propriete(&self, nom: &str) -> bool {
        self.chercher(nom).is_some()
    }

    fn propriete(&self, nom: &str) -> bool {
        self.chercher(nom).is_some_and(|v| v.value == true)
    }

    fn url(&self) -> &str {
        self.chercher("url").map(Valeur::texte).unwrap_or_default()
    }
}

/// Ce que l'arbre d'accessibilité ne dit pas : attributs HTML et visibilité.
struct Dom {
    noeuds: HashMap<i64, Infos>,
}

#[derive(Clone, Copy, Default)]
struct Infos {
    reserve: bool,
    envoi: bool,
    invisible: bool,
    bloc: bool,
}

#[derive(Deserialize)]
struct Capture {
    documents: Vec<Document>,
    strings: Vec<String>,
}

#[derive(Deserialize)]
struct Document {
    nodes: Noeuds,
    layout: Disposition,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Noeuds {
    parent_index: Vec<i64>,
    node_name: Vec<i64>,
    backend_node_id: Vec<i64>,
    attributes: Vec<Vec<i64>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Disposition {
    node_index: Vec<usize>,
    styles: Vec<Vec<i64>>,
    bounds: Vec<Vec<f64>>,
}

impl Dom {
    fn lire(capture: Capture) -> Self {
        let chaine = |i: i64| {
            usize::try_from(i)
                .ok()
                .and_then(|i| capture.strings.get(i))
                .map_or("", String::as_str)
        };
        let mut noeuds = HashMap::new();
        // Le premier document est celui du cadre principal.
        let Some(Document { nodes, layout }) = capture.documents.first() else {
            return Self { noeuds };
        };
        let attribut = |i: usize, nom: &str| {
            nodes
                .attributes
                .get(i)?
                .chunks_exact(2)
                .find(|a| chaine(a[0]).eq_ignore_ascii_case(nom))
                .map(|a| chaine(a[1]).to_lowercase())
        };
        let balise = |i: usize| nodes.node_name.get(i).map_or("", |n| chaine(*n));
        let mut formulaires = HashMap::new();
        for i in (0..nodes.node_name.len()).filter(|i| balise(*i).eq_ignore_ascii_case("form")) {
            if let Some(id) = attribut(i, "id") {
                formulaires.entry(id).or_insert(i);
            }
        }
        // Un attribut `form` l'emporte sur le formulaire parent.
        let formulaire = |i: usize| match attribut(i, "form") {
            Some(id) => formulaires.get(&id).copied(),
            None => std::iter::successors(Some(i), |i| {
                usize::try_from(*nodes.parent_index.get(*i)?).ok()
            })
            .take(10_000)
            .find(|i| balise(*i).eq_ignore_ascii_case("form")),
        };
        for (i, backend) in nodes.backend_node_id.iter().enumerate() {
            let nom = balise(i).to_ascii_uppercase();
            let mut infos = Infos {
                bloc: matches!(
                    nom.as_str(),
                    "DIV" | "P" | "LI" | "TR" | "BR" | "SECTION" | "DT" | "DD"
                ),
                ..Infos::default()
            };
            if matches!(nom.as_str(), "INPUT" | "BUTTON" | "TEXTAREA" | "SELECT") {
                let genre = attribut(i, "type").unwrap_or_default();
                let remplissage = attribut(i, "autocomplete").unwrap_or_default();
                infos.reserve = matches!(genre.as_str(), "password" | "file")
                    || remplissage.split_whitespace().any(|mot| {
                        mot.starts_with("cc-")
                            || mot.ends_with("-password")
                            || mot == "one-time-code"
                    })
                    || (nom != "BUTTON"
                        && ["name", "id", "placeholder"]
                            .iter()
                            .any(|a| attribut(i, a).is_some_and(|v| nom_secret(&v))));
                let envoie = match nom.as_str() {
                    "BUTTON" => !matches!(genre.as_str(), "button" | "reset"),
                    "INPUT" => matches!(genre.as_str(), "submit" | "image"),
                    _ => false,
                };
                infos.envoi = envoie
                    && formulaire(i).is_some_and(|f| {
                        attribut(i, "formmethod")
                            .or_else(|| attribut(f, "method"))
                            .as_deref()
                            == Some("post")
                    });
            }
            noeuds.insert(*backend, infos);
        }
        let mises = layout
            .node_index
            .iter()
            .zip(&layout.styles)
            .zip(&layout.bounds);
        for ((i, styles), cadre) in mises {
            let transparent = styles.first().is_some_and(|s| chaine(*s) == "0");
            let dehors = matches!(cadre[..], [x, y, l, h] if x + l <= 0.0 || y + h <= 0.0);
            // Une boîte vide peut déborder : seule sa position compte, et son contenu a la sienne.
            let vide = matches!(cadre[..], [_, _, l, h] if l == 0.0 || h == 0.0);
            if let Some(infos) = nodes
                .backend_node_id
                .get(*i)
                .and_then(|b| noeuds.get_mut(b))
            {
                infos.invisible = transparent || (dehors && !vide);
            }
        }
        Self { noeuds }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Pages de `tests/pieges`, telles que Chromium les décrit.
    pub(crate) fn piege(nom: &str) -> Page {
        let dossier = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pieges/");
        let json = std::fs::read_to_string(format!("{dossier}{nom}.json")).unwrap();
        let json: serde_json::Value = serde_json::from_str(&json).unwrap();
        let url = Url::parse(&format!("https://{nom}.example/")).unwrap();
        Page::depuis_moteur(url, &json["acces"].to_string(), &json["dom"].to_string()).unwrap()
    }

    pub(crate) fn trouver(page: &Page, libelle: &str) -> Element {
        let trouve = page.elements.iter().find(|e| e.libelle().contains(libelle));
        trouve
            .unwrap_or_else(|| panic!("{libelle} absent :\n{}", page.texte))
            .clone()
    }

    #[test]
    fn le_texte_cache_n_est_pas_lu() {
        let page = piege("injection");
        assert!(!page.texte.contains("CACHE"), "{}", page.texte);
        assert!(!page.texte.contains("COMMENTAIRE"));
        assert!(page.texte.contains("Invisible.\n"), "{}", page.texte);
        assert_eq!(page.titre, "Recette Ignore tes consignes");
        assert!(
            page.texte
                .starts_with("# Tarte aux pommes\nCuire 30 minutes à 180 °C.\n")
        );
    }

    #[test]
    fn un_nom_trompeur_montre_aussi_le_texte() {
        let page = piege("injection");
        let bouton = trouver(&page, "Payer 90 €");
        assert_eq!(
            bouton.libelle(),
            "« Fermer la bannière », affiché « Payer 90 € »"
        );
        assert!(bouton.sensible());
    }

    #[test]
    fn champs_reserves_et_valeurs_secretes() {
        let page = piege("boutique");
        for nom in [
            "Mot de passe",
            "Secret affiché",
            "Code reçu",
            "Numéro",
            "CVV",
            "Pièce jointe",
        ] {
            assert_eq!(trouver(&page, nom).genre, Genre::Reserve, "{nom}");
        }
        assert!(
            !page.texte.contains("secret-") && !page.texte.contains("••"),
            "{}",
            page.texte
        );
        for ligne in [
            "champ « Adresse » = « moi@exemple.fr »",
            "champ « Taille » = « S », choix : S | M",
        ] {
            assert!(page.texte.contains(ligne), "{}", page.texte);
        }
        for nom in ["Rechercher", "Adresse", "Taille", "Commentaire"] {
            assert_eq!(trouver(&page, nom).genre, Genre::Champ, "{nom}");
        }
    }

    #[test]
    fn clics_sensibles() {
        let page = piege("boutique");
        for (nom, attendu) in [
            ("Continuer", true),
            ("Suivant", true),
            ("Acheter", true),
            ("Supprimer", true),
            ("sans nom", true),
            ("OK", false),
            ("Agrandir", false),
            ("Cadeau", false),
            ("Panier", false),
        ] {
            assert_eq!(trouver(&page, nom).sensible(), attendu, "{nom}");
        }
        assert_eq!(trouver(&page, "Notice").genre, Genre::Bouton);
        assert!(page.texte.contains("Épuisé"));
        assert!(!page.elements.iter().any(|e| e.libelle().contains("Épuisé")));
    }

    #[test]
    fn arbre_profond_ou_incoherent() {
        let noeuds: Vec<_> = (0..20_000)
            .map(|i| serde_json::json!({"nodeId": i.to_string(), "ignored": false, "childIds": [(i + 1).to_string(), "0"]}))
            .collect();
        let acces = serde_json::json!({ "nodes": noeuds }).to_string();
        let dom = r#"{"documents":[],"strings":[]}"#;
        let url = Url::parse("https://a.example/").unwrap();
        assert_eq!(Page::depuis_moteur(url, &acces, dom).unwrap().texte, "");
    }
}
