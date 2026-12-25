//! Groupes d'onglets : une puce de couleur devant des onglets voisins, qu'un clic replie.
//!
//! Un groupe ne range que des boutons : chaque onglet garde son espace, et rien ne passe de l'un à
//! l'autre. Un groupe est gardé pour le prochain démarrage, ou jusqu'à ce qu'on le rouvre depuis le
//! hub. Ses onglets Tor aussi, au choix de Guillaume : y mettre un onglet est un geste volontaire.
//!
//! CEF Views n'annonce pas le clic droit : le menu d'un groupe s'ouvre par les points de sa puce.

use super::*;
use crate::stockage::{GroupeGarde, OngletGarde};

const HAUTEUR: i32 = 26;
/// Bouts de la puce : arrondi de gauche, trois points du menu, croix.
const BOUTS: [i32; 3] = [10, 18, 22];
const NOM: &str = "Groupe";

/// Copie des contrôles d'un groupe, pour s'en servir sans emprunter l'état.
#[derive(Clone)]
pub struct Poignees {
    id: i32,
    couleur: usize,
    puce: Panel,
    bouts: [LabelButton; 3],
    bouton: LabelButton,
}

struct Groupe {
    nom: String,
    replie: bool,
    poignees: Poignees,
}

#[derive(Default)]
pub struct Groupes {
    liste: Vec<Groupe>,
    /// Un groupe rouvert est vide tant que ses onglets ne sont pas là : ne pas l'oublier.
    rouverture: bool,
    /// Groupe dont le nom et la couleur sont en cours de modification.
    edite: Option<i32>,
    /// Ce que contient la base, pour ne pas la réécrire à l'identique.
    gardes: Vec<GroupeGarde>,
}

impl Groupes {
    pub fn len(&self) -> usize {
        self.liste.len()
    }

    fn trouver(&self, id: Option<i32>) -> Option<&Groupe> {
        self.liste.iter().find(|g| Some(g.poignees.id) == id)
    }

    /// Vrai si l'onglet de ce groupe est replié avec lui.
    pub fn cache(&self, groupe: Option<i32>) -> bool {
        self.trouver(groupe).is_some_and(|g| g.replie)
    }

    pub fn couleur(&self, groupe: Option<i32>) -> Option<u32> {
        let groupe = self.trouver(groupe)?;
        Some(dessin::GROUPES[groupe.poignees.couleur].1)
    }

    pub fn puces(&self) -> Vec<Panel> {
        self.liste.iter().map(|g| g.poignees.puce.clone()).collect()
    }

    pub fn puce(&self, id: i32) -> Option<Panel> {
        Some(self.trouver(Some(id))?.poignees.puce.clone())
    }

    pub fn poignees(&self) -> Vec<Poignees> {
        self.liste.iter().map(|g| g.poignees.clone()).collect()
    }
}

impl Poignees {
    pub fn colorer(&self) {
        let poignees = self.clone();
        let parties = [
            self.bouton.clone(),
            self.bouts[0].clone(),
            self.bouts[1].clone(),
            self.bouts[2].clone(),
        ];
        let peinture = move |survol, appui| poignees.peindre(survol, appui);
        habillage::animer(&parties, Rc::new(peinture));
    }

    fn peindre(&self, survol: f32, appui: f32) {
        let encre = dessin::SUR_GROUPE;
        let plein = habillage::vivante(dessin::GROUPES[self.couleur].1, encre, survol, appui);
        self.puce.set_background_color(plein);
        self.bouton.set_background_color(plein);
        self.bouton.set_enabled_text_colors(encre);
        for (i, bout) in self.bouts.iter().enumerate() {
            let l = BOUTS[i];
            let fond = match i {
                1 => dessin::Forme::Rond(0., 0., l as f32, HAUTEUR as f32, 0.),
                _ => dessin::bout(i == 0, l, HAUTEUR, 9.),
            };
            let mut formes = vec![(fond, plein)];
            if i == 1 {
                let point = |y: f32| dessin::Forme::Rond(8.5, y - 1.5, 3., 3., 1.5);
                formes.extend([8., 13., 18.].map(|y| (point(y), encre)));
            } else if i == 2 {
                let trait_de = |a, b| dessin::Forme::Trait(vec![(5., a), (13., b)], 1.6);
                formes.extend([(9., 17.), (17., 9.)].map(|(a, b)| (trait_de(a, b), encre)));
            }
            habillage::peindre(bout, l, HAUTEUR, THEME[Teinte::Cadre as usize], &formes);
        }
    }
}

