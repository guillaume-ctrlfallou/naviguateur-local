//! Le fichier KDBX 4, lisible par KeePassXC et les autres programmes KeePass.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};

use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::{DatabaseOpenError, EntryId, EntryRef, GroupId, History, Times, fields};
use keepass::error::DatabaseKeyError;
use keepass::{Database, DatabaseKey};
use url::Url;
use zeroize::Zeroizing;

use naviguateur_coffre::{Commande, Entree, Erreur, Etat, Reponse, Secret};

use crate::entete;

/// Un voleur du fichier essaie les mots de passe hors ligne : la longueur est la vraie protection.
const LONGUEUR_MAITRE: usize = 12;

pub struct Coffre {
    fichier: PathBuf,
    ouvert: Option<Ouvert>,
    /// Tenu jusqu'à la fin du processus : deux coffres écraseraient leurs changements.
    _verrou: File,
}

struct Ouvert {
    base: Database,
    cle: DatabaseKey,
    /// Le fichier chiffré tel qu'on l'a lu ou écrit, pour voir qu'un autre programme l'a changé.
    octets: Vec<u8>,
}

impl Coffre {
    pub fn nouveau(fichier: PathBuf) -> io::Result<Self> {
        // Un lien vers un dossier synchronisé doit rester un lien après un enregistrement.
        let fichier = match fs::canonicalize(&fichier) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => fichier,
            vrai => vrai?,
        };
        let verrou = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(a_cote(&fichier, ".verrou"))?;
        verrou.try_lock()?;
        Ok(Self {
            fichier,
            ouvert: None,
            _verrou: verrou,
        })
    }

    pub fn verrouiller(&mut self) {
        self.ouvert = None;
    }

    pub fn executer(&mut self, commande: Commande) -> Result<Reponse, Erreur> {
        match commande {
            Commande::Etat => Ok(Reponse::Etat(match &self.ouvert {
                Some(_) => Etat::Ouvert,
                None if self.fichier.exists() => Etat::Verrouille,
                None => Etat::Absent,
            })),
            Commande::Creer { maitre } => self.creer(&maitre),
            Commande::Ouvrir { maitre } => self.ouvrir(&maitre),
            Commande::Verrouiller => {
                self.verrouiller();
                Ok(Reponse::Fait)
            }
            Commande::Lister => Ok(Reponse::Entrees(
                entrees(self.base()?).map(|e| resume(&e)).collect(),
            )),
            Commande::Correspondances { origine } => {
                let voulue = origine_sure(&origine).ok_or(Erreur::Origine)?;
                Ok(Reponse::Entrees(
                    entrees(self.base()?)
                        .filter(|e| origine_de(e).as_ref() == Some(&voulue))
                        .map(|e| resume(&e))
                        .collect(),
                ))
            }
            Commande::Remplir { id, origine } => {
                let base = self.base()?;
                let entree = base.entry(trouver(base, &id)?).ok_or(Erreur::Introuvable)?;
                let voulue = origine_sure(&origine).ok_or(Erreur::Origine)?;
                if origine_de(&entree) != Some(voulue) {
                    return Err(Erreur::Origine);
                }
                let identifiant = entree.get_username().unwrap_or_default();
                let mot_de_passe = entree.get_password().unwrap_or_default();
                if [identifiant, mot_de_passe]
                    .iter()
                    .any(|v| v.contains("{REF:"))
                {
                    return Err(Erreur::Renvoi);
                }
                Ok(Reponse::Identifiants {
                    identifiant: identifiant.into(),
                    mot_de_passe: Zeroizing::new(mot_de_passe.into()),
                })
            }
            Commande::Ajouter {
                origine,
                identifiant,
                mot_de_passe,
            } => {
                let origine = origine_sure(&origine).ok_or(Erreur::Origine)?;
                verifier_texte(&identifiant)?;
                let mot_de_passe = match mot_de_passe {
                    Some(choisi) => choisi,
                    None => inventer()?,
                };
                self.changer(|base| {
                    let mut racine = base.root_mut();
                    let mut entree = racine.add_entry();
                    entree.set_unprotected(fields::TITLE, origine.trim_start_matches("https://"));
                    entree.set_unprotected(fields::URL, origine.as_str());
                    entree.set_unprotected(fields::USERNAME, identifiant);
                    entree.set_protected(fields::PASSWORD, mot_de_passe.as_str());
                    Ok(())
                })
            }
            Commande::Modifier {
                id,
                identifiant,
                mot_de_passe,
            } => self.changer(|base| {
                verifier_texte(identifiant.as_deref().unwrap_or_default())?;
                let id = trouver(base, &id)?;
                let mut entree = base.entry_mut(id).ok_or(Erreur::Introuvable)?;
                let mut historique = History::default();
                historique.add_entry((*entree).clone());
                // `add_entry` insère au début, et KeePassXC attend la plus ancienne en premier :
                // dans l'autre sens, il effacerait les versions récentes.
                for version in entree.history.iter().flat_map(|h| h.get_entries()).rev() {
                    historique.add_entry(version.clone());
                }
                entree.history = Some(historique);
                if let Some(identifiant) = identifiant {
                    entree.set_unprotected(fields::USERNAME, identifiant);
                }
                if let Some(mot_de_passe) = mot_de_passe {
                    entree.set_protected(fields::PASSWORD, mot_de_passe.as_str());
                }
                entree.times.last_modification = Some(Times::now());
                Ok(())
            }),
            Commande::Supprimer { id } => self.changer(|base| {
                let id = trouver(base, &id)?;
                let corbeille = corbeille(base);
                let mut entree = base.entry_mut(id).ok_or(Erreur::Introuvable)?;
                match corbeille {
                    Some(groupe) => entree
                        .track_changes()
                        .move_to(groupe)
                        .map_err(|_| Erreur::NonEnregistre)?,
                    None => entree.track_changes().remove(),
                }
                Ok(())
            }),
        }
    }

    fn base(&self) -> Result<&Database, Erreur> {
        Ok(&self.ouvert.as_ref().ok_or(Erreur::Verrouille)?.base)
    }

    fn creer(&mut self, maitre: &str) -> Result<Reponse, Erreur> {
        if self.fichier.exists() {
            return Err(Erreur::DejaCree);
        }
        if maitre.chars().count() < LONGUEUR_MAITRE {
            return Err(Erreur::MaitreTropCourt);
        }
        let mut reglages = DatabaseConfig::default();
        // Le défaut de la bibliothèque (1 Mio) est trop faible contre une carte graphique.
        reglages.kdf_config = KdfConfig::Argon2id {
            iterations: 4,
            memory: 256 * 1024 * 1024,
            parallelism: 4,
            version: argon2::Version::Version13,
        };
        let base = Database::with_config(reglages);
        let cle = DatabaseKey::new().with_password(maitre);
        let octets = enregistrer(&self.fichier, &base, &cle, None)?;
        self.ouvert = Some(Ouvert { base, cle, octets });
        Ok(Reponse::Fait)
    }

    fn ouvrir(&mut self, maitre: &str) -> Result<Reponse, Erreur> {
        self.verrouiller();
        let octets = fs::read(&self.fichier).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => Erreur::Absent,
            _ => Erreur::Abime,
        })?;
        let cle = DatabaseKey::new().with_password(maitre);
        let mut base = dechiffrer(&octets, &cle)?;
        // D'autres programmes enregistrent en 4.0, la bibliothèque n'écrit que la 4.1.
        base.upgrade().map_err(|_| Erreur::Abime)?;
        self.ouvert = Some(Ouvert { base, cle, octets });
        Ok(Reponse::Fait)
    }

    /// Le changement se fait sur une copie : en cas d'échec, ni la mémoire ni le fichier ne bougent.
    fn changer(
        &mut self,
        changement: impl FnOnce(&mut Database) -> Result<(), Erreur>,
    ) -> Result<Reponse, Erreur> {
        let ouvert = self.ouvert.as_mut().ok_or(Erreur::Verrouille)?;
        let mut base = ouvert.base.clone();
        changement(&mut base)?;
        ouvert.octets = enregistrer(&self.fichier, &base, &ouvert.cle, Some(&ouvert.octets))?;
        ouvert.base = base;
        Ok(Reponse::Fait)
    }
}

