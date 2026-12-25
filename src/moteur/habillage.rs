//! Applique les couleurs et les images de `dessin` aux contrôles. Tout est gardé dans une liste,
//! parce que Chromium remet ses propres couleurs quand la fenêtre s'affiche ou que le système change
//! de thème.

use super::dessin::{self, Forme, Icone, THEME, Teinte};
use cef::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Dessin = Box<dyn Fn() -> Vec<(Forme, u32)>>;
/// Peint un bouton selon son survol et son appui, de 0 à 1.
type Peinture = Rc<dyn Fn(f32, f32)>;

enum Couche {
    Fond(Panel, Teinte),
    Texte(LabelButton, Teinte, Teinte),
    Anime(Vec<LabelButton>, Peinture),
    Image(LabelButton, (i32, i32), Teinte, Dessin),
}

#[derive(Default)]
pub struct Habillage(Vec<Couche>);

impl Habillage {
    pub fn fond(&mut self, panneau: &Panel, teinte: Teinte) {
        self.0.push(Couche::Fond(panneau.clone(), teinte));
    }

    pub fn texte(&mut self, bouton: &LabelButton, fond: Teinte, encre: Teinte) {
        self.0.push(Couche::Texte(bouton.clone(), fond, encre));
    }

    /// Bouton qui réagit à la souris. `parties` : tous les morceaux dont il est fait.
    pub fn anime(&mut self, parties: &[&LabelButton], peinture: impl Fn(f32, f32) + 'static) {
        let parties = parties.iter().map(|b| (*b).clone()).collect();
        self.0.push(Couche::Anime(parties, Rc::new(peinture)));
    }

    pub fn icone(&mut self, bouton: &LabelButton, icone: Icone, taille: (i32, i32), fond: Teinte) {
        dimensionner(bouton, taille.0, taille.1);
        let peinture = peinture_icone(bouton, icone, taille, fond, Teinte::Encre);
        self.anime(&[bouton], peinture);
    }

    pub fn image(
        &mut self,
        bouton: &LabelButton,
        taille: (i32, i32),
        fond: Teinte,
        dessin: impl Fn() -> Vec<(Forme, u32)> + 'static,
    ) {
        dimensionner(bouton, taille.0, taille.1);
        self.0.push(Couche::Image(
            bouton.clone(),
            taille,
            fond,
            Box::new(dessin),
        ));
    }

    /// Extrémité ronde d'une pastille ou d'un champ de couleur `plein`, posé sur `fond`.
    pub fn bout(
        &mut self,
        bouton: &LabelButton,
        gauche: bool,
        taille: (i32, i32),
        plein: Teinte,
        fond: Teinte,
    ) {
        let rayon = (taille.1 as f32 / 2.).min(taille.0 as f32);
        self.image(bouton, taille, fond, move || {
            let forme = dessin::bout(gauche, taille.0, taille.1, rayon);
            vec![(forme, THEME[plein as usize])]
        });
    }

    pub fn appliquer(&self) {
        for couche in &self.0 {
            match couche {
                Couche::Fond(panneau, teinte) => {
                    panneau.set_background_color(THEME[*teinte as usize]);
                }
                Couche::Texte(bouton, fond, encre) => {
                    bouton.set_background_color(THEME[*fond as usize]);
                    bouton.set_enabled_text_colors(THEME[*encre as usize]);
                }
                Couche::Anime(parties, peinture) => animer(parties, peinture.clone()),
                Couche::Image(bouton, (l, h), fond, dessin) => {
                    let fond = THEME[*fond as usize];
                    peindre(bouton, *l, *h, fond, &dessin());
                }
            }
        }
    }
}

/// Taille exacte, sans la marge que Chromium met autour du texte.
pub fn dimensionner(bouton: &LabelButton, largeur: i32, hauteur: i32) {
    let taille = Size {
        width: largeur,
        height: hauteur,
    };
    bouton.set_insets(Some(&Insets::default()));
    bouton.set_minimum_size(Some(&taille));
    bouton.set_maximum_size(Some(&taille));
}

/// L'image occupe tout le bouton.
pub fn peindre(bouton: &LabelButton, l: i32, h: i32, fond: u32, formes: &[(Forme, u32)]) {
    bouton.set_background_color(fond);
    let mut image = dessin::image(l, h, fond, formes);
    for etat in [
        ButtonState::NORMAL,
        ButtonState::HOVERED,
        ButtonState::PRESSED,
    ] {
        bouton.set_image(etat, image.as_mut());
    }
}

