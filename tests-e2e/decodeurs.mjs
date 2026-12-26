// Notre moteur (moteur/) lit-il l'AAC et le H.264 avec les décodeurs de Windows ?
//   node tests-e2e/decodeurs.mjs DOSSIER_ESSAIS
// Les extraits sont ceux des essais de Chromium : la même scène dans chaque format. Son enveloppe
// sonore doit donc ressembler à celle de la version Opus, que tous nos moteurs savent lire.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import http from "node:http";
import { Session, jusqua, temporaire } from "./outils.mjs";

const EXTRAITS = "https://raw.githubusercontent.com/chromium/chromium/160.0.8195.19/media/test/data";
const REFERENCE = "bear-opus.ogg";
// Lus par morceaux (MSE), comme sur les sites, sauf la référence et la vidéo.
const SONS = {
  [REFERENCE]: "c074407b7126060972b5e9eb4081e04e35c88857d7125151cbb9e5d9a1191dae",
  "bear-audio-lc-aac.aac": "4d820c54c41d850fd72d4b81780fc0e007a938643181e26dacbb5da0f6d569c7",
  "bear-audio-implicit-he-aac-v1.aac": "0f083db31aea4a1ce99d9543755e394dafddd545052728e83ca460228dce4595",
  "bear-audio-implicit-he-aac-v2.aac": "7808edff0b8cb27e9994fba9c0a55a240a557541825f4bea1535baf9c6b9b554",
  "bear-640x360-a_frag.mp4": "68fdae35e7d5087367d1425eabef3c6101bbbc29aae8f403fec26883137c88f9",
};
const VIDEO = "bear-1280x720.mp4";
const EMPREINTES = { ...SONS, [VIDEO]: "bcb75d3db0a1a5056f4cd5c770ceccdb4cae920f21abb8139b29cd9ad39e3857" };

const fichiers = {};
for (const [nom, attendue] of Object.entries(EMPREINTES)) {
  // GitHub répond parfois 503.
  const reponse = await jusqua(`téléchargement de ${nom}`, async () => {
    const r = await fetch(`${EXTRAITS}/${nom}`);
    if (!r.ok) throw new Error(r.status);
    return r;
  });
  const contenu = Buffer.from(await reponse.arrayBuffer());
  assert.equal(createHash("sha256").update(contenu).digest("hex"), attendue, nom);
  fichiers[nom] = contenu;
}
const types = { aac: "audio/aac", mp4: "video/mp4", ogg: "audio/ogg" };
const serveur = http.createServer((req, res) => {
  const contenu = fichiers[req.url.slice(1)];
  res.setHeader("Content-Type", contenu ? types[req.url.split(".").pop()] : "text/html; charset=utf-8");
  res.end(contenu ?? "<title>Décodeurs</title>");
});
await new Promise((ok) => serveur.listen(0, "127.0.0.1", ok));
const SITE = `http://127.0.0.1:${serveur.address().port}/`;

/** Dans la page : lit un extrait jusqu'au bout, rend le volume entendu par tranche. */
async function lire(nom, morceaux) {
  const media = document.createElement("video");
  document.body.replaceChildren(media);
  const contexte = new AudioContext({ sampleRate: 48000 });
  await contexte.resume();
  const mesure = contexte.createScriptProcessor(2048, 2, 1);
  const volumes = [];
  mesure.onaudioprocess = ({ inputBuffer }) => {
    const x = inputBuffer.getChannelData(0);
    volumes.push(Math.sqrt(x.reduce((somme, v) => somme + v * v, 0) / x.length));
  };
  contexte.createMediaElementSource(media).connect(mesure).connect(contexte.destination);
  const fin = new Promise((ok) => {
    media.onended = () => ok("fini");
    media.onerror = () => ok(`erreur ${media.error.code} : ${media.error.message}`);
    setTimeout(() => ok(`bloqué à ${media.currentTime} s`), 15000);
  });
  if (morceaux) {
    const source = new MediaSource();
    media.src = URL.createObjectURL(source);
    await new Promise((ok) => (source.onsourceopen = ok));
    const tampon = source.addSourceBuffer(morceaux);
    tampon.appendBuffer(await (await fetch(nom)).arrayBuffer());
    await new Promise((ok) => (tampon.onupdateend = ok));
    if (source.readyState === "open") source.endOfStream();
  } else media.src = nom;
  media.play().catch(() => {});
  const etat = await fin;
  const { totalVideoFrames: images } = media.getVideoPlaybackQuality();
  await contexte.close();
  return { etat, duree: media.currentTime, images, volumes };
}

