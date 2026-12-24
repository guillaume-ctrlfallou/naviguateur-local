//! Une session de l'assistant : chaque commande est vérifiée, notée au journal, puis exécutée.

use crate::garde::{Arret, Garde, Question, refus, site};
use crate::page::{Element, Genre, Page, propre};
use crate::{Commande, Reponse};
use serde_json::json;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;
use url::Url;

const ONGLETS_MAX: usize = 10;
/// Refus de suite avant l'arrêt : une page piégée ne doit pas pouvoir user l'utilisateur.
const REFUS_MAX: u32 = 3;
/// Au-delà, l'utilisateur ne peut plus juger d'une adresse qu'on lui montre.
const ADRESSE_MAX: usize = 2_000;
const SAISIE_MAX: usize = 10_000;
/// Caractères rendus par lecture.
const LECTURE: usize = 20_000;
const JOURNAL_MAX: u64 = 1 << 20;

/// Le navigateur, vu d'une session. Les appels bloquent, donc jamais sur le fil de l'interface.
///
/// À la charge de celui qui l'écrit :
/// - les onglets sont sans compte, et leurs téléchargements et permissions sont refusés ;
/// - chaque chargement du cadre principal passe par `Garde::navigation` ;
/// - une pop-up s'ouvre dans le même onglet, donc passe par là aussi ;
/// - un clic vérifie que l'élément est bien celui affiché à cet endroit ;
/// - une erreur rendue ne contient aucun texte venu d'un site ;
/// - une question est affichée hors de la page, et vaut « non » au bout d'un moment ou dès que
///   `Garde::est_finie`.
pub trait Navigateur: Send {
    fn demander(&mut self, question: &Question) -> bool;
    /// Charge une adresse, dans un nouvel onglet si `onglet` est vide. Rend l'onglet.
    fn ouvrir(&mut self, onglet: Option<i32>, url: &Url) -> Result<i32, String>;
    /// La page affichée, une fois chargée.
    fn page(&mut self, onglet: i32) -> Result<Page, String>;
    fn cliquer(&mut self, onglet: i32, element: i64) -> Result<(), String>;
    /// Remplace le contenu du champ, ou choisit cette option.
    fn remplir(&mut self, onglet: i32, element: i64, texte: &str) -> Result<(), String>;
    fn retour(&mut self, onglet: i32) -> Result<(), String>;
    fn fermer(&mut self, onglet: i32);
}

pub struct Session {
    navigateur: Box<dyn Navigateur>,
    garde: Arc<Garde>,
    arret: Arc<Arret>,
    journal: Journal,
    /// Onglets ouverts par l'assistant, avec la dernière page qu'il y a lue. Il n'en voit aucun autre.
    onglets: Vec<(i32, Option<Page>)>,
    refus: u32,
}

type Resultat<T = Reponse> = Result<T, String>;

impl Session {
    /// Demande l'accord de l'utilisateur. Un refus coupe l'accès.
    pub fn ouvrir(
        navigateur: Box<dyn Navigateur>,
        garde: Arc<Garde>,
        arret: Arc<Arret>,
        journal: Journal,
    ) -> Resultat<Self> {
        let mut session = Self {
            navigateur,
            garde,
            arret,
            journal,
            onglets: Vec::new(),
            refus: 0,
        };
        if let Err(refus) = session.demander(&Question::Session) {
            session.arret.arreter();
            return Err(refus);
        }
        Ok(session)
    }

    pub fn executer(&mut self, commande: Commande) -> Reponse {
        let resultat = self.verifier().and_then(|()| match commande {
            Commande::Onglets => self.lister(),
            Commande::Ouvrir { onglet, url } => self.aller(onglet, &url),
            Commande::Lire { onglet, page } => self.lire(onglet, page),
            Commande::Cliquer { onglet, element } => self.cliquer(onglet, element),
            Commande::Remplir {
                onglet,
                element,
                texte,
            } => self.remplir(onglet, element, &texte),
            Commande::Retour { onglet } => self.retour(onglet),
            Commande::Fermer { onglet } => self.fermer(onglet),
        });
        resultat.unwrap_or_else(|message| Reponse {
            message,
            ..Reponse::default()
        })
    }

    fn lister(&mut self) -> Resultat {
        let mut contenu = String::new();
        for onglet in self.onglets.iter().map(|(o, _)| *o).collect::<Vec<_>>() {
            let ligne = match self.navigateur.page(onglet) {
                Ok(page) => format!("{onglet} : {} ({})\n", page.titre, page.url),
                Err(erreur) => format!("{onglet} : {erreur}\n"),
            };
            contenu.push_str(&ligne);
        }
        Ok(Reponse {
            fait: true,
            message: format!("{} onglet(s) ouvert(s).", self.onglets.len()),
            contenu: Some(contenu).filter(|c| !c.is_empty()),
        })
    }