/// Relit ce qui va être écrit avant de remplacer l'ancien fichier : un coffre illisible, ou une
/// valeur que le format déforme, ne prend jamais sa place. `connu` : ce que le fichier doit encore
/// contenir, `None` s'il ne doit pas exister.
fn enregistrer(
    fichier: &Path,
    base: &Database,
    cle: &DatabaseKey,
    connu: Option<&[u8]>,
) -> Result<Vec<u8>, Erreur> {
    let mut octets = Vec::new();
    base.save(&mut octets, cle.clone())
        .map_err(|_| Erreur::NonEnregistre)?;
    if !dechiffrer(&octets, cle).is_ok_and(|relue| identiques(&relue, base)) {
        return Err(Erreur::NonEnregistre);
    }
    // Le plus tard possible : dériver les clés prend près d'une seconde.
    let actuel = match fs::read(fichier) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        lu => Some(lu.map_err(|_| Erreur::NonEnregistre)?),
    };
    if actuel.as_deref() != connu {
        return Err(Erreur::ModifieAilleurs);
    }
    remplacer(fichier, &octets).map_err(|_| Erreur::NonEnregistre)?;
    Ok(octets)
}

/// Comparaison sans les index internes de la bibliothèque (numéros de pièces jointes, usages des
/// icônes), qu'elle recalcule à la lecture.
fn identiques(a: &Database, b: &Database) -> bool {
    a.config == b.config
        && a.meta == b.meta
        && a.deleted_objects == b.deleted_objects
        && a.num_groups() == b.num_groups()
        && a.iter_all_groups()
            .all(|g| b.group(g.id()).is_some_and(|h| *g == *h))
        && a.num_custom_icons() == b.num_custom_icons()
        && a.iter_all_custom_icons().all(|i| {
            b.custom_icon(i.id()).is_some_and(|j| {
                (&i.name, &i.last_modification_time, &i.data)
                    == (&j.name, &j.last_modification_time, &j.data)
            })
        })
        && a.num_entries() == b.num_entries()
        && a.iter_all_entries()
            .all(|e| b.entry(e.id()).is_some_and(|f| memes_versions(&e, &f)))
}