/** Meilleure corrélation des deux enveloppes, à quelques tranches près. */
function ressemblance(a, b) {
  const utile = (v) => v.slice(v.findIndex((x) => x > 1e-4));
  [a, b] = [utile(a), utile(b)];
  const correlation = (x, y) => {
    const n = Math.min(x.length, y.length);
    const [mx, my] = [x, y].map((v) => v.slice(0, n).reduce((s, w) => s + w, 0) / n);
    let [xy, xx, yy] = [0, 0, 0];
    for (let i = 0; i < n; i++) {
      xy += (x[i] - mx) * (y[i] - my);
      xx += (x[i] - mx) ** 2;
      yy += (y[i] - my) ** 2;
    }
    return xy / Math.sqrt(xx * yy);
  };
  return Math.max(...[0, 1, 2, 3, 4].flatMap((d) => [correlation(a.slice(d), b), correlation(a, b.slice(d))]));
}

const session = await Session.ouvrir(process.argv[2], temporaire(), SITE);
let echecs = 0;
const verdict = (ok, texte) => {
  console.log(`${ok ? "ok   " : "ÉCHEC"} ${texte}`);
  if (!ok) echecs++;
};
try {
  const page = await session.page(SITE);
  const jouer = (nom, morceaux) => page.evaluer(`(${lire})(${JSON.stringify(nom)}, ${JSON.stringify(morceaux)})`, true);
  let reference;
  const essayer = async (nom, morceaux) => {
    const { etat, duree, images, volumes } = await jouer(nom, morceaux);
    reference ??= volumes;
    const force = Math.max(...volumes);
    const pareil = ressemblance(volumes, reference);
    verdict(
      etat === "fini" && force > 0.01 && pareil > 0.7,
      `${nom} : ${etat}, ${duree.toFixed(2)} s, volume ${force.toFixed(3)}, ressemblance ${pareil.toFixed(2)}`,
    );
    return images;
  };
  for (const nom of Object.keys(SONS)) {
    await essayer(nom, nom.endsWith(".aac") ? "audio/aac" : nom.endsWith(".mp4") ? 'audio/mp4; codecs="mp4a.40.2"' : null);
  }

  // Sans carte graphique (machines de GitHub), le moteur doit dire non, et non promettre puis échouer.
  const annonce = await page.evaluer(`MediaSource.isTypeSupported('video/mp4; codecs="avc1.64001f"')`);
  const images = await essayer(VIDEO, null);
  verdict(annonce ? images > 30 : images === 0, `H.264 annoncé : ${annonce}, ${images} images lues`);

  // Deux manques connus : FFmpeg n'a ni le lecteur de fichiers .aac, ni le décodeur que Web Audio attend.
  const brut = await jouer("bear-audio-lc-aac.aac", null);
  console.log(`info  fichier .aac ouvert directement : ${brut.etat}`);

  const web = await page.evaluer(`(async () => {
    const octets = await (await fetch("bear-audio-lc-aac.aac")).arrayBuffer();
    return new OfflineAudioContext(2, 1, 48000).decodeAudioData(octets).then((b) => b.duration + " s", (e) => e.message);
  })()`);
  console.log(`info  decodeAudioData sur l'AAC : ${web}`);
} finally {
  session.processus.kill();
}
process.exit(echecs ? 1 : 0);