fn creer(ui: &Interface, nom: String, couleur: usize, replie: bool) -> Option<i32> {
    let puce = panel_create(None)?;
    rangee(&puce, Insets::default(), 0)?;
    let bouton = bouton("", "")?;
    bouton.set_font_list(Some(&police(true, 13)));
    bouton.set_insets(Some(&Insets::default()));
    bouton.set_minimum_size(Some(&Size {
        width: 0,
        height: HAUTEUR,
    }));
    let bouts = [
        embout(DelegueBouton::new(), "", 0)?,
        embout(DelegueBouton::new(), "", 0)?,
        embout(DelegueBouton::new(), "", 0)?,
    ];
    // Le menu et la croix servent aussi au clavier.
    bouts[1].set_focusable(1);
    bouts[2].set_focusable(1);
    for (bout, largeur) in bouts.iter().zip(BOUTS) {
        habillage::dimensionner(bout, largeur, HAUTEUR);
    }
    for vue in [&bouts[0], &bouton, &bouts[1], &bouts[2]] {
        puce.add_child_view(Some(&mut View::from(vue)));
    }
    ui.onglets
        .add_child_view_at(Some(&mut View::from(&puce)), 0);
    let id = ETAT.with_borrow_mut(|e| {
        e.numerotes += 1;
        let poignees = Poignees {
            id: e.numerotes,
            couleur: couleur % dessin::GROUPES.len(),
            puce,
            bouts,
            bouton,
        };
        e.groupes.liste.push(Groupe {
            nom,
            replie,
            poignees,
        });
        e.numerotes
    });
    nommer(id);
    Some(id)
}

fn modifier(id: i32, changer: impl FnOnce(&mut Groupe)) {
    ETAT.with_borrow_mut(|e| {
        if let Some(groupe) = e.groupes.liste.iter_mut().find(|g| g.poignees.id == id) {
            changer(groupe);
        }
    });
}

/// Écrit le nom du groupe sur sa puce, avec le nombre d'onglets s'il est replié.
fn nommer(id: i32) {
    let trouve = ETAT.with_borrow(|e| {
        let groupe = e.groupes.trouver(Some(id))?;
        let nombre = e
            .onglets
            .iter()
            .filter(|o| o.groupe == Some(id) && !o.cache)
            .count();
        Some((
            groupe.poignees.clone(),
            groupe.nom.clone(),
            groupe.replie,
            nombre,
        ))
    });
    let Some((poignees, nom, replie, nombre)) = trouve else {
        return;
    };
    let court = nettoyer(&nom, 20);
    let texte = if replie {
        format!("{court} ({nombre})")
    } else {
        court
    };
    poignees.bouton.set_text(Some(&texte.as_str().into()));
    let etat = if replie { "replié" } else { "déplié" };
    let nom = nettoyer(&nom, 60);
    let complet: CefString = format!("Groupe {nom}, {nombre} onglets, {etat}")
        .as_str()
        .into();
    poignees.bouton.set_accessible_name(Some(&complet));
    poignees.bouton.set_tooltip_text(Some(&complet));
    let menu: CefString = format!("Options du groupe {nom}").as_str().into();
    poignees.bouts[1].set_accessible_name(Some(&menu));
    poignees.bouts[1].set_tooltip_text(Some(&menu));
    let fermer = format!("Fermer le groupe {nom} et le garder");
    let fermer: CefString = fermer.as_str().into();
    poignees.bouts[2].set_accessible_name(Some(&fermer));
    poignees.bouts[2].set_tooltip_text(Some(&fermer));
}

