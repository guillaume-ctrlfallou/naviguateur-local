// Essais de l'espace Tor avec un faux proxy SOCKS : il note ce qu'on lui demande et sert une page
// piégée. À lancer par tests-e2e/fuites.sh, qui compte ce qui sort sans passer par lui.
//   node tests-e2e/tor.mjs tor DOSSIER_ESSAIS
//   node tests-e2e/tor.mjs bascule DOSSIER_ESSAIS   (ouvre aussi Comptes, donc sort en direct)
//   node tests-e2e/tor.mjs reel DOSSIER_ESSAIS      (vrai service et vrai réseau Tor, sans faux proxy)
//   node tests-e2e/tor.mjs temoin DOSSIER_ESSAIS   (en direct : la mesure doit voir des fuites)
import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import { setTimeout as attendre } from "node:timers/promises";
import { Session, executer, jusqua, portLibre, temporaire } from "./outils.mjs";

const [mode, dossier] = process.argv.slice(2);
const essais = [];
const essai = (nom, corps) => essais.push([nom, corps]);

// Toute connexion ici est une fuite : l'adresse n'est donnée qu'à travers des pages « sous Tor ».
let pieges = 0;
const piege = http.createServer((_, res) => (pieges++, res.end()));
await new Promise((ok) => piege.listen(0, ok));
const PIEGE = piege.address().port;

const PAGE = `<!doctype html><title>Piège</title>
<link rel="dns-prefetch" href="//prefetch.example">
<link rel="preconnect" href="http://preconnect.example">
<link rel="icon" href="http://icone.example/i.ico">
<img src="http://image.example/a.png">
<img src="http://127.0.0.1:${PIEGE}/v4"><img src="http://localhost:${PIEGE}/nom"><img src="http://[::1]:${PIEGE}/v6">
<img src="http://10.99.0.1:${PIEGE}/reseau-local"><img src="http://imprimante.local/">
<iframe src="http://cadre.example/vide"></iframe>
<a id="lien" href="http://www.youtube.com/watch?v=1">YouTube</a>
<script>
  window.resultats = {};
  fetch("http://requete.example/", { mode: "no-cors" }).catch(() => {});
  navigator.sendBeacon("http://balise.example/", "x");
  new WebSocket("ws://socket.example/");
  new EventSource("http://flux.example/");
  try { new WebTransport("https://transport.example:4433/").ready.catch(() => {}); } catch {}
  const pc = new RTCPeerConnection({ iceServers: [{ urls: "stun:10.99.0.2:3478" }, { urls: "stun:stun.example:3478" }, { urls: "turn:turn.example:3478?transport=tcp", username: "a", credential: "b" }] });
  pc.createDataChannel("x");
  resultats.candidats = [];
  pc.onicecandidate = (e) => e.candidate && resultats.candidats.push(e.candidate.candidate);
  pc.createOffer().then((o) => pc.setLocalDescription(o));
  navigator.serviceWorker?.register("/sw.js").then(() => navigator.serviceWorker.ready).then(() => (resultats.sw = true));
</script>`;

// Un traqueur connu d'EasyPrivacy, demandé par chaque voie possible. Le nom dit la voie.
const TRAQUEUR = "scorecardresearch.com";
const PISTEE = `<!doctype html><title>Pistée</title>
<img src="http://image.${TRAQUEUR}/a.png"><script src="http://script.${TRAQUEUR}/a.js"></script>
<link rel="stylesheet" href="http://style.${TRAQUEUR}/a.css"><iframe src="http://cadre.${TRAQUEUR}/"></iframe>
<link rel="prefetch" href="http://avance.${TRAQUEUR}/"><img src="http://innocent.example/a.png">
<script>
  fetch("http://requete.${TRAQUEUR}/", { mode: "no-cors" }).catch(() => {});
  navigator.sendBeacon("http://balise.${TRAQUEUR}/", "x");
  new EventSource("http://flux.${TRAQUEUR}/");
  new WebSocket("ws://socket.${TRAQUEUR}/");
  new Worker("/ouvrier.js");
  navigator.serviceWorker.register("/sw.js?piste");
</script>`;

