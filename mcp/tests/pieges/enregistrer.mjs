// Enregistre ce que Chromium dit des pages piégées, au format que lit `Page::depuis_moteur`.
// À relancer quand une page change ou quand le moteur change de branche :
//   node mcp/tests/pieges/enregistrer.mjs /chemin/vers/chromium
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { jusqua, portLibre, relier } from "../../../tests-e2e/outils.mjs";

const ici = import.meta.dirname;
const port = await portLibre();
const profil = fs.mkdtempSync(path.join(os.tmpdir(), "pieges-"));
const options = ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profil}`];
if (process.getuid?.() === 0) options.push("--no-sandbox"); // Nos pages seulement, en conteneur.
const chromium = spawn(process.argv[2], [...options, "about:blank"], { stdio: "ignore" });
try {
  const cible = await jusqua("Chromium prêt", async () =>
    (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((c) => c.type === "page"));
  const page = await relier(cible);
  for (const nom of ["injection", "boutique", "caisse"]) {
    await page.envoyer("Page.navigate", { url: `file://${ici}/${nom}.html` });
    await jusqua(nom, () => page.evaluer(`document.readyState === "complete" && location.href.endsWith("${nom}.html")`));
    await page.envoyer("Accessibility.enable");
    const acces = await page.envoyer("Accessibility.getFullAXTree");
    const dom = await page.envoyer("DOMSnapshot.captureSnapshot", { computedStyles: ["opacity"] });
    fs.writeFileSync(path.join(ici, `${nom}.json`), JSON.stringify({ acces, dom }) + "\n");
  }
  page.fermer();
} finally {
  chromium.kill();
}