fn memes_versions(a: &EntryRef<'_>, b: &EntryRef<'_>) -> bool {
    let nombre = |e: &EntryRef<'_>| e.history.as_ref().map_or(0, |h| h.get_entries().len());
    nombre(a) == nombre(b)
        && meme_version(a, b)
        && (0..nombre(a)).all(|i| match (a.historical(i), b.historical(i)) {
            (Some(a), Some(b)) => meme_version(&a, &b),
            _ => false,
        })
}

fn meme_version(a: &EntryRef<'_>, b: &EntryRef<'_>) -> bool {
    let jointes = |e: &EntryRef<'_>| {
        e.attachments_named()
            .map(|(nom, piece)| (nom.to_owned(), piece.data.clone()))
            .collect::<Vec<_>>()
    };
    let (jointes_a, jointes_b) = (jointes(a), jointes(b));
    a.fields == b.fields
        && a.autotype == b.autotype
        && a.tags == b.tags
        && a.times == b.times
        && a.custom_data == b.custom_data
        && a.icon() == b.icon()
        && a.foreground_color == b.foreground_color
        && a.background_color == b.background_color
        && a.override_url == b.override_url
        && a.quality_check == b.quality_check
        && jointes_a.len() == jointes_b.len()
        && jointes_a.iter().all(|piece| jointes_b.contains(piece))
}

fn remplacer(fichier: &Path, octets: &[u8]) -> io::Result<()> {
    let temporaire = a_cote(fichier, ".nouveau");
    match fs::remove_file(&temporaire) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut sortie = options.open(&temporaire)?;
    sortie.write_all(octets)?;
    sortie.sync_all()?;
    drop(sortie);
    fs::rename(&temporaire, fichier)?;
    // Sans effet sur la réussite : le remplacement est déjà fait.
    #[cfg(unix)]
    if let Some(dossier) = fichier.parent() {
        let _ = File::open(dossier).and_then(|d| d.sync_all());
    }
    Ok(())
}

/// La bibliothèque panique sur certains en-têtes abîmés.
fn dechiffrer(octets: &[u8], cle: &DatabaseKey) -> Result<Database, Erreur> {
    entete::verifier(octets)?;
    match catch_unwind(|| Database::parse(octets, cle.clone())) {
        Ok(Ok(base)) => Ok(base),
        Ok(Err(DatabaseOpenError::Key(DatabaseKeyError::IncorrectKey))) => {
            Err(Erreur::MauvaisMotDePasse)
        }
        _ => Err(Erreur::Abime),
    }
}

