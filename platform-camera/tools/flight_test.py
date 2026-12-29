"""How the camera is flown with and without VRC+, that STOP stops, and what the host may order. Fakes only, about two minutes.
   python -B flight_test.py [names...]           see stage.py for what it needs"""
import os, re, sys, time
from concurrent.futures import ThreadPoolExecutor
from stage import Stage, TICKET
bad = []
def check(name, what, right, more=""):
    print("ok     " if right else "WRONG  ", name + ":", what, "" if right else more, flush=True)
    if not right: bad.append(f"{name}: {what}")
GO = (*TICKET, "--test-consent")
def bursts(sent, what="/usercamera/Pose"):
    """[(first, last, how many)] with more than half a second of silence between."""
    out = []
    for t, a, _ in sent:
        if a != what: continue
        if out and t - out[-1][1] < .5: out[-1][1] = t; out[-1][2] += 1
        else: out.append([t, t, 1])
    return out
def fps(s): return [float(x) for x in re.findall(r'"fps":([\d.]+)', s.server())]
def plus(s, n):
    s.at(26); m = s.sent()
    check(n, "paths fly", "paths are stretched by 1.06" in s.said() and "shot:" in s.said())
    check(n, "measured once", s.said().count("paths are stretched by") == 1, s.said()[-500:])
    check(n, "not one written place, no zoom", not any(a in ("/usercamera/Pose", "/usercamera/Zoom") for _, a, _ in m))
    check(n, "no mistakes", "ERROR" not in s.read("osc.log"), s.read("osc.log")[-300:])
def walks(s):
    """How long the player could not walk each time, and whether they can at the end."""
    out, since = [], None
    for x, w in re.findall(r"^([\d.]+) \(the player (cannot walk any more|can walk again)\)", s.read("osc.log"), re.M):
        if w.startswith("cannot"): since = float(x)
        elif since is not None: out.append(round(float(x) - since, 2)); since = None
    return out, since is None
def no_plus(s, n):
    s.at(74); b = bursts(s.sent()); gone, free = walks(s); osc = s.read("osc.log")
    print("       ", n, "places at", [round(x[0], 1) for x in b], "without sticks", gone, "s")
    check(n, "found out by itself", "filming without VRC+" in s.said(), s.said()[-600:])
    check(n, "one place for each shot, nothing in between", len(b) >= 5 and all(x[2] == 1 for x in b[1:]) and b[0][2] <= 2 and all(y[0] - x[1] > 9 for x, y in zip(b[1:], b[2:])), str(b))
    check(n, "the player walks: never longer than a quarter of a second without sticks", len(gone) >= 5 and max(gone) <= .25 and free, str(gone))
    z = zooms(s); steps = [abs(x[1] - y[1]) for x, y in zip(z, z[1:]) if not any(x[0] < c[1] + .02 and c[0] - .02 < y[0] for c in b)]; rate = max(sum(q <= u < q + 1 for u, _ in z) for q, _ in z)
    check(n, f"in between a slow zoom: at most {rate} a second", len(z) > 200 and rate <= 10 and max(steps) < .6, str(max(steps)))
    far = max(((x - 7) ** 2 + (y - 1.6) ** 2 + (z - 6) ** 2) ** .5 for x, y, z in places(s)); check(n, f"never held back by VRChat: at most {far:.1f} m from the start", far < 10 and "ERROR" not in osc and "from where it was written" not in s.said(), osc[-200:])
    check(n, "never /usercamera/Flying on", not any(a == "/usercamera/Flying" and "true" in c for _, a, c in s.sent())); check(n, "still sends 30 pictures", fps(s)[-1] > 28, str(fps(s)[-3:]))
def strolls(s, n):
    s.at(66); b = [x[0] for x in bursts(s.sent()) if x[2] == 1][-4:]; print("       ", n, "places at", b)
    check(n, "a cut waits until the player stands still", any(28 <= x < 28.9 for x in b), str(b))
    check(n, "never more than 6 s", any(5.5 < y - x - 14 < 6.6 for x, y in zip(b, b[1:])) and all(y - x < 22.8 for x, y in zip(b, b[1:])), str(b)); check(n, "and they have their sticks", walks(s)[1])
def glides(s, n):
    s.at(14); s.ctl("message=/cam%20glide%203"); s.at(58); b = [x for x in bursts(s.sent()) if x[2] > 10]
    check(n, "only on the hidden order it flies, 3 s a shot, and gives the sticks back", len(b) >= 2 and all(2.6 < x[1] - x[0] < 3.6 for x in b) and walks(s)[1], str(b) + str(walks(s)))
