"""How the camera is flown with and without VRC+, that STOP stops, and what the host may order. Fakes only, about two minutes.
   python -B flight_test.py [names...]           see stage.py for what it needs"""
import math, os, re, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor
from stage import FF, Stage, TICKET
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
# With VRC+, and the person's own camera hangs low and looks at the floor (--low in fake_vrchat.rs). Every path that is started anew is a moment without a path.
def clock(s): return float(re.findall(r"^([\d.]+)", s.read("osc.log")[:-1].rsplit("\n", 1)[0], re.M)[-1])
def filming(s, secs=60):
    """Waits for the first shot, 3 s, and `secs` more. The fake's clock when it began, and at the end."""
    while "shot:" not in s.said() and time.time() - s.t0 < 60: time.sleep(.05)
    a = clock(s); time.sleep(3 + secs); return a, clock(s)
def pictures(s, a, b):
    """{what VRChat showed: seconds} and the single times at somebody's feet, from second a to b."""
    m = [(float(t), w) for t, w in re.findall(r"^([\d.]+) \(picture: (\w+)", s.read("osc.log"), re.M)] + [(b, "")]; out, feet = {}, []
    for (t, w), (u, _) in zip(m, m[1:]):
        d = min(u, b) - max(t, a)
        if d > 0: out[w] = round(out.get(w, 0) + d, 2); w == "feet" and feet.append(round(d, 2))
    return out, feet
def viewers(s, secs, b=None):
    """Of the last `secs` seconds that really reached the server: seconds with the feet (blue), and with the waiting card.
    With `b`: the `secs` seconds before that moment on the fake's clock. While it is written the recording is more than a second behind, by an unknown time; so the program is ended first.
    Then the last picture is from that moment, or up to 0.3 s older: the part that is looked at never begins later than it should."""
    rec, late = os.path.join(s.d, "out", "rec1.mkv"), 0
    if b is not None:
        late = round((clock(s) - b) * 30); s.app.kill(); s.app.wait(); size = -1
        while os.path.getsize(rec) != size: size = os.path.getsize(rec); time.sleep(2)
    b = subprocess.run([FF, "-loglevel", "quiet", "-nostdin", "-i", os.path.join(s.d, "out", "rec1.mkv"), "-vf", "scale=1:1:flags=area,format=rgb24", "-fps_mode", "passthrough", "-f", "rawvideo", "-"], stdout=subprocess.PIPE, creationflags=0x4000).stdout
    p = [b[i:i + 3] for i in range(0, len(b) - 2, 3)]; p = p[-int(secs * 30) - late:len(p) - late]; return round(sum(x[2] > 150 and x[0] < 90 for x in p) / 30, 2), round(sum(max(x) < 60 for x in p) / 30, 2), len(p)
def flown(s, a, b): return [(float(t), [float(x) for x in c.split(",")]) for t, c in re.findall(r"^([\d.]+) cam \[(.*)\]", s.read("osc.log"), re.M) if a <= float(t) <= b]
def restless(cam):
    """Seconds in which the picture turns faster than 25 degrees a second or flies faster than 4 m/s, as when a path shakes with the player. A cut is no movement. In steps of 0.2 s."""
    t0, old, bad = 0, None, 0
    for t, q in cam:
        if old and t - t0 < .2: continue
        if old and t - t0 < .3:
            d, turn = math.dist(q[:3], old[:3]) / (t - t0), abs((q[4] - old[4] + 180) % 360 - 180) / (t - t0)
            if (d > 4 or turn > 25) and not (d > 20 or turn > 200): bad += t - t0
        t0, old = t, q
    return round(bad, 1)
def feet_all(s, n, a, b, most):
    """`most`: so many breaks are allowed. Each may show the floor in VRChat for as long as an import takes to load, and viewers never see it."""
    k = [t for t, w, c in s.sent() if w == "/dolly/Play" and "true" in c and a + 3 <= t <= b]; gaps = [round(y - x, 1) for x, y in zip(k, k[1:])]; secs = b - a - 3
    (raw, single), (blue, card, seen), wild = pictures(s, a + 3, b), viewers(s, secs, b), restless(flown(s, a + 3, b)); why = re.findall(r"Z a reel of .*?: (.*)", s.said())
    print("       ", n, f"{secs:.0f} s: VRChat showed {raw}, feet {len(single)} times, longest {max(single, default=0)} s | viewers: feet {blue} s, waiting card {card} s of {seen / 30:.0f} | {len(k)} breaks, between them {gaps} s | {len(re.findall('shot:', s.said()))} shots, reels: {why} | restless {wild} s", flush=True)
    check(n, "no more floor in VRChat than the loading takes", max(single, default=0) <= (3 if any(x in n for x in ("slow_world", "stopped")) else 1.2 if "loads" in n else .45) and len(single) <= len(k) + 1, str(single))
    check(n, "viewers never see the floor", blue == 0 and seen > 25 * secs, f"{blue} s of {seen / 30:.0f}")
    check(n, "no waiting card", card <= (.5 if "lost" in n else 0), str(card))
    check(n, f"at most {most} breaks", len(k) <= most, f"{len(k)} {why}")
    check(n, "it films all the time", raw.get("path", 0) > (.9 if any(x in n for x in ("slow_world", "stopped")) else .97) * secs, str(raw))
    check(n, "the picture does not shake with the player", wild == 0, f"{wild} s")
    check(n, "no written place: the player has their thumbsticks all the time", not places(s) and "cannot walk" not in s.read("osc.log"), str(places(s)[:3]))
    big = [int(x) for x in re.findall(r", (\d+) bytes", s.read("osc.log"))]; check(n, "no import over 3500 bytes", big and max(big) <= 3500, str(big))
    check(n, "no mistakes", "ERROR" not in s.read("osc.log"), s.read("osc.log")[-300:])
