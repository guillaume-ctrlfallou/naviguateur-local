# Crée la fiche de naviguateur.exe dans le pilote NVIDIA, pour que l'option « fréquence d'images max.
# des applications en arrière-plan » ne ralentisse plus les vidéos. Voir docs/architecture.md.
# Clic droit, « Exécuter avec PowerShell ». Ajouter -Supprimer pour retirer la fiche.
param([switch]$Supprimer)
$ErrorActionPreference = 'Stop'

$moi = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $moi.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    $arguments = '-NoProfile -ExecutionPolicy Bypass -File "{0}"' -f $PSCommandPath
    if ($Supprimer) { $arguments += ' -Supprimer' }
    Start-Process powershell -Verb RunAs -Wait -ArgumentList $arguments
    exit
}

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class FicheNvidia {
    const string Nom = "naviguateur", Programme = "naviguateur.exe";
    // Réglage non documenté, présent dans les fiches livrées par NVIDIA. À 0, la limite ne s'applique pas.
    const int LimiteArrierePlan = 0x1077A11A;
    const int TailleProfil = 4116, TailleApplication = 12296, TailleReglage = 12320, V1 = 1 << 16;
    const int ProfilIntrouvable = -163;

    [DllImport("nvapi64.dll", EntryPoint = "nvapi_QueryInterface", CallingConvention = CallingConvention.Cdecl)]
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    static extern IntPtr Fonction(uint id);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int Sans();
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int Ouvrir(out IntPtr session);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int Un(IntPtr session);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int Deux(IntPtr session, IntPtr a);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int Trois(IntPtr session, IntPtr a, IntPtr b);
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)] delegate int Profil(IntPtr session, IntPtr a, out IntPtr profil);

    static T Api<T>(uint id) {
        IntPtr f = Fonction(id);
        if (f == IntPtr.Zero) throw new Exception("Fonction absente du pilote NVIDIA : 0x" + id.ToString("X8"));
        return (T)(object)Marshal.GetDelegateForFunctionPointer(f, typeof(T));
    }
    static void Exiger(string etape, int code) {
        if (code != 0) throw new Exception("Le pilote NVIDIA refuse (" + etape + ", code " + code + ").");
    }
    static IntPtr Bloc(int taille) {
        IntPtr p = Marshal.AllocHGlobal(taille);
        Marshal.Copy(new byte[taille], 0, p, taille);
        return p;
    }
    static void Texte(IntPtr p, int position, string s) {
        byte[] octets = Encoding.Unicode.GetBytes(s);
        Marshal.Copy(octets, 0, IntPtr.Add(p, position), octets.Length);
    }

    public static void Ecrire(bool creer) {
        IntPtr s, profil;
        Exiger("Initialize", Api<Sans>(0x0150E828)());
        Exiger("CreateSession", Api<Ouvrir>(0x0694D52E)(out s));
        Exiger("LoadSettings", Api<Un>(0x375DBD6B)(s));

        IntPtr nom = Bloc(4096);
        Texte(nom, 0, Nom);
        int trouve = Api<Profil>(0x7E4A9A0B)(s, nom, out profil);
        if (trouve == 0) Exiger("DeleteProfile", Api<Deux>(0x17093206)(s, profil));
        else if (trouve != ProfilIntrouvable) Exiger("FindProfileByName", trouve);

        if (creer) {
            IntPtr p = Bloc(TailleProfil);
            Marshal.WriteInt32(p, TailleProfil | V1);
            Texte(p, 4, Nom);
            Marshal.WriteInt32(p, 4100, 1); // cartes GeForce
            Exiger("CreateProfile", Api<Profil>(0xCC176068)(s, p, out profil));

            IntPtr a = Bloc(TailleApplication);
            Marshal.WriteInt32(a, TailleApplication | V1);
            Texte(a, 8, Programme);
            Exiger("CreateApplication", Api<Trois>(0x4347A9DE)(s, profil, a));

            IntPtr r = Bloc(TailleReglage); // type entier et valeur 0 : déjà à zéro dans le bloc
            Marshal.WriteInt32(r, TailleReglage | V1);
            Marshal.WriteInt32(r, 4100, LimiteArrierePlan);
            Exiger("SetSetting", Api<Trois>(0x577DD202)(s, profil, r));
        }
        Exiger("SaveSettings", Api<Un>(0xFCBC7E14)(s)); // rien n'est écrit avant cet appel
    }
}
'@

try {
    [FicheNvidia]::Ecrire(-not $Supprimer)
    if ($Supprimer) { 'Fiche NVIDIA supprimée.' } else { 'Fiche NVIDIA créée. Relancez le navigateur.' }
    $code = 0
} catch {
    $erreur = $_.Exception.GetBaseException()
    if ($erreur -is [DllNotFoundException]) { 'Aucun pilote NVIDIA sur ce PC : rien à faire.'; $code = 0 }
    else { "Échec : $($erreur.Message)"; $code = 1 }
}
if (-not [Console]::IsInputRedirected) { Read-Host 'Entrée pour fermer' | Out-Null }
exit $code
