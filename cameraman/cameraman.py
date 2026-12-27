#!/usr/bin/env python3
"""Films the party by itself: everyone in the instance, not the one who runs it. They are only the reference point for places.

    python cameraman.py [minutes]      stop early: create the file "stop" next to this script

Where people are: camera paths are given relative to the player (IsLocal), so the pose VRChat reports at the start of a path
gives the player's place and the way they face. No Pose writes, no LookAtMe: those can stop working and take the thumbsticks.
Others: Claude marks heads in the picture, size gives distance. Uses the owner's own Claude Code login.
"""
import json, math, os, random, re, shlex, sys, threading, time
import numpy as np
import drone, eyes, osc, vrcam
from vrcam import aim, direction, wrap

HERE = os.path.dirname(os.path.abspath(__file__))
AIR = None                            # set by --air: a function that opens or closes the public live window
STOP, LOG = os.path.join(HERE, "stop"), os.path.join(HERE, "cameraman.log")
PHOTOS = os.path.join(HERE, "..", "photos")
LENS = 9.2 * 2                        # pixels of focal length per zoom unit in a 1280 wide picture
EXPOSURE = 0.7
LOAD = 0.4                            # seconds VRChat needs to take in a dolly path before Play
HEAD = 0.30                           # metres, hair included
SCHEMA = {"type": "object", "required": ["people", "blocked", "score", "note"], "properties": {
    "people": {"type": "array", "items": {"type": "object", "required": ["who", "top", "chin", "x", "facing", "hair"], "properties": {
        "who": {"type": "string"}, "x": {"type": "integer"}, "top": {"type": "integer"}, "chin": {"type": "integer"},
        "hair": {"enum": ["white", "silver", "lilac", "purple", "pink", "red", "orange", "blonde", "brown", "black", "blue", "cyan", "green", "mixed", "none"]},
        "facing": {"enum": ["camera", "left", "right", "away"]}}}},
    "blocked": {"type": "boolean"}, "score": {"type": "integer"}, "note": {"type": "string"}}}
ASK = """One frame (1280x720) of a live party broadcast from a VRChat world. List every avatar you can see, also small ones far away, at most 14, nearest first:
x = centre of the head, top = top of the head or hair, chin = bottom of the chin, all in pixels; facing = which way the face points as seen in the picture;
who = 3 words; hair = main hair colour.
Ignore posters, screens, statues and mirror images. blocked = the view is mostly a wall, furniture, or the inside of something.
score 1..10 = how good this is as a party shot: many people in the picture, faces visible, well framed in the middle half, nice background. note = 6 words."""


def log(*a):
    line = time.strftime("%H:%M:%S ") + " ".join(map(str, a))
    print(line, flush=True); open(LOG, "a", encoding="utf-8").write(line + "\n")