def feet(secs, most):
    def f(s, n): feet_all(s, n, *filming(s, secs), most)
    return f
def feet_walk(s, n):
    a, b = filming(s, 70); feet_all(s, n, a, b, 3); me = (5, -23)
    def sees(q): x, z = me[0] - q[0], me[1] - q[2]; return math.hypot(x, z), abs((math.degrees(math.atan2(x, z)) - q[4] + 180) % 360 - 180)
    late = [sees(q) for t, q in flown(s, b - 15, b)]; print("       ", n, f"at the end {max(d for d, _ in late):.1f} m from the player at most, {max(w for _, w in late):.0f} degrees beside the middle")
    check(n, "it follows somebody who walks 25 m away", max(d for d, _ in late) < 20 and max(w for _, w in late) < 40)
def home(at, lock, near=False, most=1.5):
    """After STOP (at second `at` of the program) the camera is again where the person had hung it, or 1 m before them, soon; and Lock is as it was."""
    def f(s, n):
        s.at(at + 5 + most); m = s.sent(); time.sleep(2); later = s.sent(); osc = s.read("osc.log"); own = [5.4, .7, 2.6, 62, 205]
        cam = [[float(x) for x in c.split(",")] for c in re.findall(r"cam \[(.*)\]", osc)][-1]; end = [x for x in m if x[1] == "/dolly/Play"][-1]
        if near: check(n, "the camera ends 1 m before the player", math.dist((cam[0], cam[2]), (5, -23)) < 1.3 and abs(cam[1] - 1.7) < .1 and abs(cam[3]) < 5, str(cam))
        else: check(n, "the camera ends where the person had hung it", math.dist(cam[:3], own[:3]) < .05 and abs(cam[3] - 62) < 1 and abs((cam[4] - 205 + 180) % 360 - 180) < 1, str(cam))
        last = [x for x in m if x[1] == "/dolly/Import"][-1]; check(n, f"then Play false, all within {most} s, then silence", "false" in end[2] and .3 < end[0] - last[0] < most and m[-1][0] - end[0] < .1 and len(later) == len(m), str(m[-6:]))
        w = [c for _, a, c in m if a == "/usercamera/Lock"]; check(n, "Lock: " + ("switched off again" if lock else "left alone"), w == (["[B(false)]"] if lock else []), str(w))
        check(n, "the person's settings", any(a == "/usercamera/SmoothMovement" and "true" in c for _, a, c in m[-8:]) and not places(s) and "ERROR" not in osc, str(m[-8:]))
    return f
def feet_midnight(s, n):
    """A midnight 78 s after the start: from 90 s before to 60 s after it nothing but the time itself may begin a reel."""
    s.ctl("in=85"); at = time.time() + 85; a, b = filming(s, 128); mid = b - (time.time() - at); feet_all(s, n, a, b, 1)
    k = [round(t - mid, 1) for t, w, c in s.sent() if w == "/dolly/Play" and "true" in c]; print("       ", n, "starts, seconds from midnight:", k, "|", re.findall(r"check: (the next shot.*)", s.said()))
    check(n, "no new reel from a minute before to 40 s after midnight", not any(-58 < x < 40 for x in k), str(k)); check(n, "nothing was taken for a fault, every cut was seen", "did not come" not in s.said() and s.said().count("the next shot came") >= 4 and "check failed" not in s.said() and "stopped after" not in s.said(), s.said()[-500:])
def feet_closed(s, n):
    s.at(33); q = [float(t) for t in re.findall(r"^([\d.]+) \(the player takes the camera out again", s.read("osc.log"), re.M)]; m = [x for x in s.sent() if q and x[0] > q[0]]; plays = [x[0] - q[0] for x in m if x[1] == "/dolly/Play" and "true" in x[2]]
    check(n, "back after 8 s: a reel at once, without measuring", s.said().count("measuring, start") == 1 and "as before the camera was closed" in s.said() and len(plays) == 1 and plays[0] < 2, f"{plays} " + s.said()[-600:])
    check(n, "and it films", flown(s, q[0] + 3, clock(s)) and fps(s)[-1] > 28 and "check: at the first point" in s.said().split("as before")[-1], str(fps(s)[-3:]))
