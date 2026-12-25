// Mémoire utilisée avec plusieurs onglets de vraies applications web, servies en local.
//   npm install --prefix MODULES --ignore-scripts monaco-editor@0.58.0 swagger-ui-dist@5.36.0 plotly.js-dist-min@4.4.0 mermaid@13.0.0
//   node tests-e2e/memoire.mjs DOSSIER_ESSAIS MODULES [ONGLETS]
//   node tests-e2e/memoire.mjs --chrome EXECUTABLE MODULES [ONGLETS]   (pour comparer)
// Windows : mémoire privée, celle du Gestionnaire des tâches. Linux : mémoire partagée répartie entre
// les processus (PSS), à lancer en root, car ceux de la sandbox ne se lisent pas autrement. Le
// navigateur tourne alors sous « nobody ».
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { setTimeout as attendre } from "node:timers/promises";
import { WINDOWS, jusqua, lancer, portLibre, relier, temporaire } from "./outils.mjs";

const args = process.argv.slice(2);
const chrome = args[0] === "--chrome" && args.splice(0, 2)[1];
const premier = chrome ? null : args.shift();
const modules = path.resolve(args[0], "node_modules");
const N = Number(args[1] ?? 8);
const REPOS = Number(process.env.REPOS ?? 15_000);

const APPLICATIONS = [
  `<div id=c style="height:800px"></div><script src="/monaco-editor/min/vs/loader.js"></script><script>require.config({ paths: { vs: "/monaco-editor/min/vs" } });
   require(["vs/editor/editor.main"], () => { monaco.editor.create(c, { language: "javascript", value: Array.from({ length: 3000 }, (_, i) => "function f" + i + "(a) { return a + " + i + " }").join("\\n") }); pret = 1; })</script>`,
  `<link rel=stylesheet href="/swagger-ui-dist/swagger-ui.css"><div id=c></div><script src="/swagger-ui-dist/swagger-ui-bundle.js"></script><script>const paths = {};
   for (let i = 0; i < 150; i++) paths["/r" + i] = { get: { tags: ["t" + (i % 10)], summary: "route " + i, responses: { 200: { description: "ok" } } } };
   SwaggerUIBundle({ spec: { openapi: "3.0.0", info: { title: "x", version: "1" }, paths }, dom_id: "#c", onComplete() { pret = 1; } })</script>`,
  `<div id=c></div><script src="/plotly.js-dist-min/plotly.min.js"></script><script>const x = Array.from({ length: 20000 }, (_, i) => i);
   Plotly.newPlot("c", [0, 1, 2].map((k) => ({ x, y: x.map((i) => Math.sin(i / 300 + k)), mode: "lines" }))).then(() => (pret = 1))</script>`,
  `<div id=c></div><script src="/mermaid/dist/mermaid.min.js"></script><script>mermaid.initialize({ startOnLoad: false }); let t = "graph TD\\n";
   for (let i = 0; i < 80; i++) t += "A" + i + "-->A" + ((i * 7) % 80) + "\\n"; mermaid.render("g", t).then((r) => { c.innerHTML = r.svg; pret = 1; })</script>`,
];
const TYPES = { ".js": "text/javascript", ".css": "text/css" };
const serveur = http.createServer((req, res) => {
  const { pathname } = new URL(req.url, "http://x");
  const page = pathname.match(/^\/p(\d+)$/);
  if (page) {
    res.setHeader("Content-Type", "text/html; charset=utf-8");
    return res.end(`<!doctype html><title>Application</title><body><script>var pret = 0</script>${APPLICATIONS[page[1] % APPLICATIONS.length]}`);
  }
  const fichier = path.join(modules, pathname);
  if (!fs.statSync(fichier, { throwIfNoEntry: false })?.isFile()) return res.writeHead(404).end();
  res.setHeader("Content-Type", TYPES[path.extname(fichier)] ?? "application/octet-stream");
  fs.createReadStream(fichier).pipe(res);
});
await new Promise((ok) => serveur.listen(0, "127.0.0.1", ok));
const HOTES = `MAP *.test 127.0.0.1:${serveur.address().port}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1`;

const COMPTE = WINDOWS ? {} : { uid: 65534, gid: 65534 };