def neither(s, n):
    s.at(22)
    check(n, "says it cannot be moved", "stays where the person put it" in s.said(), s.said()[-600:])
    last = s.sent()[-1][0]; time.sleep(5)
    check(n, "then no more messages", s.sent()[-1][0] == last)
    check(n, "still sends 30 pictures", fps(s)[-1] > 28, str(fps(s)[-3:]))
def zooms(s): return [(t, float(re.search(r"F\(([\d.]+)\)", c)[1])) for t, a, c in s.sent() if a == "/usercamera/Zoom"]
def slow_zoom(s, n):
    s.at(60); check(n, "only its zoom obeys, found out by itself", "only its zoom obeys: slow zoom" in s.said() and "stays where the person put it" not in s.said(), s.said()[-500:])
    flown = max((t for t, a, _ in s.sent() if a == "/usercamera/Pose"), default=0); z = [x for x in zooms(s) if x[0] > flown + .06]; tries = [v for _, v in z if v > 48.5][:3]; z = z[z.index(next(x for x in z if abs(x[1] - 48.6) < .01)):][3:]; a, b = min(v for _, v in z), max(v for _, v in z); rate = max(sum(t <= u < t + 1 for u, _ in z) for t, _ in z)
    check(n, f"modest and slow: {a:.1f} to {b:.1f}, at most {rate} a second, no jump", 44.9 <= a and 53 < b < 54.6 and rate <= 10 and all(abs(x[1] - y[1]) < .5 for x, y in zip(z, z[1:])))
    check(n, "tried with the person's own zoom and a little more", [round(v, 2) for v in tries] == [48.6] * 3, str(tries)); check(n, "still sends 30 pictures", fps(s)[-1] > 28)
def zoom_only(s, n):
    slow_zoom(s, n); osc = s.read("osc.log")
    check(n, "not one written place: the player can walk all the time", not places(s) and "cannot walk" not in osc and "/usercamera/Flying [B(true)]" not in osc, osc[-200:])
def no_orders(s, n):
    s.at(20); s.ctl("message=/cam%20faces"); time.sleep(3); s.ctl("message=/cam%20glide%203"); time.sleep(4)
    check(n, "the host cannot make it fly", not places(s) and "this camera cannot be flown" in s.said() and "cannot walk" not in s.read("osc.log"))
    s.ctl("message=/cam%20stop"); time.sleep(3); last = s.sent()[-1][0]; time.sleep(3); check(n, "/cam stop: silence", s.sent()[-1][0] == last and zooms(s)[-1][1] == 45)
    s.ctl("message=/cam%20go"); time.sleep(4); check(n, "/cam go: zooms again", s.sent()[-1][0] > last)
def zoom_back(s, n):
    s.at(34); z = zooms(s); check(n, "the person's own zoom comes back, last of all", z[-1][1] == 45 and z[-2][1] > 46 and "auto camera stopped" in s.said(), str(z[-3:])); last = s.sent()[-1][0]; time.sleep(4); check(n, "then silence", s.sent()[-1][0] == last and last - z[-1][0] < .03)
def stops(how):
    def f(s, n):
        s.at(20); t = [x for x in re.findall(r"^([\d.]+)", s.read("osc.log"), re.M)]
        s.at(27); m = s.sent()
        moved = [x for x in m if x[1] in ("/usercamera/Pose", "/dolly/Play", "/dolly/Import")]
        check(n, "it had been moving", len(moved) > 3)
        # Once a place was written, the very last word gives the sticks back.
        check(n, "nothing at all is sent afterwards", m[-1][0] <= float(t[-1]) and "auto camera stopped" in s.said(), str(m[-3:]))
        if n.startswith("pose"): check(n, "the last word: the player can walk", m[-1][1] == "/usercamera/Flying" and "false" in m[-1][2] and walks(s)[1], str(m[-3:]))
        # The person's own settings go back in the same moment as the end of the movement.
        end = m[-1][0]; tail = [x for x in m if end - x[0] < .03]
        check(n, "all of the end within one moment", len(tail) <= 8 and not any(x[1] == "/dolly/Import" for x in tail), str(tail))
        check(n, how, (fps(s)[-1] > 28) == (how == "goes on sending"), str(fps(s)[-2:]))
    return f
def port(s, n):
    s.at(26); check(n, "seen on VRChat's page", "paths are stretched by" in s.said() and "nobody" not in s.said(), s.said()[-500:])
def port_no_plus(s, n):
    s.at(26); check(n, "seen on VRChat's page, then written", "filming without VRC+" in s.said(), s.said()[-500:])
def blind(s, n):
    s.at(24); check(n, "asked, and the answer counts", "the person says it stands still" in s.said() and "stays where the person put it" in s.said(), s.said()[-500:])