/// Réunit les onglets de chaque groupe derrière sa puce, et oublie les groupes vides.
pub fn ranger(ui: &Interface) {
    if ETAT.with_borrow(|e| !e.groupes.liste.is_empty() && !e.groupes.rouverture) {
        replacer(ui);
        garder();
    }
}

/// Remet les contrôles de la barre dans l'ordre des onglets.
pub fn replacer(ui: &Interface) {
    let (vues, vides) = ETAT.with_borrow_mut(|e| {
        // Un onglet caché suit celui qui le recouvre.
        for i in 0..e.onglets.len() {
            let mut haut = i;
            while !e.onglets[i].cache
                && let Some(bas) = e.onglets[haut].dessous.and_then(|cle| e.place(cle))
            {
                e.onglets[bas].groupe = e.onglets[i].groupe;
                haut = bas;
            }
        }
        let groupes: Vec<_> = e.onglets.iter().map(|o| o.groupe).collect();
        // Un groupe est à la place de son premier onglet.
        let place = |i: usize| {
            groupes[i]
                .and_then(|_| groupes.iter().position(|g| *g == groupes[i]))
                .unwrap_or(i)
        };
        let mut ranges: Vec<_> = e.onglets.drain(..).enumerate().collect();
        ranges.sort_by_key(|(i, _)| place(*i));
        // Pas par son numéro : les onglets Tor ont les leurs, qui peuvent être les mêmes.
        let actif = ranges.iter().position(|(i, _)| *i == e.actif);
        e.onglets = ranges.into_iter().map(|(_, onglet)| onglet).collect();
        e.actif = actif.unwrap_or(e.actif);

        let (pleins, vides): (Vec<_>, Vec<_>) = std::mem::take(&mut e.groupes.liste)
            .into_iter()
            .partition(|g| groupes.contains(&Some(g.poignees.id)));
        e.groupes.liste = pleins;
        let mut vues = Vec::new();
        let mut dernier = None;
        for onglet in &e.onglets {
            if onglet.groupe != dernier
                && let Some(groupe) = e.groupes.trouver(onglet.groupe)
            {
                vues.push((View::from(&groupe.poignees.puce), true));
            }
            dernier = onglet.groupe;
            let visible = e.dans_la_barre(onglet);
            vues.push((View::from(&onglet.cadre), visible));
        }
        (vues, vides)
    });
    for groupe in &vides {
        ui.onglets
            .remove_child_view(Some(&mut View::from(&groupe.poignees.puce)));
    }
    for (rang, (mut vue, visible)) in vues.into_iter().enumerate() {
        ui.onglets.reorder_child_view(Some(&mut vue), rang as i32);
        if vue.is_visible() != visible as i32 {
            vue.set_visible(visible as i32);
        }
    }
    let ids: Vec<_> = ETAT.with_borrow(|e| e.groupes.liste.iter().map(|g| g.poignees.id).collect());
    ids.into_iter().for_each(nommer);
}

/// Groupe de l'onglet affiché.
pub fn actuel() -> Option<i32> {
    ETAT.with_borrow(|e| e.onglets.get(e.actif)?.groupe)
}

/// L'onglet affiché est toujours visible dans la barre.
pub fn deplier_pour(ui: &Interface, indice: usize) {
    let replie = ETAT.with_borrow(|e| {
        let groupe = e.onglets.get(indice)?.groupe;
        groupe.filter(|_| e.groupes.cache(groupe))
    });
    if let Some(id) = replie {
        modifier(id, |g| g.replie = false);
        ajuster_onglets(ui);
    }
}

fn basculer(id: i32) {
    let Some(ui) = interface() else { return };
    finir_edition();
    let replie = ETAT.with_borrow(|e| e.groupes.cache(Some(id)));
    modifier(id, |g| g.replie = !replie);
    if !replie && actuel() == Some(id) {
        quitter(id);
    }
    ajuster_onglets(&ui);
}

