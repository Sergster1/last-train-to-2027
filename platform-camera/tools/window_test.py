"""X asks, the background is really out of sight and really sends, a second start brings the first window back, closing ends the sending.   python -B window_test.py
Messages go only to windows of the programs started here."""
import ctypes, ctypes.wintypes as w, os, re, subprocess, sys, time
from stage import Stage, TICKET
u, bad = ctypes.windll.user32, []
def check(what, right, more=""):
    print("ok     " if right else "WRONG  ", what, "" if right else more, flush=True); right or bad.append(what)
def window(p):
    found = []
    def each(h, _):
        q = w.DWORD(); u.GetWindowThreadProcessId(w.HWND(h), ctypes.byref(q)); b = ctypes.create_unicode_buffer(200); u.GetWindowTextW(w.HWND(h), b, 200)
        if q.value == p.pid and b.value.endswith("Platform Camera"): found.append(h)
        return True
    u.EnumWindows(ctypes.WINFUNCTYPE(ctypes.c_bool, w.HWND, w.LPARAM)(each), 0); return found[0] if found else None
def seen(p): h = window(p); return bool(h and u.IsWindowVisible(w.HWND(h)))
def x(p): u.PostMessageW(w.HWND(window(p)), 0x10, 0, 0)
def until(f, secs):
    t = time.time()
    while time.time() - t < secs:
        if f(): return time.time() - t
        time.sleep(.05)
def fps(s): return [float(v) for v in re.findall(r'"fps":([\d.]+)', s.server())]
GO = (*TICKET, "--test-consent")
s = Stage("window", 8, app=(*GO, "--test-do", "4:start,18:background,41:closeyes"), fake=["--query"])
try:
    s.at(12); x(s.app); check("X while sending asks and does not close", until(lambda: "asked whether to close" in s.said(), 3) is not None and s.app.poll() is None)
    time.sleep(3); check("and it goes on sending meanwhile", fps(s)[-1] > 28)
    s.at(20); check("in the background no window is there", not seen(s.app)); check("the person is told where it is", "told the person: Platform Camera keeps sending" in s.said())
    n = len(fps(s)); s.at(28); check("it sends all the same", len(fps(s)) - n >= 3 and min(fps(s)[n:]) > 28, str(fps(s)[n:]))
    again = subprocess.Popen([str(c) for c in s.cmd], creationflags=0x4000); t = time.time(); code = again.wait(10)
    check("a second start ends at once, without a word", code == 0 and time.time() - t < 3); check("and the first window comes back", until(lambda: seen(s.app), 3) is not None)
    s.at(34); x(s.app); time.sleep(1); check("X asks again", s.said().count("asked whether to close") == 2)
    s.at(41); went = until(lambda: s.app.poll() is not None, 4); check("STOP AND CLOSE ends it", went is not None, s.said()[-300:]); print("        closed after", went and round(went, 1), "s")
    time.sleep(1); check("the server was told", '"state":"idle"' in s.server().splitlines()[-1] or '"state":"idle"' in s.server()[-900:])
finally: s.stop()
s = Stage("window2", 8, app=("--test-do", "1:name"), fake=["--query"])
try: s.at(5); x(s.app); check("X closes at once when nothing is sent and nobody waits", until(lambda: s.app.poll() is not None, 4) is not None)
finally: s.stop()
s = Stage("window3", 8, app=TICKET, fake=["--query"])
try:
    s.at(5); x(s.app); time.sleep(1); check("X asks when a place is taken", s.app.poll() is None and "asked whether to close" in s.said())
finally: s.stop()
s = Stage("window4", 8, app=(*GO, "--test-do", "4:start,33:photo"), fake=["--query"])
try:
    s.at(12); x(s.app); t = time.time(); asked = until(lambda: "asked whether to close" in s.said(), 3); time.sleep(6); x(s.app)      # a second X gives no more time
    check("without an answer it goes on for a while", asked is not None and "sending stops" not in s.said() and fps(s)[-1] > 28)
    until(lambda: "no answer to the question: sending stops" in s.said(), 14); took = time.time() - t; check(f"then it stops by itself, after {took:.1f} s", 14.5 < took < 16.5)
    check("the window stays, and the person is told", s.app.poll() is None and seen(s.app) and until(lambda: "told the person: You closed the window, so I stopped sending." in s.said(), 6) is not None)
    time.sleep(2.5); d = os.path.join(s.d, "out"); size = lambda: sum(os.path.getsize(os.path.join(d, f)) for f in os.listdir(d) if f.startswith("rec") and f.endswith(".mkv")); a, lines, last = size(), len(s.server().splitlines()), s.sent()[-1][0]
    s.at(40); new = s.server().splitlines()[lines:]
    check("nothing arrives afterwards: no video, no small pictures, no photo", size() == a and new and all(" beat " in l and '"state":"idle"' in l for l in new), str(new[-3:])); check("and VRChat hears nothing more", s.sent()[-1][0] == last)
    check("it does not begin again by itself", s.said().count("sending starts") == 1)
finally: s.stop()
print("ALL GOOD" if not bad else f"{len(bad)} WRONG: {bad}"); sys.exit(bool(bad))
