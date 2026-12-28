"""The automatic camera director: decides which party is on screen. State in, decision out; no clock, no files, no threads.

    out = step(now, cameras, screen, commands, state, stops, form, scenes)

now       unix seconds
cameras   {"cam/3": {"id": who holds this number now, "enabled": bool, "paused": bool, "silent": seconds since the last good
          picture, "previewed": the owner can see a picture made by the server, "caption": str, "audio_db": float,
          "music": bool, "home": name of a stop or "", "look": {"no": int, "mean": 0..255, "hash": str} or None}}
screen    {"lead": s, "max": 2..4, "at": unix time of the report, "states": {feed: "live|starting|reconnecting|lost|left_out"},
          "manual": the owner shows something by hand, "print": photographs are switched on, "shut": the screen can close the doors of
          one camera at once, "scene_until": screen time at which the scene that is on now is over}. Everything may be missing.
commands  [{"do": "board", "feed", "on", "id"}, {"do": "hide", "feed"}, {"do": "hold", "on"}, {"do": "next"}, {"do": "away"},
          {"do": "auto", "on"}]
state     what the last step returned as "state" (plain JSON, changed in place), None at first
stops     [{"name", "at", "big"}] in order of time
scenes    [(from, to)] in screen time: a visit that would meet one waits until it is over. Midnights do not wait
form      "wall": groups of up to four, all doors close for a change. "train": three seats, one changes at a time

out       "live": the content of live.json, None = not ours to write; "tally" and "messages" by feed; "cameras" and "why" for the
          director's page; "photo": {"stop", "at", "feeds"} or None; "notes": new lines for the log, without the names of guests;
          "shut": feeds whose doors have to close now, to be told to the screen; "save": keep "state" now

The one rule above all others: a camera is in "live" only while the owner's tick belongs to the person who has the number now, the
ticket is on and the program is not paused. That is checked last, on the finished list, see `allowed`.

Inside, all times are screen time: the screen runs `lead` seconds ahead, because VRChat shows it that much late.
"""
import bisect
import math

SEATS = {"wall": 4, "train": 3}
FREEZE = 20            # until this long after a midnight nothing changes ...
LAST = {"wall": 30, "train": 20}      # ... and this long before it the last camera comes on, so that all is quiet from -13 s
NEXT, NEXT_LEAST = 20, 15             # seconds of tally "next" before going on air: as a rule, and at least
RIDE, SWAP = 60, 20
OPENING = 4            # about what the first picture takes
GAP = 10               # wall: between closing and the next group. Until then the screen has ended the old pictures
WARM = 62              # wall: so long the screen keeps old pictures running, in case they are wanted again
SETTLED = 20           # wall: so long after a change it surely shows what we asked for
APART = 4              # train: between two changes, so that never two cameras start while an old one still runs
VISIT_MOST = 8         # cameras in one visit
STEADY = 10            # seconds a camera must send well before it is chosen
SILENT, GONE, VOUCH = 7, 10, 20
DARK = 12
HOLD, AWAY, AFTER_MANUAL = 300, 600, 60
SOUND = 45             # the main room is heard until this long after a big midnight
LINGER = {"wall": 9, "train": 2}      # the tally stays "live" until the doors are surely shut
FORGET = 120
VISIT = 140            # seconds, the longest an ordinary visit takes with its doors
BEFORE_SCENE, AFTER_SCENE = 30, 15
WAIT_MOST = 600        # so long a visit waits for a scene, then it is left out
EXTRA, EXTRA_AT = 480, {"Central Europe": 660}     # the visit before a big midnight
PHOTO, PRINT_END, PRINT_LEAST, PRINT_MOST = 20, 34, 3, 8


def fresh():
    return {"now": None, "lead": 5.7, "form": None, "auto": True, "manual": False, "rest": None, "hold": None, "on": [], "block": None,
            "cues": [], "coming": None, "last_start": -1e18, "changed": -1e18, "closed": {"feeds": [], "at": -1e18, "sure": False}, "photo": None, "cams": {}}


def newcomer(who):
    return {"id": who, "board": False, "time": 0.0, "big": 0, "prints": 0, "ok_since": None, "ready": False, "ill": None, "bad_since": None,
            "left": -1e18, "loud": -60.0, "look": None, "hash": None, "hash_at": -1e18, "dark": 0, "same": False}


