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
u.IsZoomed.argtypes = [W.HWND]; u.ShowWindow.argtypes = [W.HWND, C.c_int]; u.SetForegroundWindow.argtypes = [W.HWND]
u.SendMessageW.argtypes = [W.HWND, C.c_uint, W.WPARAM, W.LPARAM]; u.GetForegroundWindow.restype = W.HWND
PAGE = b"""<!doctype html><title>Essai</title><body style="font:20px sans-serif;background:#fed"><h1>Page sous Tor</h1><input id=i size=30><select><option>un<option>deux<option>trois</select><button onclick="document.body.style.background='#9f9'">Clic</button><p><a href="https://www.youtube.com/watch?v=x" style="position:absolute;left:20px;top:200px">YouTube</a>"""
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s): s.send_response(200); s.send_header("Content-Type", "text/html"); s.end_headers(); s.wfile.write(PAGE)
    def log_message(*a): pass
web = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=web.serve_forever, daemon=True).start()
s = socket.create_server(("127.0.0.1", 0))
def pipe(a, b):
    try:
        while d := a.recv(65536): b.sendall(d)
    except OSError: pass
    try: b.shutdown(1)
    except OSError: pass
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
def k(*vs):
    for v in vs: u.keybd_event(v, 0, 0, 0)
    for v in reversed(vs): u.keybd_event(v, 0, 2, 0)
    time.sleep(.05)
def tape(t):
    for c in t:
        v = u.VkKeyScanW(C.c_wchar(c)); k(*([16] if v & 256 else []), v & 255)
    time.sleep(.7)
u.GetWindow.restype = W.HWND; u.GetWindow.argtypes = [W.HWND, C.c_uint]; u.IsWindow.argtypes = [W.HWND]; u.IsWindowVisible.argtypes = [W.HWND]; u.ClientToScreen.argtypes = [W.HWND, C.POINTER(W.POINT)]
u.GetWindowTextW.argtypes = [W.HWND, W.LPWSTR, C.c_int]
vues = []
def nom(h): b = C.create_unicode_buffer(99); u.GetWindowTextW(h, b, 99); return b.value
def vue(n): i = ImageGrab.grab(); ImageDraw.Draw(i).text((400, 5), n, fill="red"); vues.append(i); h = u.GetForegroundWindow(); print(n, "| premier plan", h, nom(h), flush=True)
p = subprocess.Popen([exe, "--espace=comptes", "--donnees=" + d], env=env); P = attend("Naviguateur"); time.sleep(5)
u.SetWindowPos(P, None, 0, 0, 1000, 690, 0x14); time.sleep(1)
def client():
    r = W.RECT(); o = W.POINT(); u.GetClientRect(P, C.byref(r)); u.ClientToScreen(P, C.byref(o)); return o.x, o.y, r.right, r.bottom
def c(x, y):
    ox, oy, w, h = client(); cl(ox + (x if x > 0 else w + x), oy + y)
vue("00 hub"); c(500, 71); tape("http://essai.example/page.html"); k(13); time.sleep(9); vue("0 onglet Tor")
T = attend("Naviguateur : Tor"); print("P", P, "T", T, "possede par", u.GetWindow(T, 4), "client", client())
r = W.RECT(); u.GetWindowRect(T, C.byref(r)); print("T a", r.left, r.top, r.right, r.bottom)
c(260, 22); time.sleep(1); c(60, 22); vue("1 page")
c(104, 215); tape("abc"); vue("2 champ")
c(284, 215); vue("3 liste"); k(27); time.sleep(.5)
u.SetWindowPos(P, None, 20, 40, 940, 600, 0x14); time.sleep(1); c(284, 215); vue("4 liste apres deplacement"); k(27); time.sleep(.5)
c(-26, 71); vue("5 menu"); k(27); time.sleep(.5)
c(300, 22); vue("6 onglet Hub"); print("T visible", u.IsWindowVisible(T))
c(60, 22); time.sleep(1); tape("def"); vue("7 retour Tor")
c(104, 215); tape("ghi"); vue("8 champ")
ox, oy, w, h = client(); u.SetCursorPos(ox + 620, oy + 22); time.sleep(.2); u.mouse_event(2, 0, 0, 0, 0)
for i in range(6): u.mouse_event(1, 8, 5, 0, 0); time.sleep(.05)
time.sleep(.3); vue("9 pendant le glisser"); u.mouse_event(4, 0, 0, 0, 0); time.sleep(.5)
u.ShowWindow(P, 6); time.sleep(1); vue("10 reduite"); u.ShowWindow(P, 9); time.sleep(1); c(104, 215); tape("j"); vue("11 restauree")
c(54, 310); time.sleep(1); vue("11b question"); c(270, 300); time.sleep(3); vue("11c compte"); c(60, 22); time.sleep(1)
c(-70, 22); time.sleep(1); vue("11d agrandie"); print("agrandie", u.IsZoomed(P), client()); c(-70, 22); time.sleep(1); print("retablie", u.IsZoomed(P), client())
ox, oy, w, h = client(); u.SetCursorPos(ox + w - 2, oy + 300); time.sleep(.2); u.mouse_event(2, 0, 0, 0, 0)
for i in range(6): u.mouse_event(1, -12, 0, 0, 0); time.sleep(.05)
u.mouse_event(4, 0, 0, 0, 0); time.sleep(.5); print("bord tire :", w, "puis", client()[2])
k(0x12, 0x73); time.sleep(5); print("Alt+F4 : P", u.IsWindow(P), "T", u.IsWindow(T), "code", p.poll()); vue("12 fin")
for n, h in (("T", T), ("P", P)):
    if p.poll() is None: u.PostMessageW(W.HWND(h), 16, 0, 0); time.sleep(5); print("WM_CLOSE", n, ": P", u.IsWindow(P), "code", p.poll())
d = tempfile.mkdtemp(); p = subprocess.Popen([exe, "--espace=comptes", "--donnees=" + d], env=env); P = attend("Naviguateur"); time.sleep(5)
c(200, 400); k(0x12, 0x73); time.sleep(5); print("Alt+F4 dans Comptes : P", u.IsWindow(P), "code", p.poll())
l, h = 768, 576
p = Image.new("RGB", (l * 2, h * 9))
for i, v in enumerate(vues): p.paste(v.resize((l, h)), (i % 2 * l, i // 2 * h))
b = io.BytesIO(); p.convert("P", palette=Image.ADAPTIVE, colors=32).save(b, "PNG", optimize=True); t = base64.b64encode(b.getvalue()).decode()
for i in range(0, len(t), 4000): print("IMG " + t[i:i + 4000])
subprocess.run(["taskkill", "/f", "/im", "naviguateur.exe"], capture_output=True)