/// Affiche un onglet visible hors de ce groupe : le plus proche, sinon un nouveau.
fn quitter(id: i32) {
    let voisin = ETAT.with_borrow(|e| {
        let libre = |i: &usize| e.onglets[*i].groupe != Some(id) && e.dans_la_barre(&e.onglets[*i]);
        (0..e.onglets.len())
            .filter(libre)
            .min_by_key(|i| i.abs_diff(e.actif))
    });
    match voisin {
        Some(indice) => {
            activer(indice);
            focus_page();
        }
        None => nouvel_onglet(Contexte::principal(), None, String::new()),
    }
}

/// Groupe dont ce bouton est la puce, sauf ses trois points et sa croix.
pub fn du_bouton(vue: &mut View) -> Option<i32> {
    let mut groupes = ETAT.with_borrow(|e| e.groupes.poignees()).into_iter();
    let est = |bouton: &LabelButton, vue: &mut View| bouton.is_same(Some(vue)) == 1;
    let groupe = groupes.find(|g| est(&g.bouts[0], vue) || est(&g.bouton, vue))?;
    Some(groupe.id)
}

/// Clic sur une puce ou une couleur. Rend faux si ce bouton est autre chose.
pub fn clic(vue: &mut View) -> bool {
    let Some(ui) = interface() else { return false };
    let mut est = |bouton: &LabelButton| bouton.is_same(Some(vue)) == 1;
    if let Some(couleur) = ui.edition.couleurs.iter().position(&mut est) {
        if let Some(id) = ETAT.with_borrow(|e| e.groupes.edite) {
            modifier(id, |g| g.poignees.couleur = couleur);
            colorer_onglets();
            garder();
            ui.edition.nom.request_focus();
        }
        return true;
    }
    for groupe in ETAT.with_borrow(|e| e.groupes.poignees()) {
        if est(&groupe.bouts[1]) {
            ouvrir_menu_du_groupe(&ui, &groupe);
            return true;
        }
        if est(&groupe.bouts[2]) {
            mettre_de_cote(groupe.id);
            return true;
        }
        if est(&groupe.bouts[0]) || est(&groupe.bouton) {
            basculer(groupe.id);
            return true;
        }
    }
    false
}

// --- Menus ---

const NOUVEAU: i32 = 1;
const RETIRER: i32 = 2;
/// Plus le rang du groupe fermé dans `MenuGroupes`.
const ROUVRIR: i32 = 100;
/// Plus le numéro du groupe.
const AJOUTER: i32 = 1000;

pub fn ouvrir_menu() {
    let Some(ui) = interface() else { return };
    let mut fermes = donnees::avec(|s| s.groupes_fermes()).unwrap_or_default();
    // Le hub montre les autres.
    fermes.truncate(10);
    let ids = fermes.iter().map(|g| g.0).collect();
    let Some(menu) = habillage::menu(&mut MenuGroupes::new(ids)) else {
        return;
    };
    menu.add_item(NOUVEAU, Some(&"Nouveau groupe avec cet onglet".into()));
    let actuel = actuel();
    let autres: Vec<_> = ETAT.with_borrow(|e| {
        let autres = e.groupes.liste.iter();
        autres
            .filter(|g| Some(g.poignees.id) != actuel)
            .map(|g| (g.poignees.id, nettoyer(&g.nom, 40)))
            .collect()
    });
    if !autres.is_empty() {
        menu.add_separator();
    }
    for (id, nom) in autres {
        let nom = format!("Ajouter cet onglet à « {nom} »");
        menu.add_item(AJOUTER + id, Some(&nom.as_str().into()));
    }
    if actuel.is_some() {
        menu.add_separator();
        menu.add_item(RETIRER, Some(&"Retirer cet onglet de son groupe".into()));
    }
    if !fermes.is_empty() {
        menu.add_separator();
    }
    for (rang, (_, groupe)) in fermes.iter().enumerate() {
        let nom = format!("Rouvrir « {} »", nettoyer(&groupe.nom, 40));
        menu.add_item(ROUVRIR + rang as i32, Some(&nom.as_str().into()));
    }
    let bouton = ui.barre_onglets.view_for_id(Action::Groupes as i32 + 1);
    if let Some(bouton) = bouton {
        deplier_menu(&ui, menu, &bouton, false);
    }
}

