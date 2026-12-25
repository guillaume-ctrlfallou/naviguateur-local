//! Glisser-déposer dans la barre : un onglet change de place ou de groupe, une puce emmène son groupe.
//!
//! CEF Views n'annonce pas les mouvements de la souris sur un bouton, seulement qu'il est enfoncé.
//! Sa position est donc lue auprès du système, tant que le bouton de la souris reste enfoncé.

use super::*;

/// En dessous, c'est un clic.
const SEUIL: i32 = 6;
const PERIODE: i64 = 16;
/// Sous X11, le clic peut arriver après que la souris a été vue relâchée.
const APRES: i64 = 100;

#[derive(Clone, Copy, PartialEq)]
enum Objet {
    Onglet(Cle),
    Groupe(i32),
}

#[derive(Clone, Copy)]
pub struct Glisse {
    objet: Objet,
    /// Où la souris a pris la barre, puis où elle est.
    depart: i32,
    souris: i32,
    /// Entre le bord gauche de l'objet et la souris.
    prise: i32,
    bouge: bool,
    fini: bool,
    /// Groupe replié sous la souris : lâcher l'onglet ici l'y range.
    vise: Option<i32>,
}

/// Ce que montre la barre, de gauche à droite.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Quoi {
    Onglet(usize),
    Puce { replie: bool },
}

#[derive(Clone, Copy, Debug)]
struct Element {
    quoi: Quoi,
    groupe: Option<i32>,
    debut: i32,
    fin: i32,
}

impl Element {
    fn milieu(&self) -> i32 {
        (self.debut + self.fin) / 2
    }

    /// Le bord gauche d'une puce sert à passer devant le groupe, le reste à y entrer.
    fn seuil(&self) -> i32 {
        self.debut + (self.fin - self.debut) / 4
    }
}

/// Un déplacement d'une seule place : la boucle de `suivre` les enchaîne.
#[derive(PartialEq, Debug)]
enum Pas {
    Rien,
    Viser(i32),
    /// Par rapport à cet onglet, dans ce groupe.
    Avant(usize, Option<i32>),
    Apres(usize, Option<i32>),
}

/// `groupes` : celui de chaque onglet, cachés compris. `bords` : ceux de l'onglet tiré, à l'écran.
fn pas_d_onglet(
    barre: &[Element],
    groupes: &[Option<i32>],
    tire: usize,
    bords: (i32, i32),
    souris: i32,
) -> Pas {
    let Some(place) = barre.iter().position(|e| e.quoi == Quoi::Onglet(tire)) else {
        return Pas::Rien;
    };
    let premier = |g| groupes.iter().position(|x| *x == g).unwrap_or(tire);
    let dernier = |g| groupes.iter().rposition(|x| *x == g).unwrap_or(tire);
    let soi = &barre[place];
    match barre.get(place + 1) {
        Some(e) => match e.quoi {
            Quoi::Onglet(i) if bords.1 > e.milieu() => return Pas::Apres(i, e.groupe),
            Quoi::Puce { replie: false } if bords.1 > e.milieu() => {
                return Pas::Avant(premier(e.groupe), e.groupe);
            }
            Quoi::Puce { replie: true } if souris > e.fin => {
                return Pas::Apres(dernier(e.groupe), None);
            }
            Quoi::Puce { replie: true } if souris >= e.debut => {
                return e.groupe.map_or(Pas::Rien, Pas::Viser);
            }
            _ => {}
        },
        // Après le dernier onglet, il n'y a rien à dépasser pour sortir du groupe.
        None if soi.groupe.is_some() && bords.0 > soi.milieu() => return Pas::Apres(tire, None),
        None => {}
    }
    match place.checked_sub(1).map(|p| barre[p]) {
        Some(e) => match e.quoi {
            Quoi::Onglet(i) if bords.0 < e.milieu() => Pas::Avant(i, e.groupe),
            Quoi::Puce { .. } if souris < e.seuil() => Pas::Avant(premier(e.groupe), None),
            Quoi::Puce { replie: true } if souris <= e.fin => {
                e.groupe.map_or(Pas::Rien, Pas::Viser)
            }
            _ => Pas::Rien,
        },
        None => Pas::Rien,
    }
}

