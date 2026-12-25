// Provisoire : chaque service s'ouvre-t-il dans le moteur d'Edge, et un direct Twitch s'y lit-il ?
import { execFileSync } from "node:child_process";
import { setTimeout as attendre } from "node:timers/promises";
import { Session, jusqua, portLibre, relier, temporaire } from "./outils.mjs";
const dossier = process.argv[2];
const port = await portLibre();
execFileSync("reg", ["add", "HKLM\\SOFTWARE\\Policies\\Microsoft\\Edge\\WebView2\\AdditionalBrowserArguments", "/v", "naviguateur-edge.exe", "/t", "REG_SZ", "/d", `--remote-debugging-port=${port}`, "/f"]);
const liste = async () => (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).filter((c) => c.type === "page");
const LIRE = `({ url: location.href, titre: document.title, videos: [...document.querySelectorAll('video')].slice(0, 3).map(v => ({ t: v.currentTime, l: v.videoWidth, h: v.videoHeight })), texte: document.body.innerText.slice(0, 200).replace(/\\n/g, ' | ') })`;
const EME = `(async () => { const o = {}; for (const [k, r] of [['com.widevine.alpha','SW_SECURE_CRYPTO'],['com.microsoft.playready.recommendation','2000']]) o[k] = await navigator.requestMediaKeySystemAccess(k, [{ initDataTypes: ['cenc'], videoCapabilities: [{ contentType: 'video/mp4; codecs="avc1.640028"', robustness: r }] }]).then(() => 'oui', (e) => e.name); return o; })()`;
for (const adresse of ["https://www.twitch.tv/directory/all", "https://www.primevideo.com/", "https://www.disneyplus.com/", "https://www.canalplus.com/", "https://open.spotify.com/", "https://www.crunchyroll.com/", "https://www.tf1.fr/", "https://www.m6.fr/"]) {
  const nom = new URL(adresse).hostname;
  let s;
  try {
    s = await Session.ouvrir(dossier, temporaire(), adresse, undefined, { NAVIGUATEUR_ESSAI_SOCKS: "9" });
    const avis = await s.page("naviguateur://edge/");
    console.log("AVIS", nom, await avis.evaluer("document.querySelector('h1').innerText"));
    await avis.evaluer("document.querySelector('a[href*=jeton]').click()", true).catch(() => {});
    const page = await relier(await jusqua("page Edge", async () => (await liste())[0]));
    await attendre(9000);
    if (nom.includes("twitch")) {
      await page.evaluer(`document.querySelector('a[data-a-target="preview-card-image-link"]').click()`, true);
      await attendre(12_000);
      const a = await page.evaluer(LIRE);
      await attendre(6000);
      const b = await page.evaluer(LIRE);
      console.log("TWITCH", b.videos[0]?.t > a.videos[0]?.t + 3 && b.videos[0].l > 0 ? "LU" : "PAS LU");
    }
    if (nom.includes("prime")) {
      await page.evaluer(`[...document.querySelectorAll('a')].find(a => /signin|auth/i.test(a.href))?.click()`, true);
      await attendre(6000);
    }
    console.log("EDGE", nom, JSON.stringify(await page.evaluer(LIRE)), JSON.stringify(await page.evaluer(EME).catch((e) => e.message)));
    const { data } = await page.envoyer("Page.captureScreenshot", { format: "jpeg", quality: 35 });
    for (let i = 0; i < data.length; i += 4000) console.log(`IMG wv-${nom} ${data.slice(i, i + 4000)}`);
    page.fermer();
  } catch (e) {
    console.log("EDGE", nom, "ERREUR", e.message);
  }
  s?.processus.kill();
  await attendre(4000);
  try { execFileSync("taskkill", ["/f", "/im", "naviguateur-edge.exe"], { stdio: "ignore" }); } catch {}
  await attendre(1500);
}
process.exit(0);