    fn aller(&mut self, onglet: Option<i32>, url: &str) -> Resultat {
        match onglet {
            Some(onglet) => _ = self.onglet(onglet)?,
            None if self.onglets.len() >= ONGLETS_MAX => {
                return Err(format!("Déjà {ONGLETS_MAX} onglets : fermez-en un."));
            }
            None => {}
        }
        let url = Url::parse(url)
            .map_err(|_| "Adresse invalide : il faut une adresse complète, avec https://.")?;
        if url.as_str().len() > ADRESSE_MAX {
            return Err("Adresse trop longue. Si c'est un lien de la page, cliquez dessus.".into());
        }
        self.charger(onglet, &url, false)
    }

    /// `suivie` : l'adresse vient de la page, pas de l'assistant.
    fn charger(&mut self, onglet: Option<i32>, url: &Url, suivie: bool) -> Resultat {
        if let Some(raison) = refus(url) {
            self.noter("ouvrir", Some(url), "interdit")?;
            return Err(format!("Adresse refusée : {raison}."));
        }
        if let Some(question) = self.garde.question_adresse(url, suivie) {
            self.demander(&question)?;
            self.garde.permettre_site(url);
        }
        self.noter("ouvrir", Some(url), "fait")?;
        let ouvert = self.navigateur.ouvrir(onglet, url)?;
        if onglet.is_none() {
            self.onglets.push((ouvert, None));
        }
        self.suite(ouvert, format!("Onglet {ouvert} : page ouverte."))
    }

    /// Fin d'une action : si elle menait à un nouveau site, l'accord se demande maintenant.
    fn suite(&mut self, onglet: i32, message: String) -> Resultat {
        match self.garde.prendre_bloquee(onglet) {
            Some(url) => self.charger(Some(onglet), &url, true),
            None => Ok(Reponse {
                fait: true,
                message,
                contenu: None,
            }),
        }
    }

    fn lire(&mut self, onglet: i32, numero: usize) -> Resultat {
        self.onglet(onglet)?;
        // Une page peut avoir voulu partir ailleurs depuis la dernière action.
        self.suite(onglet, String::new())?;
        let page = self.navigateur.page(onglet)?;
        self.noter("lire", Some(&page.url), "fait")?;
        self.garde
            .retenir_liens(page.elements.iter().filter_map(|e| match &e.genre {
                Genre::Lien(url) => Some(url),
                _ => None,
            }));
        let total = page.texte.chars().count().div_ceil(LECTURE).max(1);
        let debut = numero.max(1).min(total);
        let texte: String = page
            .texte
            .chars()
            .skip((debut - 1) * LECTURE)
            .take(LECTURE)
            .collect();
        let contenu = format!("{}\n{}\n\n{texte}", page.titre, page.url);
        self.onglet(onglet)?.1 = Some(page);
        Ok(Reponse {
            fait: true,
            message: format!("Onglet {onglet}, partie {debut} sur {total}."),
            contenu: Some(contenu),
        })
    }

    fn cliquer(&mut self, onglet: i32, id: i64) -> Resultat {
        let (page, element) = self.retrouver(onglet, id)?;
        match &element.genre {
            Genre::Reserve => return self.reserve(&page),
            Genre::Lien(url) => {
                // Même contrôle que pour une adresse, avant le clic.
                if let Some(raison) = refus(url) {
                    self.noter("cliquer", Some(&page.url), "interdit")?;
                    return Err(format!("Lien refusé : {raison}."));
                }
            }
            _ => {}
        }
        if let Some(question) = self.garde.question_clic(&page.url, &element) {
            self.demander(&question)?;
            self.inchange(onglet, &page, &element)?;
        }
        self.noter("cliquer", Some(&page.url), "fait")?;
        self.navigateur.cliquer(onglet, id)?;
        self.suite(
            onglet,
            format!("Clic fait sur l'élément {id}. Relisez la page."),
        )
    }

    fn remplir(&mut self, onglet: i32, id: i64, texte: &str) -> Resultat {
        let (page, element) = self.retrouver(onglet, id)?;
        match element.genre {
            Genre::Champ => {}
            Genre::Reserve => return self.reserve(&page),
            _ => return Err("Cet élément n'est pas un champ.".into()),
        }
        if texte.chars().count() > SAISIE_MAX {
            return Err(format!(
                "Texte trop long ({SAISIE_MAX} caractères au plus)."
            ));
        }
        // Ce qui est affiché à l'utilisateur est exactement ce qui sera écrit.
        let lignes: Vec<_> = texte.lines().map(|l| propre(l, usize::MAX)).collect();
        let texte = lignes.join("\n");
        if let Some(question) = self.garde.question_saisie(&page.url, &element, &texte) {
            self.demander(&question)?;
            self.garde.permettre_saisie(&page.url);
            self.inchange(onglet, &page, &element)?;
        }
        self.noter("remplir", Some(&page.url), "fait")?;
        self.navigateur.remplir(onglet, id, &texte)?;
        self.suite(onglet, format!("Champ {id} rempli."))
    }