def places(s): return [[float(x) for x in re.findall(r"F\((-?[\d.]+)\)", c)[:3]] for _, a, c in s.sent() if a == "/usercamera/Pose"]
def zeros_told(s, n):
    s.at(26); p = places(s); check(n, "a page of zeros is no place; asked by one place, VRChat says the real one", "but where is it?" in s.said() and "VRChat says where the camera is" in s.said() and p[0] == [0, 1.5, 0], s.said()[-400:])
    q = [x for x in p if x != [0, 1.5, 0]]; check(n, "it films around there", len(q) >= 2 and abs(q[0][0] - 7) < .1 and abs(q[0][1] - 1.9) < .1 and all(((x - 7) ** 2 + (z - 6) ** 2) ** .5 < 10 for x, y, z in q), str(q[:3])); check(n, "the player walks", walks(s)[1] and max(walks(s)[0]) <= .25 * 5, str(walks(s)))
def zeros_opened(s, n):
    s.at(28); p = places(s); check(n, "the place comes when the camera is taken out", len(p) >= 2 and "but where is it?" not in s.said() and abs(p[0][0] - 7) < .1 and abs(p[0][1] - 1.9) < .1, str(p[:2]) + s.said()[-300:])
def zeros_port(s, n):
    s.at(26); check(n, "nobody can tell: asked, no place written", not places(s) and "the person says it stands still" in s.said(), str(places(s)[:3]) + s.said()[-300:])
def orders(s, n):
    s.at(9); s.ctl("message=/cam%20stop")        # stands there before the camera flies: it counts, but the host may take it back
    s.at(12); s.ctl("message=/cam%20go"); s.at(22); s.ctl("message=/cam%20faces%20in"); s.at(38); shots = re.findall(r"the host orders: (.*)|shot: ([^,]*),", s.said())
    i = next((i for i, x in enumerate(shots) if "Faces" in x[0]), None); print("       ", n, [a or b for a, b in shots])
    check(n, "stop and go", "stopped by the host" in s.said() and "Go" in s.said())
    check(n, "the next shot is the one ordered", i is not None and shots[i + 1:i + 2] == [("", "all the faces")])
    s.ctl("message=/cam%20stop"); time.sleep(3); last = s.sent()[-1][0]; time.sleep(5)
    check(n, "/cam stop: silence", s.sent()[-1][0] == last)
    s.ctl("message=/cam%20stop%202"); time.sleep(1)
def gone(s, n):
    s.at(30); m = s.sent(); vanished = 16
    check(n, "a closed camera is not opened again, and nothing is written to it", "/usercamera/Mode" not in str(m) and not any(t > vanished + 4 for t, _, _ in m), str(m[-3:]))
def closed(s, n):
    s.at(11); check(n, "START with a closed camera sends nothing and keeps asking", "sending starts" not in s.said() and sum(a == "/usercamera/Mode" for _, a, _ in s.sent()) >= 5, str(s.sent()))
    s.at(30); check(n, "taken out later: it sends by itself, and flies", fps(s)[-1:] > [28] and "shot:" in s.said() and "cannot be moved" not in s.said(), s.said()[-400:])
    k = sum(a == "/usercamera/Mode" for _, a, _ in s.sent()); time.sleep(3); check(n, "and asks no more", k == sum(a == "/usercamera/Mode" for _, a, _ in s.sent()))
def put_away(s, n):
    s.at(31); osc = s.read("osc.log"); at = float(re.search(r"([\d.]+) \(the player closes", osc)[1]); late = [x for x in s.sent() if x[0] > at + 2.5]
    check(n, "closed by the player: no picture any more, although VRChat still shares it", fps(s)[-1] == 0 and "camera is in mode 0" in s.said() and '"error"' in s.server().splitlines()[-1] + s.server()[-600:], s.said()[-400:])
    check(n, "no message to it, not taken out again, nothing wrong said about VRC+", not late and "cannot be moved" not in s.said() and "they need VRC+" not in s.said().split("mode 0")[-1], str(late[:3]))
def look(s, n):
    s.at(18); m = [c for _, a, c in s.sent() if a == "/usercamera/LookAtMe"]; check(n, "Look-At-Me is off while it flies", m == ["[B(false)]"], str(m))
    s.at(24); m = [c for _, a, c in s.sent() if a == "/usercamera/LookAtMe"]; check(n, "and on again afterwards", m == ["[B(false)]", "[B(true)]"], str(m))
