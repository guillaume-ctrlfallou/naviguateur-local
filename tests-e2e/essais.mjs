// Essais de bout en bout, sans dépendance (Node 22 ou plus).
//   node tests-e2e/essais.mjs DOSSIER_ESSAIS [DOSSIER_DISTRIBUE]
//   node tests-e2e/essais.mjs --refus DOSSIER   (sur une machine sans sandbox utilisable)
// DOSSIER_ESSAIS est un paquet compilé avec `--features essais`, l'autre est la version distribuée.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { setTimeout as attendre } from "node:timers/promises";
import { DELAI, Session, WINDOWS, clavier, cliquer as cliquerLien, executer, jusqua, lancer, lances, portLibre, portOuvert, proxy, relier, rendusConfines, temporaire } from "./outils.mjs";
import { Publication } from "./tuf.mjs";

const essais = [];
// Ceux qui demandent le clavier, passés un par un.
const seuls = [];
const TOUCHES = { "ctrl+t": "^t", "ctrl+shift+l": "^+l", "ctrl+shift+s": "^+s", "ctrl+Tab": "^{TAB}", Tab: "{TAB}", Return: "{ENTER}", Down: "{DOWN}", Escape: "{ESC}", "ctrl+l": "^l", "alt+Left": "%{LEFT}", "alt+Right": "%{RIGHT}" };
const essai = (nom, corps) => essais.push([nom, corps]);