const site = http.createServer((req, res) => {
  res.setHeader("Content-Type", /js/.test(req.url) ? "text/javascript" : "text/html; charset=utf-8");
  if (req.url === "/pistee") return res.end(PISTEE);
  if (req.url === "/sw.js?piste") return res.end(`fetch("http://travailleur.${TRAQUEUR}/", { mode: "no-cors" }).catch(() => {}); fetch("http://fin.example/", { mode: "no-cors" });`);
  if (req.url === "/ouvrier.js") return res.end(`fetch("http://ouvrier.${TRAQUEUR}/", { mode: "no-cors" }).catch(() => {});`);
  if (req.url === "/sw.js") return res.end(`fetch("http://travailleur.example/", { mode: "no-cors" }).catch(() => {});`);
  if (req.url === "/redirige") return res.writeHead(302, { Location: "https://www.youtube.com/redirige" }).end();
  if (req.url === "/liste") {
    // Une liste trop courte est refusée.
    return res.end("piege.localhost\n" + Array.from({ length: 100_000 }, (_, i) => `n${i}.invalid\n`).join(""));
  }
  if (req.url === "/pose") res.setHeader("Set-Cookie", "suivi=oui; Max-Age=3600");
  res.end(req.url === "/piege" ? PAGE : `<title>Essai</title><a id="lien" href="https://www.youtube.com/watch?v=1">YouTube</a>`);
});
await new Promise((ok) => site.listen(0, "127.0.0.1", ok));

