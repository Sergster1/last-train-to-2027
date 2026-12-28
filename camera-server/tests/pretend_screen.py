"""A stand-in for the radio's screen: what the screen's window.rs does with live.json (sizes, doors, old pictures that run on, "shut"),
in seconds instead of frames and without pictures. `Screen` plays it against
the real files; as a program it does so in real time:   python pretend_screen.py RUNFOLDER CLOCK_OFFSET shut|old"""
import json
import os
import random
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import autodirector as auto                                                 # noqa: E402

LEAD = 5.7


class WallScreen:
    """What window.rs does with a list of cameras, in seconds instead of frames."""

    def __init__(self, video, rng):
        self.video, self.rng = video, rng            # video(feed): does a picture arrive at the server?
        self.want, self.goal, self.tiles, self.lost = [], [], [], []
        self.inputs, self.view, self.moving = {}, "Scenery", None      # inputs: (feed, size) -> [first picture due, last picture, good since]
        self.rest, self.off, self.steady, self.warm, self.warm_until, self.empty_until = 99.0, 0.0, 0.0, {}, 0.0, 0.0

    def ready(self, f, size, t):
        i = self.inputs.get((f, size))
        return bool(i and i[2] is not None and t - i[2] >= 0.5)

    def close(self, to, t):
        if not self.want:
            self.warm, self.warm_until = dict(auto.sizes(self.tiles)), t + 60
        self.rest, self.moving = 0.0, (t + (1.2 if to else 0.55), to)

    def step(self, want, t, dt, calm, shut=()):
        want = [f for f in want if f not in shut]    # as window.rs `bar`: its doors close, its tile keeps the place, its decoders end
        self.inputs = {k: i for k, i in self.inputs.items() if k[0] not in shut}
        self.warm, self.lost = {f: s for f, s in self.warm.items() if f not in shut}, [f for f in self.lost if f not in shut]
        self.barred = shut
        if self.moving and self.moving[1] and all(f in shut for f in self.moving[1]):
            self.moving = (self.moving[0], [])
        self.empty_until = self.empty_until if want else t + dt / 2
        self.want = want
        for (f, _), i in self.inputs.items():
            if self.video(f) and t >= i[0]:
                i[1], i[2] = t, t if i[2] is None else i[2]
            elif t - i[1] > 0.25:
                i[2] = None
        shown = auto.sizes(self.tiles)
        any_ready = lambda f: any(self.ready(g, s, t) for g, s in self.inputs if g == f)
        for f, size in shown.items():
            if f in shut:
                continue
            i = self.inputs.get((f, size))
            if (i is None or t - i[1] >= 10) and f not in self.lost and not any_ready(f):
                self.lost.append(f)
        self.lost = [f for f in self.lost if f in want]

        def alive(f):
            if f in self.lost:
                return any(i[2] is not None and t - i[2] >= 5 for (g, _), i in self.inputs.items() if g == f)
            return any_ready(f) or f in self.tiles and self.view == "Live"
        goal = [f for f in want if alive(f)][:4]
        self.steady = self.steady + dt if goal == self.goal else 0.0
        self.goal = goal
        self.lost = [f for f in self.lost if f not in goal]
        agreed = self.steady >= (0.5 if len(goal) == min(4, len(want)) else 3)
        # Which pictures are needed, and which old ones run on.
        if t > self.warm_until or want and not all(f in want for f in self.warm):
            self.warm = {}
        need = dict.fromkeys((f, s) for f, s in shown.items() if f not in shut)
        if self.moving:
            need.update(dict.fromkeys(x for x in auto.sizes(self.moving[1]).items() if x[0] not in shut))
        if len(want) == 1:
            need[want[0], "alone"] = None
        elif agreed:
            need.update(dict.fromkeys(auto.sizes(goal).items()))
        for f, size in auto.sizes(want).items():
            if f not in [n[0] for n in need]:
                need[f, size] = None
        there = {f for f, s in need if self.ready(f, s, t)}
        self.inputs = {k: i for k, i in self.inputs.items() if k in need or k[0] in goal and k[0] not in there or self.warm.get(k[0]) == k[1]}
        for k in need:
            self.inputs.setdefault(k, [t + self.rng.uniform(1.5, 5), t, None, t])
        if self.moving:
            if t >= self.moving[0]:
                self.tiles, self.moving = list(self.moving[1]), None
                self.view = "Live" if self.tiles else "Scenery"
            return
        self.rest += dt
        self.off = 0.0 if want else self.off + dt
        if not want:
            if self.tiles and self.off >= 2.5 and self.rest >= 8:
                self.close([], t)
            return
        if len(want) > 1 and not calm or goal == self.tiles or not goal or not (agreed or len(want) == 1):
            return
        if self.rest >= (10 if self.view == "Scenery" else 0 if any(f in self.lost for f in self.tiles) else 4) and all(self.ready(f, s, t) for f, s in auto.sizes(goal).items()):
            self.close(goal, t)

    def decoded(self):
        return sum(self.video(f) for f, _ in self.inputs)

    def visible(self):
        return [f for f in self.tiles if f not in self.barred] if self.view == "Live" else []

    def states(self, t):
        shown = auto.sizes(self.tiles)
        return {f: ("live" if t - self.inputs[f, shown[f]][1] < 1 else "reconnecting") if f in shown and (f, shown[f]) in self.inputs else "lost" if f in self.lost else "starting"
                for f in self.want}



