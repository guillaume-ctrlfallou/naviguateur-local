// Outils communs aux essais : lancer le navigateur et le piloter par le port de débogage.
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as attendre } from "node:timers/promises";

export const WINDOWS = process.platform === "win32";
export const DELAI = 30_000;

export async function jusqua(description, condition, delai = DELAI) {
  const fin = Date.now() + delai;
  let erreur;
  while (Date.now() < fin) {
    try {
      const valeur = await condition();
      if (valeur) return valeur;
    } catch (e) {
      erreur = e;
    }
    await attendre(200);
  }
  throw new Error(`Délai dépassé : ${description}${erreur ? ` (${erreur.message})` : ""}`);
}

export const portLibre = () =>
  new Promise((ok) => {
    const s = net.createServer().listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => ok(port));
    });
  });

export const portOuvert = (port) =>
  new Promise((ok) => {
    const s = net.connect(port, "127.0.0.1");
    s.on("connect", () => (s.destroy(), ok(true)));
    s.on("error", () => ok(false));
  });

/** Proxy SOCKS5 qui envoie tout vers le port local `vrai`. `demandes` : « type hôte:port ». */
export async function proxy(vrai) {
  const demandes = [];
  const ouvertes = new Set();
  const s = net.createServer((c) => {
    ouvertes.add(c);
    c.on("error", () => {}).on("close", () => ouvertes.delete(c));
    c.once("data", () => {
      c.write(Buffer.from([5, 0]));
      c.once("data", (d) => {
        const nom = d[3] === 3;
        const hote = nom ? d.subarray(5, 5 + d[4]).toString() : d[3] === 1 ? [...d.subarray(4, 8)].join(".") : "ipv6";
        const port = d.readUInt16BE(d.length - 2);
        demandes.push(`${nom ? "nom" : "ip"} ${hote}:${port}`);
        const vers = net.connect(vrai, "127.0.0.1", () => {
          c.write(Buffer.from([5, 0, 0, 1, 0, 0, 0, 0, 0, 0]));
          c.pipe(vers).pipe(c);
        });
        vers.on("error", () => c.destroy());
        c.on("close", () => vers.destroy());
      });
    });
  });
  await new Promise((ok) => s.listen(0, "127.0.0.1", ok));
  return { port: s.address().port, demandes, couper: () => (s.close(), ouvertes.forEach((c) => c.destroy())) };
}

/** Clic réel : seul un geste de l'utilisateur compte comme un clic. */
export async function cliquer(page) {
  await page.evaluer("document.getElementById('lien').style = 'position:fixed;inset:0;z-index:9'; 0");
  await page.evaluer("new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(() => ok(0))))");
  for (const type of ["mousePressed", "mouseReleased"]) {
    await page.envoyer("Input.dispatchMouseEvent", { type, x: 50, y: 50, button: "left", clickCount: 1 });
  }
}

export const lances = [];

export function lancer(dossier, args, env = {}, options = {}) {
  const exe = path.join(path.resolve(dossier), WINDOWS ? "naviguateur.exe" : "naviguateur");
  const p = spawn(exe, args, { env: { ...process.env, ...env }, stdio: ["ignore", "inherit", "pipe"], ...options });
  p.erreurs = "";
  p.stderr.on("data", (d) => (p.erreurs += String(d).replace(/^.*ERROR:dbus.*\n/gm, "")));
  lances.push(p);
  p.fini = new Promise((ok) => p.on("exit", (code, signal) => ok({ code, signal })));
  return p;
}

/** Client minimal du protocole de débogage, relié à une page. */
export async function relier(cible) {
  const ws = new WebSocket(cible.webSocketDebuggerUrl);
  await new Promise((ok, ko) => ((ws.onopen = ok), (ws.onerror = ko)));
  let id = 0;
  const attente = new Map();
  const evenements = [];
  ws.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    if (m.method) evenements.push(m);
    else attente.get(m.id)?.(m);
  };
  // Un onglet qui se ferme ne répond plus : sans ceci, l'essai attendrait pour toujours.
  ws.onclose = () => attente.forEach((repondre) => repondre({ error: { message: "page fermée" } }));
  const envoyer = (method, params = {}) =>
    new Promise((ok, ko) => {
      attente.set(++id, (m) => (m.error ? ko(new Error(m.error.message)) : ok(m.result)));
      ws.send(JSON.stringify({ id, method, params }));
    });
  return {
    envoyer,
    evenements,
    fermer: () => ws.close(),
    async evaluer(expression, userGesture = false) {
      const r = await envoyer("Runtime.evaluate", { expression, userGesture, awaitPromise: true, returnByValue: true });
      assert(!r.exceptionDetails, JSON.stringify(r.exceptionDetails));
      return r.result.value;
    },
  };
}