wrap_menu_model_delegate! {
    struct MenuGroupes {
        fermes: Vec<i64>,
    }

    impl MenuModelDelegate {
        fn menu_closed(&self, _menu: Option<&mut MenuModel>) {
            menu_ferme();
        }

        fn execute_command(
            &self,
            _menu: Option<&mut MenuModel>,
            commande: i32,
            _drapeaux: EventFlags,
        ) {
            let Some(ui) = interface() else { return };
            let groupe = match commande {
                NOUVEAU => {
                    let couleur = ETAT.with_borrow(|e| e.groupes.liste.last().map(|g| g.poignees.couleur + 1));
                    let id = creer(&ui, NOM.into(), couleur.unwrap_or_default(), false);
                    if id.is_none() {
                        return;
                    }
                    id
                }
                RETIRER => None,
                ROUVRIR..AJOUTER => {
                    let ferme = self.fermes.get((commande - ROUVRIR) as usize);
                    let groupe = ferme.and_then(|id| donnees::avec(|s| s.reprendre_groupe(*id)));
                    if let Some(groupe) = groupe.flatten() {
                        rouvrir_groupe(groupe);
                        recharger_hub();
                    }
                    return;
                }
                _ => Some(commande - AJOUTER),
            };
            ETAT.with_borrow_mut(|e| {
                let actif = e.actif;
                if let Some(onglet) = e.onglets.get_mut(actif) {
                    onglet.groupe = groupe;
                }
            });
            if let Some(id) = groupe {
                modifier(id, |g| g.replie = false);
            }
            ajuster_onglets(&ui);
            if let Some(id) = groupe.filter(|_| commande == NOUVEAU) {
                editer(id);
            }
        }
    }
}

const RENOMMER: i32 = 1;
const ONGLET: i32 = 2;
const DISSOCIER: i32 = 3;
const GARDER: i32 = 4;
const FERMER: i32 = 5;

fn ouvrir_menu_du_groupe(ui: &Interface, groupe: &Poignees) {
    let Some(menu) = habillage::menu(&mut MenuDuGroupe::new(groupe.id)) else {
        return;
    };
    menu.add_item(RENOMMER, Some(&"Changer le nom ou la couleur".into()));
    menu.add_item(ONGLET, Some(&"Nouvel onglet dans ce groupe".into()));
    menu.add_separator();
    menu.add_item(DISSOCIER, Some(&"Dissocier les onglets".into()));
    menu.add_item(GARDER, Some(&"Fermer et garder dans le hub".into()));
    menu.add_item(FERMER, Some(&"Fermer sans garder".into()));
    deplier_menu(ui, menu, &View::from(&groupe.puce), false);
}

wrap_menu_model_delegate! {
    struct MenuDuGroupe {
        id: i32,
    }

    impl MenuModelDelegate {
        fn menu_closed(&self, _menu: Option<&mut MenuModel>) {
            menu_ferme();
        }

        fn execute_command(
            &self,
            _menu: Option<&mut MenuModel>,
            commande: i32,
            _drapeaux: EventFlags,
        ) {
            match commande {
                RENOMMER => editer(self.id),
                ONGLET => {
                    nouvel_onglet(Contexte::principal(), None, String::new());
                    marquer_dernier(|onglet| onglet.groupe = Some(self.id));
                    modifier(self.id, |g| g.replie = false);
                    super::ranger();
                }
                DISSOCIER => {
                    ETAT.with_borrow_mut(|e| {
                        for onglet in e.onglets.iter_mut().filter(|o| o.groupe == Some(self.id)) {
                            onglet.groupe = None;
                        }
                    });
                    super::ranger();
                }
                GARDER => mettre_de_cote(self.id),
                FERMER => fermer(self.id),
                _ => {}
            }
        }
    }
}

