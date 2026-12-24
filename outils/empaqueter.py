#!/usr/bin/env python3
"""Épingle le moteur CEF (moteur.json) et assemble le paquet distribué.

La crate `cef` fixe l'API de compilation. L'API de CEF étant versionnée, on livre
la libcef la plus récente de la même branche, celle épinglée dans moteur.json.
L'archive de compilation y est épinglée aussi : son code est lié à notre binaire.
"""

import argparse
import hashlib
import json
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.parse
import urllib.request
from pathlib import Path

RACINE = Path(__file__).resolve().parent.parent
MOTEUR = RACINE / "moteur.json"
CACHE = RACINE / ".cache" / "cef"
VERROU = RACINE / "Cargo.lock"
CDN = "https://cef-builds.spotifycdn.com"
CIBLES = ("linux64", "windows64")

# Fichiers dont l'absence rend le paquet inutilisable.
COMMUNS = ("icudtl.dat", "resources.pak", "chrome_100_percent.pak",
           "chrome_200_percent.pak", "v8_context_snapshot.bin",
           "locales/en-US.pak", "locales/fr.pak")
ATTENDUS = {
    "linux64": COMMUNS + ("libcef.so",),
    "windows64": COMMUNS + ("libcef.dll", "chrome_elf.dll"),
}
# chrome-sandbox (setuid) : la sandbox Linux passe par les espaces de noms utilisateur.
EXCLUS = ("chrome-sandbox", "bootstrap.exe", "bootstrapc.exe")


class Erreur(Exception):
    pass


def empreinte(chemin, algo="sha256"):
    with open(chemin, "rb") as f:
        return hashlib.file_digest(f, algo).hexdigest()


def verifier(chemin, attendu, algo="sha256"):
    obtenu = empreinte(chemin, algo)
    if obtenu != attendu.lower():
        raise Erreur(f"{algo} incorrect pour {chemin} : attendu {attendu}, obtenu {obtenu}")


def nom_sur(nom, cible):
    """Le nom vient du réseau ou d'un fichier et sert de chemin."""
    if not re.fullmatch(rf"cef_binary_[\w.+-]+_{cible}_minimal\.tar\.(bz2|xz)", nom):
        raise Erreur(f"nom d'archive inattendu pour {cible} : {nom!r}")
    return nom


def ouvrir_url(url):
    requete = urllib.request.Request(url, headers={"User-Agent": "empaqueter"})
    return urllib.request.urlopen(requete, timeout=60)


def telecharger(nom, algo, attendu):
    """Retourne l'archive du cache, téléchargée au besoin et toujours vérifiée."""
    dest = CACHE / nom
    if dest.exists():
        verifier(dest, attendu, algo)
        return dest
    CACHE.mkdir(parents=True, exist_ok=True)
    partiel = CACHE / (nom + ".part")
    print(f"Téléchargement de {nom}")
    with ouvrir_url(f"{CDN}/{urllib.parse.quote(nom)}") as reponse, open(partiel, "wb") as f:
        shutil.copyfileobj(reponse, f)
    verifier(partiel, attendu, algo)
    partiel.replace(dest)
    return dest


def cle_version(version):
    """Chromium d'abord (correctifs de sécurité), puis le numéro CEF."""
    m = re.fullmatch(r"([\d.]+)\+g\w+\+chromium-([\d.]+)", version)
    if not m:
        raise Erreur(f"version CEF illisible : {version!r}")
    cef, chromium = (tuple(int(n) for n in g.split(".")) for g in m.groups())
    return chromium, cef


def choisir(index, debut):
    """Version stable la plus récente qui commence par `debut`, présente pour toutes les cibles."""
    if isinstance(debut, int):
        debut = f"{debut}."
    par_cible = {}
    for cible in CIBLES:
        par_cible[cible] = {
            v["cef_version"]: f
            for v in index[cible]["versions"]
            if v["channel"] == "stable" and v["cef_version"].startswith(debut)
            for f in v["files"] if f["type"] == "minimal"
        }
    communes = set.intersection(*(set(v) for v in par_cible.values()))
    if not communes:
        raise Erreur(f"aucune version stable {debut}* commune à {CIBLES}")
    version = max(communes, key=cle_version)
    return version, {cible: par_cible[cible][version] for cible in CIBLES}


def version_compilation(verrou):
    """Version de CEF exigée par la crate `cef` : 156.7.0+156.0.31 donne 156.0.31."""
    m = re.search(r'^name = "cef"\nversion = "[^"+]+\+([\d.]+)"', verrou, re.MULTILINE)
    if not m:
        raise Erreur("version de la crate cef introuvable dans Cargo.lock")
    return m[1]


