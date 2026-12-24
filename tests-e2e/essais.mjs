// Essais de bout en bout, sans dépendance (Node 22 ou plus).
//   node tests-e2e/essais.mjs DOSSIER_ESSAIS [DOSSIER_DISTRIBUE]
//   node tests-e2e/essais.mjs --refus DOSSIER   (sur une machine sans sandbox utilisable)
// DOSSIER_ESSAIS est un paquet compilé avec `--features essais`, l'autre est la version distribuée.
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as attendre } from "node:timers/promises";

const WINDOWS = process.platform === "win32";
const DELAI = 30_000;

async function jusqua(description, condition, delai = DELAI) {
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

const portLibre = () =>
  new Promise((ok) => {
    const s = net.createServer().listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => ok(port));
    });
  });

const portOuvert = (port) =>
  new Promise((ok) => {
    const s = net.connect(port, "127.0.0.1");
    s.on("connect", () => (s.destroy(), ok(true)));
    s.on("error", () => ok(false));
  });

const lances = [];

function lancer(dossier, args, env = {}) {
  const exe = path.join(path.resolve(dossier), WINDOWS ? "naviguateur.exe" : "naviguateur");
  const p = spawn(exe, args, { env: { ...process.env, ...env }, stdio: ["ignore", "inherit", "pipe"] });
  p.erreurs = "";
  p.stderr.on("data", (d) => (p.erreurs += String(d).replace(/^.*ERROR:dbus.*\n/gm, "")));
  lances.push(p);
  p.fini = new Promise((ok) => p.on("exit", (code, signal) => ok({ code, signal })));
  return p;
}

/** Client minimal du protocole de débogage, relié à une page. */
async function relier(cible) {
  const ws = new WebSocket(cible.webSocketDebuggerUrl);
  await new Promise((ok, ko) => ((ws.onopen = ok), (ws.onerror = ko)));
  let id = 0;
  const attente = new Map();
  ws.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    attente.get(m.id)?.(m);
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
    fermer: () => ws.close(),
    async evaluer(expression, userGesture = false) {
      const r = await envoyer("Runtime.evaluate", { expression, userGesture, awaitPromise: true, returnByValue: true });
      assert(!r.exceptionDetails, JSON.stringify(r.exceptionDetails));
      return r.result.value;
    },
  };
}

class Session {
  static async ouvrir(dossier, donnees, url, ephemere) {
    const s = new Session();
    s.port = await portLibre();
    const env = { NAVIGUATEUR_PORT_ESSAIS: String(s.port) };
    if (ephemere) env.NAVIGUATEUR_ESSAI_EPHEMERE = ephemere;
    s.processus = lancer(dossier, [`--donnees=${donnees}`, ...(url ? [url] : [])], env);
    await jusqua("démarrage", () => s.pages()).catch((e) => {
      throw new Error(`${e.message}\n${s.processus.erreurs}`);
    });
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
    if (!fin) this.processus.kill();
    assert.deepEqual(fin, { code: 0, signal: null }, "arrêt propre après le dernier onglet");
  }
}

/**
 * Preuve côté système (Linux). Les processus de rendu naissent d'un zygote confiné et gardent son
 * nom : on les reconnaît à leurs deux ancêtres zygotes. Chacun doit avoir un filtre seccomp.
 */