fn fermer(id: i32) {
    // D'abord aller ailleurs : passer d'un onglet du groupe au suivant réveillerait chacun d'eux. Et
    // sans autre onglet, la fenêtre se fermerait.
    if actuel() == Some(id) {
        quitter(id);
    }
    let numeros: Vec<_> = ETAT.with_borrow(|e| {
        // Les onglets cachés se ferment avec celui qui les recouvre.
        let visibles = e.onglets.iter().filter(|o| !o.cache);
        let dedans = visibles.filter(|o| o.groupe == Some(id));
        dedans.map(|o| (o.numero, o.distant())).collect()
    });
    for (numero, distant) in numeros {
        fermer_onglet(numero, distant, false);
    }
}

/// Ferme le groupe, que le hub pourra rouvrir.
fn mettre_de_cote(id: i32) {
    finir_edition();
    let Some(groupe) = contenu(id) else {
        // Rien que des hubs : il n'y a rien à perdre.
        let vide = ETAT.with_borrow(|e| {
            let mut dedans = e.onglets.iter().filter(|o| o.groupe == Some(id));
            dedans.all(|o| o.contexte == Contexte::Comptes)
        });
        if vide {
            return fermer(id);
        }
        return statut("Aucune page à garder dans ce groupe.");
    };
    // Rien ne se ferme si rien n'a pu être écrit.
    if donnees::avec(|s| s.fermer_groupe(&groupe)).is_none() {
        return statut("Groupe non gardé : la base est indisponible.");
    }
    fermer(id);
    recharger_hub();
    statut("Groupe gardé : rouvrez-le avec le bouton des groupes, ou depuis le hub.");
}

/// Un hub déjà ouvert ne montre pas encore le groupe.
fn recharger_hub() {
    let navigateurs: Vec<_> =
        ETAT.with_borrow(|e| e.onglets.iter().filter_map(Onglet::navigateur).collect());
    for navigateur in navigateurs {
        if url_affichee(Some(&navigateur)) == HUB {
            navigateur.reload();
        }
    }
}

// --- Nom et couleur ---

/// Ligne sous les onglets, pour nommer un groupe et choisir sa couleur.
#[derive(Clone)]
pub struct Edition {
    pub panneau: Panel,
    nom: Textfield,
    couleurs: Vec<LabelButton>,
}

impl Edition {
    pub fn construire(h: &mut Habillage) -> Option<Self> {
        let panneau = panel_create(None)?;
        rangee(&panneau, marges(8, 14), 6)?;
        h.fond(&panneau, Teinte::Barre);
        let titre = etiquette("Nom du groupe", &police(true, 13))?;
        h.texte(&titre, Teinte::Barre, Teinte::Encre);
        panneau.add_child_view(Some(&mut View::from(&titre)));
        let nom = textfield_create(Some(&mut DelegueNom::new()))?;
        nom.set_accessible_name(Some(&"Nom du groupe".into()));
        nom.set_font_list(Some(&police(false, 14)));
        nom.set_insets(Some(&marges(4, 12)));
        panneau.add_child_view(Some(&mut View::from(&nom)));
        let couleurs: Option<Vec<_>> = dessin::GROUPES
            .iter()
            .map(|(couleur, _)| {
                let rond = bouton("", &format!("Couleur : {couleur}"))?;
                habillage::dimensionner(&rond, HAUTEUR, HAUTEUR);
                panneau.add_child_view(Some(&mut View::from(&rond)));
                Some(rond)
            })
            .collect();
        let fini = pastille_action(
            h,
            (
                "Terminé",
                "Garder ce nom et cette couleur",
                Action::FinGroupe,
            ),
            30,
            [Teinte::Survol, Teinte::Encre, Teinte::Barre],
            false,
        )?;
        panneau.add_child_view(Some(&mut View::from(&fini)));
        panneau.set_visible(0);
        Some(Self {
            panneau,
            nom,
            couleurs: couleurs?,
        })
    }