    fn retour(&mut self, onglet: i32) -> Resultat {
        self.onglet(onglet)?.1 = None;
        self.noter("retour", None, "fait")?;
        self.navigateur.retour(onglet)?;
        self.suite(onglet, "Page précédente. Relisez la page.".into())
    }

    fn fermer(&mut self, onglet: i32) -> Resultat {
        self.onglet(onglet)?;
        self.noter("fermer", None, "fait")?;
        self.navigateur.fermer(onglet);
        self.onglets.retain(|(o, _)| *o != onglet);
        Ok(Reponse {
            fait: true,
            message: "Onglet fermé.".into(),
            contenu: None,
        })
    }

    fn reserve(&mut self, page: &Page) -> Resultat {
        self.noter("élément réservé", Some(&page.url), "interdit")?;
        Err("Mot de passe, code, carte bancaire ou fichier : c'est à l'utilisateur de s'en charger lui-même.".into())
    }

    fn onglet(&mut self, onglet: i32) -> Resultat<&mut (i32, Option<Page>)> {
        let trouve = self.onglets.iter_mut().find(|(o, _)| *o == onglet);
        trouve
            .ok_or_else(|| "Onglet inconnu : seuls ceux ouverts par vous sont accessibles.".into())
    }

    /// L'élément que l'assistant a lu, s'il est toujours le même dans la page.
    fn retrouver(&mut self, onglet: i32, id: i64) -> Resultat<(Page, Element)> {
        let lue = self
            .onglet(onglet)?
            .1
            .clone()
            .ok_or("Lisez d'abord la page.")?;
        let element = lue
            .element(id)
            .cloned()
            .ok_or("Élément inconnu : relisez la page.")?;
        self.inchange(onglet, &lue, &element)?;
        Ok((lue, element))
    }

    /// Une page peut changer un bouton après sa lecture, ou pendant que l'utilisateur répond.
    fn inchange(&mut self, onglet: i32, lue: &Page, element: &Element) -> Resultat<()> {
        let page = self.navigateur.page(onglet)?;
        if sans_ancre(&page.url) == sans_ancre(&lue.url)
            && page.element(element.id) == Some(element)
        {
            return self.verifier();
        }
        Err("La page a changé : relisez-la.".into())
    }

    fn demander(&mut self, question: &Question) -> Resultat<()> {
        self.verifier()?;
        let accord = self.navigateur.demander(question);
        let (action, site) = match question {
            Question::Session => ("session", None),
            Question::Site { site, .. } => ("accord : site", Some(site)),
            Question::Adresse { site, .. } => ("accord : adresse", Some(site)),
            Question::Saisie { site, .. } => ("accord : saisie", Some(site)),
            Question::Clic { site, .. } => ("accord : clic", Some(site)),
        };
        let site = site.and_then(|s| Url::parse(s).ok());
        self.noter(
            action,
            site.as_ref(),
            if accord { "accepté" } else { "refusé" },
        )?;
        // Arrêtée ou coupée pendant la question : la réponse ne vaut plus.
        self.verifier()?;
        if accord {
            self.refus = 0;
            return Ok(());
        }
        self.refus += 1;
        if self.refus >= REFUS_MAX {
            self.arret.arreter();
        }
        Err("Refusé par l'utilisateur. N'insistez pas, demandez-lui comment continuer.".into())
    }

    fn verifier(&self) -> Resultat<()> {
        if self.arret.est_arrete() || self.garde.est_finie() {
            return Err("Arrêté par l'utilisateur.".into());
        }
        Ok(())
    }

    fn noter(&mut self, action: &str, url: Option<&Url>, resultat: &str) -> Resultat<()> {
        self.verifier()?;
        // Sans trace, pas d'action.
        let note = self.journal.noter(action, url.map(site), resultat);
        note.map_err(|e| format!("Journal impossible à écrire, action annulée : {e}"))
    }
}

fn sans_ancre(url: &Url) -> Url {
    let mut url = url.clone();
    url.set_fragment(None);
    url
}

/// Journal local : heure, action, site et résultat. Ni adresse complète, ni texte saisi ou lu.
pub struct Journal(PathBuf);

impl Journal {
    pub fn new(fichier: PathBuf) -> Self {
        Self(fichier)
    }

    fn noter(&self, action: &str, site: Option<String>, resultat: &str) -> std::io::Result<()> {
        if std::fs::metadata(&self.0).is_ok_and(|m| m.len() > JOURNAL_MAX) {
            std::fs::rename(&self.0, self.0.with_extension("ancien"))?;
        }
        let heure = SystemTime::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs());
        let ligne = json!({ "heure": heure, "action": action, "site": site, "resultat": resultat });
        ouvrir_prive(OpenOptions::new().create(true).append(true), &self.0)?
            .write_all(format!("{ligne}\n").as_bytes())
    }
}

/// Lisible par l'utilisateur seul. Sous Windows, le dossier de données l'est déjà.
pub(crate) fn ouvrir_prive(
    options: &mut OpenOptions,
    fichier: &std::path::Path,
) -> std::io::Result<File> {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options.open(fichier)
}