/// Un groupe passe d'un bloc devant ou derrière un onglet seul ou un autre groupe.
fn pas_de_groupe(barre: &[Element], groupes: &[Option<i32>], tire: i32, bords: (i32, i32)) -> Pas {
    let a_lui = |e: &Element| e.groupe == Some(tire);
    let (Some(debut), Some(fin)) = (barre.iter().position(a_lui), barre.iter().rposition(a_lui))
    else {
        return Pas::Rien;
    };
    // Du premier au dernier élément du voisin, et ses onglets.
    let bloc = |e: &Element| {
        let meme = |x: &&Element| match e.groupe {
            Some(_) => x.groupe == e.groupe,
            None => x.quoi == e.quoi,
        };
        let milieu = (barre.iter().find(meme)?.debut + barre.iter().rfind(meme)?.fin) / 2;
        let onglets = match e.quoi {
            Quoi::Onglet(i) if e.groupe.is_none() => (i, i),
            _ => (
                groupes.iter().position(|g| *g == e.groupe)?,
                groupes.iter().rposition(|g| *g == e.groupe)?,
            ),
        };
        Some((milieu, onglets))
    };
    if let Some((milieu, (_, dernier))) = barre.get(fin + 1).and_then(bloc)
        && bords.1 > milieu
    {
        return Pas::Apres(dernier, Some(tire));
    }
    if let Some((milieu, (premier, _))) = debut.checked_sub(1).and_then(|p| bloc(&barre[p]))
        && bords.0 < milieu
    {
        return Pas::Avant(premier, Some(tire));
    }
    Pas::Rien
}

/// Nouvel ordre des onglets : `tires` vont à côté de `repere`. S'il en fait partie, rien ne bouge.
fn ordre(total: usize, tires: &[usize], repere: usize, apres: bool) -> Vec<usize> {
    if tires.contains(&repere) {
        return (0..total).collect();
    }
    let mut ordre = Vec::with_capacity(total);
    for i in (0..total).filter(|i| !tires.contains(i)) {
        if i == repere && !apres {
            ordre.extend(tires);
        }
        ordre.push(i);
        if i == repere && apres {
            ordre.extend(tires);
        }
    }
    ordre
}

// --- Suivi de la souris ---

/// Position de la souris dans la barre, et vrai si son bouton est enfoncé.
fn souris(ui: &Interface) -> Option<(i32, bool)> {
    let echelle = ui.fenetre.display()?.device_scale_factor();
    let (x, enfonce) = greffe::souris(greffe::numero(&ui.fenetre))?;
    let x = (x as f32 / echelle).round() as i32;
    Some((x - ui.onglets.bounds().x, enfonce))
}

/// Un bouton de la barre vient de changer d'état : peut-être le début d'un déplacement.
pub fn enfonce(bouton: &Button) {
    if bouton.state() != ButtonState::PRESSED
        || ETAT.with_borrow(|e| e.glisse.is_some_and(|g| !g.fini))
    {
        return;
    }
    let mut vue = View::from(bouton);
    let objet =
        match ETAT.with_borrow(|e| onglet_du_bouton(e, &mut vue).map(|i| e.onglets[i].cle())) {
            Some(cle) => Some(Objet::Onglet(cle)),
            None => groupes::du_bouton(&mut vue).map(Objet::Groupe),
        };
    let (Some(objet), Some(ui)) = (objet, interface()) else {
        return;
    };
    // Au clavier aussi, un bouton est « enfoncé ».
    let Some((x, true)) = souris(&ui) else { return };
    let Some(debut) = vues(objet).first().map(|v| v.bounds().x) else {
        return;
    };
    let nouveau = Glisse {
        objet,
        depart: x,
        souris: x,
        prise: x - debut,
        bouge: false,
        fini: false,
        vise: None,
    };
    // La ronde du déplacement précédent peut encore attendre : elle suivra celui-ci.
    if ETAT
        .with_borrow_mut(|e| e.glisse.replace(nouveau))
        .is_none()
    {
        post_delayed_task(ThreadId::UI, Some(&mut Suivre::new()), PERIODE);
    }
}