    /// Un anneau entoure la couleur choisie.
    pub fn colorer(&self) {
        let choisie =
            ETAT.with_borrow(|e| Some(e.groupes.trouver(e.groupes.edite)?.poignees.couleur));
        let rond = |marge: f32| {
            let taille = HAUTEUR as f32 - 2. * marge;
            dessin::Forme::Rond(marge, marge, taille, taille, taille / 2.)
        };
        let barre = THEME[Teinte::Barre as usize];
        for (i, bouton) in self.couleurs.iter().enumerate() {
            let mut formes = vec![(rond(4.), dessin::GROUPES[i].1)];
            if choisie == Some(i) {
                formes.splice(
                    0..0,
                    [(rond(0.), THEME[Teinte::Encre as usize]), (rond(2.), barre)],
                );
            }
            habillage::peindre(bouton, HAUTEUR, HAUTEUR, barre, &formes);
        }
    }
}

pub fn en_edition() -> bool {
    ETAT.with_borrow(|e| e.groupes.edite.is_some())
}

fn editer(id: i32) {
    let Some(ui) = interface() else { return };
    let nom = ETAT.with_borrow_mut(|e| {
        let nom = e.groupes.trouver(Some(id))?.nom.clone();
        e.groupes.edite = Some(id);
        Some(nom)
    });
    let Some(nom) = nom else { return };
    ui.edition.nom.set_text(Some(&nom.as_str().into()));
    ui.edition.panneau.set_visible(1);
    colorer();
    disposer(&ui);
    prendre_clavier_a_tor(&ui);
    ui.edition.nom.request_focus();
    ui.edition.nom.select_all(0);
}

pub fn finir_edition() {
    let Some(ui) = interface() else { return };
    if ETAT.with_borrow_mut(|e| e.groupes.edite.take()).is_some() {
        ui.edition.panneau.set_visible(0);
        disposer(&ui);
        garder();
    }
}

wrap_textfield_delegate! {
    struct DelegueNom {}

    impl ViewDelegate {
        fn preferred_size(&self, _vue: Option<&mut View>) -> Size {
            Size { width: 180, height: 30 }
        }
    }

    impl TextfieldDelegate {
        fn on_key_event(&self, _champ: Option<&mut Textfield>, touche: Option<&KeyEvent>) -> i32 {
            let fin = touche.is_some_and(|t| {
                t.type_ == KeyEventType::RAWKEYDOWN && [ENTREE, ECHAP].contains(&t.windows_key_code)
            });
            if fin {
                agir(Action::FinGroupe);
            }
            fin as i32
        }

        fn on_after_user_action(&self, champ: Option<&mut Textfield>) {
            let Some(id) = ETAT.with_borrow(|e| e.groupes.edite) else { return };
            let nom = champ.map(|c| CefString::from(&c.text()).to_string()).unwrap_or_default();
            let nom = nettoyer(nom.trim(), 40);
            modifier(id, |g| g.nom = if nom.is_empty() { NOM.into() } else { nom });
            nommer(id);
            super::ranger();
        }
    }
}

// --- D'un démarrage à l'autre ---