const serveur = http.createServer((req, res) => {
  if (req.url.startsWith("/renvoi-")) {
    res.writeHead(Number(req.url.slice(8)), { Location: "naviguateur://historique/" }).end();
    return;
  }
  if (req.url === "/hub-307") {
    res.writeHead(307, { Location: "naviguateur://hub/" }).end();
    return;
  }
  if (req.url === "/vers-piege") {
    res.writeHead(302, { Location: `http://faux.piege.localhost:${serveur.address().port}/` }).end();
    return;
  }
  if (req.url === "/liste") {
    res.end("piege.localhost\n" + Array.from({ length: 100_000 }, (_, i) => `n${i}.invalid\n`).join(""));
    return;
  }
  if (req.url === "/vers-direct") {
    res.writeHead(302, { Location: `${SITE}/direct-seul` }).end();
    return;
  }
  if (req.url === "/pose") res.setHeader("Set-Cookie", "session=oui; Max-Age=3600; SameSite=Lax");
  if (req.url.startsWith("/fichier")) res.setHeader("Content-Disposition", `attachment; filename=${path.basename(req.url)}.bin`);
  res.setHeader("Content-Type", "text/html; charset=utf-8");
  if (req.url.startsWith("/long")) return res.end("<title>Longue</title><p style='height:5000px'>");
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
  essai("le hub s'ouvre, avec le seul script du fond, et un site ne peut pas l'atteindre", async () => {
    const s = await Session.ouvrir(premier, temporaire());
    const hub = await s.page("naviguateur://hub/");
    assert(await hub.evaluer("!!document.querySelector('form[role=search] input[name=q]')"), "barre de recherche au centre");
    assert.doesNotMatch(await hub.evaluer("document.body.innerText"), /Connecter Google/);
    assert.equal(await hub.evaluer("document.scripts.length"), 1);
    await hub.envoyer("Page.navigate", { url: `${SITE}/` });
    const site = await s.page(SITE);
    await site.evaluer("location.href = 'naviguateur://hub/'", true);
    await attendre(1000);
    assert((await s.pages()).every((c) => c.url.startsWith(SITE)), "navigation vers le hub refusée");
    await s.quitter();
  });

  // Échoue si `grille.js` change sans son empreinte dans `pages.rs` : la CSP refuse alors le script.
  essai("le fond des pages internes s'allume sous la souris, et aucun autre script n'y tourne", async () => {
    const s = await Session.ouvrir(premier, temporaire());
    let page = await s.page("naviguateur://hub/");
    assert(await page.evaluer("!!document.querySelector('header a[href=\"https://accounts.google.com/\"]')"), "bouton de connexion du hub");
    for (const url of ["naviguateur://hub/", "naviguateur://reglages/"]) {
      await page.envoyer("Page.navigate", { url });
      page = await s.page(url);
      assert.equal(await page.evaluer("typeof organicGrid"), "function", `script du fond accepté sur ${url}`);
      // Sans souris sur la machine d'essai, le fond reste volontairement éteint.
      if (await page.evaluer("matchMedia('(hover:hover)').matches && !matchMedia('(prefers-reduced-motion:reduce)').matches")) {
        let x = 100;
        await jusqua(`fond allumé sur ${url}`, async () => {
          await page.envoyer("Page.bringToFront");
          await page.envoyer("Input.dispatchMouseEvent", { type: "mouseMoved", x: (x = (x + 40) % 400), y: 120 });
          return page.evaluer("(() => { const c = document.querySelector('.grille canvas'); return c.getContext('2d').getImageData(0, 0, c.width, c.height).data.some(Boolean); })()");
        });
      } else console.log("  fond non allumé : ni souris ni animations sur cette machine");
      const intrus = await page.evaluer(`(() => { const s = document.createElement("script"); s.textContent = "window.intrus = 1"; document.body.append(s);
        const b = document.createElement("b"); b.setAttribute("onclick", "window.intrus = 2"); document.body.append(b); b.click(); return window.intrus ?? "aucun"; })()`);
      assert.equal(intrus, "aucun", `script ajouté refusé sur ${url}`);
    }
    await s.quitter();
  });

  essai("la recherche du hub ouvre une adresse locale en direct", async () => {
    const s = await Session.ouvrir(premier, temporaire());
    const hub = await s.page("naviguateur://hub/");
    await hub.evaluer(`const f = document.querySelector("form[role=search]"); f.querySelector("[name=q]").value = "${SITE}/cherche"; f.requestSubmit(); 0`, true);
    await s.page(`${SITE}/cherche`);
    await s.quitter();
  });

  essai("le tableau de bord du hub ajoute et retire un site, et un site web ne peut pas y poster", async () => {
    const s = await Session.ouvrir(premier, temporaire());
    let hub = await s.page("naviguateur://hub/");
    const contient = (titre) =>
      jusqua(`hub avec « ${titre} »`, () => hub.evaluer(`document.readyState === "complete" && document.body.innerText.includes("${titre}")`));
    const ajouter = (titre, url) =>
      hub.evaluer(`const f = [...document.forms].find((f) => f.querySelector("[name=url]") && !f.querySelector("[value=retirer]"));
        f.querySelector("[name=titre]").value = "${titre}"; f.querySelector("[name=url]").value = "${url}";
        f.querySelector("[value=enregistrer]").click(); 0`, true);
    await ajouter("Gardien", `${SITE}/gardien`);
    await contient("Gardien");

    // La redirection 307 passe la barrière de Chromium : seul le jeton retient alors le formulaire.
    for (const action of ["naviguateur://hub/", "/hub-307"]) {
      const [onglet] = await s.pages();
      await (await relier(onglet)).envoyer("Page.navigate", { url: `${SITE}/attaque` });
      const site = await s.page(`${SITE}/attaque`);
      await site.evaluer(`document.body.innerHTML = '<form method="post"><input name="action" value="enregistrer"><input name="titre" value="Intrus">' +
        '<input name="url" value="${SITE}/intrus"><input name="tor" value="0"></form>';
        document.forms[0].action = "${action}"; document.forms[0].submit(); 0`, true).catch(() => {});
      await attendre(1000);
    }
    const [cible] = await s.pages();
    hub = await relier(cible);
    await hub.envoyer("Page.navigate", { url: "naviguateur://hub/" });
    hub = await s.page("naviguateur://hub/");
    await contient("Gardien");
    assert(!(await hub.evaluer("document.body.innerHTML")).includes("Intrus"), "rien d'ajouté par un site");

    // Un seul site ajouté : le bouton « retirer » le plus proche de son nom est le sien.
    await hub.evaluer(`const loin = (e) => { let n = 0; while (e && !e.textContent.includes("Gardien")) (e = e.parentElement), n++; return n; };
      [...document.querySelectorAll("button[value=retirer]")].sort((a, b) => loin(a) - loin(b))[0].click(); 0`, true);
    await jusqua("site retiré", () => hub.evaluer(`document.readyState === "complete" && !document.body.innerText.includes("Gardien")`));
    await s.quitter();
  });

  essai("un groupe gardé revient en veille au démarrage, sans rien charger", async () => {
    const donnees = temporaire();
    let s = await Session.ouvrir(premier, donnees);
    await s.page("naviguateur://hub/");
    await s.quitter();

    const { DatabaseSync } = await import("node:sqlite");
    const base = new DatabaseSync(path.join(donnees, "navigation.sqlite"));
    base.exec(`INSERT INTO groupes (id, nom, couleur) VALUES (1, 'Essai', 0);
      INSERT INTO onglets_groupes (id, groupe, url, titre, direct) VALUES (1, 1, '${SITE}/groupe-un', 'Un', 1), (2, 1, '${SITE}/groupe-deux', 'Deux', 1);`);
    base.close();

    const demandes = [];
    const noter = (req) => req.url.startsWith("/groupe-") && demandes.push(req.url);
    serveur.on("request", noter);
    s = await Session.ouvrir(premier, donnees);
    await s.page("naviguateur://hub/");
    await attendre(3000);
    assert.deepEqual(demandes, [], "aucun onglet du groupe n'est chargé");
    assert.equal((await s.pages()).length, 1);
    const gardes = new DatabaseSync(path.join(donnees, "navigation.sqlite"), { readOnly: true });
    assert.equal(gardes.prepare("SELECT count(*) AS n FROM onglets_groupes").get().n, 2, "le groupe est toujours gardé");
    gardes.close();
    // Fermer l'accueil réveille un onglet du groupe : la preuve qu'il avait bien été rouvert.
    // Chaque fermeture peut en réveiller un autre : on ferme jusqu'à l'arrêt.
    let fin;
    s.processus.fini.then((f) => (fin = f));
    await jusqua("arrêt après le dernier onglet", async () => {
      for (const c of fin ? [] : await s.pages()) await fetch(`http://127.0.0.1:${s.port}/json/close/${c.id}`);
      return fin;
    });
    assert.deepEqual(fin, { code: 0, signal: null });
    assert(demandes.length > 0, "le groupe gardé n'a pas été rouvert");
    serveur.off("request", noter);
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

  // L'extension est installée par le port de débogage : la boutique n'est pas joignable partout.
  const installer = async (s) => {
    const adresse = (chemin) => `http://127.0.0.1:${s.port}/json/${chemin}`;
    const moteur = await relier(await (await fetch(adresse("version"))).json());
    // Une copie : Chromium y écrit ses règles compilées.
    const copie = temporaire();
    fs.cpSync(path.join(import.meta.dirname, "extension"), copie, { recursive: true });
    await moteur.envoyer("Extensions.loadUnpacked", { path: copie });
    moteur.fermer();
    const cibles = async () => (await fetch(adresse("list"))).json();
    const cible = await jusqua("extension lancée", async () => (await cibles()).find((c) => c.url.endsWith("/service.js")));
    const service = await relier(cible);
    // La cible existe avant que Chromium y ajoute les API d'extension.
    await jusqua("API d'extension", () => service.evaluer("typeof chrome === 'object' && !!chrome.windows"));
    return { cibles, service };
  };
  const touchee = (page) => page.evaluer("document.documentElement.dataset.extension === 'oui'");
  const interdit = (page) => page.evaluer("fetch('/interdit').then(() => false, () => true)");

  essai("une extension agit dans Comptes, mais ni dans Éphémère, ni sous Tor, ni sur les pages internes", async () => {
    const donnees = temporaire();
    const s = await Session.ouvrir(premier, donnees, undefined, `${SITE}/ephemere`);
    const { service } = await installer(s);
    await lancer(premier, [`--donnees=${donnees}`, `${SITE}/comptes`]).fini;
    const comptes = await s.page(`${SITE}/comptes`);
    assert.deepEqual([await touchee(comptes), await interdit(comptes)], [true, true]);
    const ephemere = await s.page(`${SITE}/ephemere`);
    await ephemere.evaluer("location.reload(); 0");
    await attendre(1000);
    assert.deepEqual([await touchee(ephemere), await interdit(ephemere)], [false, false]);

    const p = await proxy(serveur.address().port);
    const tor = await Session.ouvrirTor(premier, donnees, p.port, "http://exemple.example/");
    const cachee = await tor.page("http://exemple.example/");
    assert.deepEqual([await touchee(cachee), await interdit(cachee)], [false, false]);
    tor.processus.kill();

    // Ce qu'une extension voit : les pages de Comptes, sans pouvoir lire le hub ni le coffre.
    const vues = JSON.parse(
      await service.evaluer(`(async () => {
        const cibles = (await chrome.debugger.getTargets()).filter((c) => c.type === "page");
        const lire = (cible) => chrome.debugger.attach(cible, "1.3").then(() => "lue", (e) => e.message);
        return JSON.stringify(await Promise.all(cibles.map(async (c) => [c.url, await lire({ targetId: c.id })])));
      })()`),
    );
    const hub = vues.find(([url]) => url.startsWith("naviguateur://hub/"));
    assert.match(hub[1], /^Cannot/, JSON.stringify(vues));
    assert(!vues.some(([url]) => url.includes("/ephemere") || url.includes("exemple.example")), JSON.stringify(vues));
    s.processus.kill();
  });

  essai("une fenêtre demandée par une extension devient un de nos onglets", async () => {
    const s = await Session.ouvrir(premier, temporaire(), `${SITE}/comptes`);
    await s.page(`${SITE}/comptes`);
    const { cibles, service } = await installer(s);
    await service.evaluer(`chrome.windows.create({ url: "${SITE}/demandee" }).then(() => 0)`);
    await s.page(`${SITE}/demandee`);
    await service.evaluer("chrome.windows.create({}).then(() => 0)").catch(() => {});
    await attendre(1000);
    const restes = (await cibles()).filter((c) => c.type !== "service_worker").map((c) => c.url);
    assert.deepEqual(restes.sort(), [`${SITE}/comptes`, `${SITE}/demandee`]);
    service.fermer();
    await s.quitter();
  });

  essai("un site signalé est arrêté, et s'ouvre seulement si l'utilisateur insiste", async () => {
    // Chromium résout tout `*.localhost` vers cette machine.
    const PIEGE = SITE.replace("127.0.0.1", "faux.piege.localhost");
    const donnees = temporaire();
    const env = { NAVIGUATEUR_ESSAI_DANGER: `${SITE}/liste` };
    let demandes = 0;
    const compter = (req) => (demandes += req.headers.host.includes("piege"));
    serveur.on("request", compter);
    const s = await Session.ouvrir(premier, donnees, `${SITE}/`, `${SITE}/ephemere`, env);
    await jusqua("liste téléchargée", () => fs.existsSync(path.join(donnees, "danger.txt")));
    await attendre(500);
    for (const depart of [`${SITE}/ephemere`, `${SITE}/`]) {
      const site = await s.page(depart);
      await site.evaluer(`location.href = '${SITE}/vers-piege'; 0`, true);
      const avis = await s.page("naviguateur://danger/");
      assert.match(await avis.evaluer("document.body.innerText"), /faux\.piege\.localhost/);
      assert.equal(await avis.evaluer("document.scripts.length"), 0);
      assert.equal(demandes, 0, "aucune requête au site signalé");
      if (depart.endsWith("ephemere")) await avis.envoyer("Page.navigate", { url: `${SITE}/fini` });
      else await avis.evaluer("document.querySelector('details a').click()", true);
    }
    const ouvert = await s.page(PIEGE);
    assert.match(await ouvert.evaluer("document.body.innerText"), /aucun cookie/);
    serveur.off("request", compter);
    await s.quitter();
    // Le port 1 ne répond pas : la fenêtre Tor avertit avec la liste du disque, sans réseau.
    const tor = await Session.ouvrirTor(premier, donnees, 1, PIEGE);
    const avis = await tor.page("naviguateur://danger/");
    assert.equal(await avis.evaluer("document.querySelector('a').href"), "naviguateur://tor/");
    await tor.quitter();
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

  essai("l'historique garde les pages de Comptes seulement, et s'efface", async () => {
    const donnees = temporaire();
    let s = await Session.ouvrir(premier, donnees, `${SITE}/visitee`, `${SITE}/passagere`);
    await s.page(`${SITE}/passagere`);
    let page = await s.page(`${SITE}/visitee`);
    await page.envoyer("Page.navigate", { url: "naviguateur://historique/" });
    page = await s.page("naviguateur://historique/");
    let texte = await page.evaluer("document.body.innerText");
    assert(texte.includes(`${SITE}/visitee`), texte);
    assert(!texte.includes("passagere"), texte);
    await s.quitter();
    // Rien de l'onglet éphémère ne doit rester sur le disque, base comprise.
    for (const f of fs.readdirSync(donnees, { recursive: true, withFileTypes: true })) {
      if (!f.isFile()) continue;
      const chemin = path.join(f.parentPath, f.name);
      assert(!fs.readFileSync(chemin).includes("/passagere"), `trace de l'onglet éphémère dans ${chemin}`);
    }

    s = await Session.ouvrir(premier, donnees, "naviguateur://historique/");
    page = await s.page("naviguateur://");
    if (!(await page.evaluer("location.href")).includes("historique")) {
      await page.envoyer("Page.navigate", { url: "naviguateur://historique/" });
      page = await s.page("naviguateur://historique/");
    }
    await page.evaluer("document.querySelector('button[value=tout]').click()", true);
    await jusqua("historique vide", async () => {
      page = await s.page("naviguateur://historique/");
      return !(await page.evaluer("document.body.innerText")).includes("/visitee");
    });
    await s.quitter();
    // Le cache HTTP, lui, garde les pages : seules les bases d'historique sont visées ici.
    for (const nom of fs.readdirSync(donnees, { recursive: true }).filter((f) => /navigation\.sqlite|History/.test(f))) {
      assert(!fs.readFileSync(path.join(donnees, nom)).includes("/visitee"), `trace de la visite dans ${nom}`);
    }
  });

  essai("un site ne peut ni lire ni commander les pages internes", async () => {
    const s = await Session.ouvrir(premier, temporaire(), `${SITE}/cible`);
    let page = await s.page(SITE);
    const lu = await page.evaluer(`fetch("naviguateur://historique/").then((r) => r.text()).catch(() => "refus")`);
    assert.equal(lu, "refus");
    await page.evaluer(`document.body.innerHTML = '<iframe src="naviguateur://historique/"></iframe>' +
      '<iframe name="cadre"></iframe><form method="post" action="naviguateur://historique/">' +
      '<input name="action" value="effacer"><input name="periode" value="tout"></form>';
      document.forms[0].target = "cadre"; document.forms[0].submit(); 0`, true);
    await attendre(1000);
    await page.evaluer(`document.forms[0].action = "/renvoi-307"; document.forms[0].submit(); 0`, true);
    await attendre(1000);
    await page.evaluer(`document.querySelector("iframe").src = "/renvoi-302"; 0`);
    await attendre(1000);
    const cadre = await page.evaluer(`(() => { try { return document.querySelector("iframe").contentDocument.body.innerText } catch { return "" } })()`);
    assert(!cadre.includes("Historique"));
    for (const action of ["naviguateur://historique/", "/renvoi-307"]) {
      page = await s.page(SITE);
      await page.evaluer(`document.body.innerHTML = '<form method="post"><input name="action" value="effacer"><input name="periode" value="tout"></form>';
        document.forms[0].action = "${action}"; document.forms[0].submit(); 0`, true).catch(() => {});
      await attendre(1000);
      const [cible] = await s.pages();
      page = await relier(cible);
      await page.envoyer("Page.navigate", { url: `${SITE}/suite` });
      await s.page(`${SITE}/suite`);
    }
    page = await s.page(SITE);
    await page.envoyer("Page.navigate", { url: "naviguateur://historique/" });
    page = await s.page("naviguateur://historique/");
    assert((await page.evaluer("document.body.innerText")).includes(`${SITE}/cible`), "l'historique n'a pas été effacé");
    await s.quitter();
  });

  essai("une autorisation est demandée, retenue pour ce site, et jamais accordée d'office", async () => {
    const donnees = temporaire();
    const etat = "navigator.permissions.query({ name: 'notifications' }).then((p) => p.state)";
    for (const [reponse, attendu] of [["bloquer", "denied"], ["autoriser", "granted"]]) {
      const dossier = path.join(donnees, reponse);
      let s = await Session.ouvrir(premier, dossier, `${SITE}/`, undefined, { NAVIGUATEUR_ESSAI_AUTORISATION: reponse });
      let page = await s.page(SITE);
      assert.equal(await page.evaluer(etat), "prompt");
      assert.equal(await page.evaluer("Notification.requestPermission()", true), attendu);
      assert.equal(await page.evaluer("navigator.mediaDevices?.getDisplayMedia({ video: true }).then(() => 'ok', (e) => e.name)", true), "NotAllowedError");
      await s.quitter();
      s = await Session.ouvrir(premier, dossier, `${SITE}/`);
      page = await s.page(SITE);
      assert.equal(await page.evaluer(etat), attendu);
      await s.quitter();
    }
  });

  essai("deux profils ne partagent rien, et un profil ouvert ne s'efface pas", async () => {
    const donnees = temporaire();
    const principal = await Session.ouvrir(premier, donnees);
    const hub = await principal.page("naviguateur://hub/");
    await lancer(premier, [`--donnees=${donnees}`, `${SITE}/pose`]).fini;
    await principal.page(SITE);
    await hub.evaluer("location.href = 'naviguateur://profils/'; 0");
    let page = await principal.page("naviguateur://profils/");
    await page.evaluer("nom.value = 'Travail'; document.querySelector('[value=creer]').click()");
    const dossier = path.join(donnees, "profils", "1");
    await jusqua("création du profil", () => fs.existsSync(path.join(dossier, "nom.txt")));
    // Après un formulaire, la page se réaffiche au lieu de rester blanche.
    await jusqua("retour à la liste", () => page.evaluer("document.body.innerText.includes('Travail')"));

    const travail = await Session.ouvrir(premier, dossier, `${SITE}/`);
    const autre = await travail.page(SITE);
    assert.match(await autre.evaluer("document.body.innerText"), /aucun cookie/);
    const texte = (p) => p.evaluer("document.querySelector('main')?.innerText");
    page.fermer();
    page = await principal.page("naviguateur://profils/");
    await page.envoyer("Network.enable");
    await page.evaluer("location.reload()");
    const recue = await jusqua("rechargement", () => page.evenements.find((e) => e.method === "Network.responseReceived"));
    assert.equal(recue.params.response.headers["Content-Security-Policy"], "frame-ancestors 'none'");
    await jusqua("profil vu ouvert", async () => /Ouvert dans une autre fenêtre/.test(await texte(page)));
    assert.equal(await page.evaluer("document.querySelector('[value=supprimer]')"), null);
    // Rouvrir un profil déjà ouvert lui ajoute un onglet, sans le relancer.
    const avant = (await travail.pages()).length;
    await page.evaluer("[...document.querySelectorAll('[value=ouvrir]')].at(-1).click()");
    await jusqua("onglet ajouté au profil", async () => (await travail.pages()).length === avant + 1);
    await travail.quitter();

    await page.evaluer("location.reload()");
    await jusqua("profil vu fermé", () => page.evaluer("document.querySelector('[value=supprimer]') !== null"));
    await page.evaluer("document.querySelector('[value=supprimer]').click()");
    await jusqua("profil effacé", () => fs.readdirSync(path.join(donnees, "profils")).length === 0);
    await principal.quitter();
  });

  // Authentificateur simulé : ne dit rien de Windows Hello ni du téléphone, à essayer sur un vrai PC.
  essai("une passkey se crée puis sert à se connecter", async () => {
    const s = await Session.ouvrir(premier, temporaire(), `${SITE.replace("127.0.0.1", "localhost")}/`);
    const page = await s.page("http://localhost");
    await page.envoyer("WebAuthn.enable");
    await page.envoyer("WebAuthn.addVirtualAuthenticator", {
      options: { protocol: "ctap2", transport: "internal", hasResidentKey: true, hasUserVerification: true, isUserVerified: true, hasPrf: true, ctap2Version: "ctap2_1" },
    });
    const commun = "challenge: new Uint8Array(32)";
    const creer = `navigator.credentials.create({ publicKey: { ${commun}, rp: { id: "localhost", name: "Essai" },
      user: { id: new Uint8Array(8), name: "essai", displayName: "essai" }, pubKeyCredParams: [{ type: "public-key", alg: -7 }],
      authenticatorSelection: { residentKey: "required", userVerification: "required" }, extensions: { prf: {} } } }).then((c) => c.id)`;
    // Chromium exige une page au premier plan : la fenêtre d'un autre essai peut la lui prendre.
    const devant = (js) => jusqua("passkey", async () => (await page.envoyer("Page.bringToFront"), page.evaluer(js, true)));
    const id = await devant(creer);
    const utiliser = `navigator.credentials.get({ publicKey: { ${commun}, rpId: "localhost" } }).then((c) => c.id)`;
    assert.equal(await devant(utiliser), id);
    // Windows Hello échoue sur l'extension PRF d'une passkey suggérée : elle est retirée là, et là seulement.
    const prf = (mediation) => devant(`navigator.credentials.get({ mediation: "${mediation}", publicKey: { ${commun}, rpId: "localhost",
      extensions: { prf: { eval: { first: new Uint8Array(32) } } } } }).then((c) => c.id + " " + !!c.getClientExtensionResults().prf?.results)`);
    assert.equal(await prf("conditional"), `${id} false`);
    assert.equal(await prf("optional"), `${id} true`);
    await s.quitter();
  });

  essai("un téléchargement est enregistré et listé, sauf depuis un onglet éphémère", async () => {
    const recus = temporaire();
    const s = await Session.ouvrir(premier, temporaire(), `${SITE}/comptes`, `${SITE}/ephemere`, { NAVIGUATEUR_ESSAI_TELECHARGEMENTS: recus });
    let page = await s.page(`${SITE}/comptes`);
    const prive = await s.page(`${SITE}/ephemere`);
    await prive.evaluer("location.href = '/fichier-prive'", true);
    await jusqua("premier fichier", () => fs.readdirSync(recus).length === 1);
    await page.evaluer("location.href = '/fichier'", true);
    await jusqua("second fichier", () => fs.readdirSync(recus).filter((f) => f.endsWith(".bin")).length === 2);
    // Le fichier peut être là avant que le moteur annonce la fin, surtout sous Windows.
    const noms = await jusqua("téléchargement listé", async () => {
      await page.envoyer("Page.navigate", { url: "naviguateur://telechargements/" });
      page = await s.page("naviguateur://telechargements/");
      return page.evaluer("[...document.querySelectorAll('ul.liste > li')].map((l) => l.innerText).join('|')");
    });
    assert.match(noms, /fichier\.bin/);
    assert.doesNotMatch(noms, /fichier-prive/);
    assert.doesNotMatch(noms, /interrompu/i);
    await s.quitter();
  });

  essai("un onglet inactif se met en veille, sauf avec une saisie, et se recharge", async () => {
    const donnees = temporaire();
    const s = await Session.ouvrir(premier, donnees, `${SITE}/dormeur`, undefined, { NAVIGUATEUR_ESSAI_VEILLE: "2" });
    const autre = async (chemin) => {
      await lancer(premier, [`--donnees=${donnees}`, SITE + chemin]).fini;
      return s.page(SITE + chemin);
    };
    const dormeur = await s.page(`${SITE}/dormeur`);
    const saisie = await autre("/saisie");
    await saisie.evaluer(`document.body.innerHTML = "<iframe></iframe>"; frames[0].document.body.innerHTML = "<input>"; frames[0].document.querySelector("input").value = "brouillon"; 0`);
    const previent = await autre("/previent");
    await previent.evaluer("addEventListener('beforeunload', () => {}); 0");
    await autre("/actif");
    dormeur.fermer();
    await jusqua("mise en veille", async () => (await s.pages()).length === 3);
    await attendre(3000);
    assert.deepEqual((await s.pages()).map((c) => c.url.replace(SITE, "")).sort(), ["/actif", "/previent", "/saisie"]);
    // Fermer les autres ramène l'onglet endormi au premier plan.
    for (const c of await s.pages()) await fetch(`http://127.0.0.1:${s.port}/json/close/${c.id}`);
    await s.page(`${SITE}/dormeur`);
    await s.quitter();
  });

  essai("au-delà de trois onglets, les plus anciens s'endorment plus tôt", async () => {
    const donnees = temporaire();
    const s = await Session.ouvrir(premier, donnees, `${SITE}/a`, undefined, { NAVIGUATEUR_ESSAI_VEILLE: "1800,2" });
    await s.page(`${SITE}/a`);
    for (const chemin of ["/b", "/c", "/d", "/e"]) {
      await lancer(premier, [`--donnees=${donnees}`, SITE + chemin]).fini;
      await s.page(SITE + chemin);
    }
    await jusqua("deux onglets en veille", async () => (await s.pages()).length === 3);
    await attendre(3000);
    assert.deepEqual((await s.pages()).map((c) => c.url.replace(SITE, "")).sort(), ["/c", "/d", "/e"]);
    // Fermer les pages une à une réveillerait celles qui dorment.
    s.processus.kill();
    await s.processus.fini;
  });

  essai("une deuxième instance ouvre un onglet dans la première", async () => {
    const donnees = temporaire();
    const s = await Session.ouvrir(premier, donnees, `${SITE}/un`);
    const autre = lancer(premier, [`--donnees=${donnees}`, `${SITE}/deux`]);
    await s.page(`${SITE}/deux`);
    await autre.fini;
    await s.quitter();
  });

  essai("une mise à jour signée s'installe sur demande, et l'ancienne revient si la nouvelle est cassée", async () => {
    const nom = path.basename(path.resolve(premier));
    // Chemin fixe : sous Ubuntu, le profil AppArmor de la CI l'autorise.
    const base = path.resolve(premier, "../../dist-maj");
    const installation = path.join(base, nom);
    const [donnees, envoi] = [temporaire(), temporaire()];
    fs.rmSync(installation, { recursive: true, force: true });
    fs.cpSync(premier, installation, { recursive: true });
    const version = path.join(installation, "maj", "version.txt");
    const depart = fs.readFileSync(version, "utf8");
    const paquet = (v) => `${nom}-${v}${WINDOWS ? ".zip" : ".tar.gz"}`;
    const tar = WINDOWS ? "C:\\Windows\\System32\\tar.exe" : "/usr/bin/tar";
    const archiver = (dossier, archive) => execFileSync(tar, ["-cf", archive, "-C", dossier, nom]);

    const publication = new Publication();
    fs.writeFileSync(path.join(installation, "maj", "racine.json"), publication.racine);
    fs.writeFileSync(path.join(installation, "maj", "adresse.txt"), await publication.servir());
    fs.writeFileSync(version, "99.0.1");
    archiver(base, path.join(envoi, "bonne"));
    fs.writeFileSync(version, depart);
    // Un programme qui s'arrête aussitôt en erreur.
    fs.mkdirSync(path.join(envoi, nom, "maj"), { recursive: true });
    fs.writeFileSync(path.join(envoi, nom, "maj", "version.txt"), "99.0.0");
    if (WINDOWS) fs.copyFileSync("C:\\Windows\\System32\\where.exe", path.join(envoi, nom, "naviguateur.exe"));
    else fs.writeFileSync(path.join(envoi, nom, "naviguateur"), "#!/bin/sh\nexit 1\n", { mode: 0o755 });
    archiver(envoi, path.join(envoi, "cassee"));

    const etat = path.join(donnees, "maj", "etat.txt");
    const attendreEtat = (voulu) =>
      jusqua(`état « ${voulu} »`, () => fs.readFileSync(etat, "utf8") === voulu, 60_000);
    const reglages = async (s) => {
      // Pas `/json/new` : cette page serait hors de la fenêtre, et la garderait ouverte.
      const accueil = await s.page("naviguateur://");
      await accueil.envoyer("Page.navigate", { url: "naviguateur://reglages/" });
      return s.page("naviguateur://reglages/");
    };
    const redemarrer = async (s, voulue) => {
      const page = await reglages(s);
      assert.match(await page.evaluer("document.body.innerText"), new RegExp(`La version ${voulue} est prête`));
      assert.equal(fs.readFileSync(version, "utf8"), depart, "rien ne s'installe sans clic");
      page.evaluer("document.querySelector('[value=mettre-a-jour]').click()").catch(() => {});
      const fin = await Promise.race([s.processus.fini, attendre(DELAI)]);
      assert.deepEqual(fin, { code: 0, signal: null }, "le navigateur se ferme de lui-même");
    };

    publication.publier(1, paquet("99.0.0"), path.join(envoi, "cassee"));
    let s = await Session.ouvrir(installation, donnees);
    await attendreEtat("prete 99.0.0");
    await redemarrer(s, "99.0.0");
    await attendreEtat("refusee 99.0.0");
    // Rouvert par le programme de mise à jour, avec le même port d'essais.
    let page = await jusqua("retour de l'ancienne version", () => reglages(s));
    assert.match(await page.evaluer("document.body.innerText"), /La version 99\.0\.0 n'a pas démarré/);
    assert.equal(fs.readFileSync(version, "utf8"), depart);
    const fermer = async () => {
      for (const c of await s.pages()) await fetch(`http://127.0.0.1:${s.port}/json/close/${c.id}`);
      await jusqua("fermeture", async () => !(await portOuvert(s.port)));
      await attendre(1000);
    };
    await fermer();

    // Le lendemain, la version refusée n'est plus proposée, ni téléchargée.
    const hier = () => fs.utimesSync(etat, new Date(), new Date(Date.now() - 25 * 3600_000));
    const telecharges = () => publication.demandes.filter((d) => d.url.startsWith("/targets/")).length;
    hier();
    const avant = telecharges();
    s = await Session.ouvrir(installation, donnees);
    await jusqua("nouvelle recherche", () => Date.now() - fs.statSync(etat).mtimeMs < 3600_000);
    assert.equal(fs.readFileSync(etat, "utf8"), "refusee 99.0.0");
    assert.equal(telecharges(), avant);
    await s.quitter();

    hier();
    publication.publier(2, paquet("99.0.1"), path.join(envoi, "bonne"));
    s = await Session.ouvrir(installation, donnees);
    await attendreEtat("prete 99.0.1");
    await redemarrer(s, "99.0.1");
    page = await jusqua("nouvelle version ouverte", () => reglages(s));
    assert.match(await page.evaluer("document.body.innerText"), /Le navigateur est à jour/);
    assert.equal(fs.readFileSync(version, "utf8"), "99.0.1");
    await jusqua("ancienne version effacée", () => fs.readdirSync(base).length === 1);
    await fermer();

    // Rien ne dit qui demande, ni avec quelle version.
    const entetes = new Set(publication.demandes.flatMap((d) => Object.keys(d.entetes)));
    assert.deepEqual([...entetes].sort(), ["accept", "host"]);
    assert(publication.demandes.every((d) => !d.url.includes("?")));
    for (const d of [installation, envoi]) fs.rmSync(d, { recursive: true, force: true, maxRetries: 5 });
  });
  // Les fenêtres natives ne se pilotent pas par le port de débogage : vrai clavier. Sous Linux,
  // sur un écran à part ; sous Windows il n'y a qu'un écran, donc après les autres essais.
  const auClavier = (nom, corps) =>
    (WINDOWS ? seuls : essais).push([
      nom,
      async () => {
        const ecran = !WINDOWS && spawn("Xvfb", ["-displayfd", "3", "-screen", "0", "1280x900x24"], { stdio: ["ignore", "ignore", "ignore", "pipe"] });
        try {
          const DISPLAY = ecran ? await new Promise((ok) => ecran.stdio[3].once("data", (d) => ok(`:${String(d).trim()}`))) : "";
          const xdotool = (...args) => execFileSync("xdotool", args, { env: { ...process.env, DISPLAY }, encoding: "utf8" });
          const visible = (titre) => (WINDOWS ? clavier("-Titre", titre) : xdotool("search", "--onlyvisible", "--name", titre).trim().split("\n")[0]);
          const fenetre = (titre) => jusqua(`fenêtre « ${titre} »`, () => visible(titre));
          const taper = async (titre, ...touches) => {
            if (WINDOWS) return jusqua(`touches dans « ${titre} »`, () => clavier("-Titre", titre, "-Touches", touches.map((t) => TOUCHES[t] ?? t.slice(1)).join()));
            // Sans gestionnaire de fenêtres, c'est à nous de donner le clavier.
            xdotool("windowfocus", "--sync", await fenetre(titre));
            await attendre(300);
            for (const t of touches) xdotool(...(t.startsWith("=") ? ["type", t.slice(1)] : ["key", t]));
          };
          // Clique, puis tape sans redonner le clavier à la fenêtre : elle doit l'avoir pris seule.
          // Titre exact : la page Tor affichée a sa propre fenêtre, « Naviguateur : Tor ».
          const cliquer = async (x, y, ...touches) => {
            const frappes = touches.map((t) => TOUCHES[t] ?? t.slice(1)).join();
            if (WINDOWS) return clavier("-Titre", "^Naviguateur$", "-Clic", `${x},${y}`, ...(frappes ? ["-Touches", frappes] : []));
            xdotool("mousemove", "--window", await fenetre("^Naviguateur$"), x, y);
            await attendre(200);
            xdotool("click", 1);
            await attendre(1000);
            for (const t of touches) (xdotool(...(t.startsWith("=") ? ["type", t.slice(1)] : ["key", t])), await attendre(200));
          };
          // Appuie dans la barre d'onglets, glisse jusqu'à `vers`, puis relâche.
          const glisser = async (x, vers) => {
            if (WINDOWS) return clavier("-Titre", "^Naviguateur$", "-Clic", `${x},22`, "-Vers", String(vers));
            const f = await fenetre("^Naviguateur$");
            xdotool("mousemove", "--window", f, x, 22);
            await attendre(200);
            xdotool("mousedown", 1);
            for (let i = 1; i <= 20; i++) (await attendre(20), xdotool("mousemove", "--window", f, Math.round(x + ((vers - x) * i) / 20), 22));
            await attendre(150);
            if (process.env.PHOTOS) execFileSync("import", ["-window", "root", `${process.env.PHOTOS}/${x}-${vers}.png`], { env: { ...process.env, DISPLAY } });
            xdotool("mouseup", 1);
            await attendre(1000);
          };
          await corps({ DISPLAY, visible, taper, cliquer, glisser });
        } catch (e) {
          if (WINDOWS) {
            const photo = path.join(temporaire(), "ecran.jpg");
            clavier("-Capture", photo);
            console.log(`photo ${nom} : ${fs.readFileSync(photo, "base64")}`);
            // Les essais suivants tapent sur le même écran.
            for (const p of lances) p.kill();
          }
          throw e;
        } finally {
          if (ecran) ecran.kill();
        }
      },
    ]);

  auClavier("Ctrl+T ouvre le hub", async ({ DISPLAY, taper }) => {
    const s = await Session.ouvrir(premier, temporaire(), `${SITE}/comptes`, undefined, { DISPLAY });
    await s.page(`${SITE}/comptes`);
    await taper("Naviguateur", "ctrl+t");
    await s.page("naviguateur://hub/");
    await s.quitter();
  });

  auClavier("un clic sur un bouton de la fenêtre laisse le clavier à la page", async ({ DISPLAY, cliquer }) => {
    const s = await Session.ouvrir(premier, temporaire(), `${SITE}/comptes`, undefined, { DISPLAY });
    const page = await s.page(`${SITE}/comptes`);
    await page.evaluer("document.body.innerHTML = '<input autofocus>'; document.querySelector('input').focus(); 0");
    // Le menu des groupes s'ouvre, puis se referme.
    await cliquer(298, 22, "Escape", "=suite");
    assert.equal(await page.evaluer("document.querySelector('input').value"), "suite");
    await s.quitter();
  });

  auClavier("la petite fenêtre d'une extension connaît l'onglet affiché", async ({ DISPLAY, cliquer }) => {
    const s = await Session.ouvrir(premier, temporaire(), `${SITE}/comptes`, undefined, { DISPLAY });
    await s.page(`${SITE}/comptes`);
    const { cibles, service } = await installer(s);
    service.fermer();
    await attendre(1000);
    // Le bouton est à droite, et l'écran de la CI Windows n'a que 1024 points de large.
    await cliquer(WINDOWS ? 914 : 1097, 70, "Down", "Return");
    await jusqua("petite fenêtre", async () => (await cibles()).some((c) => c.url.endsWith("/popup.html") && c.title === `${SITE}/comptes`));
    s.processus.kill();
  });

  auClavier("un onglet réveillé retrouve sa position, « Retour » et « Suivant »", async ({ DISPLAY, taper }) => {
    const donnees = temporaire();
    const s = await Session.ouvrir(premier, donnees, `${SITE}/long1`, undefined, { DISPLAY, NAVIGUATEUR_ESSAI_VEILLE: "2" });
    let page = await s.page(`${SITE}/long1`);
    const affiche = (chemin) =>
      jusqua(`page ${chemin}`, () => page.evaluer(`location.pathname === "${chemin}" && document.readyState === "complete"`));
    for (const chemin of ["/long2", "/long3"]) {
      await page.envoyer("Page.navigate", { url: SITE + chemin });
      await affiche(chemin);
    }
    await page.evaluer("history.back(); 0");
    await affiche("/long2");
    await page.evaluer("scrollTo(0, 1500); 0");
    await lancer(premier, [`--donnees=${donnees}`, `${SITE}/actif`]).fini;
    await s.page(`${SITE}/actif`);
    page.fermer();
    await jusqua("mise en veille", async () => (await s.pages()).length === 1);

    // Fermer l'autre onglet ramène celui qui dort.
    const [{ id }] = await s.pages();
    await fetch(`http://127.0.0.1:${s.port}/json/close/${id}`);
    page = await s.page(`${SITE}/long2`);
    await jusqua("position retrouvée", () => page.evaluer("scrollY === 1500"));
    for (const [touche, chemin] of [["alt+Right", "/long3"], ["alt+Left", "/long2"], ["alt+Left", "/long1"], ["alt+Right", "/long2"]]) {
      await taper("Naviguateur", touche);
      await affiche(chemin);
    }
    // Une page nouvelle efface celles d'après.
    await page.envoyer("Page.navigate", { url: `${SITE}/long4` });
    await affiche("/long4");
    await taper("Naviguateur", "alt+Right");
    await attendre(1000);
    await affiche("/long4");
    await s.quitter();
  });

  auClavier("un onglet Tor retrouvé d'un clic reprend le clavier", async ({ DISPLAY, taper, cliquer }) => {
    const portTor = await portLibre();
    const s = await Session.ouvrir(premier, temporaire(), `${SITE}/comptes`, undefined, {
      DISPLAY,
      NAVIGUATEUR_PORT_ESSAIS_TOR: String(portTor),
      NAVIGUATEUR_ESSAI_SOCKS: "9",
    });
    const page = await s.page(`${SITE}/comptes`);
    await taper("Naviguateur", "ctrl+t");
    await s.page("naviguateur://hub/");
    await taper("Naviguateur", "ctrl+l", "=http://exemple.example/", "Return");
    const tor = Object.assign(new Session(), { port: portTor });
    const ouvert = (adresse) => jusqua(adresse, async () => (await tor.pages()).some((c) => c.url.startsWith(adresse)));
    await ouvert("http://exemple.example/");
    await attendre(2000);
    await cliquer(80, 22);
    await jusqua("page en direct affichée", () => page.evaluer("document.visibilityState === 'visible'"));
    await cliquer(330, 22, "ctrl+l", "=http://suite.example/", "Return");
    await ouvert("http://suite.example/");
    s.processus.kill();
    await s.processus.fini;
  });

  auClavier("les onglets se glissent, et un groupe fermé se rouvre depuis le hub", async ({ DISPLAY, cliquer, glisser }) => {
    const donnees = temporaire();
    let s = await Session.ouvrir(premier, donnees);
    await s.page("naviguateur://hub/");
    await s.quitter();
    const { DatabaseSync } = await import("node:sqlite");
    const fichier = path.join(donnees, "navigation.sqlite");
    let base = new DatabaseSync(fichier);
    base.exec(`INSERT INTO groupes (id, nom, couleur) VALUES (1, 'Essai', 0);
      INSERT INTO onglets_groupes (id, groupe, url, titre, direct) VALUES (1, 1, '${SITE}/un', 'Un', 1), (2, 1, '${SITE}/deux', 'Deux', 1);`);
    base.close();
    s = await Session.ouvrir(premier, donnees, `${SITE}/trois`, undefined, { DISPLAY });
    await s.page(`${SITE}/trois`);
    await attendre(1000);
    base = new DatabaseSync(fichier, { readOnly: true });
    const garde = (ferme) =>
      base.prepare("SELECT url FROM groupes JOIN onglets_groupes ON groupe = groupes.id WHERE ferme = ? ORDER BY onglets_groupes.id").all(ferme)
        .map((o) => o.url.split("/").pop()).join(" ");
    const attendu = (ferme, onglets) =>
      jusqua(`« ${onglets} »`, () => garde(ferme) === onglets, 5000).catch((e) => {
        throw new Error(`${e.message}, obtenu « ${garde(ferme)} »`);
      });
    assert.equal(garde(0), "un deux");

    // Déplier le groupe : sa puce, puis « un » vers 200, « deux » vers 440 et « trois » vers 680.
    await cliquer(30, 22);
    await glisser(440, 180);
    await attendu(0, "deux un");
    // Lâché sur la puce, l'onglet entre dans le groupe. Tiré au bout de la barre, il en sort.
    await glisser(680, 40);
    await attendu(0, "trois deux un");
    await glisser(200, 1000);
    await attendu(0, "deux un");
    // Un clic sans mouvement affiche toujours l'onglet.
    await cliquer(200, 22);
    await s.page(`${SITE}/deux`);
    // La puce emmène son groupe derrière « trois ». Un glissement n'est pas un clic : il reste déplié.
    await glisser(30, 400);
    await cliquer(100, 22);

    // La croix de la puce ferme le groupe et le garde. L'écran de la CI Windows, plus étroit, serre les onglets.
    await cliquer(WINDOWS ? 292 : 315, 22);
    await attendu(1, "deux un");
    // Ses onglets se ferment l'un après l'autre.
    await attendu(0, "");
    await jusqua("onglets du groupe fermés", async () => (await s.pages()).every((c) => c.url === `${SITE}/trois`));
    await lancer(premier, [`--donnees=${donnees}`]).fini;
    const hub = await s.page("naviguateur://hub/");
    await attendre(1000);
    await hub.evaluer(`document.querySelector("button[value=rouvrir]").click(); 0`, true);
    await s.page(`${SITE}/deux`);
    await attendu(0, "deux un");
    assert.equal(garde(1), "");
    assert(!(await s.pages()).some((c) => c.url === `${SITE}/un`), "les autres onglets du groupe dorment");
    base.close();
    s.processus.kill();
    await s.processus.fini;
  });

  auClavier("un groupe sans page quitte aussi la barre, et se rouvre depuis le hub", async ({ DISPLAY, cliquer }) => {
    const s = await Session.ouvrir(premier, temporaire(), undefined, undefined, { DISPLAY });
    await s.page("naviguateur://hub/");
    const hubs = async (nombre, groupes) => {
      const pages = await jusqua(`${nombre} hub`, async () => {
        const pages = await s.pages();
        return pages.length === nombre && pages;
      });
      const hub = await relier(pages[0]);
      await jusqua(`${groupes} groupe`, () => hub.evaluer(`document.querySelectorAll("button[value=rouvrir]").length === ${groupes}`));
      return hub;
    };
    await cliquer(298, 22, "Down", "Return", "=Voyage", "Return");
    await cliquer(92, 22);
    // L'onglet du groupe est fermé, un autre hub le remplace.
    const hub = await hubs(1, 1);
    await hub.evaluer(`document.querySelector("button[value=rouvrir]").click(); 0`, true);
    await hubs(2, 0);
    await s.quitter();
  });

  auClavier("un lien Tor vers un site de la liste passe en direct sur place, et « Retour » y revient", async ({ DISPLAY, taper }) => {
    const donnees = temporaire();
    fs.writeFileSync(path.join(donnees, "reglages.txt"), "autorise=127.0.0.1\n");
    const p = await proxy(serveur.address().port);
    const portTor = await portLibre();
    const s = await Session.ouvrir(premier, donnees, undefined, undefined, {
      DISPLAY,
      NAVIGUATEUR_PORT_ESSAIS_TOR: String(portTor),
      NAVIGUATEUR_ESSAI_SOCKS: String(p.port),
    });
    const tor = Object.assign(new Session(), { port: portTor });
    const lien = (page, url) =>
      page.evaluer(`document.body.innerHTML = '<a id=lien>lien</a>'; document.getElementById("lien").href = "${url}"; window.marque = 1; 0`);
    const adresses = async (session) => (await session.pages()).map((c) => c.url);
    await s.page("naviguateur://hub/");
    await taper("^Naviguateur$", "ctrl+l", "=http://exemple.example/depart", "Return");
    const depart = await tor.page("http://exemple.example/depart");
    await jusqua("accueil remplacé", async () => (await s.pages()).length === 0);

    // Sans clic, ou par une redirection, l'adresse IP ne part pas sans question.
    await depart.evaluer(`location.href = "${SITE}/direct-seul"; 0`);
    await attendre(1500);
    await lien(depart, "http://exemple.example/vers-direct");
    await cliquerLien(depart);
    await attendre(1500);
    assert.deepEqual(await adresses(s), [], "rien en direct sans clic");
    assert.equal(await depart.evaluer("location.pathname"), "/depart");

    await lien(depart, `${SITE}/direct`);
    await cliquerLien(depart);
    const direct = await s.page(`${SITE}/direct`);
    assert.equal(await direct.evaluer("document.referrer"), "");
    assert(!p.demandes.some((d) => d.includes("127.0.0.1")), "le site en direct n'est pas demandé à Tor");
    await attendre(1000);

    // Du direct vers un autre site : une page Tor par-dessus. « Retour » défait un pas à la fois.
    await lien(direct, "http://exemple.example/suite");
    await cliquerLien(direct);
    await tor.page("http://exemple.example/suite");
    await attendre(1000);
    // Sous Windows, la fenêtre de la page Tor affichée prend le clavier dès que la nôtre passe devant.
    await taper(WINDOWS ? "^Naviguateur : Tor" : "^Naviguateur$", "alt+Left");
    await jusqua("page Tor du dessus fermée", async () => (await adresses(tor)).join() === "http://exemple.example/depart");
    assert.equal(await direct.evaluer("window.marque"), 1, "la page en direct n'a pas été rechargée");
    await attendre(1000);
    await taper("^Naviguateur$", "alt+Left");
    await jusqua("page en direct fermée", async () => (await s.pages()).length === 0);
    assert.equal(await depart.evaluer("window.marque"), 1, "la page Tor n'a pas été rechargée");

    // Fermer l'onglet ferme aussi la page qu'il recouvre : la fenêtre n'a plus rien.
    await cliquerLien(depart);
    const { id } = await jusqua("de nouveau en direct", async () => (await s.pages()).find((c) => c.url === `${SITE}/direct`));
    await attendre(1000);
    await fetch(`http://127.0.0.1:${s.port}/json/close/${id}`);
    const fin = await Promise.race([s.processus.fini, attendre(DELAI)]);
    assert.deepEqual(fin, { code: 0, signal: null });
  });

  auClavier("un groupe se crée et se nomme au-dessus d'une page Tor", async ({ DISPLAY, taper, cliquer, glisser }) => {
    const donnees = temporaire();
    const portTor = await portLibre();
    const env = { DISPLAY, NAVIGUATEUR_PORT_ESSAIS_TOR: String(portTor), NAVIGUATEUR_ESSAI_SOCKS: "9" };
    let s = await Session.ouvrir(premier, donnees, undefined, undefined, env);
    await s.page("naviguateur://hub/");
    await taper("Naviguateur", "ctrl+l", "=http://exemple.example/", "Return");
    const tor = Object.assign(new Session(), { port: portTor });
    await jusqua("onglet Tor", async () => (await tor.pages()).some((c) => c.url.startsWith("http://exemple.example/")));
    await attendre(2000);

    // Le bouton « groupes » suit l'onglet. Les trois points sont ensuite au bout de la puce, à gauche.
    await cliquer(298, 22, "Down", "Return", "=Voyage", "Return");
    await cliquer(75, 22, "Down", "Down", "Return");
    await s.page("naviguateur://hub/");
    await taper("Naviguateur", "ctrl+l", `=${SITE}/comptes`, "Return");
    const { DatabaseSync } = await import("node:sqlite");
    const base = new DatabaseSync(path.join(donnees, "navigation.sqlite"), { readOnly: true });
    const gardes = () =>
      base.prepare("SELECT nom, url, tor FROM groupes JOIN onglets_groupes ON groupe = groupes.id ORDER BY onglets_groupes.id").all()
        .map((o) => `${o.nom} ${o.url} ${o.tor}`).join(", ");
    const [direct, sousTor] = [`Voyage ${SITE}/comptes 0`, "Voyage http://exemple.example/ 1"];
    const attendu = (ordre) =>
      jusqua(ordre, () => gardes() === ordre, 10_000).catch((e) => {
        throw new Error(`${e.message}, obtenu ${gardes()}`);
      });
    await attendu(`${sousTor}, ${direct}`);
    // La page Tor affichée ne gêne pas le glissement.
    await cliquer(200, 22);
    await glisser(200, 440);
    await attendu(`${direct}, ${sousTor}`);
    s.processus.kill();
    await s.processus.fini;
    await jusqua("arrêt de Tor", async () => !(await portOuvert(portTor)));

    // Au démarrage, l'onglet Tor du groupe attend : Tor ne démarre qu'à son ouverture.
    s = await Session.ouvrir(premier, donnees, undefined, undefined, env);
    await s.page("naviguateur://hub/");
    await attendre(1500);
    assert(!(await portOuvert(portTor)), "Tor ne démarre pas tout seul");
    await cliquer(30, 22);
    await cliquer(400, 22);
    await jusqua("onglet rouvert sous Tor", async () => (await tor.pages()).some((c) => c.url.startsWith("http://exemple.example/")));
    assert(!(await s.pages()).some((c) => c.url.includes("exemple.example")), "jamais en direct");
    await attendre(1000);
    assert.equal(gardes(), `${direct}, ${sousTor}`);
    base.close();
    s.processus.kill();
    await s.processus.fini;
  });

  auClavier("coffre : créé, rempli avec un mot de passe inventé, et muet pour un autre site", async ({ DISPLAY, visible, taper }) => {
    const s = await Session.ouvrir(premier, temporaire(), `${SITE}/comptes`, `${SITE}/ephemere`, { DISPLAY });
    const [page, ephemere] = [await s.page(`${SITE}/comptes`), await s.page(`${SITE}/ephemere`)];
    const aller = async (onglet, url, entetes = [], tete = "") => {
      await onglet.envoyer("Fetch.enable", { patterns: [{ urlPattern: "https://*" }] });
      onglet.envoyer("Page.navigate", { url }).catch(() => {});
      const { params } = await jusqua(url, () => {
        const i = onglet.evenements.findIndex((e) => e.method === "Fetch.requestPaused" && e.params.request.url === url);
        return i >= 0 && onglet.evenements.splice(i, 1)[0];
      });
      const html = tete + "<title>Connexion</title><form><input name=nom><input type=password name=secret><input type=password style='display:none' name=cache></form>";
      await onglet.envoyer("Fetch.fulfillRequest", {
        requestId: params.requestId,
        responseCode: 200,
        responseHeaders: [{ name: "Content-Type", value: "text/html" }, ...entetes],
        body: Buffer.from(html).toString("base64"),
      });
      await jusqua(`${url} affichée`, () => onglet.evaluer(`location.href === "${url}" && document.readyState === "complete"`));
    };
    const champs = (onglet) => onglet.evaluer("[...document.querySelectorAll('input')].map((c) => c.value)");
    const MAITRE = "agrafe pile cheval";

    // L'onglet éphémère est devant : le coffre refuse sans même s'ouvrir.
    await aller(ephemere, "https://essai.test/");
    await taper("Naviguateur", "ctrl+shift+l");
    await attendre(1000);
    assert.throws(() => visible("coffre de mots"), "aucune fenêtre du coffre");

    await taper("Naviguateur", "ctrl+Tab");
    await aller(page, "https://essai.test/");
    await taper("Naviguateur", "ctrl+shift+s");
    await taper("Créer le coffre", `=${MAITRE}`, "Tab", "=autre chose", "Return");
    await taper("Créer le coffre", `=${MAITRE}`, "Tab", `=${MAITRE}`, "Return");
    await taper("Enregistrer un mot de passe", "=moi", "Return");
    const [nom, secret, cache] = await jusqua("page remplie", async () => (await champs(page))[1] && champs(page));
    assert.equal(nom, "moi");
    assert.equal(secret.length, 20);
    assert.equal(cache, "", "un champ invisible n'est pas rempli");

    await aller(page, "https://autre.test/");
    await taper("Naviguateur", "ctrl+shift+l");
    await attendre(1000);
    assert.deepEqual(await champs(page), ["", "", ""], "rien pour un autre site");

    await aller(page, "https://essai.test/retour");
    await taper("Naviguateur", "ctrl+shift+l");
    await jusqua("deuxième remplissage", async () => (await champs(page))[1] === secret);

    // Un document isolé a l'adresse du site, pas son origine, et peut mentir sur celle-ci.
    const csp = (value) => ({ name: "Content-Security-Policy", value });
    const mensonge = "<script>window.origin = 'https://essai.test'</script>";
    await aller(page, "https://essai.test/isole", [csp("script-src 'unsafe-inline'"), csp("sandbox allow-scripts")], mensonge);
    assert.equal(await page.evaluer("self.origin"), "https://essai.test", "la page ment");
    await taper("Naviguateur", "ctrl+shift+l");
    await attendre(1000);
    assert.deepEqual(await champs(page), ["", "", ""], "rien dans un document isolé");

    await page.envoyer("Fetch.disable");
    await page.envoyer("Page.navigate", { url: "naviguateur://motsdepasse/" });
    const liste = await s.page("naviguateur://motsdepasse/");
    const html = await liste.evaluer("document.documentElement.outerHTML");
    assert.match(html, /moi/);
    assert.match(html, /https:\/\/essai\.test/);
    assert(!html.includes(secret), "la page ne contient pas le mot de passe");
    // Un coffre bloqué ne doit pas geler les autres onglets. Windows ne sait pas suspendre un processus.
    if (!WINDOWS) {
      const coffre = execFileSync("pgrep", ["-P", String(s.processus.pid), "-f", "naviguateur-coffre"], { encoding: "utf8" }).trim();
      process.kill(Number(coffre), "SIGSTOP");
      await liste.envoyer("Page.reload");
      await attendre(500);
      await ephemere.envoyer("Fetch.disable");
      await ephemere.envoyer("Page.navigate", { url: `${SITE}/libre` });
      await jusqua("autre onglet libre", () => ephemere.evaluer("location.pathname === '/libre' && document.readyState === 'complete'"), 5000);
      process.kill(Number(coffre), "SIGCONT");
      await jusqua("page revenue", () => liste.evaluer("document.readyState === 'complete' && document.body.innerText.includes('essai.test')"));
    }
    const presser = (nom) => liste.evaluer(`document.querySelector('button[value=${nom}]').click()`, true);
    await presser("verrouiller");
    await jusqua("coffre fermé", () => liste.evaluer("document.body.innerText.includes('Le coffre est fermé')"));
    await presser("ouvrir");
    await taper("Ouvrir le coffre", "=mauvais mot de passe", "Return");
    await attendre(1500);
    await taper("Ouvrir le coffre", `=${MAITRE}`, "Return");
    await jusqua("coffre rouvert", () => liste.evaluer("document.body.innerText.includes('essai.test')"));
    await presser("supprimer");
    await jusqua("compte supprimé", () => liste.evaluer("document.body.innerText.includes('Le coffre est vide')"));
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

// ESSAI=mot : seulement les essais dont le nom contient ce mot.
const choisi = ([nom]) => nom.includes(process.env.ESSAI ?? "");
await executer(essais.filter(choisi), 3, seuls.filter(choisi));
