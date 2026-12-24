#!/usr/bin/env python3
"""Asks X windows to close with WM_DELETE_WINDOW, like a window manager's close button.

`xdotool windowquit` only works through a window manager, which Xvfb doesn't have.
Usage (from input.sh, which sets DISPLAY and XAUTHORITY): wm_delete.py WINDOW...
"""
import ctypes
import sys
from ctypes import c_char_p, c_int, c_long, c_ulong, c_void_p

CLIENT_MESSAGE = 33


class ClientMessage(ctypes.Structure):  # XClientMessageEvent, padded to the size of XEvent
    _fields_ = [("type", c_int), ("serial", c_ulong), ("send_event", c_int), ("display", c_void_p),
                ("window", c_ulong), ("message_type", c_ulong), ("format", c_int), ("data", c_long * 5),
                ("pad", c_long * 12)]


x11 = ctypes.CDLL("libX11.so.6")
x11.XOpenDisplay.restype = c_void_p
x11.XInternAtom.restype = c_ulong
x11.XInternAtom.argtypes = [c_void_p, c_char_p, c_int]
x11.XSendEvent.argtypes = [c_void_p, c_ulong, c_int, c_long, c_void_p]
x11.XCloseDisplay.argtypes = [c_void_p]

display = x11.XOpenDisplay(None)
if not display:
    sys.exit("cannot open display")
# Xlib's default ends the process, e.g. on BadWindow for a window that closed meanwhile.
ignore_errors = ctypes.CFUNCTYPE(c_int, c_void_p, c_void_p)(lambda display, error: 0)
x11.XSetErrorHandler(ignore_errors)
protocols = x11.XInternAtom(display, b"WM_PROTOCOLS", 0)
delete = x11.XInternAtom(display, b"WM_DELETE_WINDOW", 0)
for window in map(int, sys.argv[1:]):
    event = ClientMessage(type=CLIENT_MESSAGE, window=window, message_type=protocols, format=32)
    event.data[0] = delete
    x11.XSendEvent(display, window, 0, 0, ctypes.byref(event))
x11.XCloseDisplay(display)
