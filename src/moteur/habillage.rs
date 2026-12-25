//! Applique les couleurs et les images de `dessin` aux contrôles. Tout est gardé dans une liste,
//! parce que Chromium remet ses propres couleurs quand la fenêtre s'affiche ou que le thème change.

use super::dessin::{self, Forme, Icone, Teinte, Theme};
use cef::*;

type Dessin = Box<dyn Fn(&Theme) -> Vec<(Forme, u32)>>;

enum Couche {
    Fond(Panel, Teinte),
    Texte(LabelButton, Teinte, Teinte),
    Icone(LabelButton, Icone, (i32, i32), Teinte),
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

    pub fn icone(&mut self, bouton: &LabelButton, icone: Icone, taille: (i32, i32), fond: Teinte) {
        dimensionner(bouton, taille.0, taille.1);
        self.0
            .push(Couche::Icone(bouton.clone(), icone, taille, fond));
    }

    pub fn image(
        &mut self,
        bouton: &LabelButton,
        taille: (i32, i32),
        fond: Teinte,
        dessin: impl Fn(&Theme) -> Vec<(Forme, u32)> + 'static,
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
        self.image(bouton, taille, fond, move |t| {
            let forme = dessin::bout(gauche, taille.0, taille.1, rayon);
            vec![(forme, t[plein as usize])]
        });
    }

    pub fn appliquer(&self, theme: &Theme) {
        for couche in &self.0 {
            match couche {
                Couche::Fond(panneau, teinte) => {
                    panneau.set_background_color(theme[*teinte as usize]);
                }
                Couche::Texte(bouton, fond, encre) => {
                    bouton.set_background_color(theme[*fond as usize]);
                    bouton.set_enabled_text_colors(theme[*encre as usize]);
                }
                Couche::Icone(bouton, icone, taille, fond) => {
                    peindre_icone(bouton, *icone, *taille, *fond, Teinte::Encre, theme);
                }
                Couche::Image(bouton, (l, h), fond, dessin) => {
                    let fond = theme[*fond as usize];
                    peindre(bouton, *l, *h, fond, &dessin(theme));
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
    bouton.set_image(
        ButtonState::NORMAL,
        dessin::image(l, h, fond, formes).as_mut(),
    );
}

/// Un rond apparaît derrière l'icône survolée. Désactivée, elle pâlit.
pub fn peindre_icone(
    bouton: &LabelButton,
    icone: Icone,
    (l, h): (i32, i32),
    fond: Teinte,
    encre: Teinte,
    theme: &Theme,
) {
    let (fond, encre) = (theme[fond as usize], theme[encre as usize]);
    let centre = (l as f32 / 2., h as f32 / 2.);
    let taille = 20_f32.min(l as f32 - 6.);
    let icone = |encre| dessin::icone(icone, centre, taille, encre);
    peindre(bouton, l, h, fond, &icone(encre));
    let rond = l.min(h) as f32;
    let (x, y) = (centre.0 - rond / 2., centre.1 - rond / 2.);
    let mut survol = vec![(
        Forme::Rond(x, y, rond, rond, rond / 2.),
        theme[Teinte::Survol as usize],
    )];
    survol.extend(icone(encre));
    let mut survol = dessin::image(l, h, fond, &survol);
    for etat in [ButtonState::HOVERED, ButtonState::PRESSED] {
        bouton.set_image(etat, survol.as_mut());
    }
    let pale = dessin::melanger(encre, fond, 0.6);
    bouton.set_image(
        ButtonState::DISABLED,
        dessin::image(l, h, fond, &icone(pale)).as_mut(),
    );
}

/// « Segoe UI » sous Windows, la police du système ailleurs.
pub fn police(gras: bool, taille: i32) -> CefString {
    let style = if gras { "Bold " } else { "" };
    format!("Segoe UI, sans-serif, {style}{taille}px")
        .as_str()
        .into()
}
