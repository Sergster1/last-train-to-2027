"""Half an hour of sending while the camera flies without VRC+: memory, processor time and pictures a second must stay level.
   python -B soak_test.py [MINUTES] [PROGRAM.exe]          see stage.py for what it needs"""
import ctypes, ctypes.wintypes as w, re, statistics as st, sys, time
from stage import Stage, TICKET
MIN, EXE = float((sys.argv[1:] or [30])[0]), (sys.argv[2:] or [None])[0]
class Mem(ctypes.Structure): _fields_ = [("cb", w.DWORD), ("faults", w.DWORD)] + [(n, ctypes.c_size_t) for n in ("peak_ws", "ws", "a", "b", "c", "d", "pagefile", "peak_pagefile", "private")]
def look(p):
    h, m, t = w.HANDLE(int(p._handle)), Mem(cb=ctypes.sizeof(Mem)), [w.FILETIME() for _ in range(4)]
    ctypes.windll.psapi.GetProcessMemoryInfo(h, ctypes.byref(m), m.cb); ctypes.windll.kernel32.GetProcessTimes(h, *map(ctypes.byref, t)); n = w.DWORD(); ctypes.windll.kernel32.GetProcessHandleCount(h, ctypes.byref(n))
    return m.private / 1e6, sum((x.dwHighDateTime << 32 | x.dwLowDateTime) / 1e7 for x in t[2:]), n.value
s = Stage("soak", 9, app=(*TICKET, "--test-consent", "--test-do", "4:start"), fake=["--no-plus", "--query"], exe=EXE)
try:
    s.at(60); rows, old = [], look(s.app)
    while time.time() - s.t0 < MIN * 60 + 60 and s.app.poll() is None:
        time.sleep(60); new = look(s.app); f = [float(x) for x in re.findall(r'"fps":([\d.]+)', s.server())][-28:]
        rows.append((new[0], (new[1] - old[1]) / 60 * 100, new[2], min(f), st.mean(f))); old = new
        print(f"minute {len(rows)}: {new[0]:.0f} MB, {rows[-1][1]:.1f} % of one core, {new[2]} handles, pictures a second {min(f):.1f} at least, {st.mean(f):.1f} on average", flush=True)
    a, b = rows[:5], rows[-5:]; mb = lambda r: st.mean(x[0] for x in r)
    good = s.app.poll() is None and mb(b) < mb(a) * 1.08 + 10 and min(x[4] for x in rows) > 29 and "PANIC" not in s.said() and s.said().count("sending starts") == 1
    print(f"memory {mb(a):.0f} -> {mb(b):.0f} MB, {len(s.sent())} messages to VRChat, {s.said().count('shot:')} shots, {re.findall(r'sent .* late', s.said())[-1:]}"); print("ALL GOOD" if good else "WRONG")
finally: s.stop()