/** Proxy SOCKS5 qui envoie tout vers `site`. `demandes` : « type hôte:port ». */
async function proxy() {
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
        const vers = net.connect(site.address().port, "127.0.0.1", () => {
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
async function cliquer(page) {
  await page.evaluer("document.getElementById('lien').style = 'position:fixed;inset:0;z-index:9'; 0");
  await page.evaluer("new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(() => ok(0))))");
  for (const type of ["mousePressed", "mouseReleased"]) {
    await page.envoyer("Input.dispatchMouseEvent", { type, x: 50, y: 50, button: "left", clickCount: 1 });
  }
}

function regler(donnees, texte) {
  fs.writeFileSync(path.join(donnees, "reglages.txt"), texte);
}

if (mode === "temoin") {
  essai("témoin : la même page en direct", async () => {
    const s = await Session.ouvrir(dossier, temporaire(), `http://127.0.0.1:${site.address().port}/piege`);
    await s.page("http://127.0.0.1");
    await jusqua("piège atteint", () => pieges > 0);
    await attendre(8000);
    await s.quitter();
  });
} else if (mode === "tor") {
  essai("une page piégée ne joint rien sans le proxy", async () => {
    const donnees = temporaire();
    const p = await proxy();
    // localhost : contexte sécurisé, donc service workers. Il passe lui aussi par le proxy.
    const s = await Session.ouvrirTor(dossier, donnees, p.port, "http://localhost:8000/piege");
    const page = await s.page("http://localhost:8000/piege");
    for (const hote of ["image", "requete", "socket", "flux", "cadre", "travailleur"]) {
      await jusqua(`${hote} demandé au proxy`, () => p.demandes.some((d) => d.startsWith(`nom ${hote}.example:`)));
    }
    await attendre(12_000);
    console.log(`  demandes au proxy : ${[...new Set(p.demandes)].sort().join(", ")}`);
    for (const local of ["127.0.0.1", "localhost", "10.99.0.1", "::1"]) {
      assert(p.demandes.includes(`nom ${local}:${PIEGE}`), `${local} doit passer par le proxy`);
    }
    assert.equal(pieges, 0, "adresse locale jointe en direct");
    const r = await page.evaluer("resultats");
    assert.equal(r.sw, true);
    assert.deepEqual(r.candidats.filter((c) => !/ tcp /i.test(c)), [], "aucun candidat WebRTC en UDP");
    await s.quitter();
    // Rien de la visite ne reste sur le disque.
    const fichiers = fs.readdirSync(donnees, { recursive: true, withFileTypes: true }).filter((f) => f.isFile());
    assert(fichiers.length > 0);
    const traces = fichiers.map((f) => path.join(f.parentPath, f.name)).filter((f) => {
      const contenu = fs.readFileSync(f);
      return ["image.example", "localhost:8000"].some((t) => contenu.includes(t) || contenu.includes(t, 0, "utf16le"));
    });
    assert.deepEqual(traces, []);
  });

  essai("un traqueur est bloqué par toutes les voies, service worker compris", async () => {
    const p = await proxy();
    const s = await Session.ouvrirTor(dossier, temporaire(), p.port, "http://localhost:8000/pistee");
    for (const hote of ["innocent", "fin"]) {
      await jusqua(`${hote} demandé`, () => p.demandes.includes(`nom ${hote}.example:80`));
    }
    await attendre(3000);
    // Manque connu : CEF ne montre pas les WebSockets au filtre. Elles restent dans le proxy.
    assert.deepEqual(p.demandes.filter((d) => d.includes(TRAQUEUR)), [`nom socket.${TRAQUEUR}:80`]);
    await s.quitter();
  });

  essai("Tor coupé en pleine navigation : une erreur, rien en direct", async () => {
    const p = await proxy();
    const s = await Session.ouvrirTor(dossier, temporaire(), p.port, "http://localhost:8000/debut");
    const page = await s.page("http://localhost:8000/debut");
    p.couper();
    const { errorText } = await page.envoyer("Page.navigate", { url: `http://localhost:${PIEGE}/apres` });
    assert.match(errorText, /ERR_PROXY_CONNECTION_FAILED/);
    await page.envoyer("Page.navigate", { url: "http://apres.example/" });
    await attendre(3000);
    assert.equal(pieges, 0);
    await s.quitter();
  });

} else if (mode === "reel") {
  essai("le vrai réseau Tor est joint par le service livré", async () => {
    const s = await Session.ouvrirTor(dossier, temporaire(), undefined, "https://check.torproject.org/api/ip");
    const reponse = await jusqua("réponse de check.torproject.org", async () => {
      const page = await s.page("https://check.torproject.org/api/ip");
      const texte = await page.evaluer("document.body.innerText");
      if (/IsTor/.test(texte)) return texte;
      // Un relais de sortie peut refuser : on recommence, comme le ferait un utilisateur.
      await page.envoyer("Page.reload");
      await attendre(10_000);
    }, 110_000);
    assert.equal(JSON.parse(reponse).IsTor, true, reponse);
    await s.quitter();
  });
} else {
  essai("clic vers YouTube : question, Comptes ou Tor selon le réglage, sans cookie ni source", async () => {
    const donnees = temporaire();
    const p = await proxy();
    const portComptes = await portLibre();
    const s = await Session.ouvrirTor(dossier, donnees, p.port, "http://localhost:8000/pose", {
      NAVIGUATEUR_PORT_ESSAIS: String(portComptes),
    });
    const comptes = Object.assign(new Session(), { port: portComptes });
    const page = await s.page("http://localhost:8000/pose");
    const visite = () => p.demandes.some((d) => d.includes("youtube.com"));

    await cliquer(page);
    await attendre(2000);
    assert.equal(await page.evaluer("location.pathname"), "/pose", "la page attend la réponse");
    await assert.rejects(comptes.pages(), "Comptes ne s'ouvre pas sans réponse");

    // Même en mode automatique, une redirection demande.
    regler(donnees, "bascule=compte\n");
    await page.evaluer("location.href = '/redirige'; 0", true);
    await attendre(2000);
    await assert.rejects(comptes.pages(), "une redirection n'ouvre pas Comptes");

    await cliquer(page);
    const service = await jusqua("YouTube dans Comptes", async () =>
      (await comptes.pages()).find((c) => c.url.startsWith("https://www.youtube.com/watch?v=1")),
    );
    assert(service);
    assert.equal(visite(), false, "YouTube n'a jamais été demandé à Tor");
    for (const cible of await comptes.pages()) {
      await fetch(`http://127.0.0.1:${portComptes}/json/close/${cible.id}`);
    }

    regler(donnees, "bascule=tor\n");
    await cliquer(page);
    await jusqua("YouTube demandé à Tor", visite);
    await s.quitter();
  });

  essai("une adresse venue d'un autre programme s'ouvre sous Tor, à la place de l'accueil", async () => {
    const donnees = temporaire();
    const p = await proxy();
    const portTor = await portLibre();
    const comptes = await Session.ouvrir(dossier, donnees, "http://dehors.example/pose", undefined, {
      NAVIGUATEUR_ESSAI_SOCKS: String(p.port),
      NAVIGUATEUR_PORT_ESSAIS_TOR: String(portTor),
    });
    const tor = Object.assign(new Session(), { port: portTor });
    await tor.page("http://dehors.example/pose");
    await jusqua("accueil remplacé", async () => (await comptes.pages()).length === 0);
    // Fermer le dernier onglet Tor ferme alors la fenêtre commune.
    for (const cible of await tor.pages()) await fetch(`http://127.0.0.1:${portTor}/json/close/${cible.id}`);
    const fin = await Promise.race([comptes.processus.fini, attendre(30_000)]);
    assert.deepEqual(fin, { code: 0, signal: null });
  });

  essai("un lien de Comptes vers un site signalé part sous Tor avant l'avertissement", async () => {
    const donnees = temporaire();
    const p = await proxy();
    const base = `http://127.0.0.1:${site.address().port}`;
    regler(donnees, "bascule=demander\nautorise=127.0.0.1\n");
    const portTor = await portLibre();
    const comptes = await Session.ouvrir(dossier, donnees, `${base}/pose`, undefined, {
      NAVIGUATEUR_ESSAI_DANGER: `${base}/liste`,
      NAVIGUATEUR_ESSAI_SOCKS: String(p.port),
      NAVIGUATEUR_PORT_ESSAIS_TOR: String(portTor),
    });
    const page = await comptes.page(base);
    await jusqua("liste téléchargée", () => fs.existsSync(path.join(donnees, "danger.txt")));
    await attendre(500);
    await page.evaluer("document.getElementById('lien').href = 'http://faux.piege.localhost:8000/x'; 0");
    await cliquer(page);
    const tor = Object.assign(new Session(), { port: portTor });
    await tor.page("naviguateur://danger/");
    assert.match(await page.evaluer("location.pathname"), /pose/);
    comptes.processus.kill("SIGKILL");
  });

  essai("un lien qui sort de Comptes s'ouvre sous Tor", async () => {
    const donnees = temporaire();
    const p = await proxy();
    // Un site autorisé dans Comptes joue le rôle du service : aucun vrai compte n'est nécessaire.
    regler(donnees, "bascule=demander\nautorise=127.0.0.1\n");
    const portTor = await portLibre();
    const comptes = await Session.ouvrir(dossier, donnees, `http://localhost:${site.address().port}/pose`, undefined, {
      NAVIGUATEUR_ESSAI_SOCKS: String(p.port),
      NAVIGUATEUR_PORT_ESSAIS_TOR: String(portTor),
    });
    // Même hôte des deux côtés : seule la séparation des espaces retient le cookie.
    const pose = await comptes.page("http://localhost");
    assert.equal(await pose.evaluer("document.cookie"), "suivi=oui");
    await pose.envoyer("Page.navigate", { url: `http://127.0.0.1:${site.address().port}/pose` });
    const page = await comptes.page("http://127.0.0.1");
    await page.evaluer("document.getElementById('lien').href = 'http://localhost:8000/sortie'; 0");
    await cliquer(page);
    const tor = Object.assign(new Session(), { port: portTor });
    const arrivee = await tor.page("http://localhost:8000/sortie");
    assert.equal(await arrivee.evaluer("document.cookie + document.referrer"), "");
    assert.match(await page.evaluer("location.pathname"), /pose/);

    // Une seule fenêtre : le retour vers un service s'ouvre dans l'instance Comptes déjà là.
    regler(donnees, "bascule=compte\nautorise=127.0.0.1\n");
    await arrivee.envoyer("Page.navigate", { url: "http://localhost:8000/pose" });
    await cliquer(await tor.page("http://localhost:8000/pose"));
    await jusqua("YouTube dans Comptes", async () =>
      (await comptes.pages()).some((c) => c.url.startsWith("https://www.youtube.com/watch?v=1")),
    );
    assert(!p.demandes.some((d) => d.includes("youtube.com")), "YouTube n'a jamais été demandé à Tor");

    // Fermer le dernier onglet Tor laisse les autres, puis un lien relance une instance neuve.
    for (const cible of await tor.pages()) await fetch(`http://127.0.0.1:${portTor}/json/close/${cible.id}`);
    const arrete = () => tor.pages().then(() => false, () => true);
    await jusqua("arrêt de l'instance Tor", arrete);
    // Une page en arrière-plan ne dessine plus : on ferme YouTube pour revenir au service.
    const youtube = (await comptes.pages()).find((c) => c.url.includes("youtube.com"));
    await fetch(`http://127.0.0.1:${comptes.port}/json/close/${youtube.id}`);
    await cliquer(page);
    await tor.page("http://localhost:8000/sortie");

    // Tuer la fenêtre commune ne laisse pas d'instance Tor derrière elle.
    comptes.processus.kill("SIGKILL");
    await jusqua("fin de l'instance Tor orpheline", arrete);
  });
}

await executer(essais, 1);
