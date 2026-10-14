#!/usr/bin/env python3
"""Simulated mouse and keyboard input on the UI-check display (XTest through ctypes).

Usage (run with `python3 -I`; -r ID is the run id start.sh printed, required, before the command):
  input.py -r ID click X Y [--button N] [--double]
  input.py -r ID move X Y
  input.py -r ID key KEYSYM [--count N]  KEYSYM like Tab, Right, space, question; modifiers: ctrl+a,
                                         shift+Tab (Shift is added by itself for shifted symbols like ?)
  input.py -r ID type TEXT               printable ASCII and newline only; no layout-specific keys
  input.py -r ID close-extra-windows     WM_DELETE_WINDOW to every mapped top-level window except the
                                         one titled "ScDJ" (the largest one if none has that title)
Refuses (exit 1) if the run's Xvfb is gone or its pid no longer matches the state file.
"""
import argparse
import ctypes
import os
import sys
import time

x11 = ctypes.CDLL("libX11.so.6")
xt = ctypes.CDLL("libXtst.so.6")
P, UL = ctypes.c_void_p, ctypes.c_ulong

x11.XOpenDisplay.restype = P
x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
x11.XFlush.argtypes = [P]
x11.XCloseDisplay.argtypes = [P]
x11.XDefaultRootWindow.restype = UL
x11.XDefaultRootWindow.argtypes = [P]
x11.XStringToKeysym.restype = UL
x11.XStringToKeysym.argtypes = [ctypes.c_char_p]
x11.XKeysymToKeycode.restype = ctypes.c_ubyte
x11.XKeysymToKeycode.argtypes = [P, UL]
x11.XKeycodeToKeysym.restype = UL
x11.XKeycodeToKeysym.argtypes = [P, ctypes.c_ubyte, ctypes.c_int]
x11.XInternAtom.restype = UL
x11.XInternAtom.argtypes = [P, ctypes.c_char_p, ctypes.c_int]
xt.XTestFakeMotionEvent.argtypes = [P, ctypes.c_int, ctypes.c_int, ctypes.c_int, UL]
xt.XTestFakeButtonEvent.argtypes = [P, ctypes.c_uint, ctypes.c_int, UL]
xt.XTestFakeKeyEvent.argtypes = [P, ctypes.c_uint, ctypes.c_int, UL]


class Attrs(ctypes.Structure):  # XWindowAttributes
    _fields_ = [(n, ctypes.c_int) for n in ("x", "y", "width", "height", "border_width", "depth")] + [
        ("visual", P), ("root", UL), ("class_", ctypes.c_int), ("bit_gravity", ctypes.c_int),
        ("win_gravity", ctypes.c_int), ("backing_store", ctypes.c_int), ("backing_planes", UL),
        ("backing_pixel", UL), ("save_under", ctypes.c_int), ("colormap", UL),
        ("map_installed", ctypes.c_int), ("map_state", ctypes.c_int), ("all_event_masks", ctypes.c_long),
        ("your_event_mask", ctypes.c_long), ("do_not_propagate_mask", ctypes.c_long),
        ("override_redirect", ctypes.c_int), ("screen", P)]


class ClientMessage(ctypes.Union):  # XEvent (padded to its real size) as an XClientMessageEvent
    class Msg(ctypes.Structure):
        _fields_ = [("type", ctypes.c_int), ("serial", UL), ("send_event", ctypes.c_int), ("display", P),
                    ("window", UL), ("message_type", UL), ("format", ctypes.c_int), ("data", ctypes.c_long * 5)]
    _fields_ = [("msg", Msg), ("pad", ctypes.c_long * 24)]


x11.XGetWindowAttributes.argtypes = [P, UL, ctypes.POINTER(Attrs)]
x11.XQueryTree.argtypes = [P, UL, ctypes.POINTER(UL), ctypes.POINTER(UL),
                           ctypes.POINTER(ctypes.POINTER(UL)), ctypes.POINTER(ctypes.c_uint)]
x11.XSendEvent.argtypes = [P, UL, ctypes.c_int, ctypes.c_long, ctypes.POINTER(ClientMessage)]
x11.XFree.argtypes = [P]
x11.XFetchName.argtypes = [P, UL, ctypes.POINTER(ctypes.c_char_p)]

# A window that vanishes mid-request raises an X error, which would kill the process: ignore them.
ERROR_HANDLER = ctypes.CFUNCTYPE(ctypes.c_int, P, P)(lambda display, event: 0)
x11.XSetErrorHandler.restype = P
x11.XSetErrorHandler(ERROR_HANDLER)

MAIN_TITLE = b"ScDJ"  # window title, apps/desktop/src-tauri/tauri.conf.json

CLIENT_MESSAGE, IS_VIEWABLE = 33, 2


def proc_start(pid):
    try:  # field 22 of /proc/PID/stat; the command name (field 2) may contain spaces
        return open(f"/proc/{pid}/stat").read().rsplit(") ", 1)[1].split()[19]
    except (OSError, IndexError):
        return None


def run_display(run_id):
    """Verify the run's Xvfb (pid, start time, command line) and return its display; sets XAUTHORITY."""
    if not run_id.isdigit():
        sys.exit(f"bad run id {run_id!r}")
    run = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "target", "uicheck", f"run-{run_id}")
    st = {}
    try:
        for line in open(os.path.join(run, "state")):
            k, _, v = line.strip().partition("=")
            st[k] = v
        pid = st["XVFB_PID"]
        cmd = open(f"/proc/{pid}/cmdline", "rb").read().replace(b"\0", b" ").decode(errors="replace")
        if proc_start(pid) != st["XVFB_START"] or f"Xvfb :{run_id} " not in cmd:
            raise KeyError
    except (OSError, KeyError):
        sys.exit(f"run {run_id} is gone (see scripts/uicheck/list.sh)")
    os.environ["XAUTHORITY"] = os.path.join(os.path.abspath(run), "Xauthority")
    return ":" + st["DISPLAY_NUM"]