def telecharger_tout(fichiers):
    archives = {}
    for cible, fichier in fichiers.items():
        chemin = telecharger(nom_sur(fichier["name"], cible), "sha1", fichier["sha1"])
        archives[cible] = {"nom": fichier["name"], "sha256": empreinte(chemin)}
    return archives


def epingler():
    moteur = json.loads(MOTEUR.read_text(encoding="utf-8"))
    with ouvrir_url(f"{CDN}/index.json") as reponse:
        index = json.load(reponse)
    version, fichiers = choisir(index, moteur["branche"])
    requise = version_compilation(VERROU.read_text(encoding="utf-8"))
    _, a_compiler = choisir(index, requise + "+g")
    moteur.update(cef=version, archives=telecharger_tout(fichiers),
                  compilation={"cef": requise, "archives": telecharger_tout(a_compiler)})
    MOTEUR.write_text(json.dumps(moteur, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(f"moteur.json : CEF {version}")


def exiger(chemin):
    if not chemin.is_file():
        raise Erreur(f"fichier attendu absent : {chemin}")
    return chemin


def compilation(cible, dossier):
    """Prépare `dossier` pour servir de CEF_PATH, dans la forme attendue par la crate `cef`.

    Sans cela, la crate télécharge elle-même une archive vérifiée par la seule empreinte
    publiée à côté d'elle, puis en exécute les fichiers CMake.
    """
    moteur = json.loads(MOTEUR.read_text(encoding="utf-8"))["compilation"]
    requise = version_compilation(VERROU.read_text(encoding="utf-8"))
    if moteur["cef"] != requise:
        raise Erreur(f"Cargo.lock demande CEF {requise}, moteur.json épingle {moteur['cef']} : "
                     "lancer `python outils/empaqueter.py epingler`")
    archive = moteur["archives"][cible]
    chemin = telecharger(nom_sur(archive["nom"], cible), "sha256", archive["sha256"])
    final = dossier / requise / {"linux64": "cef_linux_x86_64",
                                 "windows64": "cef_windows_x86_64"}[cible]
    if final.exists():
        shutil.rmtree(final)
    final.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=final.parent) as tmp:
        with tarfile.open(chemin) as tar:
            tar.extractall(tmp, filter="data")
        cef = Path(tmp) / chemin.name.rsplit(".tar.", 1)[0]
        prepare = cef / "Release"
        for source in (*(cef / "Resources").iterdir(), cef / "CMakeLists.txt", cef / "cmake",
                       cef / "include", cef / "libcef_dll"):
            shutil.move(source, prepare / source.name)
        (prepare / "archive.json").write_text(json.dumps(
            {"type": "minimal", "name": archive["nom"], "sha1": empreinte(chemin, "sha1")}))
        shutil.move(prepare, final)
    print(f"CEF_PATH prêt : {dossier}")


def assembler(cible, cef, binaires, dossier):
    """Copie le moteur extrait (`cef`) et notre binaire dans `dossier`."""
    for source in (cef / "Release", cef / "Resources"):
        if not source.is_dir():
            raise Erreur(f"dossier attendu absent : {source}")
        shutil.copytree(source, dossier, dirs_exist_ok=True,
                        ignore=shutil.ignore_patterns("*.lib", *EXCLUS))
    for nom in ATTENDUS[cible]:
        exiger(dossier / nom)
    for nom in ("LICENSE.txt", "CREDITS.html"):
        if (cef / nom).is_file():
            shutil.copy2(cef / nom, dossier / nom)

    if cible == "linux64":
        shutil.copy2(exiger(binaires / "naviguateur"), dossier / "naviguateur")
        (dossier / "naviguateur").chmod(0o755)
        shutil.copy2(exiger(RACINE / "outils" / "apparmor" / "naviguateur"),
                     dossier / "naviguateur.apparmor")
    else:
        shutil.copy2(exiger(binaires / "naviguateur.dll"), dossier / "naviguateur.dll")
        shutil.copy2(exiger(cef / "Release" / "bootstrap.exe"), dossier / "naviguateur.exe")
        shutil.copy2(exiger(RACINE / "outils" / "naviguateur.exe.manifest"),
                     dossier / "naviguateur.exe.manifest")
        shutil.copy2(exiger(RACINE / "outils" / "fiche-nvidia.ps1"), dossier / "fiche-nvidia.ps1")


def paquet(cible, binaires, sortie):
    moteur = json.loads(MOTEUR.read_text(encoding="utf-8"))
    archive = moteur["archives"][cible]
    if not (archive["nom"] and archive["sha256"]):
        raise Erreur("moteur non épinglé : lancer `python outils/empaqueter.py epingler`")
    chemin = telecharger(nom_sur(archive["nom"], cible), "sha256", archive["sha256"])

    dossier = sortie / f"naviguateur-{cible}"
    if dossier.exists():
        shutil.rmtree(dossier)
    dossier.mkdir(parents=True)
    with tempfile.TemporaryDirectory(dir=CACHE) as tmp:
        print(f"Extraction de {chemin.name}")
        with tarfile.open(chemin) as tar:
            tar.extractall(tmp, filter="data")
        assembler(cible, Path(tmp) / chemin.name.rsplit(".tar.", 1)[0], binaires, dossier)

    if cible == "linux64":
        # Les .so de CEF sont livrés avec leurs symboles : plus d'un Go pour libcef.
        for so in dossier.glob("*.so*"):
            subprocess.run(["strip", "--strip-unneeded", str(so)], check=True)

    resultat = shutil.make_archive(
        str(dossier), "zip" if cible == "windows64" else "gztar", sortie, dossier.name,
        # Extraite avec sudo, l'archive ne doit appartenir à aucun compte ordinaire.
        owner="root", group="root")
    Path(resultat + ".sha256").write_text(
        f"{empreinte(resultat)}  {Path(resultat).name}\n", encoding="utf-8", newline="\n")
    print(f"Paquet : {resultat}")


def autotest():
    v = "156.0.{}+gabc+chromium-156.0.8078.{}".format
    assert cle_version(v(9, 100)) < cle_version(v(10, 100))
    assert cle_version(v(40, 100)) < cle_version(v(31, 149))

    def entree(version, canal="stable"):
        return {"cef_version": version, "channel": canal,
                "files": [{"type": "minimal", "name": version, "sha1": ""}]}

    commun = [entree(v(31, 100)), entree(v(32, 149)), entree(v(99, 200), "beta"),
              entree("157.0.1+gabc+chromium-157.0.1.1")]
    index = {"linux64": {"versions": commun + [entree(v(33, 150))]},
             "windows64": {"versions": commun}}
    assert choisir(index, 156)[0] == v(32, 149)
    assert choisir(index, "156.0.31+g")[0] == v(31, 100)
    assert version_compilation('name = "cef"\nversion = "156.7.0+156.0.31"\n') == "156.0.31"

    with tempfile.TemporaryDirectory() as tmp:
        f = Path(tmp) / "a"
        f.write_bytes(b"abc")
        verifier(f, hashlib.sha256(b"abc").hexdigest())
        try:
            verifier(f, "0" * 64)
        except Erreur:
            pass
        else:
            raise AssertionError("une empreinte fausse a été acceptée")
    try:
        nom_sur("../cef_binary_x_linux64_minimal.tar.bz2", "linux64")
    except Erreur:
        pass
    else:
        raise AssertionError("un chemin a été accepté comme nom d'archive")
    print("Autotest réussi")


def main():
    for flux in (sys.stdout, sys.stderr):
        flux.reconfigure(encoding="utf-8")  # console Windows en cp1252
    analyse = argparse.ArgumentParser(description=__doc__)
    analyse.add_argument("--test", action="store_true", help="vérification interne")
    commandes = analyse.add_subparsers(dest="commande")
    commandes.add_parser("epingler", help="épingle le dernier moteur de la branche")
    c = commandes.add_parser("compilation", help="prépare le CEF_PATH de cargo")
    c.add_argument("--cible", required=True, choices=CIBLES)
    c.add_argument("--dossier", required=True, type=Path)
    p = commandes.add_parser("paquet", help="assemble le paquet")
    p.add_argument("--cible", required=True, choices=CIBLES)
    p.add_argument("--binaires", required=True, type=Path)
    p.add_argument("--sortie", required=True, type=Path)
    args = analyse.parse_args()
    try:
        if args.test:
            autotest()
        elif args.commande == "epingler":
            epingler()
        elif args.commande == "compilation":
            compilation(args.cible, args.dossier)
        elif args.commande == "paquet":
            paquet(args.cible, args.binaires, args.sortie)
        else:
            analyse.error("préciser `epingler`, `compilation`, `paquet` ou `--test`")
    except (Erreur, OSError, subprocess.CalledProcessError) as e:
        sys.exit(f"Erreur : {e}")


if __name__ == "__main__":
    main()