function rendusConfines(pidPrincipal) {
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

const essais = [];
const essai = (nom, corps) => essais.push([nom, corps]);
const temporaire = () => fs.mkdtempSync(path.join(os.tmpdir(), "naviguateur-"));

const serveur = http.createServer((req, res) => {
  if (req.url === "/pose") res.setHeader("Set-Cookie", "session=oui; Max-Age=3600; SameSite=Lax");
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  res.end(`<title>Essai</title><p>${req.headers.cookie ?? "aucun cookie"}`);
});
await new Promise((ok) => serveur.listen(0, "127.0.0.1", ok));
const SITE = `http://127.0.0.1:${serveur.address().port}`;

const [premier, second] = process.argv.slice(2);

if (premier === "--refus") {
  essai("sans sandbox utilisable, le navigateur refuse de démarrer", async () => {
    const p = lancer(second, [`--donnees=${temporaire()}`, `${SITE}/refus`]);
    const fin = await Promise.race([p.fini, attendre(DELAI)]);
    if (!fin) p.kill();
    assert(fin && fin.code !== 0, `arrêt attendu, obtenu ${JSON.stringify(fin)}`);
    assert.match(p.erreurs, /sandbox/i);
  });
} else {
  essai("le hub s'ouvre, sans script, et un site ne peut pas l'atteindre", async () => {
    const s = await Session.ouvrir(premier, temporaire());
    const hub = await s.page("naviguateur://hub/");
    assert.match(await hub.evaluer("document.body.innerText"), /Connecter Google/);
    assert.equal(await hub.evaluer("document.scripts.length"), 0);
    await hub.envoyer("Page.navigate", { url: `${SITE}/` });
    const site = await s.page(SITE);
    await site.evaluer("location.href = 'naviguateur://hub/'", true);
    await attendre(1000);
    assert((await s.pages()).every((c) => c.url.startsWith(SITE)), "navigation vers le hub refusée");
    await s.quitter();
  });

  essai("sandbox active et identité du moteur sans imitation", async () => {
    const s = await Session.ouvrir(premier, temporaire(), `${SITE}/`);
    const page = await s.page(SITE);
    if (!WINDOWS) assert(rendusConfines(s.processus.pid) > 0, "au moins un processus de rendu");
    const marques = await page.evaluer("navigator.userAgentData?.brands.map(b => b.brand).join() ?? ''");
    assert.doesNotMatch(marques, /Google Chrome/);
    console.log(`  identité : ${await page.evaluer("navigator.userAgent")} | ${marques}`);
    await page.envoyer("Page.navigate", { url: "chrome://sandbox" });
    const etat = await s.page("chrome://sandbox");
    let texte;
    if (WINDOWS) {
      // Un processus de rendu qui démarre n'a pas encore sa politique : on relit, sans rien tolérer de durable.
      await jusqua("tous les processus de rendu confinés", async () => {
        await etat.envoyer("Page.reload");
        await attendre(1000);
        texte = (await etat.evaluer("document.body.innerText")).split("features:")[0];
        const rendus = texte.match(/^.*\tRenderer\t.*$/gm) ?? [];
        return rendus.length > 0 && rendus.every((r) => /Untrusted/.test(r) && !/Not Sandboxed/.test(r));
      }).catch((e) => {
        throw new Error(`${e.message}\n${texte}`);
      });
    } else {
      texte = await jusqua("état de la sandbox", () => etat.evaluer("document.body.innerText"));
      assert.match(texte, /You are adequately sandboxed/);
    }
    console.log(texte.replace(/^/gm, "    "));
    await s.quitter();
  });

  essai("Comptes et Éphémère ne partagent rien ; seul Comptes survit au redémarrage", async () => {
    const donnees = temporaire();
    let s = await Session.ouvrir(premier, donnees, `${SITE}/pose`, `${SITE}/ephemere`);
    let comptes = await s.page(`${SITE}/pose`);
    let ephemere = await s.page(`${SITE}/ephemere`);
    await comptes.evaluer("localStorage.setItem('cle', 'comptes')");
    assert.equal(await ephemere.evaluer("document.cookie + (localStorage.getItem('cle') ?? '')"), "");
    await ephemere.evaluer("document.cookie = 'secret=1; Max-Age=3600'; localStorage.setItem('cle', 'ephemere')");
    assert.equal(await comptes.evaluer("document.cookie + localStorage.getItem('cle')"), "session=ouicomptes");
    await s.quitter();

    s = await Session.ouvrir(premier, donnees, `${SITE}/retour`, `${SITE}/ephemere`);
    comptes = await s.page(`${SITE}/retour`);
    ephemere = await s.page(`${SITE}/ephemere`);
    assert.equal(await comptes.evaluer("document.cookie + localStorage.getItem('cle')"), "session=ouicomptes");
    assert.equal(await ephemere.evaluer("document.cookie + (localStorage.getItem('cle') ?? '')"), "");
    await s.quitter();
  });

  essai("une pop-up sans clic est bloquée, avec clic elle devient un onglet relié", async () => {
    const s = await Session.ouvrir(premier, temporaire(), `${SITE}/`);
    const page = await s.page(SITE);
    await page.evaluer(`window.open('${SITE}/sauvage'); 0`);
    await attendre(1000);
    assert.equal((await s.pages()).length, 1);
    await page.evaluer(`window.open('${SITE}/voulue', '', 'width=400,height=400'); 0`, true);
    const popup = await s.page(`${SITE}/voulue`);
    assert.equal(await popup.evaluer("window.opener !== null"), true);
    await popup.evaluer("window.close()").catch(() => {});
    await jusqua("fermeture de la pop-up", async () => (await s.pages()).length === 1);
    await s.quitter();
  });

  essai("un Ctrl+clic ouvre un onglet sans perdre l'origine du lien", async () => {
    const s = await Session.ouvrir(premier, temporaire(), `${SITE}/`);
    const page = await s.page(SITE);
    const cible = SITE.replace("127.0.0.1", "localhost") + "/lien";
    const recue = new Promise((ok) => serveur.on("request", (req) => req.url === "/lien" && ok(req.headers)));
    await page.evaluer(`document.body.innerHTML = '<a href="${cible}" style="position:fixed;inset:0">lien</a>'; 0`);
    // Un clic envoyé avant l'affichage du lien se perd.
    await page.evaluer("new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(() => ok(0))))");
    for (const type of ["mousePressed", "mouseReleased"]) {
      await page.envoyer("Input.dispatchMouseEvent", { type, x: 50, y: 50, button: "left", clickCount: 1, modifiers: 2 });
    }
    const entetes = await Promise.race([recue, attendre(DELAI)]);
    // « none » voudrait dire adresse tapée : le site recevrait ses cookies SameSite=Strict.
    assert.equal(entetes?.["sec-fetch-site"], "cross-site");
    assert.equal(entetes.referer, undefined);
    await s.page(cible);
    assert.equal((await s.pages()).length, 2);
    await s.quitter();
  });

  essai("une deuxième instance ouvre un onglet dans la première", async () => {
    const donnees = temporaire();
    const s = await Session.ouvrir(premier, donnees, `${SITE}/un`);
    const autre = lancer(premier, [`--donnees=${donnees}`, `${SITE}/deux`]);
    await s.page(`${SITE}/deux`);
    await autre.fini;
    await s.quitter();
  });

  if (second) {
    essai("la version distribuée ignore les options dangereuses", async () => {
      const port = await portLibre();
      let visites = 0;
      serveur.on("request", (req) => (visites += req.url === "/distribue"));
      const p = lancer(
        second,
        [`--donnees=${temporaire()}`, "--no-sandbox", `--remote-debugging-port=${port}`, `${SITE}/distribue`],
        { NAVIGUATEUR_PORT_ESSAIS: String(port) },
      );
      await jusqua("page chargée", () => visites > 0);
      await attendre(2000);
      assert.equal(await portOuvert(port), false, "aucun port de débogage");
      if (!WINDOWS) assert(rendusConfines(p.pid) > 0);
      p.kill();
      await p.fini;
    });
  }
}

// Chaque essai a son port et son dossier de données : trois à la fois.
let echecs = 0;
const file = essais[Symbol.iterator]();
const ouvrier = async () => {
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
await Promise.all([ouvrier(), ouvrier(), ouvrier()]);
if (echecs) for (const p of lances) console.log(`--- journal du processus ${p.pid}\n${p.erreurs.slice(-3000)}`);
for (const p of lances) p.kill("SIGKILL");
process.exit(echecs ? 1 : 0);
