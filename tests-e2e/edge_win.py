"""Netflix dans la fenêtre commune, sous Windows : place, clavier, onglets, plein écran, arrêt.

Usage : python edge_win.py PAQUET_ESSAIS (demande pillow et websocket-client). Le port de débogage de
WebView2 passe par l'environnement, que seule la version d'essais transmet.
"""
import base64, ctypes as C, io, json, os, socket, subprocess, sys, tempfile, time, urllib.request, winreg
from ctypes import wintypes as W

import websocket
from PIL import ImageGrab

u = C.WinDLL("user32")
u.SetProcessDPIAware()
for nom in ("FindWindowW", "GetWindow", "GetForegroundWindow"):
    getattr(u, nom).restype = W.HWND
u.GetWindow.argtypes = [W.HWND, C.c_uint]
u.SetWindowPos.argtypes = [W.HWND, W.HWND, C.c_int, C.c_int, C.c_int, C.c_int, C.c_uint]
u.ShowWindow.argtypes = [W.HWND, C.c_int]
u.PostMessageW.argtypes = [W.HWND, C.c_uint, W.WPARAM, W.LPARAM]
u.IsWindowVisible.argtypes = [W.HWND]
u.GetClientRect.argtypes = u.GetWindowRect.argtypes = [W.HWND, C.POINTER(W.RECT)]
u.ClientToScreen.argtypes = [W.HWND, C.POINTER(W.POINT)]
MAJ, CTRL, ALT, ECHAP, ENTREE, TAB = 16, 17, 18, 27, 13, 9


echecs = []


def jusqua(quoi, condition, delai=12):
    fin, erreur = time.time() + delai, None
    while time.time() < fin:
        try:
            if valeur := condition():
                print("ok  ", quoi, flush=True)
                return valeur
        except (OSError, ValueError, websocket.WebSocketException) as e:
            erreur = e
        time.sleep(0.2)
    # Continuer : un seul passage montre tous les échecs.
    print("ÉCHEC", quoi, repr(erreur), "| premier plan", u.GetForegroundWindow(), flush=True)
    image(f"echec{len(echecs)}")
    echecs.append(quoi)


def touches(*vs):
    for v in vs:
        u.keybd_event(v, 0, 0, 0)
    for v in reversed(vs):
        u.keybd_event(v, 0, 2, 0)
    time.sleep(0.05)


def taper(texte):
    for c in texte:
        v = u.VkKeyScanW(C.c_wchar(c))
        touches(*([MAJ] if v & 256 else []), v & 255)


def cadre(h):
    r = W.RECT()
    u.GetWindowRect(h, C.byref(r))
    return r.left, r.top, r.right, r.bottom


def interieur(h):
    r, o = W.RECT(), W.POINT()
    u.GetClientRect(h, C.byref(r))
    u.ClientToScreen(h, C.byref(o))
    return o.x, o.y, o.x + r.right, o.y + r.bottom


def cliquer(x, y):
    u.SetCursorPos(x, y)
    time.sleep(0.2)
    u.mouse_event(2, 0, 0, 0, 0)
    u.mouse_event(4, 0, 0, 0, 0)
    time.sleep(0.5)


def image(nom):
    vue = ImageGrab.grab()
    vue.thumbnail((900, 700))
    sortie = io.BytesIO()
    vue.convert("P", palette=1, colors=32).save(sortie, "PNG", optimize=True)
    texte = base64.b64encode(sortie.getvalue()).decode()
    for i in range(0, len(texte), 4000):
        print(f"IMG {nom} {texte[i:i + 4000]}")


def evaluer(expression, vers=None):
    cibles = json.load(urllib.request.urlopen(f"http://127.0.0.1:{vers or port}/json/list", timeout=5))
    page = next(c for c in cibles if c["type"] == "page")
    ws = websocket.create_connection(page["webSocketDebuggerUrl"], suppress_origin=True, timeout=10)
    try:
        ws.send(json.dumps({"id": 1, "method": "Runtime.evaluate", "params": {
            "expression": expression, "userGesture": True, "returnByValue": True}}))
        while (reponse := json.loads(ws.recv())).get("id") != 1:
            pass
        return reponse["result"]["result"].get("value")
    finally:
        ws.close()


def reste():
    sortie = subprocess.run(["tasklist", "/fi", "imagename eq naviguateur-edge.exe"], capture_output=True)
    return b"naviguateur-edge" in sortie.stdout


with socket.create_server(("127.0.0.1", 0)) as s, socket.create_server(("127.0.0.1", 0)) as t:
    port, commune = s.getsockname()[1], t.getsockname()[1]
env = dict(os.environ, NAVIGUATEUR_ESSAI_SOCKS="9", NAVIGUATEUR_PORT_ESSAIS=str(commune),
           WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=f"--remote-debugging-port={port}")