MODIFIERS = {"ctrl": "Control_L", "shift": "Shift_L", "alt": "Alt_L", "super": "Super_L"}


def keycode(d, name):
    name = MODIFIERS.get(name.lower(), name)
    sym = x11.XStringToKeysym(name.encode())
    kc = x11.XKeysymToKeycode(d, sym) if sym else 0
    if not kc:
        sys.exit(f"unknown key: {name}")
    return kc, sym


def key_event(d, kc, down):
    xt.XTestFakeKeyEvent(d, kc, down, 0)
    x11.XFlush(d)
    time.sleep(0.05)


def click(d, a):
    xt.XTestFakeMotionEvent(d, -1, a.x, a.y, 0)
    x11.XFlush(d)
    time.sleep(0.15)
    for _ in range(2 if a.double else 1):
        for down in (1, 0):
            xt.XTestFakeButtonEvent(d, a.button, down, 0)
            x11.XFlush(d)
            time.sleep(0.06)


def move(d, a):
    xt.XTestFakeMotionEvent(d, -1, a.x, a.y, 0)
    x11.XFlush(d)
    time.sleep(0.15)


def key(d, a):
    codes = []
    for part in a.keysym.split("+"):
        kc, sym = keycode(d, part)
        if x11.XKeycodeToKeysym(d, kc, 0) != sym and x11.XKeycodeToKeysym(d, kc, 1) == sym:
            shift = keycode(d, "Shift_L")[0]  # shifted symbol (e.g. question): hold Shift
            if shift not in codes:
                codes.append(shift)
        codes.append(kc)
    for _ in range(a.count):
        for kc in codes:
            key_event(d, kc, 1)
        for kc in reversed(codes):
            key_event(d, kc, 0)
        time.sleep(0.1)


def type_text(d, a):
    shift = keycode(d, "Shift_L")[0]
    for ch in a.text:
        if ch == "\n":
            kc, sym = keycode(d, "Return")
        elif " " <= ch <= "~":
            sym = ord(ch)  # Latin-1 keysyms equal their code points
            kc = x11.XKeysymToKeycode(d, sym)
            if not kc:
                sys.exit(f"cannot type {ch!r}")
        else:
            sys.exit(f"cannot type {ch!r} (ASCII only)")
        need_shift = x11.XKeycodeToKeysym(d, kc, 0) != sym and ch != "\n"
        if need_shift:
            key_event(d, shift, 1)
        key_event(d, kc, 1)
        key_event(d, kc, 0)
        if need_shift:
            key_event(d, shift, 0)
        time.sleep(0.05)


def close_extra_windows(d, a):
    root = x11.XDefaultRootWindow(d)
    r, parent, kids, n = UL(), UL(), ctypes.POINTER(UL)(), ctypes.c_uint()
    x11.XQueryTree(d, root, ctypes.byref(r), ctypes.byref(parent), ctypes.byref(kids), ctypes.byref(n))
    wins = []
    for i in range(n.value):
        at = Attrs()
        x11.XGetWindowAttributes(d, kids[i], ctypes.byref(at))
        if at.map_state == IS_VIEWABLE and not at.override_redirect:
            name = ctypes.c_char_p()
            title = name.value if x11.XFetchName(d, kids[i], ctypes.byref(name)) and name.value else b""
            wins.append((at.width * at.height, kids[i], at.width, at.height, title))
    if kids:
        x11.XFree(kids)
    wins.sort(reverse=True)
    if not wins:
        print("no top-level windows")
    main = [w for w in wins if w[4] == MAIN_TITLE]
    if wins and not main:
        print(f'no window titled "{MAIN_TITLE.decode()}"; keeping the largest')
        main = wins[:1]
    extra = [w for w in wins if w is not main[0]] if wins else []
    protocols, delete = x11.XInternAtom(d, b"WM_PROTOCOLS", 0), x11.XInternAtom(d, b"WM_DELETE_WINDOW", 0)
    for _, win, w, h, _ in extra:
        ev = ClientMessage()
        ev.msg.type, ev.msg.window, ev.msg.message_type, ev.msg.format = CLIENT_MESSAGE, win, protocols, 32
        ev.msg.data[0], ev.msg.data[1] = delete, 0  # CurrentTime
        x11.XSendEvent(d, win, 0, 0, ctypes.byref(ev))
        x11.XFlush(d)
        print(f"closed window 0x{win:x} ({w}x{h})")
    if wins and not extra:
        print("no extra windows")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("-r", dest="run", required=True, metavar="ID", help="run id printed by start.sh")
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name, fn in (("click", click), ("move", move)):
        p = sub.add_parser(name)
        p.add_argument("x", type=int)
        p.add_argument("y", type=int)
        if name == "click":
            p.add_argument("--button", type=int, default=1)
            p.add_argument("--double", action="store_true")
        p.set_defaults(fn=fn)
    p = sub.add_parser("key")
    p.add_argument("keysym")
    p.add_argument("--count", type=int, default=1)
    p.set_defaults(fn=key)
    p = sub.add_parser("type")
    p.add_argument("text")
    p.set_defaults(fn=type_text)
    sub.add_parser("close-extra-windows").set_defaults(fn=close_extra_windows)

    a = ap.parse_args()
    d = x11.XOpenDisplay(run_display(a.run).encode())
    if not d:
        sys.exit("cannot open display")
    try:
        a.fn(d, a)
    finally:
        x11.XFlush(d)
        x11.XCloseDisplay(d)


main()