/// Couleur d'un bouton plein : plus claire au survol, plus sombre à l'appui.
pub fn vivante(plein: u32, encre: u32, survol: f32, appui: f32) -> u32 {
    let eclat = |c: u32| c.to_le_bytes().map(u32::from).iter().sum::<u32>();
    // Vers son encre, pour garder sa teinte, sauf si elle est sombre.
    let vers = if eclat(encre) > eclat(plein) {
        encre
    } else {
        THEME[Teinte::Encre as usize]
    };
    let clair = dessin::melanger(plein, vers, 0.18 * survol);
    dessin::melanger(clair, THEME[Teinte::Cadre as usize], 0.32 * appui)
}

/// Une plaque apparaît derrière l'icône survolée. À l'appui, l'icône s'enfonce et la plaque rougit.
fn formes_icone(
    icone: Icone,
    (l, h): (i32, i32),
    (fond, encre): (u32, u32),
    (survol, appui): (f32, f32),
) -> Vec<(Forme, u32)> {
    let centre = (l as f32 / 2., h as f32 / 2.);
    let taille = 20_f32.min(l as f32 - 6.) * (1. - 0.2 * appui);
    let mut formes = Vec::new();
    if survol > 0. || appui > 0. {
        let plaque = dessin::melanger(fond, THEME[Teinte::Survol as usize], survol);
        let plaque = dessin::melanger(plaque, THEME[Teinte::Direct as usize], 0.45 * appui);
        let cote = l.min(h) as f32 - 2. - 3. * appui;
        let (x, y) = (centre.0 - cote / 2., centre.1 - cote / 2.);
        formes.push((Forme::Rond(x, y, cote, cote, cote * 0.3), plaque));
    }
    formes.extend(dessin::icone(icone, centre, taille, encre));
    formes
}

pub fn peinture_icone(
    bouton: &LabelButton,
    icone: Icone,
    (l, h): (i32, i32),
    fond: Teinte,
    encre: Teinte,
) -> impl Fn(f32, f32) + 'static {
    let bouton = bouton.clone();
    let (fond, encre) = (THEME[fond as usize], THEME[encre as usize]);
    move |survol, appui| {
        let formes = formes_icone(icone, (l, h), (fond, encre), (survol, appui));
        peindre(&bouton, l, h, fond, &formes);
        // Désactivée, l'icône pâlit.
        let pale = dessin::melanger(encre, fond, 0.6);
        let formes = formes_icone(icone, (l, h), (fond, pale), (0., 0.));
        let mut image = dessin::image(l, h, fond, &formes);
        bouton.set_image(ButtonState::DISABLED, image.as_mut());
    }
}

/// Icône posée sur un fond qui s'anime lui-même : ses états changent d'un coup.
pub fn peindre_icone(
    bouton: &LabelButton,
    icone: Icone,
    (l, h): (i32, i32),
    fond: u32,
    encre: Teinte,
) {
    let couleurs = (fond, THEME[encre as usize]);
    bouton.set_background_color(fond);
    for (etat, reaction) in [
        (ButtonState::NORMAL, (0., 0.)),
        (ButtonState::HOVERED, (1., 0.)),
        (ButtonState::PRESSED, (1., 1.)),
    ] {
        let formes = formes_icone(icone, (l, h), couleurs, reaction);
        bouton.set_image(etat, dessin::image(l, h, fond, &formes).as_mut());
    }
}

// --- Réaction à la souris ---

/// Étapes d'une apparition ou d'une disparition, et durée de chacune. Des étapes entières : chaque
/// image n'est calculée qu'une fois.
const ETAPES: u8 = 6;
const ETAPE_MS: i64 = 16;

struct Anime {
    parties: Vec<LabelButton>,
    peinture: Peinture,
    survol: u8,
    appui: u8,
}

thread_local! {
    /// Fil d'interface seulement, comme `SURVOLE`. Vidés par `oublier` avant l'arrêt de CEF.
    static ANIMES: RefCell<Vec<Anime>> = RefCell::default();
    static SURVOLE: RefCell<Option<Button>> = RefCell::default();
    static EN_MARCHE: Cell<bool> = const { Cell::new(false) };
}

pub fn oublier() {
    drop(ANIMES.take());
    drop(SURVOLE.take());
}

/// Peint le bouton maintenant, puis à chaque réaction. À rappeler quand son dessin change.
pub fn animer(parties: &[LabelButton], peinture: Peinture) {
    let (survol, appui) = ANIMES.with_borrow_mut(|animes| {
        let mut cle = View::from(&parties[0]);
        let connu = animes
            .iter_mut()
            .find(|a| a.parties[0].is_same(Some(&mut cle)) == 1);
        if let Some(anime) = connu {
            anime.peinture = peinture.clone();
            return (anime.survol, anime.appui);
        }
        // Les boutons des onglets fermés.
        animes.retain(|a| a.parties[0].is_attached() == 1);
        animes.push(Anime {
            parties: parties.to_vec(),
            peinture: peinture.clone(),
            survol: 0,
            appui: 0,
        });
        (0, 0)
    });
    peinture(part(survol), part(appui));
}