export class Session {
  static async ouvrir(dossier, donnees, url, ephemere, autres = {}) {
    const s = new Session();
    s.port = await portLibre();
    const env = { NAVIGUATEUR_PORT_ESSAIS: String(s.port), ...autres };
    if (ephemere) env.NAVIGUATEUR_ESSAI_EPHEMERE = ephemere;
    s.processus = lancer(dossier, [`--donnees=${donnees}`, ...(url ? [url] : [])], env);
    await jusqua("démarrage", () => s.pages()).catch((e) => {
      throw new Error(`${e.message}\n${s.processus.erreurs}`);
    });
    return s;
  }
  /** Fenêtre Tor. Avec `portSocks`, un faux proxy remplace le vrai service. */
  static async ouvrirTor(dossier, donnees, portSocks, url, env = {}) {
    const s = new Session();
    s.port = await portLibre();
    s.processus = lancer(dossier, ["--espace=tor", `--donnees=${donnees}`, ...(url ? [url] : [])], {
      NAVIGUATEUR_PORT_ESSAIS_TOR: String(s.port),
      ...(portSocks && { NAVIGUATEUR_ESSAI_SOCKS: String(portSocks) }),
      ...env,
    });
    await jusqua("démarrage de la fenêtre Tor", () => s.pages());
    return s;
  }
  async pages() {
    const r = await fetch(`http://127.0.0.1:${this.port}/json/list`);
    return (await r.json()).filter((c) => c.type === "page");
  }
  async page(debut) {
    const cible = await jusqua(`page ${debut}`, async () => (await this.pages()).find((c) => c.url.startsWith(debut)));
    const page = await relier(cible);
    // La cible porte déjà la nouvelle adresse alors que l'ancien document est encore là.
    await jusqua(`chargement de ${debut}`, () =>
      page.evaluer(`location.href.startsWith(${JSON.stringify(debut)}) && document.readyState === 'complete'`),
    );
    return page;
  }
  /** Ferme chaque onglet, comme un utilisateur : le navigateur doit alors s'arrêter seul. */
  async quitter() {
    for (const cible of await this.pages()) {
      await fetch(`http://127.0.0.1:${this.port}/json/close/${cible.id}`);
    }
    const fin = await Promise.race([this.processus.fini, attendre(DELAI)]);
    // Un arrêt manqué est rare et vu seulement sous Windows : dire quel onglet restait.
    const restes = fin ? [] : await this.pages().catch((e) => [{ url: e.message }]);
    if (!fin) this.processus.kill();
    const message = `arrêt propre après le dernier onglet, restait : ${restes.map((c) => c.url)}`;
    assert.deepEqual(fin, { code: 0, signal: null }, message);
  }
}

/**
 * Preuve côté système (Linux). Les processus de rendu naissent d'un zygote confiné et gardent son
 * nom : on les reconnaît à leurs deux ancêtres zygotes. Chacun doit avoir un filtre seccomp.
 */
export function rendusConfines(pidPrincipal) {
  const lignes = execFileSync("ps", ["-eo", "pid=,ppid=,args=", "--width", "4000"], { encoding: "utf8" });
  const tous = [...lignes.matchAll(/^ *(\d+) +(\d+) (.*)$/gm)].map(([, pid, parent, args]) => ({ pid, parent, args }));
  const enfants = (parents) => tous.filter((p) => parents.some((q) => q.pid === p.parent));
  const premiers = enfants([{ pid: String(pidPrincipal) }]);
  assert(!premiers.some((p) => /--no-sandbox/.test(p.args)), "aucun processus lancé avec --no-sandbox");
  const zygotes = premiers.filter((p) => /--type=zygote/.test(p.args) && !/--no-zygote-sandbox/.test(p.args));
  const rendus = enfants(enfants(zygotes));
  for (const { pid } of rendus) {
    assert.match(fs.readFileSync(`/proc/${pid}/status`, "utf8"), /^Seccomp:\s+2$/m, `seccomp actif pour ${pid}`);
  }
  return rendus.length;
}

export const temporaire = () => fs.mkdtempSync(path.join(os.tmpdir(), "naviguateur-"));

/** Vrai clavier et vrai écran sous Windows : voir `clavier.ps1`. */
export const clavier = (...args) =>
  execFileSync("pwsh", ["-NoProfile", "-Command", `& '${path.join(import.meta.dirname, "clavier.ps1")}' ${args.map(citer).join(" ")}`], {
    encoding: "utf8",
  }).trim();
const citer = (a) => (/^-/.test(a) ? a : a.split(",").map((t) => `'${t.replaceAll("'", "''")}'`).join());

/** Chaque essai a son port et son dossier de données : plusieurs peuvent tourner à la fois. `seuls` passe ensuite, un par un. */
export async function executer(essais, enParallele, seuls = []) {
  let echecs = 0;
  const ouvrier = async (file) => {
    for (const [nom, corps] of file) {
      try {
        const limite = attendre(120_000).then(() => {
          throw new Error("essai bloqué depuis 2 minutes");
        });
        await Promise.race([corps(), limite]);
        console.log(`ok   ${nom}`);
      } catch (e) {
        echecs++;
        console.log(`ÉCHEC ${nom}\n${e.stack}`);
      }
    }
  };
  const file = essais[Symbol.iterator]();
  await Promise.all(Array.from({ length: enParallele }, () => ouvrier(file)));
  await ouvrier(seuls);
  if (echecs) for (const p of lances) console.log(`--- journal du processus ${p.pid}\n${p.erreurs.slice(-3000)}`);
  for (const p of lances) p.kill("SIGKILL");
  process.exit(echecs ? 1 : 0);
}
