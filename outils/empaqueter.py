#!/usr/bin/env python3
"""Épingle le moteur CEF (moteur.json) et les listes de blocage (listes.json), assemble le paquet.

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
import time
import tomllib
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

RACINE = Path(__file__).resolve().parent.parent
MOTEUR = RACINE / "moteur.json"
CACHE = RACINE / ".cache" / "cef"
VERROU = RACINE / "Cargo.lock"
CDN = "https://cef-builds.spotifycdn.com"
LISTES = RACINE / "listes.json"
CACHE_LISTES = RACINE / ".cache" / "listes"
DEPOT_LISTES = "https://github.com/easylist/easylist"
# La branche gh-pages porte les listes assemblées et garde son historique : un commit reste lisible.
BRUT_LISTES = "https://raw.githubusercontent.com/easylist/easylist"
NOMS_LISTES = ("easylist.txt", "easyprivacy.txt")
ATTRIBUTION = """EasyList et EasyPrivacy, par les auteurs d'EasyList (https://easylist.to/).
Fichiers non modifiés, pris au commit {commit} de la branche gh-pages de
{depot}

Licence annoncée par les auteurs : https://easylist.to/pages/licence.html
(GNU GPL version 3 ou ultérieure, texte dans GPL-3.0.txt ; Creative Commons
Attribution-ShareAlike 3.0, https://creativecommons.org/licenses/by-sa/3.0/).
"""
CIBLES = ("linux64", "windows64")
# Clés publiques (racine TUF) et adresse des mises à jour. Absentes, le navigateur ne cherche rien.
PUBLICATION = RACINE / "maj" / "publication"
FICHIERS_PUBLICATION = ("racine.json", "adresse.txt")

NOMS_LICENCES = ("LICEN", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE")

# Programmes livrés à côté du navigateur : service Tor, mises à jour, passerelle de
# Claude et coffre.
ANNEXES = ("tor", "maj", "mcp", "coffre")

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
    for attente in (5, 20, 60):
        try:
            return urllib.request.urlopen(requete, timeout=60)
        except urllib.error.HTTPError as erreur:
            # Serveur saturé : ce n'est pas un refus.
            if erreur.code < 500:
                raise
            time.sleep(attente)
    return urllib.request.urlopen(requete, timeout=60)


def telecharger(nom, algo, attendu, url=None, cache=CACHE):
    """Retourne le fichier du cache, téléchargé au besoin et toujours vérifié."""
    dest = cache / nom
    if dest.exists():
        verifier(dest, attendu, algo)
        return dest
    cache.mkdir(parents=True, exist_ok=True)
    partiel = cache / (nom + ".part")
    print(f"Téléchargement de {nom}")
    url = url or f"{CDN}/{urllib.parse.quote(nom)}"
    with ouvrir_url(url) as reponse, open(partiel, "wb") as f:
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


def commit_sur(commit):
    """Sert d'URL et de chemin."""
    if not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise Erreur(f"commit inattendu : {commit!r}")
    return commit


def epingler_listes():
    sortie = subprocess.run(["git", "ls-remote", DEPOT_LISTES, "refs/heads/gh-pages"],
                            check=True, capture_output=True, text=True).stdout
    commit = commit_sur(sortie.split("\t")[0])
    CACHE_LISTES.mkdir(parents=True, exist_ok=True)
    fichiers = {}
    for nom in NOMS_LISTES:
        with ouvrir_url(f"{BRUT_LISTES}/{commit}/{nom}") as reponse:
            contenu = reponse.read()
        if not contenu.startswith(b"[Adblock"):
            raise Erreur(f"{nom} ne ressemble pas à une liste de filtres")
        (CACHE_LISTES / f"{commit}-{nom}").write_bytes(contenu)
        fichiers[nom] = hashlib.sha256(contenu).hexdigest()
    LISTES.write_text(json.dumps({"commit": commit, "fichiers": fichiers}, indent=2) + "\n",
                      encoding="utf-8", newline="\n")
    print(f"listes.json : {commit}")


def copier_listes(epingle, dossier, cache=CACHE_LISTES):
    """Met les listes épinglées, vérifiées, et leur licence dans `dossier`."""
    commit = commit_sur(epingle["commit"])
    dossier.mkdir(parents=True, exist_ok=True)
    for nom in NOMS_LISTES:
        source = telecharger(f"{commit}-{nom}", "sha256", epingle["fichiers"][nom],
                             url=f"{BRUT_LISTES}/{commit}/{nom}", cache=cache)
        shutil.copyfile(source, dossier / nom)
    shutil.copyfile(RACINE / "LICENSE", dossier / "GPL-3.0.txt")
    (dossier / "ATTRIBUTION.txt").write_text(
        ATTRIBUTION.format(commit=commit, depot=DEPOT_LISTES), encoding="utf-8", newline="\n")


def copier_publication(source, version, dossier):
    """Écrit la version et, si elles existent, la clé publique et l'adresse des mises à jour."""
    dossier.mkdir()
    (dossier / "version.txt").write_text(version + "\n", encoding="utf-8", newline="\n")
    if any((source / nom).exists() for nom in FICHIERS_PUBLICATION):
        for nom in FICHIERS_PUBLICATION:
            shutil.copyfile(exiger(source / nom), dossier / nom)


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


def licences_rust(cible):
    """Licences des bibliothèques Rust, chaque texte une seule fois."""
    plateforme = {"linux64": "x86_64-unknown-linux-gnu", "windows64": "x86_64-pc-windows-msvc"}[cible]
    # La liste compte aussi quelques outils de compilation : trop de licences ne nuit pas.
    paquets = json.loads(subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", plateforme],
        cwd=RACINE, check=True, stdout=subprocess.PIPE).stdout)["packages"]
    liste, textes = [], {}
    for p in sorted(paquets, key=lambda p: (p["name"], p["version"])):
        if p["source"] is None:
            continue
        nom = f"{p['name']} {p['version']}"
        # Des bibliothèques ne joignent pas le texte : leur licence et leur adresse le désignent.
        auteurs = ", ".join(p["authors"])
        liste.append(" ; ".join(x for x in (nom, p["license"], auteurs, p["repository"]) if x))
        for fichier in sorted(Path(p["manifest_path"]).parent.iterdir()):
            if fichier.is_file() and fichier.name.upper().startswith(NOMS_LICENCES):
                texte = fichier.read_text(encoding="utf-8", errors="replace").strip()
                textes.setdefault(texte, []).append(nom)
    trait = "\n\n" + "=" * 80 + "\n"
    return "\n".join(liste) + "".join(
        f"{trait}{', '.join(noms)}\n\n{texte}" for texte, noms in textes.items()) + "\n"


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
    # LICENSE.txt est celle de CEF.
    shutil.copy2(RACINE / "LICENSE", dossier / "LICENSE-naviguateur.txt")
    (dossier / "LICENCES-rust.txt").write_text(licences_rust(cible), encoding="utf-8")

    if cible == "linux64":
        for nom in ("naviguateur", *(f"naviguateur-{a}" for a in ANNEXES)):
            shutil.copy2(exiger(binaires / nom), dossier / nom)
            (dossier / nom).chmod(0o755)
        shutil.copy2(exiger(RACINE / "outils" / "apparmor" / "naviguateur"),
                     dossier / "naviguateur.apparmor")
    else:
        for nom in ("naviguateur.dll", *(f"naviguateur-{a}.exe" for a in (*ANNEXES, "edge"))):
            shutil.copy2(exiger(binaires / nom), dossier / nom)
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
    copier_listes(json.loads(LISTES.read_text(encoding="utf-8")), dossier / "listes")
    version = tomllib.loads((RACINE / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    copier_publication(PUBLICATION, version, dossier / "maj")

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

    with tempfile.TemporaryDirectory() as tmp:
        cache, sortie, commit = Path(tmp) / "cache", Path(tmp) / "listes", "a" * 40
        cache.mkdir()
        for nom in NOMS_LISTES:
            (cache / f"{commit}-{nom}").write_bytes(nom.encode())
        epingle = {"commit": commit, "fichiers": {
            nom: hashlib.sha256(nom.encode()).hexdigest() for nom in NOMS_LISTES}}
        copier_listes(epingle, sortie, cache)
        assert all((sortie / nom).read_bytes() == nom.encode() for nom in NOMS_LISTES)
        assert commit in (sortie / "ATTRIBUTION.txt").read_text(encoding="utf-8")
        assert (sortie / "GPL-3.0.txt").is_file()
        for faux in ({**epingle, "fichiers": dict.fromkeys(NOMS_LISTES, "0" * 64)},
                     {**epingle, "commit": "../" + commit}):
            try:
                copier_listes(faux, sortie, cache)
            except Erreur:
                pass
            else:
                raise AssertionError("un épinglage faux a été accepté")
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / "publication"
        source.mkdir()
        copier_publication(source, "1.2.3", Path(tmp) / "sans")
        assert [f.name for f in (Path(tmp) / "sans").iterdir()] == ["version.txt"]
        (source / "racine.json").write_text("{}")
        try:
            copier_publication(source, "1.2.3", Path(tmp) / "moitie")
        except Erreur:
            pass
        else:
            raise AssertionError("une clé sans adresse a été acceptée")
        (source / "adresse.txt").write_text("https://exemple.fr/")
        copier_publication(source, "1.2.3", Path(tmp) / "avec")
        assert len(list((Path(tmp) / "avec").iterdir())) == 3
    epingle = json.loads(LISTES.read_text(encoding="utf-8"))
    assert commit_sur(epingle["commit"]) and set(epingle["fichiers"]) == set(NOMS_LISTES)
    print("Autotest réussi")


def main():
    for flux in (sys.stdout, sys.stderr):
        flux.reconfigure(encoding="utf-8")  # console Windows en cp1252
    analyse = argparse.ArgumentParser(description=__doc__)
    analyse.add_argument("--test", action="store_true", help="vérification interne")
    commandes = analyse.add_subparsers(dest="commande")
    commandes.add_parser("epingler", help="épingle le dernier moteur de la branche")
    commandes.add_parser("listes", help="épingle les dernières listes de blocage")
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
        elif args.commande == "listes":
            epingler_listes()
        elif args.commande == "compilation":
            compilation(args.cible, args.dossier)
        elif args.commande == "paquet":
            paquet(args.cible, args.binaires, args.sortie)
        else:
            analyse.error("préciser `epingler`, `listes`, `compilation`, `paquet` ou `--test`")
    except (Erreur, OSError, subprocess.CalledProcessError) as e:
        sys.exit(f"Erreur : {e}")


if __name__ == "__main__":
    main()