/// Vrai si ce clic n'est que la fin d'un déplacement.
pub fn clic_avale() -> bool {
    ETAT.with_borrow(|e| e.glisse.is_some_and(|g| g.bouge))
}

wrap_task! {
    struct Suivre {}

    impl Task {
        fn execute(&self) {
            if let Some(delai) = suivre() {
                post_delayed_task(ThreadId::UI, Some(&mut Suivre::new()), delai);
            }
        }
    }
}

/// Rend le délai avant la prochaine lecture, tant qu'il en faut une.
fn suivre() -> Option<i64> {
    let mut glisse = ETAT.with_borrow(|e| e.glisse)?;
    let ui = interface();
    let lue = ui.as_ref().and_then(souris).filter(|_| !glisse.fini);
    let (Some(ui), Some((x, enfonce))) = (ui, lue) else {
        ETAT.with_borrow_mut(|e| e.glisse = None);
        return None;
    };
    let immobile = x == glisse.souris;
    glisse.souris = x;
    glisse.bouge |= (x - glisse.depart).abs() > SEUIL;
    if glisse.bouge && !immobile {
        glisse.vise = deplacer(&ui, &glisse);
    }
    if !enfonce {
        if !glisse.bouge {
            ETAT.with_borrow_mut(|e| e.glisse = None);
            return None;
        }
        glisse.fini = true;
        poser_ici(&ui, &glisse);
    }
    ETAT.with_borrow_mut(|e| e.glisse = Some(glisse));
    Some(if glisse.fini { APRES } else { PERIODE })
}

/// Ce que la souris emmène : le cadre de l'onglet, ou la puce et tous les onglets du groupe.
fn vues(objet: Objet) -> Vec<View> {
    ETAT.with_borrow(|e| {
        let puce = match objet {
            Objet::Groupe(id) => e.groupes.puce(id),
            Objet::Onglet(..) => None,
        };
        let onglets = tires(e, objet).into_iter().map(|i| &e.onglets[i]);
        let visibles = onglets.filter(|o| e.dans_la_barre(o));
        let onglets = visibles.map(|o| View::from(&o.cadre));
        puce.iter().map(View::from).chain(onglets).collect()
    })
}

/// Un onglet emmène ceux qu'il recouvre.
fn tires(e: &Etat, objet: Objet) -> Vec<usize> {
    let mut tires = Vec::new();
    match objet {
        Objet::Onglet(cle) => {
            let mut suivant = e.place(cle);
            while let Some(i) = suivant {
                tires.push(i);
                suivant = e.onglets[i].dessous.and_then(|cle| e.place(cle));
            }
        }
        Objet::Groupe(id) => {
            tires.extend((0..e.onglets.len()).filter(|i| e.onglets[*i].groupe == Some(id)));
        }
    }
    tires
}

/// Lit la barre telle qu'elle est disposée. Les vues d'abord : l'état ne reste pas emprunté.
fn barre() -> (Vec<Element>, Vec<Option<i32>>) {
    let (vues, groupes) = ETAT.with_borrow(|e| {
        let mut vues = Vec::new();
        let mut dernier = None;
        let visibles = e.onglets.iter().enumerate().filter(|(_, o)| !o.cache);
        for (i, onglet) in visibles {
            let replie = e.groupes.cache(onglet.groupe);
            if onglet.groupe != dernier
                && let Some(puce) = onglet.groupe.and_then(|id| e.groupes.puce(id))
            {
                vues.push((Quoi::Puce { replie }, onglet.groupe, puce));
            }
            dernier = onglet.groupe;
            if !replie {
                vues.push((Quoi::Onglet(i), onglet.groupe, onglet.cadre.clone()));
            }
        }
        (vues, e.onglets.iter().map(|o| o.groupe).collect())
    });
    let elements = vues.into_iter().map(|(quoi, groupe, vue)| {
        let place = vue.bounds();
        Element {
            quoi,
            groupe,
            debut: place.x,
            fin: place.x + place.width,
        }
    });
    (elements.collect(), groupes)
}

