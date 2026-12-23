"""Lance un script Python dans une session Windows séparée et invisible : ses fenêtres, son presse-papiers et sa Luciole
n'ont rien à voir avec ceux du bureau. Le registre, lui, reste partagé.
  python outils/ailleurs.py essai.py
"""
import ctypes as C, ctypes.wintypes as W, msvcrt, os, sys, tempfile

u, k = C.windll.user32, C.windll.kernel32
for f, r, a in [(u.CreateWindowStationW, C.c_void_p, [W.LPCWSTR, W.DWORD, W.DWORD, C.c_void_p]), (u.GetProcessWindowStation, C.c_void_p, []),
                (u.SetProcessWindowStation, W.BOOL, [C.c_void_p]), (u.CreateDesktopW, C.c_void_p, [W.LPCWSTR, C.c_void_p, C.c_void_p, W.DWORD, W.DWORD, C.c_void_p]),
                (u.GetUserObjectInformationW, W.BOOL, [C.c_void_p, C.c_int, C.c_void_p, W.DWORD, C.c_void_p]), (k.WaitForSingleObject, W.DWORD, [W.HANDLE, W.DWORD]),
                (k.SetHandleInformation, W.BOOL, [W.HANDLE, W.DWORD, W.DWORD])]:
    f.restype, f.argtypes = r, a


class Startup(C.Structure):
    _fields_ = [("cb", W.DWORD), ("r1", W.LPWSTR), ("desktop", W.LPWSTR), ("title", W.LPWSTR)] + [(n, W.DWORD) for n in "abcdefg"] + [
        ("flags", W.DWORD), ("show", W.WORD), ("cb2", W.WORD), ("r2", C.c_void_p), ("stdin", W.HANDLE), ("stdout", W.HANDLE), ("stderr", W.HANDLE)]


class Process(C.Structure):
    _fields_ = [("process", W.HANDLE), ("thread", W.HANDLE), ("pid", W.DWORD), ("tid", W.DWORD)]


home, station, name = u.GetProcessWindowStation(), u.CreateWindowStationW(None, 0, 0xF037F, None), C.create_unicode_buffer(200)
u.SetProcessWindowStation(station)
desktop = u.CreateDesktopW("essai", None, None, 0, 0xF01FF, None)
u.GetUserObjectInformationW(station, 2, name, 400, None)
u.SetProcessWindowStation(home)
with tempfile.TemporaryFile() as out:
    handle = msvcrt.get_osfhandle(out.fileno())
    k.SetHandleInformation(handle, 1, 1)
    start, child = Startup(cb=C.sizeof(Startup), desktop=name.value + "\\essai", flags=0x100, stdout=handle, stderr=handle), Process()
    command = C.create_unicode_buffer(f'"{sys.executable}" "{os.path.abspath(sys.argv[1])}"')
    if not k.CreateProcessW(None, command, None, None, True, 0x08000000, None, None, C.byref(start), C.byref(child)):
        sys.exit(f"Impossible de lancer le script : {k.GetLastError()}")
    if k.WaitForSingleObject(child.process, 60_000):
        print("Toujours en cours après une minute.")
    out.seek(0)
    print(out.read().decode("utf-8", "replace"))
