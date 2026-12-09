"""Exit 0 when the Mac's screen is locked (or the session is not on the console), 1 when a person
could see it. A locked screen still lets Chromium draw, but nothing reaches a display, so perf
numbers taken then are not what a person sees: the perf scripts refuse to measure."""
import ctypes
import sys

cg = ctypes.CDLL('/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics')
cf = ctypes.CDLL('/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation')
cg.CGSessionCopyCurrentDictionary.restype = ctypes.c_void_p
cf.CFCopyDescription.restype = ctypes.c_void_p
cf.CFCopyDescription.argtypes = [ctypes.c_void_p]
cf.CFStringGetCString.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_long, ctypes.c_uint32]
d = cg.CGSessionCopyCurrentDictionary()
if not d:
    sys.exit(0)  # no window-server session at all: nothing is shown
buf = ctypes.create_string_buffer(1 << 16)
cf.CFStringGetCString(cf.CFCopyDescription(d), buf, len(buf), 0x08000100)
text = buf.value.decode(errors='replace')
locked = 'CGSSessionScreenIsLocked = 1' in text or 'kCGSSessionOnConsoleKey = 0' in text
sys.exit(0 if locked else 1)
