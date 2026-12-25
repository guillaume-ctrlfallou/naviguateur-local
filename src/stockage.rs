//! Base `navigation.sqlite` de l'espace Comptes : historique, favoris, téléchargements, groupes.
//!
//! Les autres espaces n'écrivent jamais dedans. C'est à l'appelant d'y veiller : rien ici ne
//! connaît l'espace d'où vient une page.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, Row, ffi, params};
use url::Url;

use crate::adresse;

/// Un script par version du schéma. On ajoute à la fin, on ne modifie jamais un script publié.
const MIGRATIONS: [&str; 3] = [
    "
    CREATE TABLE visites (
        id INTEGER PRIMARY KEY, url TEXT NOT NULL, titre TEXT NOT NULL, date INTEGER NOT NULL);
    CREATE INDEX visites_url ON visites (url);
    CREATE TABLE favoris (
        id INTEGER PRIMARY KEY, url TEXT NOT NULL UNIQUE, titre TEXT NOT NULL);
    CREATE TABLE telechargements (
        id INTEGER PRIMARY KEY, chemin TEXT NOT NULL, url TEXT NOT NULL, date INTEGER NOT NULL,
        interrompu INTEGER NOT NULL);
",
    "
    ALTER TABLE favoris ADD COLUMN rang INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE favoris ADD COLUMN tor INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE favoris ADD COLUMN icone BLOB;
    UPDATE favoris SET rang = id;
    CREATE TABLE groupes (
        id INTEGER PRIMARY KEY, nom TEXT NOT NULL, couleur INTEGER NOT NULL);
    CREATE TABLE onglets_groupes (
        id INTEGER PRIMARY KEY, groupe INTEGER NOT NULL, url TEXT NOT NULL, titre TEXT NOT NULL,
        direct INTEGER NOT NULL);
",
    "
    ALTER TABLE groupes ADD COLUMN ferme INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE onglets_groupes ADD COLUMN tor INTEGER NOT NULL DEFAULT 0;
",
];
/// Une icône de site n'en approche jamais.
const ICONE_MAX: usize = 64 << 10;

/// Colonne `date` (secondes Unix) en heure locale : SQLite évite une crate de dates.
const DATE: &str = "strftime('%d/%m/%Y %H:%M', date, 'unixepoch', 'localtime')";

pub struct Stockage(Connection, String);

pub struct Visite {
    pub id: i64,
    pub url: String,
    pub titre: String,
    pub date: String,
}

