// Essais de bout en bout, sans dépendance (Node 22 ou plus).
//   node tests-e2e/essais.mjs DOSSIER_ESSAIS [DOSSIER_DISTRIBUE]
//   node tests-e2e/essais.mjs --refus DOSSIER   (sur une machine sans sandbox utilisable)
// DOSSIER_ESSAIS est un paquet compilé avec `--features essais`, l'autre est la version distribuée.
import assert from "node:assert/strict";
import http from "node:http";
import { setTimeout as attendre } from "node:timers/promises";
import { DELAI, Session, WINDOWS, executer, jusqua, lancer, portLibre, portOuvert, rendusConfines, temporaire } from "./outils.mjs";

const essais = [];
const essai = (nom, corps) => essais.push([nom, corps]);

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

  essai("un traqueur est bloqué dans Comptes et dans Éphémère", async () => {
    const s = await Session.ouvrir(premier, temporaire(), `${SITE}/comptes`, `${SITE}/ephemere`);
    for (const adresse of [`${SITE}/comptes`, `${SITE}/ephemere`]) {
      const page = await s.page(adresse);
      await page.envoyer("Network.enable");
      await page.evaluer("fetch('http://b.scorecardresearch.com/x', { mode: 'no-cors' }).catch(() => 0)");
      const echec = await jusqua("échec de la requête", () => page.evenements.find((e) => e.method === "Network.loadingFailed"));
      // Tout autre code voudrait dire que la requête est partie.
      assert.equal(echec.params.errorText, "net::ERR_ABORTED", adresse);
    }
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

await executer(essais, 3);
