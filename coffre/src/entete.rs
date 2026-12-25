//! Contrôle de l'en-tête avant la dérivation de clé. Il n'est pas encore authentifié à ce moment :
//! un fichier modifié pourrait réclamer des téraoctets de mémoire ou des heures de calcul.

use naviguateur_coffre::Erreur;

const MEMOIRE_MAX: u64 = 1 << 30;
/// Mémoire multipliée par le nombre de passages : quelques dizaines de secondes au plus.
const TRAVAIL_MAX: u64 = 1 << 34;
/// Pour l'ancienne dérivation AES : là aussi, quelques dizaines de secondes.
const TOURS_MAX: u64 = 1 << 31;
const FILS_MAX: u64 = 64;

const PARAMETRES_DE_CLE: u8 = 11;

pub fn verifier(octets: &[u8]) -> Result<(), Erreur> {
    // Signature KeePass 2, version mineure, version majeure.
    match (octets.get(..8), octets.get(10..12)) {
        (Some([0x03, 0xD9, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5]), Some([4, 0])) => {}
        (Some([0x03, 0xD9, 0xA2, 0x9A, ..]), Some(_)) => return Err(Erreur::AncienFormat),
        _ => return Err(Erreur::Abime),
    }
    champs(&octets[12..]).ok_or(Erreur::Abime)
}

fn champs(mut reste: &[u8]) -> Option<()> {
    loop {
        let [sorte] = *prendre(&mut reste, 1)? else {
            return None;
        };
        let valeur = bloc(&mut reste)?;
        match sorte {
            0 => return Some(()),
            PARAMETRES_DE_CLE => parametres(valeur)?,
            _ => {}
        }
    }
}

/// Dictionnaire de KeePass : version, puis (type, nom, valeur) jusqu'au type 0.
fn parametres(mut reste: &[u8]) -> Option<()> {
    let (mut memoire, mut passages) = (0, 0);
    prendre(&mut reste, 2)?;
    while prendre(&mut reste, 1)? != [0] {
        let (nom, valeur) = (bloc(&mut reste)?, bloc(&mut reste)?);
        let nombre = || {
            (valeur.len() <= 8).then(|| valeur.iter().rev().fold(0, |n, o| n << 8 | u64::from(*o)))
        };
        // Plusieurs fois le même nom : le pire compte, quel que soit celui que lit la bibliothèque.
        match nom {
            b"M" => memoire = nombre()?.max(memoire),
            b"I" => passages = nombre()?.max(passages),
            b"R" if nombre()? > TOURS_MAX => return None,
            b"P" if nombre()? > FILS_MAX => return None,
            _ => {}
        }
    }
    let travail = memoire.max(1 << 20).saturating_mul(passages);
    (memoire <= MEMOIRE_MAX && travail <= TRAVAIL_MAX).then_some(())
}

fn prendre<'a>(reste: &mut &'a [u8], taille: usize) -> Option<&'a [u8]> {
    let (debut, suite) = reste.split_at_checked(taille)?;
    *reste = suite;
    Some(debut)
}

/// Longueur sur 4 octets, puis contenu.
fn bloc<'a>(reste: &mut &'a [u8]) -> Option<&'a [u8]> {
    let taille = u32::from_le_bytes(prendre(reste, 4)?.try_into().ok()?);
    prendre(reste, taille.try_into().ok()?)
}