fn part(etape: u8) -> f32 {
    f32::from(etape) / f32::from(ETAPES)
}

/// À appeler dans `on_button_state_changed` de chaque bouton.
pub fn reagir(bouton: Option<&mut Button>) {
    let Some(bouton) = bouton else { return };
    garder_clavier(bouton);
    if bouton.state() == ButtonState::PRESSED {
        // Tout de suite : même un clic très bref doit se voir.
        let mut vue = View::from(&*bouton);
        let peinture = ANIMES.with_borrow_mut(|animes| {
            let anime = animes
                .iter_mut()
                .find(|a| a.parties.iter().any(|b| b.is_same(Some(&mut vue)) == 1))?;
            (anime.survol, anime.appui) = (ETAPES, ETAPES);
            Some(anime.peinture.clone())
        });
        if let Some(peinture) = peinture {
            peinture(1., 1.);
        }
    }
    if !EN_MARCHE.replace(true) {
        post_delayed_task(ThreadId::UI, Some(&mut Etape::new()), ETAPE_MS);
    }
}

/// Un clic ne prend pas le clavier, comme dans les autres navigateurs : Chromium entourerait le
/// bouton d'un cadre. La touche Tab, elle, continue de s'arrêter sur chaque bouton.
fn garder_clavier(bouton: &Button) {
    let dessus = [ButtonState::HOVERED, ButtonState::PRESSED].contains(&bouton.state());
    let mut vue = View::from(bouton);
    let precedent = SURVOLE.take();
    let meme = precedent
        .as_ref()
        .is_some_and(|p| p.is_same(Some(&mut vue)) == 1);
    if dessus && meme {
        SURVOLE.set(precedent);
        return;
    }
    if let Some(precedent) = precedent {
        precedent.set_focusable(1);
    }
    if dessus && bouton.is_focusable() == 1 && bouton.has_focus() == 0 {
        bouton.set_focusable(0);
        SURVOLE.set(Some(bouton.clone()));
    }
}

wrap_task! {
    struct Etape {}

    impl Task {
        fn execute(&self) {
            let mut peintures = Vec::new();
            let mut encore = false;
            ANIMES.with_borrow_mut(|animes| {
                for anime in animes {
                    let a_l_etat = |etat| anime.parties.iter().any(|b| b.state() == etat);
                    let appuye = a_l_etat(ButtonState::PRESSED);
                    let survole = appuye || a_l_etat(ButtonState::HOVERED);
                    let vers = |etape: u8, haut: bool| if haut {
                        (etape + 1).min(ETAPES)
                    } else {
                        etape.saturating_sub(1)
                    };
                    let suite = (vers(anime.survol, survole), vers(anime.appui, appuye));
                    if suite != (anime.survol, anime.appui) {
                        (anime.survol, anime.appui) = suite;
                        peintures.push((anime.peinture.clone(), suite));
                        encore = true;
                    }
                }
            });
            for (peinture, (survol, appui)) in peintures {
                peinture(part(survol), part(appui));
            }
            EN_MARCHE.set(encore);
            if encore {
                post_delayed_task(ThreadId::UI, Some(&mut Etape::new()), ETAPE_MS);
            }
        }
    }
}

/// « Segoe UI » sous Windows, la police du système ailleurs.
pub fn police(gras: bool, taille: i32) -> CefString {
    let style = if gras { "Bold " } else { "" };
    format!("Segoe UI, sans-serif, {style}{taille}px")
        .as_str()
        .into()
}

pub fn menu(delegue: &mut MenuModelDelegate) -> Option<MenuModel> {
    let menu = menu_model_create(Some(delegue))?;
    colorer_menu(&menu);
    Some(menu)
}

/// Sans cela, un menu suivrait le thème du système. À appeler aussi pour chaque sous-menu.
pub fn colorer_menu(menu: &MenuModel) {
    for (genre, teinte) in [
        (MenuColorType::TEXT, Teinte::Encre),
        (MenuColorType::TEXT_HOVERED, Teinte::Encre),
        (MenuColorType::TEXT_ACCELERATOR, Teinte::Discret),
        (MenuColorType::TEXT_ACCELERATOR_HOVERED, Teinte::Discret),
        (MenuColorType::BACKGROUND, Teinte::Barre),
        (MenuColorType::BACKGROUND_HOVERED, Teinte::Survol),
    ] {
        // -1 : tous les éléments.
        menu.set_color_at(-1, genre, THEME[teinte as usize]);
    }
}
