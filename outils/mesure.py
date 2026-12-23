"""Pilote et mesure Luciole.exe sans toucher à la souris.
  mesure.py etat            fenêtres : position, visibilité, propriétaire, ordre
  mesure.py capture X.png   image réelle de chaque carte, demandée à Windows
  mesure.py clic X Y        clic envoyé à la carte musique
  mesure.py cout SECONDES   mémoire et temps processeur sur la durée
"""
import ctypes as C, ctypes.wintypes as W, os, sys, time
u, g, k, ps = C.windll.user32, C.windll.gdi32, C.windll.kernel32, C.windll.psapi
for f, r, a in [(u.FindWindowExW, W.HWND, [W.HWND, W.HWND, W.LPCWSTR, W.LPCWSTR]), (u.GetWindow, W.HWND, [W.HWND, W.UINT]), (u.GetDC, W.HDC, [W.HWND]),
                (g.CreateCompatibleDC, W.HDC, [W.HDC]), (g.CreateDIBSection, W.HBITMAP, [W.HDC, C.c_void_p, W.UINT, C.c_void_p, W.HANDLE, W.DWORD]),
                (g.SelectObject, W.HGDIOBJ, [W.HDC, W.HGDIOBJ]), (u.PrintWindow, W.BOOL, [W.HWND, W.HDC, W.UINT]), (k.OpenProcess, W.HANDLE, [W.DWORD, W.BOOL, W.DWORD]),
                (u.PostMessageW, W.BOOL, [W.HWND, W.UINT, W.WPARAM, W.LPARAM]), (u.GetClassNameW, C.c_int, [W.HWND, W.LPWSTR, C.c_int])]:
    f.restype, f.argtypes = r, a


def cards():
    out, h = [], None
    while h := u.FindWindowExW(None, h, "Luciole-carte", None):
        if not u.IsWindowVisible(h): continue
        r = W.RECT(); u.GetWindowRect(h, C.byref(r)); out.append((h, r.left, r.top, r.right - r.left, r.bottom - r.top))
    return sorted(out, key=lambda c: (c[2], c[1]))


def cls(h):
    b = C.create_unicode_buffer(64); u.GetClassNameW(h, b, 64); return b.value


def pid():
    p = W.DWORD(); u.GetWindowThreadProcessId(cards()[0][0], C.byref(p)); return p.value


class Mem(C.Structure):
    _fields_ = [("cb", W.DWORD), ("faults", W.DWORD)] + [(n, C.c_size_t) for n in ("peakws", "ws", "a", "b", "c", "d", "pagefile", "peakpagefile", "private", "privatews", "shared")]


def usage(h):
    t = [W.FILETIME() for _ in range(4)]; k.GetProcessTimes(h, *map(C.byref, t))
    m = Mem(); m.cb = C.sizeof(m); ps.GetProcessMemoryInfo(h, C.byref(m), m.cb)
    cyc = C.c_ulonglong(); k.QueryProcessCycleTime(h, C.byref(cyc))
    return sum((x.dwHighDateTime << 32 | x.dwLowDateTime) / 1e4 for x in t[2:]), m, cyc.value


what = sys.argv[1]
if what == "etat":
    for h, *r in cards():
        print(r, "visible" if u.IsWindowVisible(h) else "CACHÉE", "| propriétaire:", cls(u.GetWindow(h, 4)), "| juste en dessous:", cls(u.GetWindow(h, 2)))
elif what == "clic":
    x, y = map(int, sys.argv[2:4]); h = next(c[0] for c in cards() if c[3] == 310)
    for m in (0x201, 0x202): u.PostMessageW(h, m, 1, y << 16 | x)
elif what == "capture":
    from PIL import Image
    cs = cards(); sheet = Image.new("RGB", (310, max(c[2] + c[4] for c in cs) - cs[0][2]), "#0038a0")
    for h, x, y, w, t in cs:
        head = (C.c_byte * 44)(); C.memmove(head, (C.c_int32 * 4)(40, w, -t, 1 | 32 << 16), 16)
        bits = C.c_void_p(); dc = g.CreateCompatibleDC(None); bmp = g.CreateDIBSection(None, head, 0, C.byref(bits), None, 0); g.SelectObject(dc, bmp)
        u.PrintWindow(h, dc, 2); sheet.paste(Image.frombuffer("RGB", (w, t), C.string_at(bits, w * t * 4), "raw", "BGRX"), (x - cs[0][1], y - cs[0][2]))
    sheet.resize((sheet.width * 2, sheet.height * 2), 0).save(sys.argv[2])
elif what == "cout":
    s = float(sys.argv[2]); h = k.OpenProcess(0x1000 | 0x400, False, pid()); a, _, c0 = usage(h); t0 = time.time(); time.sleep(s); b, m, c1 = usage(h); dt = time.time() - t0
    hc = W.DWORD(); k.GetProcessHandleCount(h, C.byref(hc)); mb = 1 << 20
    print(f"mémoire privée {m.private / mb:.1f} Mo (résidente privée {m.privatews / mb:.1f}, avec DLL partagées {m.ws / mb:.1f}) | processeur {b - a:.1f} ms sur {dt:.0f} s = {(b - a) / dt / 10 / os.cpu_count():.4f} % du PC | {(c1 - c0) / dt / 1e6:.2f} Mcycles/s | handles {hc.value} | GDI {u.GetGuiResources(h, 0)}")