/// Toutes les entrées, sauf celles que KeePassXC a mises à la corbeille.
fn entrees(base: &Database) -> impl Iterator<Item = EntryRef<'_>> {
    let corbeille = base.recycle_bin().map(|g| g.id());
    base.iter_all_entries().filter(move |entree| {
        let mut groupe = Some(entree.parent().id());
        while let Some(id) = groupe {
            if Some(id) == corbeille {
                return false;
            }
            groupe = base.group(id).and_then(|g| Some(g.parent()?.id()));
        }
        true
    })
}

/// Groupe où vont les entrées supprimées, créé au besoin comme le fait KeePassXC. `None` si
/// l'utilisateur a coupé la corbeille : la suppression est alors définitive.
fn corbeille(base: &mut Database) -> Option<GroupId> {
    if base.meta.recyclebin_enabled == Some(false) {
        return None;
    }
    if let Some(groupe) = base.recycle_bin() {
        return Some(groupe.id());
    }
    let mut racine = base.root_mut();
    let mut groupe = racine.add_group();
    groupe.name = "Corbeille".into();
    let id = groupe.id();
    base.meta.recyclebin_enabled = Some(true);
    base.meta.recyclebin_uuid = Some(id.uuid());
    base.meta.recyclebin_changed = Some(Times::now());
    Some(id)
}

/// 20 caractères parmi 64, soit 120 bits. Recommence tant qu'il manque une des sortes de
/// caractères que les sites exigent.
fn inventer() -> Result<Secret, Erreur> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-!";
    loop {
        let mut hasard = Zeroizing::new([0; 20]);
        getrandom::fill(&mut *hasard).map_err(|_| Erreur::NonEnregistre)?;
        let texte: Secret = Zeroizing::new(
            hasard
                .iter()
                .map(|o| char::from(ALPHABET[usize::from(o % 64)]))
                .collect(),
        );
        let sortes = [
            char::is_uppercase,
            char::is_lowercase,
            char::is_numeric,
            |c: char| c.is_ascii_punctuation(),
        ];
        if sortes.iter().all(|sorte| texte.contains(*sorte)) {
            return Ok(texte);
        }
    }
}

fn trouver(base: &Database, id: &str) -> Result<EntryId, Erreur> {
    entrees(base)
        .map(|e| e.id())
        .find(|e| e.uuid().to_string() == id)
        .ok_or(Erreur::Introuvable)
}

fn resume(entree: &EntryRef<'_>) -> Entree {
    Entree {
        id: entree.id().uuid().to_string(),
        titre: entree.get_title().unwrap_or_default().into(),
        adresse: entree.get_url().unwrap_or_default().into(),
        identifiant: entree.get_username().unwrap_or_default().into(),
    }
}

fn origine_de(entree: &EntryRef<'_>) -> Option<String> {
    origine_sure(entree.get_url()?)
}

/// Schéma, hôte et port exacts, en HTTPS seulement. Un sous-domaine est un autre site : le confondre
/// avec son parent donnerait le mot de passe à une page hébergée chez le même fournisseur.
fn origine_sure(adresse: &str) -> Option<String> {
    let url = Url::parse(adresse).ok()?;
    (url.scheme() == "https").then(|| url.origin().ascii_serialization())
}

/// Un caractère interdit en XML rendrait tout le coffre illisible pour KeePassXC. Le mot de passe
/// n'est pas concerné : il est chiffré à part, puis écrit en base64.
fn verifier_texte(texte: &str) -> Result<(), Erreur> {
    let interdit = |c: char| c.is_control() || matches!(c, '\u{FFFE}' | '\u{FFFF}');
    if texte.contains(interdit) {
        return Err(Erreur::Illisible);
    }
    Ok(())
}

fn a_cote(fichier: &Path, suffixe: &str) -> PathBuf {
    let mut nom = OsString::from(fichier);
    nom.push(suffixe);
    nom.into()
}

#[cfg(test)]
mod tests {
    use super::origine_sure;

    #[test]
    fn origines() {
        for (adresse, attendue) in [
            ("https://Site.fr/connexion?a=1", Some("https://site.fr")),
            ("https://site.fr:443", Some("https://site.fr")),
            ("https://site.fr:8443/", Some("https://site.fr:8443")),
            ("https://site.fr@pirate.fr/", Some("https://pirate.fr")),
            ("https://sitе.fr/", Some("https://xn--sit-tdd.fr")),
            ("http://site.fr/", None),
            ("blob:https://site.fr/x", None),
            ("site.fr", None),
            ("", None),
        ] {
            assert_eq!(origine_sure(adresse).as_deref(), attendue, "{adresse}");
        }
    }
}
