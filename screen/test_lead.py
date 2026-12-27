"""Runs live for 40 s and changes run/lead: it must creep, reach the new value, and be shown in status.json."""
import json
import os
import subprocess
import sys
import tempfile
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
with tempfile.TemporaryDirectory() as run:
    open(os.path.join(run, "lead"), "w").write("4\n")
    p = subprocess.Popen([os.path.join(HERE, "target", "release", "radio-screen.exe"), "--assets", os.path.join(HERE, "..", "assets"), "--run", run,
                          "--source", "sleep 100", "--video-out", "-", "--audio-out", os.path.join(run, "a.pcm")], stdout=subprocess.PIPE)
    threading.Thread(target=lambda: [None for _ in iter(lambda: p.stdout.read(1 << 20), b"")], daemon=True).start()
    seen = []
    for i in range(36):
        time.sleep(1)
        if i == 10:
            open(os.path.join(run, "lead"), "w").write("5.5")
        try:
            s = json.load(open(os.path.join(run, "status.json")))
            seen.append((s["uptime"], s["lead"], s["lead_wanted"], s["live_sound"]))
        except (OSError, ValueError):
            pass
    subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True)
    p.wait()
print(sorted(set(seen)))
leads = [s[1] for s in seen]
ok = leads[0] == 4 and leads[-1] == 5.5 and any(4 < v < 5.5 for v in leads)
print("PASS" if ok else "FAIL")
sys.exit(not ok)