# Règle d'administrateur : sur les machines de GitHub, WebView2 semble ignorer la variable.
cle = winreg.CreateKey(winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments")
winreg.SetValueEx(cle, "naviguateur-edge.exe", 0, winreg.REG_SZ, f"--remote-debugging-port={port}")
exe = os.path.join(os.path.abspath(sys.argv[1]), "naviguateur.exe")
donnees = tempfile.mkdtemp()
p = subprocess.Popen([exe, "--donnees=" + donnees, "https://www.netflix.com/"], env=env)
try:
    P = jusqua("fenêtre commune", lambda: u.FindWindowW(None, "Naviguateur"), 30)
    jusqua("avis avant le premier démarrage", lambda: "edge" == evaluer("document.querySelector('a[href*=jeton]') && location.host", commune))
    image("avis")
    assert not reste(), "le moteur d'Edge ne démarre pas sans accord"
    evaluer("document.querySelector('a[href*=jeton]').click()", commune)
    E = jusqua("fenêtre Netflix", lambda: u.FindWindowW("NaviguateurEdge", None), 30)
    jusqua("Netflix visible", lambda: u.IsWindowVisible(E))
    assert u.GetWindow(E, 4) == P, "possédée par la fenêtre commune"
    u.SetWindowPos(P, None, 10, 10, 980, 700, 0x14)

    def en_place():
        (g, h, d, b), (G, H, D, B) = cadre(E), interieur(P)
        # La fenêtre garde un bord de 4 points pour la souris.
        return abs(g - G) < 10 and abs(d - D) < 10 and H + 40 < h < H + 200 and b <= B + 2 and b - h > 300
    print("commune", P, "Netflix", E)
    jusqua("Netflix sous la barre d'adresse", en_place)
    jusqua("page chargée", lambda: evaluer("document.readyState=='complete' && location.host.endsWith('netflix.com')"))
    time.sleep(2)
    image("page")

    with open(os.path.join(donnees, "reglages.txt"), encoding="utf-8") as f:
        assert "edge=netflix" in f.read(), "accord retenu"

    g, h, d, b = cadre(E)
    cliquer((g + d) // 2, h + 250)
    jusqua("clavier dans la page", lambda: evaluer("document.hasFocus()"))
    touches(CTRL, ord("T"))
    jusqua("Ctrl+T cache Netflix", lambda: not u.IsWindowVisible(E))
    jusqua("clavier dans la fenêtre commune", lambda: u.GetForegroundWindow() == P)
    touches(CTRL, TAB)
    jusqua("Ctrl+Tab le remontre", lambda: u.IsWindowVisible(E))
    jusqua("clavier rendu à Netflix", lambda: u.GetForegroundWindow() == E and evaluer("document.hasFocus()"))

    touches(CTRL, ord("L"))
    jusqua("Ctrl+L va à la barre d'adresse", lambda: u.GetForegroundWindow() == P)
    time.sleep(0.5)
    taper("https://www.netflix.com/login")
    touches(ENTREE)
    jusqua("adresse tapée suivie", lambda: evaluer("location.pathname.includes('login')"))
    jusqua("clavier rendu après l'adresse", lambda: u.GetForegroundWindow() == E)
    time.sleep(1)
    image("adresse")
    touches(ALT, 0x25)
    jusqua("Alt+Gauche revient", lambda: evaluer("!location.pathname.includes('login')"))

    evaluer("document.documentElement.requestFullscreen()")
    ecran = (0, 0, u.GetSystemMetrics(0), u.GetSystemMetrics(1))
    jusqua("plein écran", lambda: cadre(E)[:3] == ecran[:3] and cadre(E)[3] >= ecran[3] - 60)
    image("plein")
    jusqua("tout l'écran après l'avis", lambda: cadre(E) == ecran)
    touches(ECHAP)
    jusqua("Échap en sort", en_place)

    evaluer("document.documentElement.requestFullscreen()")
    jusqua("plein écran, encore", lambda: cadre(E)[:3] == ecran[:3])
    touches(CTRL, TAB)
    jusqua("changer d'onglet en sort", lambda: not u.IsWindowVisible(E) and cadre(P) != ecran)
    touches(CTRL, TAB)
    jusqua("retour à Netflix, hors plein écran", lambda: u.IsWindowVisible(E) and en_place())
    jusqua("la page le sait", lambda: evaluer("!document.fullscreenElement"))

    u.ShowWindow(P, 6)
    jusqua("réduit avec la fenêtre", lambda: not u.IsWindowVisible(E) or cadre(E)[2] <= 0)
    u.ShowWindow(P, 9)
    jusqua("rétabli avec elle", lambda: u.IsWindowVisible(E) and en_place())

    evaluer("location.href = 'https://example.com/'")
    time.sleep(2)
    assert evaluer("location.host.endsWith('netflix.com')"), "un autre site ne s'affiche pas ici"
    image("fin")

    u.PostMessageW(P, 0x10, 0, 0)
    assert p.wait(20) == 0, "arrêt propre"
    print("ok   arrêt propre")
    jusqua("plus de processus Edge", lambda: not reste())
    assert not echecs, echecs
except BaseException:
    image("echec")
    print(subprocess.run(["powershell", "-c", "Get-CimInstance Win32_Process -Filter \"name='msedgewebview2.exe'\" | "
                          "Select -First 2 -Expand CommandLine"], capture_output=True, text=True).stdout)
    raise
finally:
    winreg.DeleteValue(cle, "naviguateur-edge.exe")
    subprocess.run(["taskkill", "/f", "/im", "naviguateur.exe"], capture_output=True)
    subprocess.run(["taskkill", "/f", "/im", "naviguateur-edge.exe"], capture_output=True)