class Director:
    def __init__(self):
        self.c = vrcam.Cam(); self.me = None; self.others = []; self.bad = []; self.good = []; self.room = {}; self.snapped = {}; self.tried = {}; self.my_face = None; self.last_photo = 0; self.az = None; self.fails = 0; self.feet = np.zeros(3); self.yaw = 0.0; self.scale = 1.06; self.head = 1.6; self.dull = 0; self.shown = None; self.stage = None; self.props = []; self.last_us = 0; self.drone = drone.Drone(); self.goal = None; self.follow_n = 0; self.follow_t = 0
        try: q = json.load(open(os.path.join(HERE, "stage.json"))); self.stage = np.array(q["spot"]), q["yaw"]      # made by: cameraman.py --mark
        except (OSError, ValueError, KeyError): pass
        for k, v in (("Mode", 2), ("Lock", True), ("SmoothMovement", False), ("AutoLevelRoll", True), ("LookAtMe", False), ("ShowUIInCamera", False), ("Exposure", EXPOSURE), ("Flying", False), ("FlySpeed", 3.0)):
            self.c.set(k, v)
        time.sleep(.5)

    def to_local(self, v):
        """World place -> the player's own frame (x right, y up, z forward), as VRChat wants it for a local path."""
        d = np.subtract(v, self.feet); a = math.radians(self.yaw)
        return [(d[0] * math.cos(a) - d[2] * math.sin(a)) / self.scale, d[1], (d[0] * math.sin(a) + d[2] * math.cos(a)) / self.scale]

    def anchor(self, local, yaw_local):
        """Where the player stands and faces, from the reported pose of a camera whose place relative to them is known."""
        p = self.c.pose; yaw = (p[4] - yaw_local) % 360; a = math.radians(yaw); x, y, z = local
        feet = np.array([p[0] - self.scale * (x * math.cos(a) + z * math.sin(a)), p[1] - y, p[2] - self.scale * (z * math.cos(a) - x * math.sin(a))])
        moved, turned = np.linalg.norm(feet - self.feet), abs(wrap(yaw - self.yaw))
        self.feet, self.yaw = feet, yaw; self.me = feet + [0, self.head, 0]; self.my_face = yaw
        return moved, turned

    def still(self, x, y, z, yaw, secs=1.2):
        """A standing camera at a place given in the player's frame."""
        if self.c.playing: osc.dolly("Play", False); time.sleep(.4)
        pt = {"IsLocal": True, "Index": -1, "PathIndex": 0, "Duration": secs / 4, "Zoom": 45.0, "Exposure": EXPOSURE, "Position": dict(X=float(x), Y=float(y), Z=float(z)), "Rotation": dict(X=0.0, Y=float(yaw), Z=0.0)}
        osc.dolly("Import", json.dumps([pt] * 7)); time.sleep(LOAD + .05); osc.dolly("Play", True); time.sleep(.45)

    def find(self):
        """The player's place, direction and VRChat's scale for local paths, from still cameras 1 m, 3 m and 1 m in front.
        Only counts if they stood still: the first and the last picture must be taken from the same spot."""
        for n in range(10):
            got = []
            for z in (1, 3, 1): self.still(0, 1.7, z, 180); got.append(np.array(self.c.pose))
            a, b, c = got; scale = float(np.linalg.norm((b - a)[[0, 2]]) / 2)
            if np.linalg.norm(c[:3] - a[:3]) < .06 and abs(wrap(c[4] - a[4])) < 4 and .2 < scale < 6:
                self.scale = scale; self.anchor((0, 1.7, 1), 180); self.c.changed = False; return True
            if os.path.exists(STOP): break
        log("they keep moving: scale stays", round(self.scale, 3)); self.anchor((0, 1.7, 1), 180); return False

    def fly(self, points, zoom0, zoom1, secs):
        """Hand VRChat's own Camera Dolly a path. Unlike Pose it does not touch the player's thumbsticks.
        The outer two points only shape the curve, and Import does nothing while a path is playing."""
        if self.c.playing:                                  # a stop sent while nothing plays swallows the next path
            osc.dolly("Play", False); t = time.time()
            while self.c.playing and time.time() - t < .5: time.sleep(.01)
        n = len(points); step = secs / (n - 3); path = []
        for k, (pos, look) in enumerate(points):
            pi, ya = aim(pos, look); ya = wrap(ya - self.yaw); pos = self.to_local(pos); e = min(1, max(0, (k - 1) / (n - 3)))
            path.append({"IsLocal": True, "Index": -1, "PathIndex": 0, "Duration": round(step, 3), "Zoom": round(zoom0 + (zoom1 - zoom0) * e, 2),
                         "Exposure": EXPOSURE, "Position": dict(zip("XYZ", (round(float(v), 3) for v in pos))), "Rotation": {"X": round(pi, 2), "Y": round(ya, 2), "Z": 0.0}})
        osc.dolly("Import", json.dumps(path)); time.sleep(LOAD); osc.dolly("Play", True); time.sleep(.15)
        self.c.set("Exposure", EXPOSURE)

    def window(self, good):
        """Closes the public live window while there is nothing to see, opens it again with the next good shot. Only with --air."""
        if not AIR: return
        self.dull = 0 if good else self.dull + 1
        want = True if good else (False if self.dull >= 2 else self.shown)
        if want is None or want == self.shown: return
        self.shown = want; log("live window", "opens" if want else "closes"); threading.Thread(target=AIR, args=(want,), daemon=True).start()

    def ai(self):
        """Claude looks only when it matters: on New Year's Eve from noon on, on other days always. A file "ai_off" next to this script turns it off."""
        t = time.localtime()
        return not os.path.exists(os.path.join(HERE, "ai_off")) and not (t[1:3] == (12, 31) and t.tm_hour < 12)

    def look(self):
        """Ask what is in the picture; returns the answer and places the people it saw in the room."""
        p, z = self.c.pose, self.c.state.get("Zoom", 60.0); big = self.c.see(1920); im = big.resize((1280, 720)); t = time.time()
        try: r, _ = eyes.ask([im], ASK, SCHEMA, "sonnet", 25)
        except Exception as e: self.fails += 1; log("no answer:", str(e)[:120]); return None, big
        self.fails = 0; f, seen = LENS * z, []
        for q in r["people"]:
            h = max(8, q["chin"] - q["top"])
            dist = min(25, f * HEAD / h); ya = p[4] + math.degrees(math.atan((q["x"] - 640) / f))
            pi = p[3] + math.degrees(math.atan(((q["top"] + q["chin"]) / 2 - 360) / f))
            face = {"camera": ya + 180, "away": ya, "left": ya - 90, "right": ya + 90}[q["facing"]]
            seen.append({"pos": np.array(p[:3]) + direction(pi, ya) * dist, "face": face % 360, "owner": False, "who": q["who"], "hair": q["hair"], "t": t})
        if self.me is not None and seen:                  # the one whose direction fits the measured place best is the player
            to = self.me - np.array(p[:3]); far = np.linalg.norm(to)
            def off(s):
                d = s["pos"] - np.array(p[:3]); n = np.linalg.norm(d)
                return math.degrees(math.acos(np.clip(d @ to / n / far, -1, 1))) + 6 * abs(math.log(n / far))
            k = min(seen, key=off); k["owner"] = off(k) < 12
            for q, one in zip(r["people"], seen): q["owner"] = one["owner"]
            if k["owner"]:                                    # the avatar's own head height, for any size of avatar
                h = k["pos"][1] - self.feet[1]
                if .3 < h < 3: self.head += .3 * float(np.clip(h - self.head, -.4, .4))
        new = [s for s in seen if not s["owner"] and all(np.linalg.norm((s["pos"] - q)[[0, 2]]) > 3 for q, w in self.props if t - w < 900)]
        self.others = new + [o for o in self.others if t - o["t"] < 60 and all(np.linalg.norm(o["pos"] - n["pos"]) > 1.2 for n in new)]
        self.portraits(r, big)
        return r, big

    def portraits(self, r, big):
        """Keep a picture of every face that looks into the camera and is large enough."""
        for q in r["people"]:
            h = q["chin"] - q["top"]
            if r["blocked"] or q["facing"] != "camera" or h < 105 or time.time() - self.snapped.get(q["hair"], 0) < 150: continue
            k, side = 1.5, int(min(1080, 1.5 * h * 2.3)); cx, cy = q["x"] * k, (q["top"] + .62 * h) * k
            x = int(np.clip(cx - side / 2, 0, 1920 - side)); y = int(np.clip(cy - side / 2, 0, 1080 - side))
            if abs(x + side / 2 - cx) > side * .22: continue              # cut off at the edge of the picture
            folder = os.path.join(PHOTOS, "faces"); os.makedirs(folder, exist_ok=True)
            who = re.sub(r"[^a-z0-9]+", "-", q["who"].lower()).strip("-")[:40]
            name = time.strftime("%m%d_%H%M%S_") + q["hair"] + "_" + who + ".jpg"
            big.crop((x, y, x + side, y + side)).resize((800, 800), 1).save(os.path.join(folder, name), quality=94)
            self.snapped[q["hair"]] = time.time(); log("portrait saved:", q["who"])

    def plan(self, kind):
        """Centre, camera azimuth, distance and zoom for the next shot."""
        spot = self.drone.tracked(self.c.aim) if kind == "target" else None
        if spot is not None:                                  # the camera drone knows the place: go there, and again whenever they walk on
            self.c.shot = None; spot = np.array(spot) + [0, .1, 0]; self.goal = spot
            log("camera drone:", "follows them" if self.c.aim.get("Tracked") else "goes to the spot", spot.round(1))
            v = self.me - spot; side = self.az if self.az is not None and self.follow_n else math.degrees(math.atan2(v[0], v[2])) + random.choice((-40, 40))
            self.follow_n += 1; return spot, side, 2.4, 48
        if kind == "target":                                  # where the launcher pointed: a person there if we know one, else the place itself
            d = float(self.c.aim.get("Ray_Distance") or 0); d = d if 1 < d < 30 else 5.0; self.c.shot = None
            at = (.9, self.head + .9, -2.0); self.still(*at, -6, 3.0); self.anchor(at, -6)      # which way they aim right now; the drones are seen leaving
            time.sleep(1.1); self.keep("fired")
            ya, wide = self.yaw, 45                                # only roughly where the body faces: the hand may point elsewhere
            def miss(o):
                v = o["pos"] - self.me; far = np.linalg.norm(v[[0, 2]]); return abs(far - d) + abs(wrap(math.degrees(math.atan2(v[0], v[2])) - ya)) / 12
            near = sorted((o for o in self.others if time.time() - o["t"] < 90 and abs(np.linalg.norm((o["pos"] - self.me)[[0, 2]]) - d) < 1.5 + .25 * d
                           and abs(wrap(math.degrees(math.atan2(*(o["pos"] - self.me)[[0, 2]])) - ya)) < wide), key=miss)
            log("the owner fired", round(d, 1), "m far:", "camera goes to " + str(near[0].get("who")) if near else "nobody known there")
            if near: return np.array(near[0]["pos"]), near[0]["face"] + random.uniform(-20, 20), 2.6, 50
            return None
        if kind == "portrait":                                # whoever has waited longest, seen from where their face points; never the one running this
            who = [o for o in self.others if time.time() - o["t"] < 45 and np.linalg.norm(o["pos"] - self.me) < 12]
            if who:
                o = min(who, key=lambda o: (self.tried.get(o["hair"], 0), random.random())); self.tried[o["hair"]] = time.time()
                return np.array(o["pos"]), o["face"] + random.uniform(-14, 14), 1.45, 66
            kind = "group"
        if kind == "us": near = self.company(); group = [self.me] + [o["pos"] for o in near]
        reach, size = {"us": (0, 0), "friend": (12, .1), "group": (12, 4), "wide": (16, 9), "crowd": (16, 6)}[kind]
        if kind != "us": near = [o for o in self.others if np.linalg.norm((o["pos"] - self.me)[[0, 2]]) < reach]
        if near and kind != "us":                                              # centre on the thickest part of the crowd, wherever the player is
            hub = random.choice(near) if kind == "friend" else max(near, key=lambda o: sum(np.linalg.norm(o["pos"] - q["pos"]) < 4 for q in near) + random.random())
            near = [o for o in near if np.linalg.norm(o["pos"] - hub["pos"]) < size]
        if kind != "us": group = [o["pos"] for o in near] or [self.me]
        ctr = np.mean([(np.min(group, axis=0) + np.max(group, axis=0)) / 2, np.mean(group, axis=0)], axis=0)
        ctr[1] = np.clip(np.mean([g[1] for g in group]) - .12, self.me[1] - 1.2, self.me[1] + 1.2)
        spread = max([np.linalg.norm((g - ctr)[[0, 2]]) for g in group] + [.35])
        faces = [o["face"] for o in near] or [self.yaw]
        best, pick = -99, 0
        for a in range(0, 360, 20):                       # stand where most faces look, not where we just were, not in walls
            s = sum(math.cos(math.radians(wrap(a - f))) for f in faces) / max(1, len(faces)) + random.uniform(0, .5)
            if self.az is not None: s -= .9 * max(0, math.cos(math.radians(wrap(a - self.az)))) ** 4
            s -= sum(2 for b, w in self.bad if abs(wrap(a - b)) < 25)
            s += max([.12 * (g - 5) for b, g, w in self.good if abs(wrap(a - b)) < 25] + [0])
            if s > best: best, pick = s, a
        zoom = {"wide": 40, "crowd": 42, "solo": 70}.get(kind, 52)
        room = min([w for b, w in self.room.items() if abs(wrap(pick - b)) < 25] + [9.0 if kind in ("wide", "crowd") else 6.0])
        want = (spread + .55) * LENS * zoom / 430 + (1.5 if kind in ("wide", "crowd") else 0)
        dist = float(np.clip(want, 1.5, room))
        return ctr, pick, dist, zoom

    def spot(self, ctr, az, dist, up):
        a = math.radians(az); return [ctr[0] + dist * math.sin(a), ctr[1] + up, ctr[2] + dist * math.cos(a)]

    def keep(self, name):
        """A picture of launcher shots for checking the aim; the last 12 stay in photos/launcher."""
        folder = os.path.join(PHOTOS, "launcher"); os.makedirs(folder, exist_ok=True)
        try: self.c.see(1280).save(os.path.join(folder, time.strftime("shot_%m%d_%H%M%S_") + name + ".jpg"), quality=85)
        except Exception as e: log("no picture:", str(e)[:80])
        for old in sorted(f for f in os.listdir(folder) if f.startswith("shot_"))[:-12]: os.remove(os.path.join(folder, old))

    def shot(self, kind):
        goal = self.plan("group" if kind == "view" or kind.startswith("stage") else kind)
        if goal is None: time.sleep(1.5); return              # fired at a place without people: the view of the drones leaving was the shot
        ctr, az, dist, zoom = goal; up = (.35 if kind == "target" else random.uniform(-.03, .1) if kind == "portrait" else random.uniform(.1, .5)) + (.12 * dist if kind in ("wide", "crowd") else 0)
        self.az = az
        move, secs, t0, box = "slide" if kind == "portrait" else random.choice(["orbit", "orbit", "push", "crane", "slide"]), random.uniform(8, 10) if kind == "portrait" else random.uniform(11, 16), time.time(), []
        self.c.set("SmoothMovement", False)
        follows, last = False, self.c.pose
        looked, sgn, z1 = False, random.choice((-1, 1)), zoom * (1.18 if move == "push" else 1.05)
        pts = []
        for k in range(7):
            e = (k - 1) / 4                                    # points 0 and 6 lie just outside the visible move
            turn = sgn * {"orbit": 26, "slide": 12}.get(move, 5) * (e - .5)
            pts.append((self.spot(ctr, az + turn, dist * (1 - (.2 * e if move == "push" else 0)), up + (.12 * dist * e if move == "crane" else 0)), ctr))
        if kind == "view":                                      # over their shoulder at what they look at: stage, screen, fireworks
            move, secs, zoom, z1, fwd, right = "rise", 13, 34, 32, direction(0, self.yaw), direction(0, self.yaw + 90)
            pts = [(self.me - fwd * (2.4 + 2.2 * e) + right * sgn * (.9 - .5 * e) + [0, .35 + 1.5 * e, 0], self.me + fwd * 14 + [0, 2.6 + 1.2 * e, 0]) for e in ((k - 1) / 4 for k in range(7))]
            az = (self.yaw + 180) % 360; self.az = az
        if kind.startswith("stage"):                            # fixed cameras for the whole crowd, wherever the player walks
            f, r, me = direction(0, self.stage[1]), direction(0, self.stage[1] + 90), self.stage[0] + [0, 1.6, 0]; secs = 17
            def at(e):
                if kind == "stage back": return me - f * (10 + 6 * e) + [0, 4 + 2.5 * e, 0], me + f * 8 + [0, 5 - .8 * e, 0]       # the world's own countdown hangs above the screen
                if kind == "stage faces": return me + f * (9 + 5 * e) + [0, 3.5 + 2.5 * e, 0], me - f * (3 + e)
                return me + f * 7 + r * sgn * (9 - 18 * e) + [0, 4.5, 0], me - f * 2
            move, zoom, z1 = "slow", *{"stage back": (27, 27), "stage faces": (41, 36)}.get(kind, (38, 38))
            pts = [at((k - 1) / 4) for k in range(7)]; az = None
        first = self.to_local(pts[1][0]); turn0 = wrap(aim(*pts[1])[1] - self.yaw)
        self.fly(pts, zoom, z1, secs)
        moved, turned = self.anchor(first, turn0)
        if kind.startswith("stage"):                            # fixed in the room, so aim again if the player moved or turned meanwhile
            for _ in range(3):
                if not (moved > .5 or turned > 6): break
                first = self.to_local(pts[1][0]); turn0 = wrap(aim(*pts[1])[1] - self.yaw); self.fly(pts, zoom, z1, secs); moved, turned = self.anchor(first, turn0)
            t0 = time.time()
        self.drone.base(self.feet, self.yaw)
        if moved > 2.5 and not kind.startswith("stage"): self.others = []; self.bad = []; self.good = []; self.room = {}; log("you moved to", self.feet.round(1)); return None if self.at_stage() else self.chase()
        if (moved > .8 or turned > 25) and not kind.startswith("stage"): return                    # they turned or stepped away while we planned: aim again
        if kind == "target": time.sleep(.4); self.keep("target")
        if self.ai(): threading.Thread(target=lambda: box.append(self.look()), daemon=True).start()
        else: self.window(True)
        while (t := time.time() - t0) < secs and not os.path.exists(STOP):
            time.sleep(.08); q = self.c.pose; self.drone.follow(q, bool(AIR and self.shown))
            if kind == "target" and self.goal is not None and self.c.aim.get("Tracked"):
                now = self.drone.tracked(self.c.aim)
                if now is not None and np.linalg.norm(np.subtract(now, self.goal)[[0, 2]]) > 1.5: break        # they walked on: go along
            if self.c.shot and time.time() - self.c.shot > .8: break       # the owner fired: cut to the one they hit
            if t > 1 and not follows and abs(wrap(q[4] - last[4])) + 10 * math.dist(q[:3], last[:3]) > 8: follows = True; log("this path follows you")
            last = q
            if box and not looked:
                looked = True; r, im = box[0]
                if r:
                    log(f"{kind}/{move} from {az}: score {r['score']}, {len(r['people'])} people{' BLOCKED' if r['blocked'] else ''}: {r['note']}")
                    self.window(not r["blocked"] and (len(r["people"]) > 0 or kind == "view" or kind.startswith("stage")))
                    if kind == "view" or kind.startswith("stage"):
                        if r["blocked"]: break
                        continue
                    if kind == "portrait":
                        if not any(not q.get("owner") for q in r["people"]):   # nobody else is there after all
                            self.not_a_person(ctr); break
                        if r["blocked"] or r["score"] <= 3: self.not_a_person(ctr); break
                        continue
                    if kind == "us" and not any(not q.get("owner") for q in r["people"]):      # nobody is with them after all
                        gone = {id(o) for o in self.company()}; self.others = [o for o in self.others if id(o) not in gone]; break
                    if kind == "target" and not r["blocked"]: continue
                    if r["blocked"] or not r["people"]:
                        # first come closer on this side; give the side up only when even close is blocked
                        if not r["people"]: self.not_a_person(ctr)
                        if dist > 2.6: self.room[az] = dist * .55
                        else: self.bad.append((az, time.time()))
                        break
                    if r["score"] <= 3: self.bad.append((az, time.time())); break
                    self.good = [g for g in self.good if time.time() - g[2] < 300] + [(az, r["score"], time.time())]
                    if r["score"] >= 7 and time.time() - self.last_photo > 60:
                        os.makedirs(PHOTOS, exist_ok=True); self.last_photo = time.time()
                        im.save(os.path.join(PHOTOS, time.strftime("party_%m%d_%H%M%S.jpg")), quality=93)
        self.bad = [b for b in self.bad if time.time() - b[1] < 600]; self.c.set("Flying", False)

    def not_a_person(self, place):
        """A close look showed no person here: a plush, a statue, a picture. Do not go back for a while."""
        self.others = [o for o in self.others if np.linalg.norm(o["pos"] - place) > 2]
        if np.linalg.norm(place - self.me) > 1.5: self.props = self.props[-20:] + [(np.array(place), time.time())]

    def company(self):
        """People the player is with right now."""
        return [o for o in self.others if time.time() - o["t"] < 60 and np.linalg.norm((o["pos"] - self.me)[[0, 2]]) < 2.6]

    def with_us(self):
        """Every 75 s at most: one shot of the player together with whoever they are with, then back to everyone."""
        if not self.company() or time.time() - self.last_us < 75: return False
        self.last_us = time.time(); return True

    def next_kind(self, n):
        """What to film next. Around a midnight only the fixed cameras: the crowd under the countdown, then all the faces."""
        if self.c.shot and time.time() - self.c.shot < 6: self.follow_n = 0; self.follow_t = time.time(); return "target"
        if self.c.aim.get("Tracked") and time.time() - self.follow_t < 45 and self.drone.tracked(self.c.aim) is not None: return "target"   # then back to everyone
        if not self.ai(): self.others = []
        self.c.shot = None
        day, to = time.localtime()[1:3], 1800 - time.time() % 1800
        if self.at_stage():
            if day in ((12, 31), (1, 1)):
                if to < 75: return "stage back"
                if to > 1740: return ("stage faces", "stage sweep")[n % 2]
            if self.with_us(): return "us"
            if not any(time.time() - o["t"] < 60 for o in self.others): return ("stage back", "stage faces", "stage sweep")[n % 3]
            return ("stage back", "portrait", "stage faces", "portrait", "group", "stage sweep", "portrait", "crowd", "friend")[n % 9]
        if self.with_us(): return "us"
        return ("wide", "portrait", "crowd", "portrait", "group", "portrait", "friend")[n % 7]

    def at_stage(self):
        return self.stage is not None and np.linalg.norm(self.feet - self.stage[0]) < 30

    def chase(self):
        """While they walk or run: one calm view from behind and above, renewed only when they have left it."""
        side = random.choice((-1, 1)); at, turn = (side * .8, self.head + .7, -2.6), -side * 10
        for _ in range(8):
            if os.path.exists(STOP): return
            before = self.feet.copy(); self.still(*at, turn, 6.0); self.anchor(at, turn)
            if np.linalg.norm(self.feet - before) < 1.0: return                # standing again: back to proper shots
            t0, p0 = time.time(), self.c.pose
            while time.time() - t0 < 1.6 and not os.path.exists(STOP): time.sleep(.08)
            if math.dist(self.c.pose[:3], p0[:3]) > .3: log("the view travels with you")

    def run(self, minutes):
        end = time.time() + minutes * 60
        self.find(); log("you are at", self.feet.round(2), "facing", round(self.yaw), "scale", round(self.scale, 3))
        n = 0
        while time.time() < end and not os.path.exists(STOP):
            if self.c.changed and time.time() - self.c.changed > 3:      # another avatar has another size
                self.head = 1.6; self.drone = drone.Drone(); ok = self.find(); log("new avatar: scale", round(self.scale, 3))
                if not ok: self.c.changed = time.time()                  # try again when they stand
            self.shot(self.next_kind(n)); n += 1; self.c.save()
            if self.fails >= 4: log("Claude is not answering, waiting a minute"); time.sleep(60); self.fails = 0
        self.drone.home()
        if self.c.playing: osc.dolly("Play", False); time.sleep(.2)
        self.c.set("Flying", False); self.c.set("FlySpeed", 3.0); self.c.save(); log("stopped")


if __name__ == "__main__":
    if os.path.exists(STOP): os.remove(STOP)
    if "--air" in sys.argv:                                 # --air CAPTION: the radio screen's live window follows what the camera sees
        import subprocess
        caption = sys.argv[sys.argv.index("--air") + 1]
        def AIR(on):
            what = "obs " + shlex.quote(caption) if on else "off"
            r = subprocess.run(["ssh", "-i", os.path.expanduser("~/.ssh/id_ed25519"), "-o", "IdentitiesOnly=yes", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8",
                                "you@your-server", "~/radio/radio live " + what], capture_output=True, text=True, timeout=25, creationflags=0x08000000)
            if r.returncode: log("live window: the server did not answer")
    d = Director()
    if "--mark" in sys.argv:                                # stand in the middle of the crowd's place, face the stage, stand still
        if not d.find(): sys.exit("Please stand still and try again")
        json.dump({"spot": [float(v) for v in d.feet], "yaw": float(d.yaw)}, open(os.path.join(HERE, "stage.json"), "w")); sys.exit("Stage marked")
    try: d.run(float(sys.argv[1]) if sys.argv[1:] else 60)
    finally:
        if AIR: AIR(False)
