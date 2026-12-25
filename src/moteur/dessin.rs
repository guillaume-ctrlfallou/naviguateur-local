//! Couleurs, coins ronds et icônes de la fenêtre. CEF Views ne remplit que des rectangles : tout ce
//! qui est arrondi est une petite image, calculée ici aux échelles d'affichage courantes.

use cef::*;
use std::cell::RefCell;
use std::collections::HashMap;

/// Rang de chaque couleur dans `THEME`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Teinte {
    Cadre,
    Barre,
    BarreTor,
    Champ,
    ChampTor,
    Encre,
    Discret,
    Onglet,
    OngletTor,
    Page,
    Tor,
    SurTor,
    Direct,
    SurDirect,
    FondTor,
    FondDirect,
    Survol,
}

pub type Theme = [u32; 17];

/// Toujours sombre : un noir violacé, un rouge vif pour ce qui est direct, un violet pour Tor.
/// Contrastes d'au moins 4,5:1 entre chaque encre et ses fonds : vérifiés par un test.
pub const THEME: Theme = [
    0xFF0D0A13, 0xFF1C1626, 0xFF271B45, 0xFF0D0A13, 0xFF150E29, 0xFFF5F2F9, 0xFFB0A7C0, 0xFF17121F,
    0xFF1E1536, 0xFF120E19, 0xFFB99CFF, 0xFF1A0F33, 0xFFFF4D6D, 0xFF22040C, 0xFF2B1F4D, 0xFF35131F,
    0xFF3A2F4D,
];

/// Couleurs des groupes d'onglets, toutes lisibles sous `SUR_GROUPE`.
pub const GROUPES: [(&str, u32); 8] = [
    ("Rouge", 0xFFFF5C7A),
    ("Orange", 0xFFFF9F45),
    ("Jaune", 0xFFFFD84D),
    ("Vert", 0xFF4ADE80),
    ("Turquoise", 0xFF2DD4BF),
    ("Bleu", 0xFF5CB3FF),
    ("Violet", 0xFFB99CFF),
    ("Gris", 0xFFB0A7C0),
];
pub const SUR_GROUPE: u32 = 0xFF120E19;

pub fn melanger(encre: u32, fond: u32, part_du_fond: f32) -> u32 {
    let (encre, fond) = (encre.to_le_bytes(), fond.to_le_bytes());
    u32::from_le_bytes(std::array::from_fn(|i| {
        let (e, f) = (f32::from(encre[i]), f32::from(fond[i]));
        (e + (f - e) * part_du_fond).round() as u8
    }))
}

type Point = (f32, f32);

#[derive(Clone, Debug)]
pub enum Forme {
    /// Rectangle à coins ronds : x, y, largeur, hauteur, rayon.
    Rond(f32, f32, f32, f32, f32),
    /// Ligne brisée et son épaisseur.
    Trait(Vec<Point>, f32),
    /// Polygone plein.
    Aire(Vec<Point>),
}

fn au_segment((x, y): Point, (ax, ay): Point, (bx, by): Point) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let longueur = (dx * dx + dy * dy).max(f32::EPSILON);
    let t = (((x - ax) * dx + (y - ay) * dy) / longueur).clamp(0., 1.);
    (x - ax - t * dx).hypot(y - ay - t * dy)
}

impl Forme {
    /// Distance au bord, négative à l'intérieur.
    fn distance(&self, p: Point) -> f32 {
        match self {
            Forme::Rond(x, y, l, h, r) => {
                let dx = (p.0 - x - l / 2.).abs() - l / 2. + r;
                let dy = (p.1 - y - h / 2.).abs() - h / 2. + r;
                dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - r
            }
            Forme::Trait(points, epaisseur) => {
                let proche = points.windows(2).map(|s| au_segment(p, s[0], s[1]));
                proche.fold(f32::MAX, f32::min) - epaisseur / 2.
            }
            Forme::Aire(points) => {
                let mut dedans = false;
                let mut proche = f32::MAX;
                for (i, &a) in points.iter().enumerate() {
                    let b = points[(i + 1) % points.len()];
                    proche = proche.min(au_segment(p, a, b));
                    if (a.1 > p.1) != (b.1 > p.1)
                        && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0
                    {
                        dedans = !dedans;
                    }
                }
                if dedans { -proche } else { proche }
            }
        }
    }
}

/// Pixels opaques, en bleu, vert, rouge, alpha.
fn pixels(l: i32, h: i32, echelle: f32, fond: u32, formes: &[(Forme, u32)]) -> (i32, i32, Vec<u8>) {
    let taille = |v: i32| (v as f32 * echelle).round() as i32;
    let (large, haut) = (taille(l), taille(h));
    let mut sortie = Vec::with_capacity((large * haut * 4) as usize);
    for y in 0..haut {
        for x in 0..large {
            let p = ((x as f32 + 0.5) / echelle, (y as f32 + 0.5) / echelle);
            let mut couleur = fond.to_le_bytes().map(f32::from);
            for (forme, encre) in formes {
                let part = (0.5 - forme.distance(p) * echelle).clamp(0., 1.);
                for (c, e) in couleur.iter_mut().zip(encre.to_le_bytes()) {
                    *c += (f32::from(e) - *c) * part;
                }
            }
            sortie.extend(couleur.map(|c| c.round() as u8));
        }
    }
    (large, haut, sortie)
}