STOP = {"stop": "goes on sending", "end": "sends nothing more"}
ALL = {
 "plus": (plus, dict(app=(*GO, "--test-do", "4:start"), fake=[])),
 "no_plus": (no_plus, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus"])),
 "no_pose": (slow_zoom, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus", "--no-pose"])),
 "no_zoom": (neither, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus", "--no-pose", "--no-zoom"])),
 "zoom_port_taken": (slow_zoom, dict(app=(*GO, "--test-do", "4:start,18:still,26:still,34:still"), fake=["--no-plus", "--no-pose"], grab_port=True)),
 "zoom_stop": (zoom_back, dict(app=(*GO, "--test-do", "4:start,28:stop"), fake=["--no-plus", "--no-pose"])), "zoom_end": (zoom_back, dict(app=(*GO, "--test-do", "4:start,28:end"), fake=["--no-plus", "--no-pose"])),
 "zoom_only": (zoom_only, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus"])), "zoom_only_zeros": (zoom_only, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus", "--zeros"])),
 "zoom_only_stop": (zoom_back, dict(app=(*GO, "--test-do", "4:start,28:stop"), fake=["--no-plus"])), "zoom_only_orders": (no_orders, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus"])),
 "zoom_private": (zoom_back, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus", "--no-pose", "--rooms", "0:~hidden(usr_1),28:~private(usr_1)", "--room-log", "ROOMLOG"])),
 **{f"{w}_{k}": (stops(STOP[k]), dict(app=(*GO, "--test-do", f"4:start,17:{k}"), fake=f)) for k in STOP for w, f in (("pose", ["--no-plus"]), ("dolly", []))},
 **{f"{w}_private": (stops("sends nothing more"), dict(app=(*GO, "--test-do", "4:start"), fake=[*f, "--rooms", "0:~hidden(usr_1),17:~private(usr_1)", "--room-log", "ROOMLOG"])) for w, f in (("pose", ["--no-plus"]), ("dolly", []))},
 "port_taken": (port, dict(app=(*GO, "--test-do", "4:start"), fake=[], grab_port=True)),
 "port_taken_no_plus": (port_no_plus, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus"], grab_port=True)),
 "blind": (blind, dict(app=(*GO, "--test-do", "4:start,20:still"), fake=["--no-plus"], grab_port=True)),
 "zeros": (zeros_told, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus", "--zeros"])),
 "strolls": (strolls, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus", "--walks", "22-28,36-64"])),
 "glides": (glides, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus"])),
 "zeros_opened_by_start": (zeros_opened, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus", "--zeros", "--camera-closed", "--take-out-after", "1"])),
 "zeros_port_taken": (zeros_port, dict(app=(*GO, "--test-do", "4:start,20:still"), fake=["--no-plus", "--zeros"], grab_port=True)),
 "late_word": (plus, dict(app=(*GO, "--test-do", "4:start"), fake=[])),
 "orders": (orders, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus"])),
 "orders_plus": (orders, dict(app=(*GO, "--test-do", "4:start"), fake=[])),
 "camera_closed_later": (gone, dict(app=(*GO, "--test-do", "4:start"), fake=["--no-plus", "--vanish-at", "16"])),
 "camera_closed": (closed, dict(app=(*GO, "--test-do", "4:start"), fake=["--camera-closed", "--take-out-after", "8"])),
 "camera_closed_no_plus": (closed, dict(app=(*GO, "--test-do", "4:start"), fake=["--camera-closed", "--take-out-after", "8", "--no-plus", "--zeros"])),
 **{f"put_away_{w}": (put_away, dict(app=(*GO, "--test-do", "4:start"), fake=["--close-at", "20", *f], grab_port=g)) for w, f, g in (("plus", [], False), ("pose", ["--no-plus"], False), ("port_taken", [], True))},
 "look_at_me": (look, dict(app=(*GO, "--test-do", "4:start,20:stop"), fake=["--no-plus"])),
}
# These try it with the places switched off in the settings file: only the slow zoom.
OFF = {"zoom_only", "zoom_only_zeros", "zoom_only_stop", "zoom_only_orders"}
def run(n, slot):
    f, more = ALL[n]; more = {**more, "settings": {"pose_fly": False}} if n in OFF else more; more = {**more, "fake": more["fake"] + ["--query"] * (n not in ("blind", "late_word"))}; s = Stage(n, slot, **more)
    try: f(s, n)
    except Exception as e: check(n, repr(e), False)
    finally: s.stop()
names = sys.argv[1:] or list(ALL)
free = list(range(1, 6))
def one(n):
    slot = free.pop()
    try: run(n, slot)
    finally: free.append(slot)
with ThreadPoolExecutor(int(os.environ.get("PLATCAM_AT_ONCE") or 5)) as pool: list(pool.map(one, names))
print("ALL GOOD" if not bad else f"{len(bad)} WRONG: {bad}"); sys.exit(bool(bad))
