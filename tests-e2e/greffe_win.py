# Essai jetable : la fenêtre de l'instance Tor tient-elle dans la fenêtre Comptes, sous Windows ?
import base64, ctypes as C, http.server, io, os, socket, subprocess, sys, tempfile, threading, time
from ctypes import wintypes as W
from PIL import ImageGrab, ImageDraw, Image
u = C.WinDLL("user32", use_last_error=True)
u.FindWindowW.restype = W.HWND; u.SetParent.argtypes = [W.HWND, W.HWND]; u.SetParent.restype = W.HWND
u.GetWindowLongPtrW.restype = C.c_ssize_t; u.GetWindowLongPtrW.argtypes = [W.HWND, C.c_int]
u.SetWindowLongPtrW.argtypes = [W.HWND, C.c_int, C.c_ssize_t]
u.SetWindowPos.argtypes = [W.HWND, W.HWND, C.c_int, C.c_int, C.c_int, C.c_int, C.c_uint]
for f in ("GetWindowRect", "GetClientRect"): getattr(u, f).argtypes = [W.HWND, C.POINTER(W.RECT)]
u.ShowWindow.argtypes = [W.HWND, C.c_int]; u.SetForegroundWindow.argtypes = [W.HWND]
u.SendMessageW.argtypes = [W.HWND, C.c_uint, W.WPARAM, W.LPARAM]; u.GetForegroundWindow.restype = W.HWND
PAGE = b"""<!doctype html><title>Essai</title><body style="font:20px sans-serif;background:#fed"><h1>Page sous Tor</h1><input id=i size=30><select><option>un<option>deux<option>trois</select><button onclick="document.body.style.background='#9f9'">Clic</button>"""
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s): s.send_response(200); s.send_header("Content-Type", "text/html"); s.end_headers(); s.wfile.write(PAGE)
    def log_message(*a): pass
web = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=web.serve_forever, daemon=True).start()
s = socket.create_server(("127.0.0.1", 0))
def pipe(a, b):
    try:
        while d := a.recv(65536): b.sendall(d)
    except OSError: pass
    b.close()
def f(c):
    c.recv(262); c.sendall(b"\5\0"); c.recv(4); c.recv(c.recv(1)[0]); c.recv(2); c.sendall(b"\5\0\0\1" + bytes(6))
    v = socket.create_connection(web.server_address); threading.Thread(target=pipe, args=(c, v), daemon=True).start(); pipe(v, c)
def boucle():
    while 1: threading.Thread(target=f, args=(s.accept()[0],), daemon=True).start()
threading.Thread(target=boucle, daemon=True).start()
exe, d = os.path.abspath(sys.argv[1]) + "\\naviguateur.exe", tempfile.mkdtemp()
env = dict(os.environ, NAVIGUATEUR_ESSAI_SOCKS=str(s.getsockname()[1]))
def attend(t):
    for _ in range(150):
        if h := u.FindWindowW(None, t): return h
        time.sleep(.2)
    raise SystemExit("fenêtre absente : " + t)
def cl(x, y): u.SetCursorPos(x, y); time.sleep(.2); u.mouse_event(2, 0, 0, 0, 0); u.mouse_event(4, 0, 0, 0, 0); time.sleep(1)
def tape(t):
    for c in t.upper(): u.keybd_event(ord(c), 0, 0, 0); u.keybd_event(ord(c), 0, 2, 0); time.sleep(.05)
    time.sleep(.7)
vues = []
def vue(n): i = ImageGrab.grab(); ImageDraw.Draw(i).text((400, 5), n, fill="red"); vues.append(i); print(n, "premier plan", u.GetForegroundWindow(), flush=True)
subprocess.Popen([exe, "--espace=comptes", "--donnees=" + d], env=env); P = attend("Naviguateur"); time.sleep(4)
subprocess.Popen([exe, "--espace=tor", "--donnees=" + d], env=dict(env, NAVIGUATEUR_ADRESSE="http://essai.example/")); T = attend("Naviguateur : Tor"); time.sleep(5)
print("P", P, "T", T, "ecran", ImageGrab.grab().size)
u.SetWindowPos(P, None, 0, 0, 900, 640, 0x14); time.sleep(1)
r = W.RECT(); u.GetClientRect(P, C.byref(r))
u.ShowWindow(T, 0)
st = u.GetWindowLongPtrW(T, -16); print("style", hex(st & 0xffffffff))
u.SetWindowLongPtrW(T, -16, (st & ~0x80CF0000 | 0x40000000) & 0x7fffffff)
print("SetParent", u.SetParent(T, P), C.get_last_error())
u.SetWindowPos(T, 0, 0, 44, r.right, r.bottom - 44, 0x20 | 0x40); time.sleep(2)
u.SetForegroundWindow(P); vue("1 greffe")
r = W.RECT(); u.GetWindowRect(T, C.byref(r)); print("T a", r.left, r.top, r.right, r.bottom)
cl(r.left + 100, r.top + 170); tape("abc"); vue("2 champ de la page")
cl(r.left + 400, r.top + 60); tape("def"); vue("3 barre d'adresse")
u.SetWindowPos(P, None, 60, 60, 800, 600, 0x14); time.sleep(1); r2 = W.RECT(); u.GetWindowRect(T, C.byref(r2))
u.GetClientRect(P, C.byref(r)); u.SetWindowPos(T, 0, 0, 44, r.right, r.bottom - 44, 0x4); time.sleep(1)
cl(r2.left + 335, r2.top + 170); vue("4 liste apres deplacement"); u.keybd_event(27, 0, 0, 0); u.keybd_event(27, 0, 2, 0); time.sleep(.5)
cl(r2.right - 175, r2.top + 60); vue("5 menu")
W0, H0 = vues[0].size
p = Image.new("RGB", (W0 * 2, H0 * 3))
for i, v in enumerate(vues): p.paste(v, (i % 2 * W0, i // 2 * H0))
b = io.BytesIO(); p.convert("P", palette=Image.ADAPTIVE, colors=32).save(b, "PNG", optimize=True); t = base64.b64encode(b.getvalue()).decode()
for i in range(0, len(t), 4000): print("IMG " + t[i:i + 4000])
subprocess.run(["taskkill", "/f", "/im", "naviguateur.exe"], capture_output=True)
