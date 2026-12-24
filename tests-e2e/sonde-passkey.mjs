// Diagnostic temporaire : que fait le vrai Windows quand une page demande une passkey ?
import { execFileSync } from "node:child_process";
import http from "node:http";
import { setTimeout as attendre } from "node:timers/promises";
import { Session, WINDOWS, relier, temporaire } from "./outils.mjs";
const serveur = http.createServer((_, r) => { r.setHeader("Content-Type", "text/html"); r.end("<title>Sonde</title>"); });
await new Promise((ok) => serveur.listen(0, "127.0.0.1", ok));
const s = await Session.ouvrir(process.argv[2], temporaire(), `http://localhost:${serveur.address().port}/`);
const page = await s.page("http://localhost");
console.log("dispo", await page.evaluer("Promise.all([PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable(), PublicKeyCredential.isConditionalMediationAvailable()]).then(String)"));
const fenetres = () => {
  if (!WINDOWS) return;
  console.log(execFileSync("powershell", ["-NoProfile", "-Command", "Get-Process | ? { $_.MainWindowHandle -ne 0 } | Select Name,MainWindowTitle | Format-Table -Auto | Out-String; Get-Process CredentialUIBroker,LogonUI -ErrorAction SilentlyContinue | Out-String; Get-WinEvent -LogName Microsoft-Windows-WebAuthN/Operational -MaxEvents 25 -ErrorAction SilentlyContinue | Select Id,Message | Format-List | Out-String"], { encoding: "utf8" }).slice(0, 9000));
};
const essayer = async (nom, js) => {
  const debut = Date.now();
  const suite = page.evaluer(`${js}.then(() => "ok", (e) => e.name + " : " + e.message)`, true);
  console.log(`== ${nom} :`, await Promise.race([suite, attendre(9000, "toujours en attente")]), Date.now() - debut, "ms");
  fenetres();
};
await essayer("discrète puis demandée", `(async () => { const c = new AbortController();
  navigator.credentials.get({ mediation: "conditional", signal: c.signal, publicKey: { challenge: new Uint8Array(32), rpId: "localhost" } }).catch(() => {});
  await new Promise((ok) => setTimeout(ok, 2000)); c.abort();
  return navigator.credentials.get({ publicKey: { challenge: new Uint8Array(32), rpId: "localhost", timeout: 60000 } }); })()`);
const r = await fetch(`http://127.0.0.1:${s.port}/json/new?chrome://device-log/?types=FIDO`, { method: "PUT" });
const journal = await relier(await r.json());
await attendre(4000);
console.log(await journal.evaluer("location.href + String.fromCharCode(10) + document.body.innerText + [...document.querySelectorAll(\"*\")].filter((e) => e.shadowRoot).map((e) => e.shadowRoot.textContent).join(String.fromCharCode(10))").then((t) => t.replace(/\s*\n\s*/g, "\n")));
s.processus.kill();
process.exit(0);