thread_local! {
    /// Fil d'interface seulement. Vidé par `oublier` avant l'arrêt de CEF.
    static IMAGES: RefCell<HashMap<String, Image>> = RefCell::default();
}

pub fn oublier() {
    drop(IMAGES.take());
}

pub fn image(l: i32, h: i32, fond: u32, formes: &[(Forme, u32)]) -> Option<Image> {
    let cle = format!("{l} {h} {fond} {formes:?}");
    if let Some(image) = IMAGES.with_borrow(|i| i.get(&cle).cloned()) {
        return Some(image);
    }
    let image = image_create()?;
    for echelle in [1., 1.25, 1.5, 1.75, 2., 2.5, 3.] {
        let (large, haut, octets) = pixels(l, h, echelle, fond, formes);
        image.add_bitmap(
            echelle,
            large,
            haut,
            ColorType::BGRA_8888,
            AlphaType::OPAQUE,
            Some(&octets),
        );
    }
    IMAGES.with_borrow_mut(|i| i.insert(cle, image.clone()));
    Some(image)
}

/// Assez long pour que l'autre bout d'une forme sorte de l'image.
const LOIN: f32 = 400.;

/// Extrémité ronde d'une forme de même hauteur que l'image.
pub fn bout(gauche: bool, l: i32, h: i32, rayon: f32) -> Forme {
    let x = if gauche { 0. } else { l as f32 - LOIN };
    Forme::Rond(x, 0., LOIN, h as f32, rayon)
}

/// Un des quatre coins d'un panneau.
pub fn coin(gauche: bool, haut: bool, rayon: i32) -> Forme {
    let debut = |premier: bool| if premier { 0. } else { rayon as f32 - LOIN };
    Forme::Rond(debut(gauche), debut(haut), LOIN, LOIN, rayon as f32)
}

/// La marque de chaque espace : trois relais sous Tor, une ligne droite en direct. Elle se
/// reconnaît sans les couleurs.
pub fn trajet(tor: bool, x: f32, milieu: f32, largeur: f32, encre: u32) -> Vec<(Forme, u32)> {
    let e = largeur / 38.;
    let points: &[Point] = if tor {
        &[(3., 3.), (11., -4.), (19., 4.), (27., -4.), (35., 1.)]
    } else {
        &[(3., 0.), (35., 0.)]
    };
    let points: Vec<Point> = points
        .iter()
        .map(|p| (x + p.0 * e, milieu + p.1 * e))
        .collect();
    let r = 3.2 * e;
    let relais = points
        .iter()
        .map(|p| Forme::Rond(p.0 - r, p.1 - r, 2. * r, 2. * r, r));
    let mut formes: Vec<_> = relais.map(|f| (f, encre)).collect();
    formes.push((Forme::Trait(points, (1.9 * e).max(1.3)), encre));
    formes
}