/// Un site du tableau de bord.
pub struct Favori {
    pub id: i64,
    pub url: String,
    pub titre: String,
    pub tor: bool,
    pub icone: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GroupeGarde {
    pub nom: String,
    pub couleur: usize,
    pub onglets: Vec<OngletGarde>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OngletGarde {
    pub url: String,
    pub titre: String,
    pub direct: bool,
    pub tor: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Etat {
    Termine,
    Interrompu,
}

pub struct Telechargement {
    pub id: i64,
    pub chemin: String,
    pub url: String,
    pub date: String,
    pub etat: Etat,
}

/// Seules les adresses web sont gardées, et jamais avec un mot de passe dedans.
fn adresse_web(url: &str) -> Option<String> {
    adresse::externe(url).map(|url| adresse::sans_identifiants(&url))
}

impl Stockage {
    pub fn ouvrir(dossier: &Path) -> rusqlite::Result<Self> {
        let base = Connection::open(dossier.join("navigation.sqlite"))?;
        base.busy_timeout(Duration::from_secs(2))?;
        // Avant tout réglage : passer en WAL modifierait déjà le fichier.
        let version: u32 = base.query_row("PRAGMA user_version", [], |l| l.get(0))?;
        if version as usize > MIGRATIONS.len() {
            return Err(rusqlite::Error::SqliteFailure(
                ffi::Error::new(ffi::SQLITE_SCHEMA),
                Some("base créée par une version plus récente du navigateur".into()),
            ));
        }
        // secure_delete : un historique effacé ne doit pas rester lisible dans le fichier.
        base.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA secure_delete=ON;",
        )?;
        for (indice, script) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let transaction = base.unchecked_transaction()?;
            transaction.execute_batch(script)?;
            transaction.pragma_update(None, "user_version", indice as u32 + 1)?;
            transaction.commit()?;
        }
        let jeton = base.query_row("SELECT hex(randomblob(16))", [], |l| l.get(0))?;
        Ok(Self(base, jeton))
    }

    /// Tiré au sort à chaque ouverture. Les formulaires des pages internes doivent le rendre.
    pub fn jeton(&self) -> &str {
        &self.1
    }

    /// Suppression, puis journal WAL vidé pour que l'effacé n'y subsiste pas.
    fn effacer(&self, sql: &str, valeurs: impl rusqlite::Params) -> rusqlite::Result<()> {
        self.0.execute(sql, valeurs)?;
        self.vider_journal()
    }

    fn vider_journal(&self) -> rusqlite::Result<()> {
        self.0
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
    }

    fn lignes<T>(
        &self,
        sql: &str,
        valeurs: impl rusqlite::Params,
        lire: impl FnMut(&Row) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<Vec<T>> {
        self.0.prepare(sql)?.query_map(valeurs, lire)?.collect()
    }

    // --- Historique ---

    pub fn visiter(&self, url: &str, titre: &str) -> rusqlite::Result<()> {
        let Some(url) = adresse_web(url) else {
            return Ok(());
        };
        // Un rechargement ne crée pas de doublon.
        let repetee = self.0.execute(
            "UPDATE visites SET date = unixepoch()
             WHERE id = (SELECT max(id) FROM visites) AND url = ?1",
            [&url],
        )?;
        if repetee == 0 {
            self.0.execute(
                "INSERT INTO visites (url, titre, date) VALUES (?1, ?2, unixepoch())",
                [url.as_str(), titre],
            )?;
        }
        Ok(())
    }

    pub fn titrer(&self, url: &str, titre: &str) -> rusqlite::Result<()> {
        if let Some(url) = adresse_web(url) {
            self.0.execute(
                "UPDATE visites SET titre = ?2
                 WHERE id = (SELECT max(id) FROM visites WHERE url = ?1)",
                [url.as_str(), titre],
            )?;
        }
        Ok(())
    }

    /// Les plus récentes d'abord ; `avant` est l'id de la dernière visite de la page précédente.
    pub fn historique(
        &self,
        recherche: &str,
        avant: Option<i64>,
        limite: u32,
    ) -> rusqlite::Result<Vec<Visite>> {
        // shortcut: LIKE n'ignore la casse que pour l'ASCII (« é » ne trouve pas « É ») ;
        // passer à FTS5 si la recherche déçoit.
        let motif = recherche
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        self.lignes(
            &format!(
                "SELECT id, url, titre, {DATE} FROM visites
                 WHERE (url LIKE ?1 ESCAPE '\\' OR titre LIKE ?1 ESCAPE '\\')
                   AND (?2 IS NULL OR id < ?2)
                 ORDER BY id DESC LIMIT ?3"
            ),
            params![format!("%{motif}%"), avant, limite],
            |l| {
                Ok(Visite {
                    id: l.get(0)?,
                    url: l.get(1)?,
                    titre: l.get(2)?,
                    date: l.get(3)?,
                })
            },
        )
    }

    pub fn oublier_visite(&self, id: i64) -> rusqlite::Result<()> {
        self.effacer("DELETE FROM visites WHERE id = ?1", [id])
    }

    /// Les visites des `secondes` dernières secondes, ou tout.
    pub fn oublier_historique(&self, secondes: Option<i64>) -> rusqlite::Result<()> {
        self.effacer(
            "DELETE FROM visites WHERE ?1 IS NULL OR date >= unixepoch() - ?1",
            [secondes],
        )
    }

    // --- Favoris ---

    pub fn est_favori(&self, url: &str) -> rusqlite::Result<bool> {
        self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM favoris WHERE url = ?1)",
            [adresse_web(url)],
            |l| l.get(0),
        )
    }