/// Range l'objet à la place que montre la souris, puis le dessine sous elle. Rend le groupe visé.
fn deplacer(ui: &Interface, glisse: &Glisse) -> Option<i32> {
    let objet = glisse.objet;
    let gauche = glisse.souris - glisse.prise;
    let mut vise = None;
    let total = ETAT.with_borrow(|e| e.onglets.len());
    // Un mouvement rapide passe plusieurs onglets d'un coup.
    for _ in 0..=total {
        ui.onglets.invalidate_layout();
        ui.fenetre.layout();
        let vues = vues(objet);
        let (Some(debut), Some(fin)) = (vues.first(), vues.last()) else {
            return None;
        };
        let fin = fin.bounds();
        let bords = (gauche, gauche + fin.x + fin.width - debut.bounds().x);
        let (barre, groupes) = barre();
        let tires = ETAT.with_borrow(|e| tires(e, objet));
        let pas = match (objet, tires.first()) {
            (Objet::Groupe(id), _) => pas_de_groupe(&barre, &groupes, id, bords),
            (_, Some(tire)) => pas_d_onglet(&barre, &groupes, *tire, bords, glisse.souris),
            _ => Pas::Rien,
        };
        let (repere, groupe, apres) = match pas {
            Pas::Rien => break,
            Pas::Viser(id) => {
                vise = Some(id);
                break;
            }
            Pas::Avant(repere, groupe) => (repere, groupe, false),
            Pas::Apres(repere, groupe) => (repere, groupe, true),
        };
        ETAT.with_borrow_mut(|e| {
            for i in &tires {
                e.onglets[*i].groupe = groupe;
            }
            let ordre = ordre(e.onglets.len(), &tires, repere, apres);
            e.actif = ordre.iter().position(|i| *i == e.actif).unwrap_or(e.actif);
            let mut anciens: Vec<_> = e.onglets.drain(..).map(Some).collect();
            e.onglets = ordre.iter().filter_map(|i| anciens[*i].take()).collect();
        });
        groupes::replacer(ui);
        colorer_onglets();
    }
    suivre_des_yeux(objet, gauche);
    if vise != glisse.vise
        && let Objet::Onglet(..) = objet
    {
        let trouve = ETAT.with_borrow(|e| {
            let trait_groupe = &e.onglets[*tires(e, objet).first()?].trait_groupe;
            Some((trait_groupe.clone(), e.groupes.couleur(vise)))
        });
        match trouve {
            Some((trait_groupe, Some(couleur))) => trait_groupe.set_background_color(couleur),
            _ => colorer_onglets(),
        }
    }
    vise
}

/// L'objet reste sous la souris, sans passer sur les boutons après le dernier onglet.
fn suivre_des_yeux(objet: Objet, gauche: i32) {
    let vues = vues(objet);
    let (Some(debut), Some(fin)) = (vues.first(), vues.last()) else {
        return;
    };
    let (debut, fin) = (debut.bounds(), fin.bounds());
    let largeur = fin.x + fin.width - debut.x;
    let limite = barre().0.last().map_or(0, |e| e.fin);
    let place = gauche.min(limite - largeur).max(0);
    for vue in vues {
        let position = vue.position();
        vue.set_position(Some(&Point {
            x: position.x + place - debut.x,
            y: position.y,
        }));
    }
}

