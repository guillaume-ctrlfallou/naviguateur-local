// Provisoire : quels sites vidéo se lisent, dans notre moteur ou dans un autre Chromium.
//   node sonde-video.mjs PAQUET_ESSAIS | --chrome EXECUTABLE
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { setTimeout as attendre } from "node:timers/promises";
import { jusqua, lancer, portLibre, relier, temporaire } from "./outils.mjs";

const chrome = process.argv[2] === "--chrome" && process.argv[3];
const lien = (s) => `[...document.querySelectorAll('a')].map(a => a.href).find(h => ${s}.test(h))`;
const SITES = {
  twitch: ["https://www.twitch.tv/directory/all", "[...document.querySelectorAll('a[data-a-target=\"preview-card-image-link\"]')][0]?.href"],
  kick: ["https://kick.com/browse", lien("/^https:\\/\\/kick\\.com\\/(?!browse|category|following|search)[a-z0-9_-]+$/i")],
  dailymotion: ["https://www.dailymotion.com/fr", lien("/dailymotion\\.com\\/(fr\\/)?video\\/x/")],
  vimeo: ["https://vimeo.com/76979871"],
  tiktok: ["https://www.tiktok.com/@nasa", lien("/tiktok\\.com\\/@[^/]+\\/video\\/\\d+/")],
  x: ["https://x.com/NASA"],
  reddit: ["https://www.reddit.com/r/oddlysatisfying/"],
  instagram: ["https://www.instagram.com/nasa/reels/", lien("/instagram\\.com\\/.*reel\\/[\\w-]+/")],
  facebook: ["https://www.facebook.com/NASA/videos", lien("/facebook\\.com\\/.*videos\\/.*\\d{6}/")],
  franceinfo: ["https://www.franceinfo.fr/en-direct/tv.html"],
  arte: ["https://www.arte.tv/fr/direct/"],
  bfmtv: ["https://www.bfmtv.com/en-direct/"],
  rmcbfmplay: ["https://www.tf1info.fr/direct/"],
  youtube: ["https://www.youtube.com/watch?v=aqz-KE-bpKQ"],
  "drm-shaka": ["https://bitmovin.com/demos/drm"],
};
const ESPION = `(() => { const n = window.__v = { oui: [], non: [], eme: [] }; const M = window.MediaSource; if (!M) return;
  const o = M.isTypeSupported; M.isTypeSupported = (t) => { const r = o.call(M, t); const l = r ? n.oui : n.non; if (!l.includes(t) && l.length < 12) l.push(t); return r; };
  const a = navigator.requestMediaKeySystemAccess?.bind(navigator); if (a) navigator.requestMediaKeySystemAccess = (k, c) => a(k, c).then((r) => (n.eme.push(k + ' oui'), r), (e) => { n.eme.push(k + ' non'); throw e; }); })()`;
const LIRE = `(() => { const vs = [...document.querySelectorAll('video')]; for (const v of vs.slice(0, 4)) { v.muted = true; v.play().catch(() => {}); }
  return { url: location.href, titre: document.title, videos: vs.slice(0, 4).map(v => ({ t: v.currentTime, l: v.videoWidth, pret: v.readyState, err: v.error && v.error.code + ' ' + v.error.message.slice(0, 120) })), v: window.__v,
  texte: (document.body.innerText.match(/[^\\n]*(#\\d{4}|Error|Erreur|not support|pas pris en charge|format)[^\\n]*/gi) || []).slice(0, 4).map(t => t.slice(0, 160)) }; })()`;
const donnees = temporaire();
const port = await portLibre();
const liste = async () => (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
if (chrome) {
  spawn(chrome, [`--user-data-dir=${donnees}`, "--no-first-run", "--no-default-browser-check", `--remote-debugging-port=${port}`, "about:blank"], { stdio: "ignore" });
} else {
  fs.writeFileSync(path.join(donnees, "reglages.txt"), Object.values(SITES).map(([a]) => `autorise=${new URL(a).hostname.replace(/^www\./, "")}\n`).join(""));
  lancer(process.argv[2], [`--donnees=${donnees}`, "https://www.youtube.com/"], { NAVIGUATEUR_PORT_ESSAIS: String(port) });
}
const cible = await jusqua("démarrage", async () => (await liste()).find((c) => c.type === "page"));
await attendre(4000);
const page = await relier(cible);
await page.envoyer("Page.enable");
await page.envoyer("Page.addScriptToEvaluateOnNewDocument", { source: ESPION });
console.log("UA", await page.evaluer("navigator.userAgent"));
console.log("CODECS", JSON.stringify(await page.evaluer(`Object.fromEntries(['video/mp4; codecs="avc1.64002A"','audio/mp4; codecs="mp4a.40.2"','video/mp4; codecs="hvc1.1.6.L120.90"','video/mp4; codecs="av01.0.08M.08"','video/webm; codecs="vp9"','audio/webm; codecs="opus"'].map(t => [t, MediaSource.isTypeSupported(t)]))`)));
for (const [nom, [adresse, suite]] of Object.entries(SITES)) {
  try {
    await page.envoyer("Page.navigate", { url: adresse });
    await attendre(9000);
    if (suite) {
      const cible = await jusqua("lien", () => page.evaluer(suite), 12_000).catch(() => null);
      console.log("LIEN", nom, cible);
      if (cible) await page.envoyer("Page.navigate", { url: cible });
      await attendre(9000);
    }
    const avant = await page.evaluer(LIRE, true);
    await attendre(6000);
    const r = await page.evaluer(LIRE, true);
    const lit = r.videos.some((v, i) => v.t > (avant.videos[i]?.t ?? 0) + 1 && v.l > 0);
    console.log(`SITE ${nom} ${lit ? "LU" : "PAS LU"} ${JSON.stringify(r)}`);
    const { data } = await page.envoyer("Page.captureScreenshot", { format: "jpeg", quality: 35, clip: { x: 0, y: 0, width: 1000, height: 700, scale: 0.6 } });
    for (let i = 0; i < data.length; i += 4000) console.log(`IMG ${chrome ? "edge" : "nous"}-${nom} ${data.slice(i, i + 4000)}`);
  } catch (e) {
    console.log(`SITE ${nom} ERREUR ${e.message}`);
  }
}
process.exit(0);
