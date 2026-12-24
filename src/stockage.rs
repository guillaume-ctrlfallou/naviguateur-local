//! Base `navigation.sqlite` de l'espace Comptes : historique, favoris, téléchargements, réglages.
//!
//! Les autres espaces n'écrivent jamais dedans. C'est à l'appelant d'y veiller : rien ici ne
//! connaît l'espace d'où vient une page.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Row, ffi, params};

use crate::adresse;

/// Un script par version du schéma. On ajoute à la fin, on ne modifie jamais un script publié.
const MIGRATIONS: [&str; 1] = ["
    CREATE TABLE visites (
        id INTEGER PRIMARY KEY, url TEXT NOT NULL, titre TEXT NOT NULL, date INTEGER NOT NULL);
    CREATE INDEX visites_url ON visites (url);
    CREATE TABLE favoris (
        id INTEGER PRIMARY KEY, url TEXT NOT NULL UNIQUE, titre TEXT NOT NULL);
    CREATE TABLE telechargements (
        id INTEGER PRIMARY KEY, chemin TEXT NOT NULL, url TEXT NOT NULL, date INTEGER NOT NULL,
        interrompu INTEGER NOT NULL);
    CREATE TABLE reglages (cle TEXT PRIMARY KEY, valeur TEXT NOT NULL);
"];

/// Colonne `date` (secondes Unix) en heure locale : SQLite évite une crate de dates.
const DATE: &str = "strftime('%d/%m/%Y %H:%M', date, 'unixepoch', 'localtime')";

pub struct Stockage(Connection);

pub struct Visite {
    pub id: i64,
    pub url: String,
    pub titre: String,
    pub date: String,
}

pub struct Favori {
    pub id: i64,
    pub url: String,
    pub titre: String,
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
        Ok(Self(base))
    }

    /// Suppression, puis journal WAL vidé pour que l'effacé n'y subsiste pas.
    fn effacer(&self, sql: &str, valeurs: impl rusqlite::Params) -> rusqlite::Result<()> {
        self.0.execute(sql, valeurs)?;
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
        if self
            .0
            .execute("DELETE FROM favoris WHERE url = ?1", [&url])?
            > 0
        {
            return Ok(false);
        }
        self.0.execute(
            "INSERT INTO favoris (url, titre) VALUES (?1, ?2)",
            [url.as_str(), titre],
        )?;
        Ok(true)
    }

    pub fn favoris(&self) -> rusqlite::Result<Vec<Favori>> {
        self.lignes("SELECT id, url, titre FROM favoris ORDER BY id", [], |l| {
            Ok(Favori {
                id: l.get(0)?,
                url: l.get(1)?,
                titre: l.get(2)?,
            })
        })
    }

    pub fn renommer_favori(&self, id: i64, titre: &str) -> rusqlite::Result<()> {
        self.0.execute(
            "UPDATE favoris SET titre = ?2 WHERE id = ?1",
            params![id, titre],
        )?;
        Ok(())
    }

    pub fn retirer_favori(&self, id: i64) -> rusqlite::Result<()> {
        self.effacer("DELETE FROM favoris WHERE id = ?1", [id])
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

    // --- Réglages ---

    pub fn reglage(&self, cle: &str) -> rusqlite::Result<Option<String>> {
        self.0
            .query_row("SELECT valeur FROM reglages WHERE cle = ?1", [cle], |l| {
                l.get(0)
            })
            .optional()
    }

    pub fn regler(&self, cle: &str, valeur: &str) -> rusqlite::Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO reglages (cle, valeur) VALUES (?1, ?2)",
            [cle, valeur],
        )?;
        Ok(())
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

    #[test]
    fn migrations() {
        let d = dossier("migrations");
        Stockage::ouvrir(&d).unwrap().regler("a", "1").unwrap();
        let stockage = Stockage::ouvrir(&d).unwrap();
        assert_eq!(stockage.reglage("a").unwrap().as_deref(), Some("1"));
        assert_eq!(stockage.reglage("b").unwrap(), None);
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
        for fichier in std::fs::read_dir(&d).unwrap() {
            let contenu = std::fs::read(fichier.unwrap().path()).unwrap();
            assert!(!contenu.windows(4).any(|f| f == b"b.fr" || f == b"a.fr"));
        }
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