    /// Ajoute ou retire, et renvoie le nouvel état.
    pub fn basculer_favori(&self, url: &str, titre: &str) -> rusqlite::Result<bool> {
        let Some(url) = adresse_web(url) else {
            return Ok(false);
        };
        if self.est_favori(&url)? {
            self.effacer("DELETE FROM favoris WHERE url = ?1", [&url])?;
            return Ok(false);
        }
        self.ajouter_favori(&url, titre, false)?;
        Ok(true)
    }

    /// À la fin. Une adresse déjà présente garde sa place et son icône.
    pub fn ajouter_favori(&self, url: &str, titre: &str, tor: bool) -> rusqlite::Result<()> {
        if let Some(url) = adresse_web(url) {
            self.0.execute(
                "INSERT INTO favoris (url, titre, tor, rang)
                 VALUES (?1, ?2, ?3, (SELECT coalesce(max(rang), 0) + 1 FROM favoris))
                 ON CONFLICT (url) DO UPDATE SET titre = excluded.titre, tor = excluded.tor",
                params![url, titre, tor],
            )?;
        }
        Ok(())
    }

    /// Sans effet si un autre favori a déjà cette adresse.
    pub fn modifier_favori(
        &self,
        id: i64,
        url: &str,
        titre: &str,
        tor: bool,
    ) -> rusqlite::Result<()> {
        let Some(url) = adresse_web(url) else {
            return Ok(());
        };
        // L'ancienne adresse ne doit pas rester lisible non plus.
        self.effacer(
            "UPDATE OR IGNORE favoris
             SET url = ?2, titre = ?3, tor = ?4, icone = CASE WHEN url = ?2 THEN icone END
             WHERE id = ?1",
            params![id, url, titre, tor],
        )
    }

    /// Échange sa place avec le favori d'avant ou d'après, s'il y en a un.
    pub fn deplacer_favori(&self, id: i64, avant: bool) -> rusqlite::Result<()> {
        let ordre: Vec<(i64, i64)> =
            self.lignes("SELECT id, rang FROM favoris ORDER BY rang", [], |l| {
                Ok((l.get(0)?, l.get(1)?))
            })?;
        let echange = ordre.windows(2).find(|p| p[usize::from(avant)].0 == id);
        if let Some(&[(a, rang_a), (b, rang_b)]) = echange {
            self.0.execute(
                "UPDATE favoris SET rang = CASE id WHEN ?1 THEN ?4 ELSE ?2 END WHERE id IN (?1, ?3)",
                params![a, rang_a, b, rang_b],
            )?;
        }
        Ok(())
    }

    pub fn favoris(&self) -> rusqlite::Result<Vec<Favori>> {
        self.lignes(
            "SELECT id, url, titre, tor, icone FROM favoris ORDER BY rang",
            [],
            |l| {
                Ok(Favori {
                    id: l.get(0)?,
                    url: l.get(1)?,
                    titre: l.get(2)?,
                    tor: l.get(3)?,
                    icone: l.get(4)?,
                })
            },
        )
    }

