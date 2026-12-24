# Même preuve que fuites.sh, avec les journaux de Windows : chaque connexion du navigateur (audit du
# filtrage réseau) et chaque nom demandé au système (client DNS). À lancer en administrateur :
#   tests-e2e/fuites.ps1 DOSSIER_ESSAIS
param([Parameter(Mandatory)][string]$Dossier)
$ErrorActionPreference = "Stop"

$audit = "{0CCE9226-69AE-11D9-BED3-505054503030}" # Connexion de la plateforme de filtrage
$dns = "Microsoft-Windows-DNS-Client/Operational"
auditpol /set /subcategory:$audit /success:enable /failure:enable | Out-Null
if ($LASTEXITCODE) { throw "audit réseau refusé" }
wevtutil sl Security /ms:536870912
wevtutil sl $dns /e:true /q:true

function Sorties([datetime]$Debut) {
    # 5156 : connexion permise, 5157 : bloquée.
    Get-WinEvent -FilterHashtable @{ LogName = "Security"; Id = 5156, 5157; StartTime = $Debut } -ErrorAction SilentlyContinue |
        ForEach-Object {
            $d = @{}
            ([xml]$_.ToXml()).Event.EventData.Data | ForEach-Object { $d[$_.Name] = $_.'#text' }
            if ($d.Application -like "*naviguateur*" -and $d.DestAddress -notmatch '^(127\.|::1$)' -and $d.SourceAddress -notmatch '^(127\.|::1$)') {
                "$($d.DestAddress) $($d.Protocol) $($d.DestPort)"
            }
        }
    # Les noms en .example n'existent que dans la page piégée.
    Get-WinEvent -FilterHashtable @{ LogName = $dns; StartTime = $Debut } -ErrorAction SilentlyContinue |
        ForEach-Object { if ($_.Message -match '[\w-]+\.example\b') { "DNS $($Matches[0])" } }
}

function Phase([string]$Mode) {
    $debut = Get-Date
    node "$PSScriptRoot/tor.mjs" $Mode $Dossier | Out-Host
    if ($LASTEXITCODE) { throw "essais « $Mode » en échec" }
    Start-Sleep 3
    @(Sorties $debut | Sort-Object -Unique)
}

$tor = Phase "tor"
Write-Host "Hors du proxy, fenêtre Tor : $($tor.Count) destination(s). $($tor -join ', ')"
if ($tor.Count) { throw "fuite" }
$temoin = Phase "temoin"
Write-Host "Témoin en direct : $($temoin -join ', ')"
if (-not ($temoin -match ' 3478$')) { throw "la mesure n'a pas vu la connexion STUN du témoin" }
if (-not ($temoin -match '\.example$| 53$')) { throw "la mesure n'a pas vu les noms demandés par le témoin" }
Phase "bascule" | Out-Null
Write-Host "ok   aucune fuite de la fenêtre Tor, et le témoin est bien détecté"