/// La souris est relâchée : l'onglet se cale à sa place et s'affiche.
fn poser_ici(ui: &Interface, glisse: &Glisse) {
    if let Some(id) = glisse.vise {
        ETAT.with_borrow_mut(|e| {
            for i in tires(e, glisse.objet) {
                e.onglets[i].groupe = Some(id);
            }
        });
    }
    ajuster_onglets(ui);
    let Objet::Onglet(..) = glisse.objet else {
        return RendreClavier::new().execute();
    };
    let (indice, actif) = ETAT.with_borrow(|e| (tires(e, glisse.objet).first().copied(), e.actif));
    if let Some(indice) = indice {
        groupes::deplier_pour(ui, indice);
        if indice != actif {
            activer(indice);
        }
        focus_page();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const L: i32 = 200;
    const P: i32 = 80;

    /// Barre de test : `None` pour un onglet seul, sinon le groupe et vrai s'il est replié.
    fn disposer(onglets: &[Option<(i32, bool)>]) -> (Vec<Element>, Vec<Option<i32>>) {
        let (mut barre, mut x, mut dernier) = (Vec::new(), 0, None);
        for (i, onglet) in onglets.iter().enumerate() {
            let groupe = onglet.map(|o| o.0);
            let replie = onglet.is_some_and(|o| o.1);
            let mut poser = |quoi, largeur| {
                barre.push(Element {
                    quoi,
                    groupe,
                    debut: x,
                    fin: x + largeur,
                });
                x += largeur + ESPACE;
            };
            if groupe.is_some() && groupe != dernier {
                poser(Quoi::Puce { replie }, P);
            }
            if !replie {
                poser(Quoi::Onglet(i), L);
            }
            dernier = groupe;
        }
        (barre, onglets.iter().map(|o| o.map(|o| o.0)).collect())
    }

    /// Rejoue `deplacer` sans fenêtre : noms des onglets dans l'ordre, avec leur groupe.
    fn glisser(
        noms: &str,
        onglets: &[Option<(i32, bool)>],
        objet: char,
        prise: i32,
        vers: i32,
    ) -> (String, Option<i32>) {
        let mut etat: Vec<(char, Option<(i32, bool)>)> =
            noms.chars().zip(onglets.iter().copied()).collect();
        let replies: Vec<_> = onglets.iter().flatten().copied().collect();
        for tour in 0.. {
            assert!(tour < 20, "la barre oscille");
            // Comme `groupes::replacer` : un groupe est à la place de son premier onglet.
            let cles: Vec<_> = etat.iter().map(|o| o.1.map(|g| g.0)).collect();
            let mut ranges: Vec<_> = etat.iter().copied().enumerate().collect();
            ranges.sort_by_key(|(i, _)| {
                cles[*i]
                    .and_then(|_| cles.iter().position(|c| *c == cles[*i]))
                    .unwrap_or(*i)
            });
            etat = ranges.into_iter().map(|(_, o)| o).collect();
            let (barre, groupes) = disposer(&etat.iter().map(|o| o.1).collect::<Vec<_>>());
            let gauche = vers - prise;
            let (tires, pas) = match objet.to_digit(10) {
                Some(id) => {
                    let id = id as i32;
                    let siens: Vec<_> = barre.iter().filter(|e| e.groupe == Some(id)).collect();
                    let largeur = siens.last().unwrap().fin - siens[0].debut;
                    let tires = (0..etat.len())
                        .filter(|i| groupes[*i] == Some(id))
                        .collect();
                    (
                        tires,
                        pas_de_groupe(&barre, &groupes, id, (gauche, gauche + largeur)),
                    )
                }
                None => {
                    let i = etat.iter().position(|o| o.0 == objet).unwrap();
                    (
                        vec![i],
                        pas_d_onglet(&barre, &groupes, i, (gauche, gauche + L), vers),
                    )
                }
            };
            let (repere, groupe, apres) = match pas {
                Pas::Rien | Pas::Viser(_) => {
                    let texte = etat.iter().map(|(nom, g)| {
                        format!("{nom}{}", g.map_or(String::new(), |g| g.0.to_string()))
                    });
                    let vise = if let Pas::Viser(id) = pas {
                        Some(id)
                    } else {
                        None
                    };
                    return (texte.collect::<Vec<_>>().join(" "), vise);
                }
                Pas::Avant(r, g) => (r, g, false),
                Pas::Apres(r, g) => (r, g, true),
            };
            for i in &tires {
                etat[*i].1 = groupe.and_then(|g| replies.iter().find(|r| r.0 == g).copied());
            }
            etat = ordre(etat.len(), &tires, repere, apres)
                .into_iter()
                .map(|i| etat[i])
                .collect();
        }
        unreachable!()
    }

    #[test]
    fn un_onglet_change_de_place() {
        let seuls = [None; 4];
        let apres = |objet, vers| glisser("abcd", &seuls, objet, 100, vers).0;
        assert_eq!(apres('a', 100), "a b c d");
        // Il cède la place quand la moitié du voisin est couverte.
        assert_eq!(apres('a', 200), "a b c d");
        assert_eq!(apres('a', 220), "b a c d");
        assert_eq!(apres('a', 5000), "b c d a");
        assert_eq!(apres('d', -50), "d a b c");
        assert_eq!(apres('c', 300), "a c b d");
    }

    #[test]
    fn un_onglet_entre_dans_un_groupe_et_en_sort() {
        // Puce de 0 à 80, « a » jusqu'à 284, « b » jusqu'à 488, puis « c » et « d ».
        let barre = [Some((1, false)), Some((1, false)), None, None];
        let apres = |objet, prise, vers| glisser("abcd", &barre, objet, prise, vers).0;
        assert_eq!(apres('c', 100, 400), "a1 c1 b1 d");
        // Lâché sur la puce, où qu'il ait été pris.
        for prise in [5, 100, 195] {
            assert_eq!(apres('d', prise, 50), "d1 a1 b1 c", "pris à {prise}");
        }
        assert_eq!(apres('d', 100, 5), "d a1 b1 c");
        assert_eq!(apres('b', 100, 600), "a1 c b d");
        // Un groupe au bout de la barre : on en sort par la droite.
        let bout = [None, Some((1, false)), Some((1, false))];
        assert_eq!(glisser("abc", &bout, 'c', 100, 800).0, "a b1 c");
        assert_eq!(glisser("abc", &bout, 'a', 100, 170).0, "a1 b1 c1");
    }

    #[test]
    fn un_groupe_replie_se_vise_ou_se_saute() {
        // « a », puis la puce de 204 à 284, puis « d ».
        let barre = [None, Some((1, true)), Some((1, true)), None];
        let apres = |objet, vers| glisser("abcd", &barre, objet, 100, vers);
        assert_eq!(apres('a', 250), ("a b1 c1 d".into(), Some(1)));
        assert_eq!(apres('d', 250), ("a b1 c1 d".into(), Some(1)));
        assert_eq!(apres('a', 287), ("b1 c1 a d".into(), None));
        assert_eq!(apres('d', 210), ("a d b1 c1".into(), None));
    }

    #[test]
    fn un_groupe_se_deplace_en_entier() {
        let barre = [
            Some((1, false)),
            Some((1, false)),
            None,
            Some((2, true)),
            None,
        ];
        let apres = |objet, vers| glisser("abcde", &barre, objet, 20, vers).0;
        assert_eq!(apres('1', 150), "c a1 b1 d2 e");
        assert_eq!(apres('1', 5000), "c d2 e a1 b1");
        assert_eq!(apres('2', -100), "d2 a1 b1 c e");
    }

    #[test]
    fn aucune_position_ne_fait_osciller_la_barre() {
        let barre = [
            None,
            Some((1, false)),
            Some((1, false)),
            Some((2, true)),
            None,
            Some((3, false)),
        ];
        for objet in "abcef123".chars() {
            for prise in [2, 40, 78] {
                for vers in -100..1400 {
                    glisser("abcdef", &barre, objet, prise, vers);
                }
            }
        }
    }
}