    /// Ce favori s'ouvre sous Tor. Faux pour une adresse inconnue.
    pub fn sous_tor(&self, url: &str) -> rusqlite::Result<bool> {
        self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM favoris WHERE url = ?1 AND tor)",
            [adresse_web(url)],
            |l| l.get(0),
        )
    }

    fn favoris_sans_icone(&self, url: &str) -> rusqlite::Result<Vec<i64>> {
        let hote = |url: &str| Url::parse(url).ok()?.host_str().map(String::from);
        let Some(voulu) = hote(url) else {
            return Ok(Vec::new());
        };
        let mut favoris: Vec<(i64, String)> =
            self.lignes("SELECT id, url FROM favoris WHERE icone IS NULL", [], |l| {
                Ok((l.get(0)?, l.get(1)?))
            })?;
        favoris.retain(|f| hote(&f.1).as_ref() == Some(&voulu));
        Ok(favoris.into_iter().map(|f| f.0).collect())
    }

    /// Vrai si un favori du même hôte attend son icône.
    pub fn sans_icone(&self, url: &str) -> rusqlite::Result<bool> {
        Ok(!self.favoris_sans_icone(url)?.is_empty())
    }

    pub fn garder_icone(&self, url: &str, png: &[u8]) -> rusqlite::Result<()> {
        if png.len() > ICONE_MAX || !png.starts_with(b"\x89PNG") {
            return Ok(());
        }
        for id in self.favoris_sans_icone(url)? {
            self.0.execute(
                "UPDATE favoris SET icone = ?2 WHERE id = ?1",
                params![id, png],
            )?;
        }
        Ok(())
    }

    pub fn retirer_favori(&self, id: i64) -> rusqlite::Result<()> {
        self.effacer("DELETE FROM favoris WHERE id = ?1", [id])
    }

    // --- Groupes d'onglets ---

    /// Remplace les groupes ouverts ; les fermés restent. Un onglet qui n'est pas une page web est
    /// laissé de côté.
    pub fn garder_groupes(&self, groupes: &[GroupeGarde]) -> rusqlite::Result<()> {
        let transaction = self.0.unchecked_transaction()?;
        transaction.execute_batch(
            "DELETE FROM groupes WHERE NOT ferme;
             DELETE FROM onglets_groupes WHERE groupe NOT IN (SELECT id FROM groupes);",
        )?;
        for groupe in groupes {
            self.inserer_groupe(groupe, false)?;
        }
        transaction.commit()?;
        self.vider_journal()
    }

    /// Met un groupe de côté, pour le hub. Un onglet qui n'est pas une page web est laissé de côté.
    pub fn fermer_groupe(&self, groupe: &GroupeGarde) -> rusqlite::Result<()> {
        let transaction = self.0.unchecked_transaction()?;
        self.inserer_groupe(groupe, true)?;
        transaction.commit()
    }

    /// À appeler dans une transaction.
    fn inserer_groupe(&self, groupe: &GroupeGarde, ferme: bool) -> rusqlite::Result<()> {
        self.0.execute(
            // Jamais un numéro déjà servi : une ancienne page du hub viserait un autre groupe.
            "INSERT INTO groupes (id, nom, couleur, ferme) VALUES (
                (SELECT max(ifnull(max(id), 0) + 1, unixepoch('subsec') * 1000) FROM groupes),
                ?1, ?2, ?3)",
            params![groupe.nom, groupe.couleur as i64, ferme],
        )?;
        let id = self.0.last_insert_rowid();
        for onglet in &groupe.onglets {
            if let Some(url) = adresse_web(&onglet.url) {
                self.0.execute(
                    "INSERT INTO onglets_groupes (groupe, url, titre, direct, tor)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id, url, onglet.titre, onglet.direct, onglet.tor],
                )?;
            }
        }
        Ok(())
    }

    /// Les groupes ouverts.
    pub fn groupes(&self) -> rusqlite::Result<Vec<GroupeGarde>> {
        let groupes = self.lire_groupes(false, None)?;
        Ok(groupes.into_iter().map(|g| g.1).collect())
    }

    /// Le plus récent d'abord.
    pub fn groupes_fermes(&self) -> rusqlite::Result<Vec<(i64, GroupeGarde)>> {
        let mut groupes = self.lire_groupes(true, None)?;
        groupes.reverse();
        Ok(groupes)
    }

    fn lire_groupes(
        &self,
        ferme: bool,
        id: Option<i64>,
    ) -> rusqlite::Result<Vec<(i64, GroupeGarde)>> {
        let mut groupes = self.lignes(
            "SELECT id, nom, couleur FROM groupes
             WHERE ferme = ?1 AND (?2 IS NULL OR id = ?2) ORDER BY id",
            params![ferme, id],
            |l| {
                let groupe = GroupeGarde {
                    nom: l.get(1)?,
                    couleur: usize::try_from(l.get::<_, i64>(2)?).unwrap_or_default(),
                    onglets: Vec::new(),
                };
                Ok((l.get(0)?, groupe))
            },
        )?;
        for (id, groupe) in &mut groupes {
            groupe.onglets = self.lignes(
                "SELECT url, titre, direct, tor FROM onglets_groupes WHERE groupe = ?1 ORDER BY id",
                [*id],
                |l| {
                    Ok(OngletGarde {
                        url: l.get(0)?,
                        titre: l.get(1)?,
                        direct: l.get(2)?,
                        tor: l.get(3)?,
                    })
                },
            )?;
        }
        Ok(groupes)
    }

    /// Repasse un groupe fermé parmi les ouverts et le rend.
    pub fn reprendre_groupe(&self, id: i64) -> rusqlite::Result<Option<GroupeGarde>> {
        let groupe = self.lire_groupes(true, Some(id))?.pop();
        if groupe.is_some() {
            self.0
                .execute("UPDATE groupes SET ferme = 0 WHERE id = ?1", [id])?;
        }
        Ok(groupe.map(|g| g.1))
    }

    /// Sans effet sur un groupe ouvert.
    pub fn oublier_groupe(&self, id: i64) -> rusqlite::Result<()> {
        let transaction = self.0.unchecked_transaction()?;
        if transaction.execute("DELETE FROM groupes WHERE id = ?1 AND ferme", [id])? == 1 {
            transaction.execute("DELETE FROM onglets_groupes WHERE groupe = ?1", [id])?;
        }
        transaction.commit()?;
        self.vider_journal()
    }

    // --- Téléchargements ---

    pub fn noter_telechargement(
        &self,
        chemin: &str,
        url: &str,
        etat: Etat,
    ) -> rusqlite::Result<()> {
        // Une URL data: contient le fichier lui-même : inutile et parfois énorme.
        let url = if url.starts_with("data:") {
            "data:".into()
        } else {
            adresse::sans_identifiants(url)
        };
        self.0.execute(
            "INSERT INTO telechargements (chemin, url, date, interrompu)
             VALUES (?1, ?2, unixepoch(), ?3)",
            params![chemin, url, etat == Etat::Interrompu],
        )?;
        Ok(())
    }

    pub fn telechargements(&self) -> rusqlite::Result<Vec<Telechargement>> {
        self.lignes(
            &format!(
                "SELECT id, chemin, url, {DATE}, interrompu FROM telechargements
                 ORDER BY id DESC LIMIT 500"
            ),
            [],
            |l| {
                Ok(Telechargement {
                    id: l.get(0)?,
                    chemin: l.get(1)?,
                    url: l.get(2)?,
                    date: l.get(3)?,
                    etat: if l.get(4)? {
                        Etat::Interrompu
                    } else {
                        Etat::Termine
                    },
                })
            },
        )
    }

    /// Retire la ligne de la liste. Le fichier n'est jamais touché.
    pub fn oublier_telechargement(&self, id: i64) -> rusqlite::Result<()> {
        self.effacer("DELETE FROM telechargements WHERE id = ?1", [id])
    }

    pub fn oublier_telechargements(&self) -> rusqlite::Result<()> {
        self.effacer("DELETE FROM telechargements", [])
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Dossier vide, propre à un test.
    pub(crate) fn dossier(nom: &str) -> std::path::PathBuf {
        let dossier =
            std::env::temp_dir().join(format!("naviguateur-{}-{nom}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dossier);
        std::fs::create_dir_all(&dossier).unwrap();
        dossier
    }

    /// Vrai si la base ou son journal contient ce texte.
    fn present(dossier: &Path, texte: &str) -> bool {
        std::fs::read_dir(dossier).unwrap().any(|fichier| {
            let contenu = std::fs::read(fichier.unwrap().path()).unwrap();
            contenu.windows(texte.len()).any(|f| f == texte.as_bytes())
        })
    }

    #[test]
    fn migration_depuis_la_version_1() {
        let d = dossier("version1");
        let base = Connection::open(d.join("navigation.sqlite")).unwrap();
        base.execute_batch(MIGRATIONS[0]).unwrap();
        base.execute_batch(
            "INSERT INTO favoris (url, titre) VALUES ('https://a.fr/', 'A'), ('https://b.fr/', 'B');
             PRAGMA user_version = 1;",
        )
        .unwrap();
        drop(base);
        let s = Stockage::ouvrir(&d).unwrap();
        s.basculer_favori("https://c.fr/", "C").unwrap();
        assert_eq!(titres(&s), ["A", "B", "C"]);
        assert!(!s.sous_tor("https://a.fr/").unwrap());
        assert!(s.groupes().unwrap().is_empty());
    }

    fn titres(s: &Stockage) -> Vec<String> {
        s.favoris().unwrap().into_iter().map(|f| f.titre).collect()
    }

    #[test]
    fn tableau_de_bord() {
        let d = dossier("tableau");
        let s = Stockage::ouvrir(&d).unwrap();
        s.ajouter_favori("https://moi:secret@a.fr", "A", true)
            .unwrap();
        s.ajouter_favori("https://b.fr/", "B", false).unwrap();
        s.ajouter_favori("https://c.fr/", "C", false).unwrap();
        s.ajouter_favori("file:///etc/passwd", "non", false)
            .unwrap();
        assert!(s.sous_tor("https://a.fr/").unwrap());
        assert!(!s.sous_tor("https://b.fr/").unwrap() && !s.sous_tor("https://z.fr/").unwrap());

        let id = |titre: &str| {
            let favoris = s.favoris().unwrap();
            favoris.iter().find(|f| f.titre == titre).unwrap().id
        };
        let (a, b, c) = (id("A"), id("B"), id("C"));
        s.deplacer_favori(c, true).unwrap();
        s.deplacer_favori(a, false).unwrap();
        assert_eq!(titres(&s), ["C", "A", "B"]);
        for (id, avant) in [(c, true), (b, false), (99, true)] {
            s.deplacer_favori(id, avant).unwrap();
        }
        assert_eq!(titres(&s), ["C", "A", "B"]);

        // Adresse déjà prise : l'ajout met à jour, la modification est ignorée.
        s.ajouter_favori("https://a.fr/", "A2", false).unwrap();
        s.modifier_favori(b, "https://a.fr/", "B2", true).unwrap();
        assert_eq!(titres(&s), ["C", "A2", "B"]);

        let png = b"\x89PNG...";
        s.garder_icone("https://a.fr/x", b"<svg>").unwrap();
        s.garder_icone("https://a.fr/x", &[&png[..], &[0; ICONE_MAX]].concat())
            .unwrap();
        assert!(s.sans_icone("https://a.fr/page").unwrap());
        s.garder_icone("https://a.fr/x", png).unwrap();
        assert!(!s.sans_icone("https://a.fr/").unwrap());
        assert!(s.sans_icone("https://b.fr/").unwrap() && !s.sans_icone("https://z.fr/").unwrap());
        s.modifier_favori(a, "https://a.fr/", "A3", true).unwrap();
        assert_eq!(s.favoris().unwrap()[1].icone.as_deref(), Some(&png[..]));
        s.modifier_favori(a, "https://d.fr/", "A3", true).unwrap();
        assert!(s.favoris().unwrap()[1].icone.is_none());
        assert!(!present(&d, "a.fr"));

        s.retirer_favori(a).unwrap();
        s.basculer_favori("https://b.fr/", "").unwrap();
        assert_eq!(titres(&s), ["C"]);
        assert!(!present(&d, "d.fr") && !present(&d, "b.fr"));
    }

    #[test]
    fn groupes_gardes() {
        let d = dossier("groupes");
        let s = Stockage::ouvrir(&d).unwrap();
        let onglet = |url: &str, direct| OngletGarde {
            url: url.into(),
            titre: "T".into(),
            direct,
            tor: !direct,
        };
        let groupe = |nom: &str, onglets| GroupeGarde {
            nom: nom.into(),
            couleur: 3,
            onglets,
        };
        let mut groupes = vec![
            groupe(
                "Zèbre",
                vec![
                    onglet("https://b.fr/", true),
                    onglet("https://a.fr/", false),
                ],
            ),
            groupe("Achats", vec![onglet("https://c.fr/", false)]),
        ];
        s.garder_groupes(&groupes).unwrap();
        assert_eq!(s.groupes().unwrap(), groupes);
        groupes.remove(0);
        groupes[0].onglets.push(onglet("naviguateur://hub/", true));
        s.garder_groupes(&groupes).unwrap();
        groupes[0].onglets.pop();
        assert_eq!(s.groupes().unwrap(), groupes);
        assert!(!present(&d, "a.fr"));
    }

    #[test]
    fn migration_depuis_la_version_2() {
        let d = dossier("version2");
        let base = Connection::open(d.join("navigation.sqlite")).unwrap();
        base.execute_batch(&MIGRATIONS[..2].concat()).unwrap();
        base.execute_batch(
            "INSERT INTO groupes (nom, couleur) VALUES ('G', 3);
             INSERT INTO onglets_groupes (groupe, url, titre, direct)
             VALUES (1, 'https://a.fr/', 'A', 1);
             PRAGMA user_version = 2;",
        )
        .unwrap();
        drop(base);
        let s = Stockage::ouvrir(&d).unwrap();
        let groupes = s.groupes().unwrap();
        assert_eq!((groupes.len(), groupes[0].onglets.len()), (1, 1));
        assert!(!groupes[0].onglets[0].tor);
        assert!(s.groupes_fermes().unwrap().is_empty());
    }

    #[test]
    fn groupes_fermes() {
        let d = dossier("fermes");
        let s = Stockage::ouvrir(&d).unwrap();
        let groupe = |hote: &str| GroupeGarde {
            nom: hote.into(),
            couleur: 1,
            onglets: vec![OngletGarde {
                url: format!("https://{hote}/"),
                titre: "T".into(),
                direct: false,
                tor: true,
            }],
        };
        let [a, b, c] = ["a.fr", "b.fr", "c.fr"].map(groupe);
        s.garder_groupes(std::slice::from_ref(&a)).unwrap();
        s.fermer_groupe(&b).unwrap();
        s.fermer_groupe(&c).unwrap();
        let mut interne = groupe("x");
        interne.onglets[0].url = "naviguateur://hub/".into();
        s.fermer_groupe(&interne).unwrap();
        let (id_vide, vide) = s.groupes_fermes().unwrap().remove(0);
        assert!(vide.nom == "x" && vide.onglets.is_empty());
        s.oublier_groupe(id_vide).unwrap();

        // Garder les ouverts ne touche pas aux fermés.
        s.garder_groupes(std::slice::from_ref(&a)).unwrap();
        assert_eq!(s.groupes().unwrap(), std::slice::from_ref(&a));
        let fermes = s.groupes_fermes().unwrap();
        let [(id_c, lu_c), (id_b, lu_b)] = &fermes[..] else {
            panic!("{fermes:?}");
        };
        assert_eq!((lu_c, lu_b), (&c, &b));

        assert_eq!(s.reprendre_groupe(*id_b).unwrap(), Some(b.clone()));
        assert_eq!(s.reprendre_groupe(*id_b).unwrap(), None);
        assert_eq!(s.reprendre_groupe(99).unwrap(), None);
        // Un groupe ouvert ne s'oublie pas d'ici.
        s.oublier_groupe(*id_b).unwrap();
        assert!(s.groupes().unwrap().contains(&b));

        s.oublier_groupe(*id_c).unwrap();
        assert!(s.groupes_fermes().unwrap().is_empty());
        assert!(!present(&d, "c.fr") && present(&d, "b.fr"));
    }

    #[test]
    fn migrations() {
        let d = dossier("migrations");
        Stockage::ouvrir(&d)
            .unwrap()
            .visiter("https://a.fr/", "A")
            .unwrap();
        let stockage = Stockage::ouvrir(&d).unwrap();
        assert_eq!(stockage.historique("", None, 9).unwrap().len(), 1);
        stockage.0.pragma_update(None, "user_version", 99).unwrap();
        drop(stockage);
        assert!(Stockage::ouvrir(&d).is_err());
        let base = Connection::open(d.join("navigation.sqlite")).unwrap();
        let version: i64 = base
            .query_row("PRAGMA user_version", [], |l| l.get(0))
            .unwrap();
        assert_eq!(version, 99);
    }

    #[test]
    fn historique_sans_doublon_recherche_et_effacement() {
        let d = dossier("historique");
        let s = Stockage::ouvrir(&d).unwrap();
        s.visiter("https://moi:secret@a.fr/", "").unwrap();
        s.visiter("https://a.fr/", "").unwrap();
        s.titrer("https://a.fr/", "100% sûr").unwrap();
        s.visiter("https://b.fr/x_y", "B").unwrap();
        s.visiter("file:///etc/passwd", "non").unwrap();

        let urls = |recherche, avant| -> Vec<String> {
            let visites = s.historique(recherche, avant, 10).unwrap();
            visites.into_iter().map(|v| v.url).collect()
        };
        assert_eq!(urls("", None), ["https://b.fr/x_y", "https://a.fr/"]);
        assert_eq!(urls("%", None), ["https://a.fr/"]);
        assert_eq!(urls("_", None), ["https://b.fr/x_y"]);
        assert!(urls("\\", None).is_empty());
        let dernier = s.historique("", None, 1).unwrap()[0].id;
        assert_eq!(urls("", Some(dernier)), ["https://a.fr/"]);

        s.0.execute(
            "UPDATE visites SET date = date - 7200 WHERE id < ?1",
            [dernier],
        )
        .unwrap();
        s.oublier_historique(Some(3600)).unwrap();
        assert_eq!(urls("", None), ["https://a.fr/"]);
        s.oublier_historique(None).unwrap();
        assert!(urls("", None).is_empty());
        // Ni la base ni son journal ne gardent l'adresse effacée.
        assert!(!present(&d, "a.fr") && !present(&d, "b.fr"));
    }

    #[test]
    fn favoris_et_telechargements() {
        let s = Stockage::ouvrir(&dossier("favoris")).unwrap();
        assert!(s.basculer_favori("https://a.fr", "A").unwrap());
        assert!(s.est_favori("https://a.fr/").unwrap());
        assert!(!s.basculer_favori("https://a.fr/", "A").unwrap());
        assert!(!s.basculer_favori("javascript:alert(1)", "").unwrap());
        assert!(s.favoris().unwrap().is_empty());

        s.noter_telechargement("/t/a", "data:text/plain,secret", Etat::Interrompu)
            .unwrap();
        let t = &s.telechargements().unwrap()[0];
        assert_eq!((t.url.as_str(), t.etat), ("data:", Etat::Interrompu));
        s.oublier_telechargement(t.id).unwrap();
        assert!(s.telechargements().unwrap().is_empty());
    }
}
