# Vrai clavier et vrai écran sous Windows, à la place de xdotool :
#   clavier.ps1 -Titre MOTIF                     affiche le titre de la fenêtre visible trouvée
#   clavier.ps1 -Titre MOTIF -Touches "^+l","a"  la met devant puis tape (syntaxe de SendKeys)
#   clavier.ps1 -Titre MOTIF -Clic X,Y -Touches … clique dans la fenêtre, puis tape sans la remettre devant
#   clavier.ps1 -Titre MOTIF -Clic X,Y -Vers X   appuie en X,Y, glisse jusqu'à l'autre X, puis relâche
#   clavier.ps1 -Capture FICHIER.jpg             photographie l'écran
param([string]$Titre, [string[]]$Touches = @(), [int[]]$Clic, [int]$Vers = -1, [string]$Capture)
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
  [DllImport("user32")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32")] public static extern void mouse_event(uint d, int x, int y, uint n, IntPtr e);
  [DllImport("user32")] public static extern bool GetWindowRect(IntPtr f, int[] r);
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
if ($Clic) {
    $r = New-Object int[] 4
    [void][Fenetres]::GetWindowRect($f.Key, $r)
    [void][Fenetres]::SetCursorPos($r[0] + $Clic[0], $r[1] + $Clic[1])
    foreach ($d in 2, 4) {
        Start-Sleep -Milliseconds 150
        for ($i = 1; $d -eq 4 -and $Vers -ge 0 -and $i -le 20; $i++) {
            [void][Fenetres]::SetCursorPos($r[0] + $Clic[0] + ($Vers - $Clic[0]) * $i / 20, $r[1] + $Clic[1])
            Start-Sleep -Milliseconds 20
        }
        [Fenetres]::mouse_event($d, 0, 0, 0, [IntPtr]::Zero)
    }
    Start-Sleep -Milliseconds 1000
}
if ($Touches) {
    if (-not $Clic -and [Fenetres]::GetForegroundWindow() -ne $f.Key) {
        # Windows ne laisse passer devant que le programme qui vient de recevoir une touche. F15 ne fait rien.
        [Fenetres]::keybd_event(0x7E, 0, 0, [IntPtr]::Zero)
        [Fenetres]::keybd_event(0x7E, 0, 2, [IntPtr]::Zero)
        [void][Fenetres]::SetForegroundWindow($f.Key)
        Start-Sleep -Milliseconds 300
    }
    if (-not $Clic -and [Fenetres]::GetForegroundWindow() -ne $f.Key) { throw "« $($f.Value) » n'a pas pris le clavier" }
    foreach ($t in $Touches) { [System.Windows.Forms.SendKeys]::SendWait($t); Start-Sleep -Milliseconds 80 }
}
$f.Value