def feet_instance(s, n):
    """Another instance in the middle of a reel: it measures anew and goes on. The program must not hang (it did)."""
    s.at(40); said = s.said(); after = said.split("another instance: measuring anew"); m = len(s.sent())
    check(n, "measures anew in the other instance and films again", len(after) == 2 and "a reel of" in after[1] and "check: at the first point" in after[1], said[-500:])
    k = len(s.said()); time.sleep(16); check(n, "and is still alive", len(s.said()) > k, s.said()[-300:])
def feet_never(s, n):
    """Somebody stops every path 5 s after it began: twice it goes on, then it is their wish, and the window says so."""
    s.at(50); k = [t for t, w, c in s.sent() if w == "/dolly/Play" and "true" in c]; said = s.said(); m = len(s.sent()); time.sleep(3)
    check(n, "stopped three times: lets go, and not before", said.count("the reel was stopped after") == 3 and "stopped again and again" in said and len(k) == 6, f"{k} " + said[-700:]); check(n, "then silence", len(s.sent()) == m)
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
 # As measured in the real game on Dec 31: after a stop VRChat shows the hung camera, or stays where it is (--stays); an import needs time to load. The long one lasts longer than two reels.
 **{f"feet_{w}": (g, dict(app=(*GO, "--test-do", "4:start"), fake=["--low", *f])) for w, g, f in (
    ("dance", feet(60, 1), ["--dance", "1"]), ("quiet", feet(60, 1), ["--quiet", "--dance", "1"]), ("standing", feet(60, 1), []), ("stays", feet(60, 1), ["--stays", "--dance", "1"]), ("long", feet(370, 4), ["--dance", "1"]),
    ("walk", feet_walk, ["--away-at", "28"]), ("walk_stays", feet_walk, ["--stays", "--away-at", "28"]), ("turn", feet(60, 2), ["--turn-at", "38"]),
    ("loads_slowly", feet(60, 2), ["--load", "0.4", "--dance", "1"]), ("loads_little", feet(60, 3), ["--most", "2500", "--dance", "1"]),
    ("lost_look", feet(30, 2), ["--lose", "2"]), ("lost_reel", feet(30, 2), ["--lose", "4"]))},
 # In a full world: an import is loaded only after 0.5 or 0.8 s, and VRChat says true, true, false. The view is blocked once, so a new reel begins just then. And a reel that is stopped in its middle.
 **{f"feet_{w}": (g, dict(app=(*GO, "--test-do", "4:start"), fake=["--low", *f])) for w, g, f in (
    ("slow_world5", feet(50, 3), ["--wall", "17-19", "--load-later", "0.5"]), ("slow_world8", feet(50, 4), ["--wall", "17-19", "--load-later", "0.8", "--stays"]), ("stopped_once", feet(50, 1), ["--grab-at", "27"]), ("stopped_always", feet_never, ["--stopper"]),
    ("instance", feet_instance, ["--rooms", "0:~hidden(usr_1),20:~hidden(usr_2)", "--room-log", "ROOMLOG"]), ("closed", feet_closed, ["--close-at", "17", "--open-again", "25"]), ("midnight", feet_midnight, ["--late", "1.03", "--dance", "1"]), ("loads_part", feet(50, 2), ["--load", "0.4", "--part"]))},
 "feet_line": (feet(60, 3), dict(app=(*GO, "--test-do", "4:start"), fake=["--low", "--dance", "1"])), # only with "# test reel 25" in server.txt next to the program
 "feet_two_reels": (feet(60, 3), dict(app=(*GO, "--test-do", "4:start"), fake=["--low", "--dance", "1"], env={"PLATCAM_TEST_REEL": "25"})),
 **{f"home_{w}": (g, dict(app=(*GO, "--test-do", f"4:start,{at}:{how}"), fake=["--low", *f])) for w, g, at, how, f in (
    ("stop", home(20, False), 20, "stop", []), ("stop_stays", home(20, False), 20, "stop", ["--stays"]), ("end_stays", home(20, False), 20, "end", ["--stays"]), ("off_stays", home(20, False, most=10), 20, "off", ["--stays"]),
    ("lock", home(20, True), 20, "stop", ["--stays", "--locks"]), ("locked", home(20, False), 20, "stop", ["--stays", "--locked"]), ("walked", home(62, False, True), 62, "stop", ["--stays", "--away-at", "28"]))},
 "home_quit": (home(20, True), dict(app=(*GO, "--test-do", "4:start", "--test-exit-after", "20"), fake=["--low", "--stays", "--locks"])),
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