class Screen:
    """Reads live.json, writes status.json every 5 s and when a door has shut. `seen`: (time, who is behind open doors, pictures decoded)."""

    def __init__(self, run, stops, video, can=("shut",), seed=1):
        self.run, self.stops, self.can, self.wall = run, stops, can, WallScreen(video, random.Random(seed))
        self.wall.barred, self.told, self.closed, self.seen, self.feeds, self.shut, self.most = (), -1e9, [], [], [], [], 0

    def step(self, now, dt):
        t = now + LEAD
        try:
            with open(os.path.join(self.run, "live.json"), encoding="utf-8") as f:
                d = json.load(f)
            self.feeds = [e["feed"] for e in d.get("wall") or [d] if e.get("feed")]
            self.shut = [f for f in d.get("shut", []) if "shut" in self.can]
        except FileNotFoundError:
            self.feeds, self.shut = [], []
        except (OSError, ValueError):                # Windows, in the moment it is replaced
            pass
        calm = not any(-13 < t - s["at"] < (20 if "shut" in self.can else 1) for s in self.stops)
        self.wall.step(self.feeds, t, dt, calm, self.shut)
        self.seen.append((now, self.wall.visible(), self.wall.decoded()))
        if now - self.told >= 5 or set(self.shut) - set(self.closed):
            self.told, self.closed = now, list(self.shut)
            states = {**self.wall.states(t), **{f: "shut" for f in self.shut}}
            path = os.path.join(self.run, "status.json")
            with open(path + ".tmp", "w") as f:
                json.dump({"window": self.wall.view, "lead": LEAD, "wall_max": 4, **({"can": list(self.can)} if self.can else {}),
                           "wall": [{"feed": f, "state": s} for f, s in states.items()]}, f)
            try:
                os.replace(path + ".tmp", path)
            except OSError:
                pass


def main():
    import cameras
    stops = cameras.load_stops(os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "stops.json"))
    s, last = Screen(sys.argv[1], stops, lambda feed: True, ("shut",) if sys.argv[3] == "shut" else ()), time.time()
    with open(os.path.join(sys.argv[1], "screen.log"), "w") as log:
        while True:
            time.sleep(0.05)
            now = time.time()
            before = s.seen[-1][1] if s.seen else None
            s.step(now + float(sys.argv[2]), now - last)
            last = now
            if s.seen[-1][1] != before:
                log.write(json.dumps([now, s.seen[-1][1]]) + "\n")
                log.flush()
            del s.seen[:-1]


if __name__ == "__main__":
    main()
