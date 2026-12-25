// Dépôt TUF d'essai, signé sur place avec une clé jetable qui ne quitte pas la mémoire.
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import { pipeline } from "node:stream/promises";

/** JSON canonique : clés triées, sans espace. Suffit pour du texte simple et des entiers. */
const canonique = (v) => {
  if (Array.isArray(v)) return `[${v.map(canonique).join()}]`;
  if (v === null || typeof v !== "object") return JSON.stringify(v);
  return `{${Object.keys(v).sort().map((c) => `${JSON.stringify(c)}:${canonique(v[c])}`).join()}}`;
};
const sha256 = (octets) => createHash("sha256").update(octets).digest("hex");

export class Publication {
  fichiers = new Map();
  demandes = [];
  #cle;
  #id;

  constructor() {
    const { publicKey, privateKey } = generateKeyPairSync("ed25519");
    this.#cle = privateKey;
    const publique = Buffer.from(publicKey.export({ format: "jwk" }).x, "base64url").toString("hex");
    const cle = { keytype: "ed25519", scheme: "ed25519", keyval: { public: publique } };
    this.#id = sha256(canonique(cle));
    const role = { keyids: [this.#id], threshold: 1 };
    this.racine = this.#signer("root", 1, {
      consistent_snapshot: true,
      keys: { [this.#id]: cle },
      roles: { root: role, snapshot: role, targets: role, timestamp: role },
    });
  }

  #signer(type, version, contenu) {
    const expires = new Date(Date.now() + 86_400_000).toISOString().replace(/\.\d+Z/, "Z");
    const signed = { _type: type, spec_version: "1.0.0", version, expires, ...contenu };
    const sig = sign(null, Buffer.from(canonique(signed)), this.#cle).toString("hex");
    return JSON.stringify({ signed, signatures: [{ keyid: this.#id, sig }] });
  }

  /** `numero` : version des métadonnées. `archive` : chemin du paquet, publié sous `nom`. */
  publier(numero, nom, archive) {
    const empreinte = createHash("sha256");
    const fichier = fs.openSync(archive, "r");
    const tampon = Buffer.alloc(1 << 20);
    for (let lus; (lus = fs.readSync(fichier, tampon)) > 0; ) empreinte.update(tampon.subarray(0, lus));
    fs.closeSync(fichier);
    const hash = empreinte.digest("hex");
    const cible = { length: fs.statSync(archive).size, hashes: { sha256: hash } };
    const targets = this.#signer("targets", numero, { targets: { [nom]: cible } });
    const decrire = (texte) => ({ version: numero, length: texte.length, hashes: { sha256: sha256(texte) } });
    const snapshot = this.#signer("snapshot", numero, { meta: { "targets.json": decrire(targets) } });
    const timestamp = this.#signer("timestamp", numero, { meta: { "snapshot.json": decrire(snapshot) } });
    this.fichiers = new Map([
      [`/metadata/${numero}.targets.json`, targets],
      [`/metadata/${numero}.snapshot.json`, snapshot],
      ["/metadata/timestamp.json", timestamp],
      [`/targets/${hash}.${nom}`, { archive }],
    ]);
  }

  /** Rend l'adresse. En clair, le programme n'accepte que cette machine. */
  async servir() {
    const serveur = http.createServer(async (req, res) => {
      this.demandes.push({ url: req.url, entetes: req.headers });
      const contenu = this.fichiers.get(req.url);
      if (!contenu) return res.writeHead(404).end();
      if (typeof contenu === "string") return res.end(contenu);
      await pipeline(fs.createReadStream(contenu.archive), res).catch(() => {});
    });
    await new Promise((ok) => serveur.listen(0, "127.0.0.1", ok));
    return `http://127.0.0.1:${serveur.address().port}/`;
  }
}