/// Une personne, dans un rond de 28 au centre d'un carré de 36.
pub fn personne(rond: u32, encre: u32) -> Vec<(Forme, u32)> {
    vec![
        (Forme::Rond(4., 4., 28., 28., 14.), rond),
        (Forme::Rond(13.5, 10., 9., 9., 4.5), encre),
        (Forme::Rond(10.5, 20.5, 15., 7., 3.5), encre),
    ]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icone {
    Retour,
    Avance,
    Recharger,
    Etoile,
    EtoilePleine,
    Reglages,
    Menu,
    Plus,
    Croix,
    Reduire,
    Agrandir,
    Restaurer,
    Haut,
    Bas,
    Coche,
    Groupe,
}

/// Dessinée dans un carré de 20, puis placée à ce centre.
pub fn icone(icone: Icone, centre: Point, taille: f32, encre: u32) -> Vec<(Forme, u32)> {
    let etoile = || {
        let pointe = |i: i32| {
            let angle = std::f32::consts::PI * (i as f32 / 5. - 0.5);
            let r = if i % 2 == 0 { 7.4 } else { 3.3 };
            (10. + r * angle.cos(), 10.4 + r * angle.sin())
        };
        (0..=10).map(pointe).collect()
    };
    let fleche = |x: f32| {
        let m = |p: f32| if x < 10. { p } else { 20. - p };
        vec![
            vec![(m(10.), 4.5), (m(4.5), 10.), (m(10.), 15.5)],
            vec![(m(4.5), 10.), (m(15.5), 10.)],
        ]
    };
    let lignes: Vec<Vec<Point>> = match icone {
        Icone::Retour => fleche(0.),
        Icone::Avance => fleche(20.),
        Icone::Recharger => {
            let arc = (0..=20).map(|i| {
                let angle = -0.7 - i as f32 * 0.255;
                (10. + 5.7 * angle.cos(), 10. - 5.7 * -angle.sin())
            });
            vec![arc.collect(), vec![(14.6, 2.9), (14.6, 6.5), (11., 6.5)]]
        }
        Icone::Etoile | Icone::EtoilePleine => vec![etoile()],
        Icone::Reglages => vec![
            vec![(3., 6.5), (17., 6.5)],
            vec![(12.5, 4.2), (12.5, 8.8)],
            vec![(3., 13.5), (17., 13.5)],
            vec![(7.5, 11.2), (7.5, 15.8)],
        ],
        Icone::Menu => [5.5, 10., 14.5].map(|y| vec![(4., y), (16., y)]).to_vec(),
        Icone::Plus => vec![vec![(10., 4.), (10., 16.)], vec![(4., 10.), (16., 10.)]],
        Icone::Croix => vec![
            vec![(5.5, 5.5), (14.5, 14.5)],
            vec![(14.5, 5.5), (5.5, 14.5)],
        ],
        Icone::Reduire => vec![vec![(5., 10.), (15., 10.)]],
        Icone::Agrandir => vec![vec![
            (5.5, 5.5),
            (14.5, 5.5),
            (14.5, 14.5),
            (5.5, 14.5),
            (5.5, 5.5),
        ]],
        Icone::Restaurer => vec![
            vec![(5., 7.5), (12.5, 7.5), (12.5, 15.), (5., 15.), (5., 7.5)],
            vec![(7.5, 5.), (15., 5.), (15., 12.5)],
        ],
        Icone::Haut => vec![vec![(5., 12.5), (10., 7.5), (15., 12.5)]],
        Icone::Bas => vec![vec![(5., 7.5), (10., 12.5), (15., 7.5)]],
        Icone::Coche => vec![vec![(4.5, 10.5), (8.5, 14.5), (15.5, 6.)]],
        // Des onglets réunis sous un trait.
        Icone::Groupe => vec![
            vec![(3.5, 4.5), (16.5, 4.5)],
            vec![(3.5, 8.), (8.5, 8.), (8.5, 15.), (3.5, 15.), (3.5, 8.)],
            vec![(11.5, 8.), (16.5, 8.), (16.5, 15.), (11.5, 15.), (11.5, 8.)],
        ],
    };
    let e = taille / 20.;
    let placer = |(x, y): Point| (centre.0 + (x - 10.) * e, centre.1 + (y - 10.) * e);
    let mut formes = Vec::new();
    for ligne in lignes {
        let ligne: Vec<Point> = ligne.into_iter().map(placer).collect();
        if icone == Icone::EtoilePleine {
            formes.push((Forme::Aire(ligne.clone()), encre));
        }
        formes.push((Forme::Trait(ligne, 1.6 * e), encre));
    }
    formes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_coin_laisse_voir_le_fond_autour() {
        let (l, h, octets) = pixels(
            16,
            16,
            1.5,
            0xFF102030,
            &[(coin(true, true, 16), 0xFFFFFFFF)],
        );
        assert_eq!((l, h), (24, 24));
        assert_eq!(octets.len(), 24 * 24 * 4);
        assert_eq!(octets[..4], [0x30, 0x20, 0x10, 0xFF]);
        assert_eq!(octets[octets.len() - 4..], [0xFF; 4]);
    }

    #[test]
    fn textes_lisibles() {
        use Teinte::*;
        let luminance = |c: u32| {
            let [b, v, r, _] = c.to_le_bytes().map(|o| {
                let o = f64::from(o) / 255.;
                if o <= 0.04045 {
                    o / 12.92
                } else {
                    ((o + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * v + 0.0722 * b
        };
        let encres: [(Teinte, &[Teinte]); 6] = [
            (
                Encre,
                &[
                    Cadre, Barre, BarreTor, Champ, ChampTor, Page, FondTor, FondDirect,
                ],
            ),
            (
                Discret,
                &[
                    Cadre, Barre, BarreTor, Champ, ChampTor, Onglet, OngletTor, Page,
                ],
            ),
            (Tor, &[FondTor, OngletTor, BarreTor]),
            (Direct, &[FondDirect, Barre, Onglet]),
            (SurTor, &[Tor]),
            (SurDirect, &[Direct]),
        ];
        for (encre, fonds) in encres {
            for fond in fonds {
                let (a, b) = (
                    luminance(THEME[encre as usize]),
                    luminance(THEME[*fond as usize]),
                );
                let contraste = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(contraste >= 4.5, "{encre:?} sur {fond:?} : {contraste:.2}");
            }
        }
        for (nom, fond) in GROUPES {
            let contraste = (luminance(fond) + 0.05) / (luminance(SUR_GROUPE) + 0.05);
            assert!(contraste >= 4.5, "{nom} : {contraste:.2}");
        }
    }
}
