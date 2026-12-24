# Essai : le moteur d'Edge (WebView2) lit-il Netflix dans une fenêtre à nous ?
# Clic droit, « Exécuter avec PowerShell ». Rien n'est installé. Tout, connexion à Netflix comprise,
# est dans un dossier temporaire effacé à la fermeture. -Auto : mesure seule, puis ferme.
param([switch]$Auto, [string]$Journal = (Join-Path $PSScriptRoot 'resultat-essai-edge.txt'))
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$version = '1.0.4443.33'
$empreinte = 'a570cb0767db31c525040c4f889aa32cedbd71ff92d5fc2e0e98b85f9530d44b'
$dossier = Join-Path $env:TEMP ('essai-edge-' + [guid]::NewGuid())
$null = New-Item -ItemType Directory "$dossier\page"

try {
    [Net.ServicePointManager]::SecurityProtocol = 'Tls12'
    $paquet = "$dossier\webview2.zip"
    Invoke-WebRequest -UseBasicParsing -OutFile $paquet "https://api.nuget.org/v3-flatcontainer/microsoft.web.webview2/$version/microsoft.web.webview2.$version.nupkg"
    if ((Get-FileHash $paquet -Algorithm SHA256).Hash -ne $empreinte) { throw 'Paquet WebView2 inattendu : essai arrêté.' }
    Expand-Archive $paquet "$dossier\sdk"

    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    Add-Type -Path "$dossier\sdk\lib\net462\Microsoft.Web.WebView2.Core.dll"
    Add-Type -Path "$dossier\sdk\lib\net462\Microsoft.Web.WebView2.WinForms.dll"
    $arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'win-arm64' } else { 'win-x64' }
    [Microsoft.Web.WebView2.Core.CoreWebView2Environment]::SetLoaderDllFolderPath("$dossier\sdk\runtimes\$arch\native")

    Set-Content -Encoding UTF8 "$dossier\page\index.html" @'
<!doctype html><meta charset="utf-8"><title>Essai</title>
<style>body{font:18px system-ui;max-width:44em;margin:3em auto;padding:0 1em}a{display:inline-block;padding:.7em 1.2em;background:#0b57d0;color:#fff;border-radius:.5em;text-decoration:none}pre{white-space:pre-wrap}</style>
<h1>Essai de Netflix avec le moteur d'Edge</h1>
<p>1. Ouvre Netflix, connecte-toi et lance une vidéo.<br>2. Regarde si l'image et le son passent. Note le code d'erreur s'il y en a un.<br>3. Ferme la fenêtre : ta connexion est effacée.</p>
<p><a href="https://www.netflix.com/fr/login">Ouvrir Netflix</a></p><pre id="r">Mesure en cours…</pre>
<script>
(async () => {
  const lignes = [], son = 'audio/mp4; codecs="mp4a.40.2"', image = 'video/mp4; codecs="avc1.640028"';
  for (const [nom, type] of [['H.264', image], ['AAC', son]])
    lignes.push(nom + ' : ' + (MediaSource.isTypeSupported(type) ? 'oui' : 'non'));
  for (const [nom, cle, robustesse] of [
    ['Widevine', 'com.widevine.alpha', 'SW_SECURE_DECODE'],
    ['PlayReady', 'com.microsoft.playready.recommendation', '2000'],
    ['PlayReady matériel', 'com.microsoft.playready.recommendation.3000', '3000']]) {
    const essai = navigator.requestMediaKeySystemAccess(cle, [{ initDataTypes: ['cenc'],
      audioCapabilities: [{ contentType: son }],
      videoCapabilities: [{ contentType: image, robustness: robustesse }] }]).then(a => a.createMediaKeys());
    const delai = new Promise((_, non) => setTimeout(() => non(new Error('pas de réponse')), 15000));
    lignes.push(nom + ' : ' + await Promise.race([essai, delai]).then(() => 'oui', e => 'non (' + e.message + ')'));
  }
  document.getElementById('r').textContent = lignes.join('\n');
  chrome.webview.postMessage(lignes.join('\r\n'));
})();
</script>
'@

    $fenetre = New-Object Windows.Forms.Form -Property @{ Text = "Essai de Netflix (moteur d'Edge)"; Width = 1280; Height = 800; StartPosition = 'CenterScreen' }
    $vue = New-Object Microsoft.Web.WebView2.WinForms.WebView2 -Property @{ Dock = 'Fill' }
    $vue.CreationProperties = New-Object Microsoft.Web.WebView2.WinForms.CoreWebView2CreationProperties -Property @{ UserDataFolder = "$dossier\profil" }
    $fenetre.Controls.Add($vue)

    $vue.add_CoreWebView2InitializationCompleted({
        param($source, $e)
        if (-not $e.IsSuccess) {
            Set-Content -Encoding UTF8 $Journal "Moteur d'Edge indisponible : $($e.InitializationException.Message)"
            return $fenetre.Close()
        }
        $vue.CoreWebView2.SetVirtualHostNameToFolderMapping('essai.example', "$dossier\page", 'Deny')
        $vue.CoreWebView2.add_WebMessageReceived({
            param($source, $e)
            # Seule notre page de mesure écrit dans le journal, pas Netflix.
            if (-not $e.Source.StartsWith('https://essai.example/')) { return }
            Set-Content -Encoding UTF8 $Journal ("Moteur $($vue.CoreWebView2.Environment.BrowserVersionString)`r`n" + $e.TryGetWebMessageAsString())
            if ($Auto) { $fenetre.Close() }
        })
        $vue.CoreWebView2.Navigate('https://essai.example/index.html')
    })
    $fenetre.add_Shown({ $null = $vue.EnsureCoreWebView2Async($null) })
    if ($Auto) {
        $minuteur = New-Object Windows.Forms.Timer -Property @{ Interval = 90000 }
        $minuteur.add_Tick({ $fenetre.Close() })
        $minuteur.Start()
    }
    $null = $fenetre.ShowDialog()
    $processus = try { Get-Process -Id $vue.CoreWebView2.BrowserProcessId } catch { $null }
    $vue.Dispose()
    if ($processus) { $null = $processus.WaitForExit(10000) }
}
catch {
    Set-Content -Encoding UTF8 $Journal "Échec : $_"
    if (-not $Auto) { Write-Host "Échec : $_"; Read-Host 'Entrée pour fermer' }
}
finally {
    # Le profil d'abord, connexion comprise. PowerShell garde les DLL ouvertes : le reste part après lui.
    foreach ($i in 1..10) {
        Remove-Item -Recurse -Force "$dossier\profil" -ErrorAction SilentlyContinue
        if (-not (Test-Path "$dossier\profil")) { break }
        Start-Sleep 1
    }
    if (Test-Path "$dossier\profil") {
        Write-Host "À effacer à la main : $dossier"
        if (-not $Auto) { Read-Host 'Entrée pour fermer' }
    }
    $menage = "Wait-Process -Id $PID -ErrorAction SilentlyContinue; Remove-Item -Recurse -Force -LiteralPath '$($dossier.Replace("'", "''"))'"
    Start-Process powershell -WindowStyle Hidden -ArgumentList '-NoProfile', '-EncodedCommand', ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($menage)))
}