def step(now, cameras, screen, commands, state, stops, form="wall", scenes=()):
    return Step(now, cameras, screen or {}, state or fresh(), stops, form, scenes).run(commands or [])


def sizes(feeds):
    """What the screen asks its sources for: the size of a picture depends on how many stand on the wall."""
    n = len(feeds)
    return dict(zip(feeds, ["alone"] if n == 1 else ["tall"] * 2 if n == 2 else ["tall", "flat", "flat"] if n == 3 else ["flat"] * n))


def wait(seconds):
    return f"{math.ceil(seconds)} s" if seconds < 100 else f"{round(seconds / 60)} min"


class Step:
    def __init__(self, now, cameras, screen, state, stops, form, scenes=()):
        self.now, self.cameras, self.screen, self.s, self.stops, self.form = now, cameras, screen, state, stops, form
        self.notes, self.shut, self.dirty, self.scenes = [], [], False, scenes
        gap = 0 if state["now"] is None else now - state["now"]
        if gap > FORGET:                             # after a long pause the train is not where we left it
            self.clear()
        self.dt = min(max(gap, 0), 2)
        self.ats = [x["at"] for x in stops]
        if screen.get("lead") is not None and not self.near(now + state["lead"], 120, 120):
            state["lead"] = screen["lead"]           # a jump of this clock must not fall into a midnight
        state["now"] = now
        self.t = now + state["lead"]
        self.seats = max(1, min(SEATS[form], screen.get("max") or 9))
        # From the last moment to come on until 20 s after midnight: nothing but what consent or the owner asks for.
        self.still = self.near(self.t, LAST[form], FREEZE)

    def near(self, t, before, after):
        """The stop with -before < t - at < after, or None."""
        i = bisect.bisect_left(self.ats, t - after)
        for stop in self.stops[i:i + 2]:
            if -before < t - stop["at"] < after:
                return stop
        return None

    def say(self, text):
        self.notes.append(text)
        self.dirty = True

    # ---- the cameras

    def look_over(self):
        s, t = self.s, self.t
        for feed in [f for f in s["cams"] if f not in self.cameras]:
            del s["cams"][feed]
            self.dirty = True
        for feed, c in self.cameras.items():
            r = s["cams"].get(feed)
            if not r or r["id"] != c["id"]:          # somebody else has this number now: nothing of the old one counts
                r = s["cams"][feed] = newcomer(c["id"])
                self.dirty = True
            if not c["enabled"] and r["board"]:
                r["board"], self.dirty = False, True
            look = c.get("look")
            if look and look["no"] != r["look"]:
                r["look"] = look["no"]
                r["dark"] = r["dark"] + 1 if look["mean"] < DARK else 0
                if look["hash"] != r["hash"]:
                    r["hash"], r["hash_at"], r["same"] = look["hash"], t, False
                elif t - r["hash_at"] >= 4:          # sooner it may be the same key frame
                    r["same"] = True
            r["ill"] = ("ticket switched off" if not c["enabled"] else "paused by the program" if c.get("paused") else
                        "no picture" if c["silent"] > SILENT else "black picture" if r["dark"] >= 2 else
                        "picture stands still" if r["same"] else None)
            r["ok_since"] = None if r["ill"] else t if r["ok_since"] is None else r["ok_since"]
            r["loud"] += (min(c.get("audio_db", -90), 0) - r["loud"]) * min(1, self.dt / 20)
        self.good = [f for f, r in s["cams"].items() if r["board"] and r["ok_since"] is not None and t - r["ok_since"] >= STEADY]
        old = [r for r in s["cams"].values() if r["ready"]]
        for feed, r in s["cams"].items():
            if feed in self.good and not r["ready"] and old:
                # Who comes later or comes back joins the line, and does not get everything until the others are caught up with.
                r["time"], r["big"] = max(r["time"], min(o["time"] for o in old)), max(r["big"], min(o["big"] for o in old))
            r["ready"] = feed in self.good

    def allowed(self, feed):
        c, r = self.cameras.get(feed), self.s["cams"].get(feed)
        return bool(c and r and r["board"] and r["id"] == c["id"] and c["enabled"] and not c.get("paused"))

    def on(self):
        return [x["feed"] for x in self.s["on"] if x["feed"]]

    def told(self, feed):
        """From when on its tally says "next" if it is lined up now."""
        return max(self.t, self.s["cams"][feed]["left"] + LINGER[self.form])

    def lined(self):
        return [f for q in self.s["cues"] for f in q.get("feeds", ())] + [x["next"] for x in self.s["on"] if x.get("next")]

    def pick(self, count, final=False, seen_too=True):
        """The next ones for a seat: who has had the least time on screen; for a midnight who has had the fewest midnights."""
        s, block = self.s, self.s["block"] or {"seen": [], "stop": None}
        busy = set(self.on()) | set(self.lined())
        free = [f for f in self.good if f not in busy and (seen_too or f not in block["seen"])]

        def key(f):
            r = s["cams"][f]
            left = self.t - r["left"] < (WARM if self.form == "wall" else SWAP + 5)
            if final:
                return left, self.cameras[f].get("home") != block["stop"], r["big"], r["time"], r["left"], f
            return left, f in block["seen"], r["time"], r["left"], f
        return sorted(free, key=key)[:max(0, count)]

    # ---- the owner

    def obey(self, q):
        s, t, do, feed = self.s, self.t, q.get("do"), q.get("feed")
        r, c = s["cams"].get(feed), self.cameras.get(feed)
        if do == "board" and q.get("on"):
            if not r or q.get("id") != c["id"]:
                self.say("Not ticked: somebody else has this number now. Look again")
            elif not c["enabled"]:
                self.say("Not ticked: this ticket is switched off")
            elif not c.get("previewed"):
                self.say("Not ticked: look at its picture first")
            elif not r["board"]:
                r["board"] = True
                self.say(f"Camera {feed[4:]} is approved and appears by itself from now on")
        elif do in ("board", "hide"):
            if r and r["board"]:
                r["board"] = False
                self.say(f"Camera {feed[4:]} is hidden until it is approved again")
        elif do == "hold":
            if not q.get("on"):
                s["hold"] = None
                self.say("HOLD is over")
            elif not self.on():
                self.say("HOLD: nobody is on screen")
            else:
                s["hold"] = t + HOLD
                self.say(f"HOLD: these stay, for at most {HOLD // 60} min")
        elif do == "next":
            self.next_now()
        elif do == "away":
            self.leave()
            s["rest"], s["hold"] = t + AWAY, None
            missed = next((x for x in self.stops if t < x["at"] < t + AWAY + 95), None)
            self.say(f"The train is sent away for {AWAY // 60} min" + (f". {missed['name']} passes without cameras unless you press AUTO" if missed else ""))
        elif do == "auto":
            s["rest"] = s["hold"] = None
            if s["auto"] != bool(q.get("on")):
                s["auto"] = bool(q.get("on"))
                self.say("Automatic " + ("on" if s["auto"] else "off"))

    def next_now(self):
        s, t = self.s, self.t
        if not s["auto"] or s["manual"]:
            return self.say("NEXT works with the automatic only")
        soon = max([t, *map(self.told, self.pick(self.seats))]) + NEXT_LEAST
        if self.still or self.near(soon, LAST[self.form], FREEZE):
            return self.say("Not now: nothing changes around a midnight")
        if not self.pick(1) and not self.lined():
            return self.say("There is no other camera to show")
        s["rest"] = s["hold"] = None
        self.dirty = True
        if not s["block"]:
            _, start = self.upcoming()
            if start - t < 2 * NEXT:
                return self.say(f"The next visit begins in {wait(start - t)}")
            return self.begin({"kind": "visit", "stop": None, "at": None, "start": soon})
        visit = s["block"]["kind"] == "visit"
        q = next((q for q in s["cues"] if q["do"] != "off"), None)
        if q:                                        # it was coming anyway: bring it forward
            at = max(t, max(q["feeds"].values()) + NEXT_LEAST) if q["feeds"] else soon
            if self.form == "wall" and self.on():
                at = max(at, t + GAP)
            early = q["at"] - at
            if early > 0:
                mine = s["cues"] if visit else s["cues"][:s["cues"].index(q) + 1]
                for x in mine:
                    x["at"] -= early
        else:
            end = s["cues"].pop()
            if self.form == "wall" and self.on():
                s["cues"].append({"do": "off", "at": soon - GAP})
            s["cues"] += [self.cue("swap" if self.form == "train" else "fill", soon, any=True), {"do": "off", "at": max(end["at"], soon + 2 * SWAP)}]

    # ---- the programme: visits and midnights, each a list of cues

    def cue(self, do, at, n=None, final=False, any=False):
        return {"do": do, "at": at, "n": n or (1 if do == "swap" else self.seats), "final": final, "any": any, "short": False, "feeds": {}}

    def after_scenes(self, mark):
        """When the visit planned for `mark` can begin so that no scene meets it, or None."""
        start = mark
        for a, b in self.scenes:                       # in order of their beginning
            if start < b + AFTER_SCENE and start + VISIT > a - BEFORE_SCENE:
                start = b + AFTER_SCENE
        return start if start <= mark + WAIT_MOST and not self.near(start, 240, 180) else None

    def upcoming(self):
        """(programme, its start) that comes next. Three visits an hour and one before a big midnight, away from every midnight and
        every scene. A visit is known by its mark, the time it has without scenes."""
        s, t = self.s, self.t
        if s["coming"] and s["coming"]["until"] > t and s["coming"].get("mark", s["coming"]["start"]) > s["last_start"] and s["coming"]["form"] == self.form:
            return s["coming"], s["coming"]["start"]
        found = []
        for stop in self.stops[bisect.bisect(self.ats, t):][:2]:
            start = stop["at"] - (75 if stop["big"] else 40)
            found.append({"kind": "big" if stop["big"] else "small", "stop": stop["name"], "at": stop["at"], "start": start, "mark": start,
                          "until": stop["at"] - LAST[self.form] - NEXT})
        marks = [t // 3600 * 3600 + 60 * m for m in (12, 27, 42, 72, 87, 102, 132)] + [q["at"] - EXTRA_AT.get(q["stop"], EXTRA) for q in found if q["kind"] == "big"]
        visits = [(m, self.after_scenes(m)) for m in marks if not self.near(m, 240, 180)]
        found += [{"kind": "visit", "stop": None, "at": None, "start": start, "mark": m, "until": start + 10} for m, start in visits if start is not None]
        s["coming"] = min((q for q in found if q["until"] > t and q["mark"] > s["last_start"]), key=lambda q: q["start"])
        s["coming"]["form"] = self.form
        return s["coming"], s["coming"]["start"]

    def begin(self, plan):
        s, t, kind, at, held = self.s, self.t, plan["kind"], plan["at"], bool(self.s["hold"])
        if not self.good:
            return
        if s["on"] and not held:                     # a visit is still running: it makes room for the midnight
            self.leave()
        s["last_start"] = max(s["last_start"], plan.get("mark", plan["start"])) if plan is s["coming"] else s["last_start"]
        start = max(plan["start"], t + NEXT_LEAST)
        late = start > plan["start"] + 5
        s["block"] = {"kind": kind, "stop": plan["stop"], "at": at, "seen": self.on(), "final": [], "heard": None, "counted": False}
        s["cues"] = cues = []
        n, k = len(self.good), min(len(self.good), self.seats)
        cue, off = self.cue, lambda x: {"do": "off", "at": x}
        train = self.form == "train"
        if kind == "small":
            cues += [cue("fill", start), off(at + 30)]
        elif kind == "visit" and train:
            swaps = min(n, VISIT_MOST) - k
            cues += [cue("fill", start)] + [cue("swap", start + SWAP * (i + 1)) for i in range(swaps)] + [off(start + max(RIDE, SWAP * (swaps + 1)))]
        elif kind == "visit":
            groups, many = (2 if n > self.seats else 1), min(n, 2 * self.seats)
            for i in range(groups):
                begin = start + i * (RIDE + OPENING + GAP)
                cues += [cue("fill", begin, (many + groups - 1 - i) // groups), off(begin + RIDE + OPENING)]
        else:
            s["block"]["final"] = self.pick(self.seats, final=True) if not held else self.on()
            if train:
                early = 0 if late or held else min(2, n - k, k - 1)          # who may be seen before the final three stand
                cues += [cue("fill", start)] + [cue("swap", at + x, final=True) for x in (-55, -35)[:early]]
                cues += [cue("swap", at + x) for x in (36, 50, 64)[:max(0, n - k - early)]] + [off(at + 90)]
            elif n > k:
                cues += [cue("fill", start, final=True), off(at + SOUND + 1), cue("fill", at + SOUND + 1 + GAP, min(k, n - k)), off(at + SOUND + 1 + GAP + RIDE + OPENING)]
            else:
                cues += [cue("fill", start, final=True), off(at + 90)]
            if not held:
                self.cast(cues[0], early if train else 0)
        if held:
            cues.pop(0)                              # the ones that are held have these seats
        self.dirty = True

    def cast(self, q, early):
        """Seats for a big midnight. Only the final ones will be heard, so the heard one is there from the first moment."""
        s, final = self.s, self.s["block"]["final"]
        heard = s["block"]["heard"] = self.liveliest(final)
        rest = [f for f in final if f != heard]
        q["feeds"] = {f: self.told(f) for f in [heard] + rest[:self.seats - 1 - early]}
        extra = self.pick(self.seats + early)        # these ride first and leave first: from the right
        q["feeds"].update({f: self.told(f) for f in [f for f in extra if f not in final][:early]})

    def liveliest(self, feeds):
        cams, stop = self.s["cams"], self.s["block"]["stop"]
        return max(feeds, key=lambda f: (self.cameras[f].get("home") == stop, not self.cameras[f].get("music"), cams[f]["loud"]), default=None)

    def line_up(self):
        """Chooses who comes next, in time for the tally, and chooses again when one of them falls ill."""
        for q in self.s["cues"]:
            if q["do"] == "off":
                continue
            for f in [f for f in q["feeds"] if f not in self.good or f in self.on()]:
                del q["feeds"][f]
                q["short"] = self.dirty = True       # an older screen closed them all: then others may come with less notice
            if q["at"] - self.t > NEXT or self.s["hold"]:
                continue
            missing = q["n"] - len(q["feeds"]) - (len(self.on()) if q["do"] == "fill" and self.form == "train" else 0)
            if missing > 0:
                new = self.pick(missing, q["final"], q["any"] or q["final"])
                new = {f: self.told(f) for f in new if q["short"] and not self.screen.get("shut") or self.told(f) + NEXT_LEAST <= q["at"] + 0.01}
                q["feeds"].update(new)
                self.dirty |= bool(new)

    def play(self):
        """Carries out the cues that are due."""
        s, t = self.s, self.t
        held = bool(s["hold"])
        if held and s["block"]["kind"] == "visit":
            for q in s["cues"]:
                q["at"] += self.dt
        while s["cues"] and s["cues"][0]["at"] <= t:
            q = s["cues"][0]
            if self.still or held and q["do"] == "off":
                return
            if q["do"] == "off":
                s["cues"].pop(0)
                self.leave()
                if not s["cues"]:
                    s["block"] = None
                continue
            if held or t - q["at"] > GAP or not q["feeds"]:      # overtaken by events, or nobody is there
                s["cues"].pop(0)
                continue
            if self.form == "train":
                if t - s["changed"] < APART:
                    return
                if q["do"] == "swap" and not self.make_room(q):
                    s["cues"].pop(0)
                    continue
            elif s["on"]:
                s["cues"].pop(0)
                continue
            elif t < s["closed"]["at"] + (GAP if s["closed"]["sure"] else GAP + 3):
                return                               # a wall that has just opened stays 8 s before the screen closes it
            else:
                self.trim(q["feeds"])
            s["cues"].pop(0)
            free = self.seats - len(self.on()) if self.form == "train" else self.seats
            s["on"] = [x for x in s["on"] if x["feed"]] if q["do"] == "fill" else s["on"]
            for f in list(q["feeds"])[:free][::-1]:
                self.enter(f)

    def trim(self, feeds):
        """Wall: whoever was there a moment ago is still being decoded, and once more if now in another size. More than four pictures at
        a time are too much for the server, so then some of these wait for the next group."""
        closed = self.s["closed"]
        old = sizes(closed["feeds"]) if self.t - closed["at"] < WARM else {}
        again = [f for f in feeds if f in old]
        if len(again) < len(feeds):                  # mixed, the screen would even try sizes in between: new ones only
            for f in again:
                del feeds[f]
        while len(feeds) > 1:
            twice = [f for f, size in sizes(list(feeds)).items() if f in old and not (closed["sure"] and old[f] == size)]
            if len(feeds) + len(twice) <= 4:
                return
            del feeds[twice[-1]]

    def make_room(self, q):
        """Train: the front carriage leaves, that is the last in the list. Not the one that is heard, and nobody who is there for the midnight."""
        s, block = self.s, self.s["block"]
        if len(s["on"]) < self.seats:
            return True
        stay = set()
        if block["at"] and self.t < block["at"] + SOUND:
            stay = set(block["final"]) if self.t < block["at"] and not q["any"] else {self.heard()}
        out = next((x for x in reversed(s["on"]) if x["feed"] not in stay), None)
        if out:
            self.gone(out)
        return bool(out)

    # ---- on and off the screen

    def enter(self, feed, place=0):
        s = self.s
        s["on"].insert(place, {"feed": feed, "caption": self.cameras[feed]["caption"], "since": int(self.now), "at": self.t})
        s["changed"], s["cams"][feed]["bad_since"], self.dirty = self.t, None, True
        if s["block"] and feed not in s["block"]["seen"]:
            s["block"]["seen"].append(feed)
        if s["block"] and s["block"]["at"] and self.t < s["block"]["at"] and self.s["block"]["final"] and feed not in s["block"]["final"]:
            q = s["cues"][0] if s["cues"] else {}
            if not (q.get("do") == "swap" and q["at"] < s["block"]["at"]):
                s["block"]["final"].append(feed)     # nobody else comes before midnight, so this one is there for it

    def gone(self, seat, shut=False):
        """`shut`: the seat stays, with closed doors and the name, so that nothing else moves."""
        s = self.s
        if seat["feed"] in s["cams"]:
            s["cams"][seat["feed"]]["left"] = self.t
        if self.form == "wall":
            self.remember()
            s["changed"] = self.t
        if shut:
            seat["feed"] = None
        else:
            s["on"].remove(seat)
        self.dirty = True

    def remember(self):
        s = self.s
        sure = self.t - s["changed"] >= SETTLED and all(f in s["cams"] and s["cams"][f]["bad_since"] is None for f in self.on())
        s["closed"] = {"feeds": self.on(), "at": self.t, "sure": sure}

    def leave(self):
        s = self.s
        if s["on"]:
            self.remember()
            for f in self.on():
                if f in s["cams"]:
                    s["cams"][f]["left"] = self.t
            s["on"], self.dirty = [], True

    def clear(self):
        self.s.update(on=[], cues=[], block=None, hold=None, coming=None)
        self.dirty = True

    def consent(self):
        """Who may not be seen goes in this very step, whatever the hour."""
        s = self.s
        out = [x for x in s["on"] if x["feed"] and not self.allowed(x["feed"])]
        for x in out:
            paused = self.cameras.get(x["feed"], {}).get("paused")
            self.shut.append(x["feed"])
            if self.form == "wall" and not paused and not self.screen.get("shut"):
                # Its picture still arrives, and the screen keeps a tile until the others have new sizes, before a midnight even
                # longer. Only an empty list closes its doors at once. The others come back after it.
                others = [f for f in self.on() if self.allowed(f)]
                self.leave()
                s["hold"] = None
                if s["block"] and others:
                    self.refill(GAP, others)
                return
            self.gone(x, shut=self.still or self.form == "train")

    def trouble(self):
        """Gone, black or frozen: the next one takes the seat. Never around a midnight, then closed doors stay."""
        s, t = self.s, self.t
        states = self.screen.get("states") or {}
        for x in list(s["on"]):
            if not x["feed"]:
                continue
            r, c = s["cams"][x["feed"]], self.cameras[x["feed"]]
            state = states.get(x["feed"]) if self.screen.get("at", 0) > x["since"] + 1 else None
            r["screen"] = state
            bad = r["ill"] or state in ("reconnecting", "lost") or state == "starting" and t - x["at"] > VOUCH
            r["bad_since"] = None if not bad else t if r["bad_since"] is None else r["bad_since"]
            if not bad or self.still:
                continue
            if self.form == "train":
                if c["silent"] >= GONE or t - r["bad_since"] >= GONE or r["ill"] in ("black picture", "picture stands still") or state == "starting":
                    self.gone(x, shut=True)
            elif state == "lost" or c["silent"] >= GONE + 4 and state != "live":
                self.gone(x)                         # after 10 s the screen lets it go by itself; not before it, that would only be one more change
            elif c["silent"] >= VOUCH and self.screen.get("shut"):
                self.shut.append(x["feed"])          # its program is silent but the video runs on: nobody can vouch for that
                self.gone(x)
            elif c["silent"] >= VOUCH:
                others = [f for f in self.on() if f != x["feed"]]
                self.leave()
                s["hold"] = None
                if others:
                    self.refill(GAP, others)
                return
        if self.still:
            return
        for x in [x for x in s["on"] if not x["feed"]]:
            if self.form == "wall":
                s["on"].remove(x)
            elif t - s["changed"] >= APART:
                new = x.get("next")
                if new in self.good and new not in self.on():
                    if t >= x["due"]:
                        place = s["on"].index(x)
                        s["on"].remove(x)
                        self.enter(new, place)
                    continue
                x["next"], self.dirty = None, True   # the doors stay closed while the one who steps in is told
                stop, ends = s["block"]["at"], s["cues"][-1]["at"] if s["cues"] else t
                new = next(iter(self.pick(1, bool(stop) and t < stop)), None)
                due = self.told(new) + NEXT_LEAST if new else t
                if new and (ends - due > NEXT_LEAST or s["hold"]) and not self.near(due, LAST["train"], FREEZE):
                    x["next"], x["due"] = new, due
                else:
                    s["on"].remove(x)                # nobody, or not enough time: the train closes up

    def refill(self, after, feeds=()):
        """Puts a fill into the running programme, if there is still time for it."""
        s, at = self.s, self.t + after
        stop = s["block"]["at"]
        end = next((q["at"] for q in s["cues"] if q["do"] == "off"), 0)
        if end - at < 30 or self.near(at, LAST[self.form], FREEZE):
            return
        q = self.cue("fill", at, final=bool(stop) and at < stop, any=True)
        q["feeds"], q["short"] = {f: self.told(f) for f in feeds if f in self.good}, bool(feeds)
        s["cues"].insert(0, q)
        self.dirty = True

    def top_up(self):
        """Free seats although somebody is waiting: after trouble, or because a camera has just come."""
        s, after = self.s, max(NEXT, LINGER[self.form] + NEXT_LEAST + 1)
        if s["hold"] or self.still or any(q["do"] != "off" and q["at"] - self.t < after + 5 for q in s["cues"]):
            return
        if len(self.on()) < self.seats and (self.form == "train" or not s["on"]) and self.pick(1):
            self.refill(after)

    # ---- one step

    def run(self, commands):
        s, t = self.s, self.t
        if s["form"] != self.form:
            self.leave()
            self.clear()
            s["form"] = self.form
        self.look_over()
        manual = bool(self.screen.get("manual"))
        if manual != s["manual"]:
            s["manual"] = manual
            if manual:
                self.leave()
                self.clear()
            else:
                s["rest"] = t + AFTER_MANUAL
            self.dirty = True
        had = bool(s["on"])
        for q in commands:
            self.obey(q)
        self.good = [f for f in self.good if self.allowed(f)]
        if s["rest"] and t >= s["rest"]:
            s["rest"], self.dirty = None, True
        if s["hold"] and (t >= s["hold"] or not self.on()):
            s["hold"], self.dirty = None, True
        running = s["auto"] and not manual and not s["rest"]
        if running:
            self.consent()
            plan, start = self.upcoming()
            late = (self.screen.get("scene_until") or 0) + AFTER_SCENE
            if plan["kind"] == "visit" and not s["block"] and start - NEXT <= t and start < late:      # a scene that began later than planned
                mark, self.dirty = plan.get("mark", start), True
                if late <= mark + WAIT_MOST and not self.near(late, 240, 180):
                    plan["start"], plan["until"] = late, late + 10
                else:
                    s["last_start"] = mark
                plan, start = self.upcoming()
            if t >= start - NEXT:
                if plan["kind"] != "visit" or not s["block"]:
                    self.begin(plan)
                else:
                    s["last_start"] = plan.get("mark", start)
            if s["block"]:
                self.trouble()
                self.top_up()
                self.line_up()
                self.play()
        elif s["on"] or s["block"]:
            self.leave()
            self.clear()
        self.count()
        s["on"] = [x for x in s["on"] if not x["feed"] or self.allowed(x["feed"])]
        ours = s["auto"] and not manual
        return {"live": self.live() if ours else {} if had and not manual else None, "tally": self.tally(), "messages": self.messages(),
                "cameras": {f: {"board": r["board"], "trouble": r["ill"], "seconds": int(r["time"]), "midnights": r["big"]} for f, r in s["cams"].items()},
                "why": self.why(), "photo": s["photo"], "shut": self.shut, "notes": self.notes, "save": self.dirty, "state": s}

    def count(self):
        s, t, block = self.s, self.t, self.s["block"]
        for f in self.on():
            if not s["cams"][f]["ill"] and s["cams"][f].get("screen") in (None, "live"):
                s["cams"][f]["time"] += self.dt
        since = t - block["at"] if block and block["kind"] == "big" else None
        if since is None or not -30 <= since < PRINT_END:
            s["photo"] = None
            return
        if since >= 0 and not block["counted"]:
            block["counted"], self.dirty = True, True
            for f in self.on():
                s["cams"][f]["big"] += 1
        taken = s["photo"] and s["photo"]["taken"]
        if taken:                                    # hidden afterwards: off the print too
            s["photo"]["feeds"] = [f for f in s["photo"]["feeds"] if f in s["cams"] and s["cams"][f]["board"]]
            return
        ready = sorted(self.good, key=lambda f: (f not in self.on(), s["cams"][f]["prints"], s["cams"][f]["time"], f))[:PRINT_MOST]
        s["photo"] = {"stop": block["stop"], "at": block["at"] + PHOTO - s["lead"], "taken": since >= PHOTO, "feeds": ready} if len(ready) >= PRINT_LEAST else None
        if s["photo"] and since >= PHOTO:
            self.dirty = True
            for f in ready:
                s["cams"][f]["prints"] += 1

    def heard(self):
        block, on = self.s["block"], self.on()
        if not on:
            return None
        if self.form == "wall":
            return on[0]
        if block["heard"] not in on:
            block["heard"] = self.liveliest(on)
        return block["heard"]

    def live(self):
        heard = self.heard()
        if not heard:
            return {}
        entries = []
        for x in self.s["on"]:
            if x["feed"]:
                x["caption"] = self.cameras[x["feed"]]["caption"]
            entries.append({"feed": x["feed"], "caption": x["caption"]})
        main = next(x for x in self.s["on"] if x["feed"] == heard)
        out = {"feed": heard, "caption": main["caption"], "since": main["since"]}
        if self.form == "train":
            return {**out, "form": "train", "wall": entries}
        return {**out, "wall": entries} if len(entries) > 1 else out

    def tally(self):
        s, on, lined = self.s, self.on(), self.lined()
        printed = s["photo"]["feeds"] if s["photo"] and s["photo"]["taken"] and self.screen.get("print") else ()
        return {f: "off" if r["ill"] == "paused by the program" else
                "live" if f in on or f in printed or self.t - r["left"] < LINGER[self.form] else "next" if f in lined else "off" if r["ill"] else "ready"
                for f, r in s["cams"].items()}

    def messages(self):
        photo = self.s["photo"]
        out = {f: "Not on the list yet: the owner looks at your picture first" for f, r in self.s["cams"].items() if not r["board"] and not r["ill"]}
        if photo and not photo["taken"] and self.screen.get("print"):
            text = f"Group photograph about {round(PHOTO - self.s['lead'])} s after midnight, {photo['stop']}"
            out.update({f: text for f in photo["feeds"]})
        return out

    def why(self):
        """One sentence for the director's page: who is on, or why nobody is."""
        s, t, on = self.s, self.t, self.on()
        if not s["auto"]:
            return "The automatic is switched off."
        if s["manual"]:
            return f"You are showing cameras by hand. The automatic goes on {AFTER_MANUAL} s after they are off air."
        if s["rest"]:
            return f"The automatic is resting and comes back in {wait(s['rest'] - t)}. AUTO brings it back now."
        if s["hold"]:
            return f"HOLD: these stay for another {wait(s['hold'] - t)} at most."
        if on:
            return f"On screen: {', '.join(self.cameras[f]['caption'] or f for f in on)}." + (" Nothing changes until 20 s after midnight." if self.still else "")
        cams = s["cams"]
        if not cams:
            return "Nobody is on screen: no camera has a ticket yet."
        if not self.good:
            ticked = [f for f in cams if cams[f]["board"]]
            sending = sum(not r["ill"] for r in cams.values())
            if not ticked:
                return f"Nobody is on screen: {sending} cameras are sending, but none has a Board tick." if sending else "Nobody is on screen: no camera is sending."
            return "Nobody is on screen: " + ", ".join(f"{self.cameras[f]['caption'] or f} {cams[f]['ill'] or 'is just joining'}" for f in ticked) + "."
        if s["cues"] and any(q["do"] != "off" for q in s["cues"]):
            first = next(q for q in s["cues"] if q["do"] != "off")
            return f"The next cameras come on in {wait(max(0, first['at'] - t))}."
        plan, start = self.upcoming()
        return f"The night alone, on purpose. {len(self.good)} aboard, the next visit begins in {wait(max(0, start - t))}" + (f" ({plan['stop']})." if plan["stop"] else ".")
