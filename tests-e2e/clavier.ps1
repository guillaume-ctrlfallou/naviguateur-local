# Vrai clavier et vrai écran sous Windows, à la place de xdotool :
#   clavier.ps1 -Titre MOTIF                     affiche le titre de la fenêtre visible trouvée
#   clavier.ps1 -Titre MOTIF -Touches "^+l","a"  la met devant puis tape (syntaxe de SendKeys)
#   clavier.ps1 -Capture FICHIER.jpg             photographie l'écran
param([string]$Titre, [string[]]$Touches = @(), [string]$Capture)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.Runtime.InteropServices, System.Collections @"
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class Fenetres {
  delegate bool Visite(IntPtr f, IntPtr p);
  [DllImport("user32")] static extern bool EnumWindows(Visite v, IntPtr p);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr f);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr f, StringBuilder s, int n);
  [DllImport("user32")] public static extern bool SetForegroundWindow(IntPtr f);
  [DllImport("user32")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32")] public static extern void keybd_event(byte t, byte s, uint d, IntPtr e);
  public static List<KeyValuePair<IntPtr, string>> Visibles() {
    var toutes = new List<KeyValuePair<IntPtr, string>>();
    EnumWindows((f, p) => {
      var titre = new StringBuilder(300);
      if (IsWindowVisible(f) && GetWindowText(f, titre, 300) > 0)
        toutes.Add(new KeyValuePair<IntPtr, string>(f, titre.ToString()));
      return true;
    }, IntPtr.Zero);
    return toutes;
  }
}
"@
if ($Capture) {
    $e = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object System.Drawing.Bitmap $e.Width, $e.Height
    [System.Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $image.Size)
    $image.Save($Capture, [System.Drawing.Imaging.ImageFormat]::Jpeg)
    exit
}
$f = [Fenetres]::Visibles() | Where-Object { $_.Value -cmatch $Titre } | Select-Object -First 1
if (-not $f) { throw "aucune fenêtre « $Titre » parmi : $(([Fenetres]::Visibles()).Value -join ' | ')" }
if ($Touches) {
    if ([Fenetres]::GetForegroundWindow() -ne $f.Key) {
        # Windows ne laisse passer devant que le programme qui vient de recevoir une touche. F15 ne fait rien.
        [Fenetres]::keybd_event(0x7E, 0, 0, [IntPtr]::Zero)
        [Fenetres]::keybd_event(0x7E, 0, 2, [IntPtr]::Zero)
        [void][Fenetres]::SetForegroundWindow($f.Key)
        Start-Sleep -Milliseconds 300
    }
    if ([Fenetres]::GetForegroundWindow() -ne $f.Key) { throw "« $($f.Value) » n'a pas pris le clavier" }
    foreach ($t in $Touches) { [System.Windows.Forms.SendKeys]::SendWait($t); Start-Sleep -Milliseconds 80 }
}
$f.Value
