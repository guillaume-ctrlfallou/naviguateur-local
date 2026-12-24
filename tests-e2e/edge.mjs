// Essai du processus Edge (Windows) : la fenêtre s'annonce, Netflix répond, l'entrée fermée l'arrête.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { jusqua } from "./outils.mjs";

const exe = path.resolve(process.argv[2]);
const donnees = fs.mkdtempSync(path.join(os.tmpdir(), "essai-edge-"));
const lancer = (adresse) => {
  const p = spawn(exe, [`--donnees=${donnees}`, adresse], { stdio: ["pipe", "pipe", "inherit"] });
  p.lignes = [];
  let reste = "";
  p.stdout.setEncoding("utf8").on("data", (d) => {
    const morceaux = (reste + d).split("\n");
    reste = morceaux.pop();
    p.lignes.push(...morceaux);
  });
  p.fini = new Promise((ok) => p.on("exit", ok));
  p.a = (debut) => p.lignes.find((l) => l.startsWith(debut));
  return p;
};

const refuse = lancer("https://exemple.fr/");
assert.equal(await refuse.fini, 1, "un autre site est refusé");

const p = lancer("https://www.netflix.com/");
try {
  await jusqua("fenêtre", () => p.a("fenetre\t"));
  await jusqua("adresse de Netflix", () => p.a("adresse\thttps://www.netflix.com/"));
  await jusqua("titre", () => p.lignes.some((l) => /^titre\t.*Netflix/i.test(l)));
  p.stdin.write("ouvrir\thttps://exemple.fr/\nouvrir\thttps://www.netflix.com/login\n");
  await jusqua("ordre suivi", () => p.lignes.some((l) => /^adresse\t.*login/.test(l)));
  assert(!p.lignes.some((l) => l.includes("exemple.fr")), "adresse étrangère ignorée");
  p.stdin.write("retour\n");
  await jusqua("retour", () => p.a("historique\t01") || p.a("historique\t11"));
  p.stdin.end();
  assert.equal(await Promise.race([p.fini, new Promise((ok) => setTimeout(ok, 10_000, "délai"))]), 0, "arrêt propre");
} finally {
  console.log(p.lignes.join("\n"));
  p.kill();
}
await jusqua("données libérées", () => (fs.rmSync(donnees, { recursive: true, force: true }), true));
console.log("Processus Edge : tout passe");
