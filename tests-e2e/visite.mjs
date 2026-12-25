// TEMPORAIRE, à retirer : visite de la version sous Windows, photos dans le journal.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { setTimeout as attendre } from "node:timers/promises";
import { Session, clavier, jusqua, lances, portLibre, temporaire } from "./outils.mjs";
const dossier = process.argv[2];
const photo = (nom) => {
  const f = path.join(temporaire(), `${nom}.jpg`);
  clavier("-Capture", f);
  console.log(`PHOTO ${nom} ${fs.readFileSync(f).toString("base64")}`);
};
const pas = async (nom, corps) => {
  try { console.log(`PAS ${nom} : ${(await corps()) ?? "fait"}`); } catch (e) { console.log(`PAS ${nom} : ERREUR ${e.message.slice(0, 1500)}`); }
};
const cliquer = (x, y) => execFileSync("pwsh", ["-NoProfile", "-Command", `Add-Type -AssemblyName System.Windows.Forms; $e = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; [System.Windows.Forms.Cursor]::Position = [System.Drawing.Point]::new($e.Width * ${x}, $e.Height * ${y}); $m = Add-Type -Name M -PassThru -MemberDefinition '[DllImport("user32")] public static extern void mouse_event(uint f, uint x, uint y, uint d, System.IntPtr e);'; $m::mouse_event(2,0,0,0,0); $m::mouse_event(4,0,0,0,0)`]);
const theme = (clair) => {
  const cle = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
  for (const v of ["AppsUseLightTheme", "SystemUsesLightTheme"]) execFileSync("reg", ["add", cle, "/v", v, "/t", "REG_DWORD", "/d", clair ? "1" : "0", "/f"]);
};
const fin = async () => { for (const p of lances.splice(0)) p.kill(); await attendre(1500); };

for (const clair of [true, false]) {
  const t = clair ? "clair" : "sombre";
  await pas(`thème ${t}`, async () => {
    theme(clair);
    const tor = await portLibre();
    const s = await Session.ouvrir(dossier, temporaire(), undefined, undefined, { NAVIGUATEUR_PORT_ESSAIS_TOR: String(tor) });
    await attendre(3000);
    photo(`hub-${t}`);
    const T = Object.assign(new Session(), { port: tor });
    const urls = async (x) => { try { return (await x.pages()).map((p) => p.url).join(" "); } catch { return "fermé"; } };
    await pas(`${t}, recherche tapée au clavier`, async () => {
      clavier("-Titre", "Naviguateur", "-Touches", "^l,wikipedia,{ENTER}");
      const fini = await jusqua("résultats sous Tor", async () => {
        const p = await T.page("https://");
        return p.evaluer("document.title + ' ' + document.body.innerText.length");
      }, 90_000).catch((e) => e.message);
      await attendre(4000);
      photo(`tor-${t}`);
      return `${fini} | comptes ${await urls(s)} | tor ${await urls(T)}`;
    });
    await pas(`${t}, question en cliquant un lien Google sous Tor`, async () => {
      const p = await T.page("http");
      await p.evaluer("(() => { const a = document.createElement('a'); a.href = 'https://www.youtube.com/'; document.body.append(a); a.click(); })()", true);
      await attendre(2500);
      photo(`question-${t}`);
    });
    await pas(`${t}, YouTube tapé`, async () => {
      clavier("-Titre", "Naviguateur", "-Touches", "{ESC},^l,www.youtube.com,{ENTER}");
      await attendre(9000);
      photo(`youtube-${t}`);
      return `comptes ${await urls(s)} | tor ${await urls(T)}`;
    });
    await pas(`${t}, menu et agrandissement`, async () => {
      cliquer(0.976, 0.097);
      await attendre(1500);
      photo(`menu-${t}`);
      clavier("-Titre", "Naviguateur", "-Touches", "{ESC}");
      cliquer(0.938, 0.034);
      await attendre(1500);
      photo(`agrandi-${t}`);
    });
    await pas(`${t}, Netflix tapé`, async () => {
      clavier("-Titre", "Naviguateur", "-Touches", "^l,www.netflix.com,{ENTER}");
      await attendre(3000);
      photo(`netflix-avis-${t}`);
      const p = await s.page("naviguateur://edge");
      await p.evaluer("[...document.querySelectorAll('main a, a')].find((a) => a.href.includes('jeton')).click()", true);
      await attendre(15_000);
      photo(`netflix-${t}`);
    });
    for (const nom of ["reglages", "motsdepasse"]) {
      await pas(`${t}, page ${nom}`, async () => {
        clavier("-Titre", "Naviguateur", "-Touches", `^l,naviguateur://${nom}/,{ENTER}`);
        await attendre(2000);
        photo(`${nom}-${t}`);
        if (nom !== "motsdepasse") return urls(s);
        const p = await s.page("naviguateur://motsdepasse");
        await p.evaluer("document.querySelector('main button').click()", true);
        await attendre(2000);
        photo(`coffre-${t}`);
        clavier("-Titre", "Créer le coffre", "-Touches", "{ESC}");
      });
    }
  });
  await fin();
}
theme(true);
await pas("sites courants en direct", async () => {
  const s = await Session.ouvrir(dossier, temporaire(), "https://www.youtube.com/");
  const p = await s.page("https://www.youtube.com/");
  for (const site of ["www.wikipedia.org", "www.lemonde.fr"]) {
    await pas(site, async () => {
      p.evenements.length = 0;
      await p.envoyer("Network.enable");
      await p.envoyer("Page.enable");
      await Promise.race([p.envoyer("Page.navigate", { url: `https://${site}` }), attendre(15_000)]);
      await attendre(6000);
      const statut = p.evenements.filter((e) => e.method === "Network.responseReceived" && e.params.type === "Document").map((e) => e.params.response.status).slice(0, 3);
      const image = await Promise.race([p.envoyer("Page.captureScreenshot", { format: "jpeg", quality: 40, clip: { x: 0, y: 0, width: 1000, height: 650, scale: 0.4 } }), attendre(8000)]);
      if (image?.data) console.log(`PHOTO site-${site.replaceAll(/[^a-z]/g, "_")} ${image.data}`);
      return `${statut} ${await p.evaluer("location.href.slice(0,120) + ' « ' + document.title.slice(0,80) + ' » ' + document.body.innerText.length")}`;
    });
  }
});
await fin();
process.exit(0);