/** Tous les processus : [pid, parent, octets]. Sous Linux, la mémoire n'est lue que pour les nôtres. */
function processus() {
  if (WINDOWS) {
    const commande =
      "Get-CimInstance Win32_PerfRawData_PerfProc_Process | ForEach-Object { \"$($_.IDProcess) $($_.CreatingProcessID) $($_.WorkingSetPrivate)\" }";
    const texte = execFileSync("powershell", ["-NoProfile", "-Command", commande], { encoding: "utf8" });
    return texte.trim().split(/\r?\n/).map((l) => l.split(" ").map(Number));
  }
  return fs.readdirSync("/proc").filter((p) => /^\d+$/.test(p)).flatMap((p) => {
    try {
      const etat = fs.readFileSync(`/proc/${p}/stat`, "utf8");
      return [[Number(p), Number(etat.slice(etat.lastIndexOf(")") + 2).split(" ")[1]), null]];
    } catch {
      return []; // Processus fini entre-temps.
    }
  });
}

function memoire(racine) {
  const tous = processus();
  const notres = new Set([racine]);
  for (let avant = 0; avant !== notres.size; ) {
    avant = notres.size;
    for (const [pid, parent] of tous) if (notres.has(parent)) notres.add(pid);
  }
  let total = 0;
  for (const [pid, , octets] of tous.filter((p) => notres.has(p[0]))) {
    total += octets ?? 1024 * Number(fs.readFileSync(`/proc/${pid}/smaps_rollup`, "utf8").match(/^Pss:\s+(\d+)/m)[1]);
  }
  return `${Math.round(total / 2 ** 20)} Mo, ${notres.size} processus`;
}

async function mesurer(nom, adresses) {
  const donnees = temporaire();
  if (!WINDOWS) fs.chownSync(donnees, COMPTE.uid, COMPTE.gid);
  const env = { HOME: donnees };
  const port = await portLibre();
  let p;
  if (chrome) {
    const options = [`--user-data-dir=${donnees}`, "--no-first-run", "--no-default-browser-check", `--remote-debugging-port=${port}`, `--host-resolver-rules=${HOTES}`];
    p = spawn(chrome, options, { stdio: "ignore", env: { ...process.env, ...env }, ...COMPTE });
    p.fini = new Promise((ok) => p.on("exit", ok));
  } else {
    // Ouverts par un autre programme, ces sites partiraient sous Tor.
    fs.writeFileSync(path.join(donnees, "reglages.txt"), adresses.map((a) => `autorise=${new URL(a).hostname}\n`).join(""));
    p = lancer(premier, [`--donnees=${donnees}`], { ...env, NAVIGUATEUR_PORT_ESSAIS: String(port), NAVIGUATEUR_ESSAI_HOTES: HOTES }, COMPTE);
  }
  const demander = async (chemin, options) => (await fetch(`http://127.0.0.1:${port}/json/${chemin}`, options)).json();
  await jusqua("démarrage", () => demander("list"));
  for (const adresse of adresses) {
    if (chrome) await demander(`new?${encodeURIComponent(adresse)}`, { method: "PUT" });
    else await lancer(premier, [`--donnees=${donnees}`, adresse], env, COMPTE).fini;
    const cible = await jusqua(adresse, async () => (await demander("list")).find((c) => c.url === adresse));
    const page = await relier(cible);
    await jusqua(`application prête : ${adresse}`, () => page.evaluer("pret === 1"));
    page.fermer();
  }
  await attendre(REPOS);
  const eveilles = (await demander("list")).filter((c) => adresses.includes(c.url)).length;
  console.log(`${nom} : ${memoire(p.pid)}, ${eveilles} onglet(s) éveillé(s) sur ${adresses.length}`);
  p.kill();
  await p.fini;
}

assert(fs.existsSync(modules), `applications absentes : ${modules}`);
await mesurer("Accueil", []);
await mesurer(`${N} sites`, Array.from({ length: N }, (_, i) => `http://site${i}.test/p${i}`));
await mesurer(`${N} onglets du même site`, Array.from({ length: N }, (_, i) => `http://site.test/p${i}`));
process.exit(0);