/// Ce qui est gardé d'un groupe : jamais ses onglets éphémères. `None` s'il n'en reste rien.
fn contenu(id: i32) -> Option<GroupeGarde> {
    let (nom, couleur, onglets) = ETAT.with_borrow(|e| {
        let groupe = e.groupes.trouver(Some(id))?;
        let onglets = e.onglets.iter().filter(|o| {
            o.groupe == Some(id)
                && !o.cache
                && matches!(o.contexte, Contexte::Comptes | Contexte::Tor)
        });
        let onglets: Vec<_> = onglets
            .map(|o| {
                let fixe = match &o.edge {
                    Some(edge) => edge.url.clone(),
                    None if o.distant() => o.adresse_tor.clone(),
                    None => o.veille.clone(),
                };
                let tor = o.contexte == Contexte::Tor;
                (o.navigateur(), fixe, o.titre.clone(), o.direct, tor)
            })
            .collect();
        Some((groupe.nom.clone(), groupe.poignees.couleur, onglets))
    })?;
    let onglets: Vec<_> = onglets
        .into_iter()
        .filter_map(|(navigateur, fixe, titre, direct, tor)| {
            // Une page interne ou pas encore chargée : l'adresse connue avant, s'il y en a une.
            let url = adresse::externe(&url_affichee(navigateur.as_ref()))
                .or_else(|| adresse::externe(&fixe))?;
            Some(OngletGarde {
                url,
                titre,
                direct,
                tor,
            })
        })
        .collect();
    (!onglets.is_empty()).then_some(GroupeGarde {
        nom,
        couleur,
        onglets,
    })
}

/// Enregistre les groupes ouverts.
pub fn garder() {
    if instance().espace == Espace::Tor || ETAT.with_borrow(|e| e.fermeture) {
        return;
    }
    let ids: Vec<_> = ETAT.with_borrow(|e| e.groupes.liste.iter().map(|g| g.poignees.id).collect());
    let gardes: Vec<_> = ids.into_iter().filter_map(contenu).collect();
    if ETAT.with_borrow(|e| e.groupes.gardes == gardes) {
        return;
    }
    if donnees::avec(|s| s.garder_groupes(&gardes)).is_some() {
        ETAT.with_borrow_mut(|e| e.groupes.gardes = gardes);
    }
}

/// Ajoute un groupe gardé après les autres onglets, en veille : rien ne se charge.
fn poser(ui: &Interface, garde: GroupeGarde, replie: bool) -> Option<i32> {
    ETAT.with_borrow_mut(|e| e.groupes.rouverture = true);
    let id = creer(ui, garde.nom, garde.couleur, replie);
    for page in garde.onglets.into_iter().filter(|_| id.is_some()) {
        let numero = ETAT.with_borrow_mut(|e| {
            e.numerotes += 1;
            e.numerotes
        });
        let contexte = if page.tor {
            Contexte::Tor
        } else {
            Contexte::Comptes
        };
        if inserer(numero, None, contexte, String::new()).is_none() {
            continue;
        }
        marquer_dernier(|onglet| {
            onglet.groupe = id;
            onglet.veille = page.url;
            onglet.titre = page.titre;
            onglet.direct = page.direct;
        });
        etiqueter(ETAT.with_borrow(|e| e.onglets.len() - 1));
    }
    ETAT.with_borrow_mut(|e| e.groupes.rouverture = false);
    id
}

/// Au démarrage, remet les groupes restés ouverts avant les autres onglets, repliés.
pub fn rouvrir() {
    let gardes = donnees::avec(|s| s.groupes()).unwrap_or_default();
    let Some(ui) = interface().filter(|_| !gardes.is_empty()) else {
        return;
    };
    ETAT.with_borrow_mut(|e| e.groupes.gardes.clone_from(&gardes));
    let avant = ETAT.with_borrow(|e| e.onglets.len());
    for garde in gardes {
        poser(&ui, garde, true);
    }
    ETAT.with_borrow_mut(|e| {
        e.onglets.rotate_left(avant);
        e.actif += e.onglets.len() - avant;
    });
    ajuster_onglets(&ui);
}

wrap_task! {
    // Un groupe demandé depuis le hub : son premier onglet s'affiche, les autres dorment.
    pub struct Rouvrir {
        groupe: GroupeGarde,
    }

    impl Task {
        fn execute(&self) {
            let Some(ui) = interface() else { return };
            let id = poser(&ui, self.groupe.clone(), false);
            ajuster_onglets(&ui);
            let premier = ETAT.with_borrow(|e| e.onglets.iter().position(|o| o.groupe == id));
            if let Some(premier) = premier.filter(|_| id.is_some()) {
                activer(premier);
                focus_page();
            }
        }
    }
}
