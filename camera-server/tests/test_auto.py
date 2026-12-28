"""The automatic director inside the camera server: approvals, HIDE, pause, restart, the page's buttons.   python tests/run_all.py
Time is a fake clock here, the screen is pretend_screen.py."""
import collections
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unittest.mock
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from test_cameras import GOOD, JPEG, KEYS, RTSP, STOPS, TOP, Case, DeskCase, Joining, Time, WebCase, cameras, said, setUpModule, tearDownModule, video_server  # noqa: E402, F401
import autodirector                                                         # noqa: E402
import pretend_screen                                                       # noqa: E402

TOKYO = next(s["at"] for s in STOPS if s["name"] == "Tokyo")
PAUSE = {"state": "idle", "fps": 0, "pause": True}
GREY = bytes(range(60, 252)) * 12                                           # 64x36 dots


class Party(DeskCase):
    """Cameras that send, the server, the screen and somebody who writes down what each guest was told."""
    CAN, LIMIT, scenes = ("shut",), 100, ()

    def screen_can(self, *can):
        self.can = self.screen.can = can
        self.screen.told = -1e9                      # it writes its status now

    def begin(self, before, n=8, approve=True, can=None, offset=0.0):
        """`before` seconds before 00:00 in Tokyo as the screen counts it."""
        self.can, self.n, self.offset = self.CAN if can is None else can, n, offset
        self.run_dir = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.run_dir, True)
        self.time = Time(TOKYO - pretend_screen.LEAD - before - offset)
        self.sends = {i: {**GOOD, "audio_db": -20 - i} for i in range(1, n + 1)}               # what each program says; without: it is closed
        self.may, self.told, self.warned, self.short = set(), collections.defaultdict(list), {}, []
        self.screen = pretend_screen.Screen(self.run_dir, STOPS, lambda feed: self.sends.get(int(feed[4:]), PAUSE)["state"] == "sending", self.can)
        self.wall = "train" not in self.can          # the stand-in knows no carriages: its count of pictures is only right for the wall
        self.five = 0.0
        self.screen.step(self.now(), 0.25)
        self.desk = self.make()
        self.was = self.feeds()
        for i in self.sends:
            self.desk.beat(i, GOOD)
            self.desk.set_camera(i, {"caption": f"Room {i}"})
            self.look(i)
            if approve:
                self.approve(i)

    def make(self, form="wall"):
        return cameras.Desk(self.run_dir, KEYS, STOPS, clock=self.time.wall, mono=self.time.mono, schedule="cam/1 Tokyo 75 6", rtsp=RTSP, offset=getattr(self, "offset", 0.0), form=form, scenes=self.scenes)

    def on_disk(self):
        with open(os.path.join(self.run_dir, "live.json"), encoding="utf-8") as f:
            return json.load(f)

    def now(self):
        return self.time.wall() + self.offset

    @property
    def at(self):                                    # screen time, midnight in Tokyo is 0
        return self.now() + pretend_screen.LEAD - TOKYO

    def look(self, n, grey=GREY):
        self.desk.seen(self.desk.cameras[n], JPEG, grey)

    def approve(self, n):
        self.desk.order({"do": "board", "on": True, "n": n, "id": self.desk.board_id(n)})
        self.may.add(n)

    def hide(self, n):
        self.may.discard(n)
        self.desk.order({"do": "hide", "n": n})

    def feeds(self):
        d = self.on_disk()
        return [int(e["feed"][4:]) for e in d.get("wall") or [d] if e.get("feed")]

    def step(self, dt=0.25):
        self.time.t += dt
        i = round(self.time.t * 4)
        for n, says in self.sends.items():
            if (i + n) % 8 == 0:                     # every 2 s, not all in the same moment
                tally = self.desk.beat(n, says)["tally"]
                if not self.told[n] or self.told[n][-1][1] != tally:
                    self.told[n].append((self.time.t, tally))
            if (i + n * 5) % 60 == 0 and says["state"] == "sending":
                self.look(n, bytes((g + i // 60 * 37) % 200 + 20 for g in GREY))
        self.desk.tick()
        self.screen.step(self.now(), dt)
        on = self.feeds()
        for n in on:                                 # the rule above all others, by a book of our own
            self.assertIn(n, self.may, f"{n} is on air at {self.at:.2f}")
            self.assertNotIn("pause", self.sends.get(n, GOOD), f"{n} is paused at {self.at:.2f}")
        for n in set(on) - set(self.was):            # as the guest heard it: "next" and for how long
            last = self.told[n][-1] if self.told[n] else (0, "")
            self.short.append(self.time.t - last[0] if last[1] == "next" else 0)
        if "shut" in self.can:
            for feed in self.screen.wall.visible():
                self.assertIn(int(feed[4:]), self.may, f"{feed} is still to be seen at {self.at:.2f}")
                self.assertNotIn("pause", self.sends.get(int(feed[4:]), GOOD), f"{feed} is paused and still to be seen at {self.at:.2f}")
        if self.wall:
            n = self.screen.wall.decoded()           # five for up to 3 s: accepted, when one of a new group is slower than the others
            self.five += dt * (n > 4)
            self.assertTrue(n <= 5 and self.five <= 3, f"{n} pictures at once at {self.at:.2f}, five for {self.five} s: {sorted(self.screen.wall.inputs)} for {on}, shut {self.screen.shut}")
        self.was = on

    def until(self, at, each=None):
        while self.at < at - 0.01:
            self.step()
            each and each()

    def restart(self, pause=3):
        for _ in range(int(pause * 4)):              # the screen goes on meanwhile
            self.time.t += 0.25
            self.screen.step(self.now(), 0.25)
        self.desk = self.make()
        for n in range(1, 13):
            self.desk.cameras[n].version = "1.0.0-beta.2"


class Approval(Party):
    def test_nothing_without_a_yes(self):
        self.begin(130, approve=False)
        self.assertEqual(self.desk.state()["auto"]["waiting"], 8)
        self.until(60, lambda: self.assertEqual((self.on_disk(), self.desk.live), ({}, None)))
        self.assertIn("Nobody is approved yet: 8 cameras are sending", self.desk.state()["auto"]["line"])
        self.assertIn("the owner looks at your picture first", self.desk.beat(3, GOOD)["message"])
        self.desk.order({"do": "auto", "on": False})
        self.assertEqual(self.desk.beat(3, GOOD)["message"], "")            # nobody is looking then

    def test_only_with_our_own_picture_and_for_the_right_person(self):
        self.begin(3000, n=3, approve=False)
        yes = lambda n, **k: self.desk.order({"do": "board", "on": True, "n": n, "id": self.desk.board_id(n), **k})
        c = self.desk.cameras[1]
        c.checked = False                            # only what the guest's program says it is
        self.desk.preview(1, JPEG)
        self.assertFalse(self.desk.state()["cameras"][0]["previewed"])
        self.assertIn("no picture of it", self.refused(409, yes, 1))
        self.look(1)
        self.time.t += 61                            # too old
        self.refused(409, yes, 1)
        self.look(1)
        self.assertIn("Somebody else", self.refused(409, yes, 1, id=self.desk.board_id(2)))
        self.assertIn("Somebody else", self.refused(409, yes, 1, id=None))
        self.assertFalse(self.desk.approved(c))
        self.assertIn("Camera 1 is approved", yes(1)[0])
        s = self.desk.state()["cameras"][0]
        self.assertEqual((s["approved"], s["id"], len(s["id"])), (True, self.desk.board_id(1), 12))
        self.assertNotIn(self.desk.keys[1][:10], json.dumps(self.desk.state()))
        for bad in ({}, {"do": "x"}, {"do": ["board"]}, {"do": "board", "n": 1}, {"do": "board", "on": 1, "n": 1}, {"do": "hide"}, {"do": "hide", "n": 13}, {"do": "hide", "n": True},
                    {"do": "hide", "n": "1"}, {"do": "hold"}, {"do": "auto", "on": None}, {"do": "hide", "n": {}}):
            self.refused(400, self.desk.order, bad)
        self.assertTrue(self.desk.approved(c))
        self.desk.set_camera(2, {"enabled": False})
        self.refused(409, yes, 2)

    def test_one_yes_for_the_whole_evening(self):
        """Off for an hour, paused, restarted: no new yes is asked for."""
        self.begin(2400, n=2)
        self.until(-2300)
        self.sends = {2: GOOD}
        self.until(-1000)
        self.sends = {1: PAUSE, 2: GOOD}
        self.until(-600)
        self.restart()
        self.sends = {1: GOOD, 2: GOOD}
        self.until(0)
        self.assertEqual(sorted(self.feeds()), [1, 2])

    def test_a_new_owner_of_a_number_starts_without(self):
        self.begin(300, n=2)
        key, code = Joining.guest(self)
        self.sends[13] = GOOD
        self.desk.beat(13, GOOD)
        self.look(13)
        self.approve(13)
        self.until(-60)
        self.assertIn(13, self.feeds())
        self.may.discard(13)
        old = self.desk.board_id(13)
        self.desk.throw_out(13)
        self.assertNotIn(13, self.feeds())
        self.assertIn("cam/13", self.on_disk()["shut"])
        self.assertEqual(len(self.feeds()), 2)       # the others stay
        Joining.guest(self, "Kim", "b")              # in the same second somebody else gets the number, and sends
        self.desk.beat(13, GOOD)
        self.look(13)
        self.assertNotEqual(self.desk.board_id(13), old)
        self.refused(409, self.desk.order, {"do": "board", "on": True, "n": 13, "id": old})
        self.until(60)
        self.assertFalse(self.desk.state()["cameras"][12]["approved"])

    def test_nobody_is_shown_after_a_damaged_file(self):
        self.begin(100)
        self.until(-50)
        self.assertEqual(len(self.feeds()), 4)
        for text in ("{", '{"auto": 7}', '{"auto": {"cams": 5}}'):
            with open(os.path.join(self.run_dir, "cameras_state.json"), "w") as f:
                f.write(text)
            self.desk = self.make()
            self.assertEqual(self.on_disk(), {}, text)
            self.assertFalse(self.desk.approved(self.desk.cameras[1]))

    def test_state_of_the_version_before(self):
        self.begin(3000, n=2, approve=False)
        self.desk.take("cam/1", "By hand")
        path = os.path.join(self.run_dir, "cameras_state.json")
        with open(path) as f:
            d = json.load(f)
        for k in ("auto", "shut", "can"):
            del d[k]
        with open(path, "w") as f:
            json.dump(d, f)
        self.desk = self.make()
        self.assertEqual((self.on_disk()["caption"], self.desk.auto["auto"]), ("By hand", True))


class Midnight(Party):
    def test_eight_cameras_through_tokyo_with_a_restart(self):
        plain = None
        for restarts in ((), (-300, -74, -20, -2, 0.5, 47, 70)):
            self.begin(700)
            seen, lines, left = [], set(), sorted(restarts)
            while self.at < 200:
                if left and self.at >= left[0]:
                    left.pop(0)
                    self.restart(2)
                self.step()
                if not seen or seen[-1][1] != self.feeds():
                    seen.append((round(self.at), self.feeds()))
                lines.add(re.sub(r"in \d+ (s|min)", "in N", self.desk.state()["auto"]["line"]))
                d = self.on_disk()
                self.assertEqual(d.get("form"), "wall" if d else None)
                if -13 <= self.at < 20:
                    self.assertEqual(len(d["wall"]), 4)
            self.assertGreaterEqual(min(self.short), 15, "a guest heard of it too late")
            groups = [f for _, f in seen if f]
            self.assertEqual(sorted(sum(groups[:2], [])), list(range(1, 9)))         # the visit before shows everybody
            self.assertEqual(sorted(sum(groups[2:4], [])), list(range(1, 9)))        # and so do the minutes around midnight
            cams = self.desk.state()["cameras"][:8]
            self.assertEqual([sorted(c["midnights"] for c in cams), {c["seconds"] > 60 for c in cams}], [[0] * 4 + [1] * 4, {True}])
            if plain:                                # the same evening, apart from the seconds the server was away
                self.assertEqual([f for _, f in seen], [f for _, f in plain])
            plain = plain or seen
        for want in ("Showing 4 of 8 cameras, next: Room", "Showing 4 of 8 cameras. Nothing changes until 20 s after midnight.", "Showing 4 of 8 cameras. The doors close in N.",
                     "Next: Room", "Only the night train, on purpose. 8 cameras ready, next in N"):
            self.assertTrue(any(want in x for x in lines), (want, lines))

    def test_hide_at_the_worst_moments(self):
        """In the file in the same moment, off the screen in the next look at it, the others stay, and it never comes back."""
        for second in (-94, -76, -72, -40, -13, -0.25, 0, 1, 19.75, 46.5, 50, 57, 60):
            self.begin(130)
            self.until(second)
            before = self.feeds()
            who = (before or [int(f[4:]) for f in self.desk.shut] or [int(f[4:]) for f in self.screen.wall.visible()] or [5])[0]
            self.hide(who)
            d = self.on_disk()
            self.assertIn(f"cam/{who}", d["shut"], second)
            self.assertEqual(self.feeds(), [n for n in before if n != who], second)
            self.until(-650 + 1000)
            self.assertIn(f"cam/{who}", self.on_disk()["shut"])
            self.assertTrue(self.desk.state()["cameras"][who - 1]["hidden"])
            self.assertLess(self.five, 3.01)
            self.assertGreaterEqual(min(self.short, default=20), 15, f"somebody else came too suddenly after HIDE at {second}")

    def test_hide_all_of_them_one_after_the_other(self):
        self.begin(130)
        self.until(-3)
        for n in self.feeds() * 2:
            self.hide(n)
        self.assertEqual(self.feeds(), [])
        self.assertEqual(len(self.on_disk()["shut"]), 4)
        self.step()
        self.assertEqual(self.screen.wall.visible(), [])
        self.until(200)

    def test_no_guest_on_a_screen_that_cannot_hide(self):
        """Not by itself, not by hand, not by schedule; and off at once when the screen is exchanged for an older one."""
        self.begin(130, can=())
        for f, a in ((self.desk.take, ("cam/1",)), (self.desk.take, ("wall",))):
            self.refused(409, f, *a)
        self.desk.set_schedule({**self.desk.schedule[0], "on": True})
        self.until(60, lambda: self.assertEqual((self.on_disk(), self.screen.wall.visible()), ({}, [])))
        self.assertIn("too old to hide a camera at once, so no camera is shown", self.desk.state()["auto"]["line"])
        self.assertEqual({c["trouble"] for c in self.desk.state()["cameras"]}, {""})
        self.assertTrue(self.desk.approved(self.desk.cameras[1]))
        self.assertEqual(self.desk.beat(1, GOOD)["tally"], "ready")
        for by_hand in (False, True):
            self.begin(700 if by_hand else 130)
            self.until(-500 if by_hand else -5)
            if by_hand:
                self.desk.take("cam/2", "", seen="+".join(f"cam/{n}" for n in self.feeds()) or None)
            self.assertTrue(self.feeds())
            self.screen_can()
            self.step()
            self.step()
            self.assertEqual(self.on_disk(), {}, by_hand)
            self.until(self.at + 30, lambda: self.assertEqual(self.on_disk(), {}))
            self.screen_can("shut")                  # and the new one again: they come back without a new yes
            self.until(0 if by_hand else 1000)
            self.assertTrue(self.feeds() or not by_hand)

    def test_before_the_screen_ever_ran(self):
        with unittest.mock.patch.object(cameras, "CAN", ()):
            self.begin(130)
            os.remove(os.path.join(self.run_dir, "status.json"))
            os.remove(os.path.join(self.run_dir, "cameras_state.json"))
            self.desk = self.make()
            self.assertIn("has not said yet", self.desk.state()["auto"]["line"])
            self.desk.beat(1, GOOD)
            self.refused(409, self.desk.take, "cam/1")

    def test_paused_and_back_without_a_new_yes(self):
        for second in (-94, -70, -13, 0, 10, 48, 60):
            self.begin(130, n=5)
            self.until(second)
            who = (self.feeds() or [3])[0]
            others = [n for n in self.feeds() if n != who]
            self.sends[who] = PAUSE
            self.desk.beat(who, PAUSE)               # at once, not at the next tick
            self.assertEqual((self.feeds(), self.on_disk()["shut"]), (others, [f"cam/{who}"]), second)
            self.assertEqual(self.desk.beat(who, PAUSE)["tally"], "off")
            self.assertEqual(self.desk.cameras[who].preview, b"")
            self.until(80)
            self.sends[who] = GOOD
            back = []
            self.until(1000, lambda: back.append(who in self.feeds()))
            self.assertTrue(any(back), second)
            self.assertNotIn(f"cam/{who}", self.on_disk().get("shut", []))
            self.assertNotIn("private", json.dumps(self.desk.state()["events"]))

    def test_ticket_off_and_on_again_between_two_ticks(self):
        self.begin(130)
        self.until(-5)
        who = self.feeds()[1]
        self.may.discard(who)
        self.desk.set_camera(who, {"enabled": False})
        self.assertNotIn(who, self.feeds())
        self.desk.set_camera(who, {"enabled": True})
        self.until(200)
        self.assertFalse(self.desk.approved(self.desk.cameras[who]))

    def test_carriages_only_when_the_screen_can(self):
        for can in (("shut",), ("shut", "train")):
            self.begin(130, can=can)
            self.desk = self.make("train")
            self.until(-5)
            d = self.on_disk()
            self.assertEqual((d["form"], len(d["wall"])), ("train", 3) if "train" in can else ("wall", 4))
            if "train" in can:
                who = self.feeds()[0]
                self.hide(who)
                self.assertIsNone(self.on_disk()["wall"][0]["feed"])         # its carriage stays, with closed doors
                self.assertEqual(self.on_disk()["shut"], [f"cam/{who}"])

    def test_rehearsal_with_a_shifted_clock(self):
        self.begin(130, offset=4 * 86400.0)
        self.until(-5)
        self.assertEqual(len(self.feeds()), 4)
        self.assertLess(abs(self.on_disk()["since"] - self.time.wall()), 90)                  # the screen's other files have the real clock


class ByHand(Party):
    def test_by_hand_goes_first_and_automatic_comes_back(self):
        self.begin(700)
        self.until(-470)
        self.wall = False                            # from a wall of four to one by hand: five pictures, as always
        on = self.feeds()
        self.assertEqual(len(on), 4)
        self.desk.take("cam/1", "Mine", seen="+".join(f"cam/{n}" for n in on))
        self.until(-300)
        self.assertEqual((self.on_disk()["caption"], "form" in self.on_disk(), self.desk.state()["auto"]["manual"]), ("Mine", False, True))
        self.assertIn("by hand", self.desk.state()["auto"]["line"])
        self.desk.off_air()
        self.until(-245, lambda: self.assertEqual(self.feeds(), []))
        self.assertIn("by themselves in", self.desk.state()["auto"]["line"])
        self.until(0)
        self.assertEqual(len(self.feeds()), 4)

    def test_taking_what_is_on_already(self):
        self.begin(130, n=1)
        self.until(-40)
        self.assertEqual((self.feeds(), self.desk.live["by"]), ([1], "auto"))
        self.desk.take("cam/1", "Mine")
        self.assertEqual((self.desk.live["by"], "raw" in self.desk.live, self.on_disk()["caption"]), (None, False, "Mine"))
        self.until(300)                              # and now it stays until somebody ends it
        self.assertEqual(self.feeds(), [1])
        self.begin(130, n=2)
        self.until(-40)
        for n in self.feeds():
            self.desk.set_wall({"add": f"cam/{n}"})
        self.desk.take("wall")
        self.assertEqual((self.desk.live["by"], self.desk.live["until"]), (None, None))

    def test_hide_beats_the_hand_and_the_schedule(self):
        self.begin(130, n=3)
        self.desk.order({"do": "auto", "on": False})
        self.desk.set_schedule({**self.desk.schedule[0], "more": ["cam/2"], "on": True})
        self.until(-60)
        self.assertEqual(self.feeds(), [1, 2])
        self.hide(1)
        self.assertEqual((self.feeds(), self.on_disk()["shut"]), ([2], ["cam/1"]))
        self.until(60)
        self.assertEqual(self.feeds(), [2])
        self.begin(130, n=1)
        self.desk.order({"do": "auto", "on": False})
        self.desk.set_schedule({**self.desk.schedule[0], "on": True})
        self.hide(1)
        self.restart()                               # also after a restart
        self.until(60, lambda: self.assertEqual(self.feeds(), []))
        self.may.add(1)
        self.desk.take("cam/1", "")                  # by hand it can be shown, approved it is not
        self.assertFalse(self.desk.approved(self.desk.cameras[1]))
        self.hide(1)
        self.assertEqual(self.on_disk(), {"shut": ["cam/1"]})

    def test_off_the_wall_by_hand(self):
        self.begin(3000, n=3)
        for n in (1, 2, 3):
            self.desk.set_wall({"add": f"cam/{n}"})
        self.desk.take("wall")
        self.desk.take_out("cam/2")
        self.assertEqual((self.feeds(), self.on_disk()["shut"], self.desk.approved(self.desk.cameras[2])), ([1, 3], ["cam/2"], True))
        self.desk.set_wall({"add": "cam/2"})
        self.desk.take("wall")
        self.assertEqual((sorted(self.feeds()), "shut" in self.on_disk()), ([1, 2, 3], False))

    def test_the_big_buttons(self):
        self.begin(500)
        self.until(-484)
        self.desk.order({"do": "next"})
        self.until(-460)
        on = self.feeds()
        self.desk.order({"do": "hold", "on": True})
        self.assertGreater(self.desk.state()["auto"]["hold"], 290)
        self.until(-360)
        self.assertEqual(self.feeds(), on)
        self.assertIn("HOLD: they stay for another", self.desk.state()["auto"]["line"])
        self.desk.order({"do": "hold", "on": False})
        self.desk.order({"do": "next"})
        self.until(-330)
        self.assertEqual(sorted(on + self.feeds()), list(range(1, 9)))
        self.desk.off_air()                          # OFF AIR while the automatic is on: the train goes away
        self.assertEqual((self.on_disk().get("feed"), self.desk.state()["auto"]["rest"] > 590), (None, True))
        self.until(-200, lambda: self.assertEqual(self.feeds(), []))
        self.assertIn("The train is away. It comes back by itself in", self.desk.state()["auto"]["line"])
        self.desk.order({"do": "auto", "on": True})
        self.until(-1)
        self.assertEqual(len(self.feeds()), 4)
        self.assertIn("nothing changes around a midnight", self.desk.order({"do": "next"})[0])
        self.desk.order({"do": "auto", "on": False})
        self.assertEqual((self.feeds(), self.desk.state()["auto"]["line"]), ([], "AUTO is off. Cameras come on by hand only."))
        self.restart()
        self.until(100, lambda: self.assertEqual(self.feeds(), []))
        self.desk.take("cam/2", "")
        self.desk.order({"do": "away"})              # also what is on by hand
        self.assertEqual(self.feeds(), [])

    def test_captions_and_highlight_on_an_automatic_wall(self):
        self.begin(130)
        self.until(-40)
        who = self.feeds()[1]
        self.desk.set_camera(who, {"caption": "New name"})
        self.assertEqual(self.on_disk()["wall"][1]["caption"], "New name")
        self.desk.set_focus(f"cam/{who}")
        self.assertEqual(self.on_disk()["focus"]["feed"], f"cam/{who}")
        self.desk.recaption(f"cam/{who}", "Not this way")
        self.assertEqual(self.on_disk()["wall"][1]["caption"], "New name")
        self.desk.keep_open()
        self.until(0)
        self.assertEqual((self.desk.live["by"], len(self.feeds())), ("auto", 4))


class Trouble(Party):
    def test_a_fault_in_the_automatic(self):
        self.begin(500)
        self.until(-440)
        hidden, real, calls = self.feeds()[0], autodirector.step, []

        def broken(*a):
            calls.append(1)
            raise KeyError("Room 1 is secret")
        with unittest.mock.patch.object(autodirector, "step", broken):
            self.hide(hidden)                        # just then
            self.assertEqual((self.on_disk().get("feed"), self.desk.live), (None, None))
            self.until(-430)
            self.assertLess(len(calls), 5)
        self.assertIn("had a fault (KeyError", self.desk.state()["events"][0]["text"])
        self.assertNotIn("Room 1 is secret", said.getvalue())
        self.assertIs(autodirector.step, real)
        self.until(0)
        self.assertEqual([self.desk.approved(self.desk.cameras[n]) for n in range(1, 9)], [n != hidden for n in range(1, 9)])
        self.assertEqual(len(self.feeds()), 4)       # and it goes on

    def test_full_disk(self):
        self.begin(130)
        self.until(-40)
        real, path = self.desk.put, os.path.join(self.run_dir, "live.json")

        def full(name, *a):
            raise OSError(28, "No space left on device")
        self.desk.put = full
        self.hide(self.feeds()[0])
        self.assertFalse(os.path.exists(path))       # that also means: nobody
        for _ in range(8):
            self.desk.tick()
        self.assertFalse(os.path.exists(path))
        self.desk.put = real
        self.desk.tick()
        self.assertEqual(len(self.feeds()), 3)

    def test_the_program_dies_and_the_video_runs_on(self):
        self.begin(500, n=4)
        self.until(-460)
        who = self.feeds()[0]
        self.assertEqual(len(self.feeds()), 4)
        real = self.sends.pop(who)                   # its video still arrives, but nobody says whether it may be shown
        self.screen.wall.video = lambda feed: True
        self.until(-436)
        self.assertEqual((len(self.feeds()), who in self.feeds(), self.on_disk()["shut"]), (3, False, [f"cam/{who}"]))
        self.assertEqual(self.desk.state()["cameras"][who - 1]["trouble"], "no picture")
        self.sends[who] = real

    def test_black_and_frozen(self):
        self.begin(3000, n=1)
        c = self.desk.cameras[1]
        trouble = lambda: (self.time.__dict__.update(t=self.time.t + 2), self.desk.beat(1, GOOD), self.desk.tick(), self.desk.state()["cameras"][0]["trouble"])[-1]
        self.assertEqual(trouble(), "")
        night = bytes([5]) * (video_server.GREY - 40) + bytes([210]) * 40    # a dark club with a lit stage is not black
        for grey, want in ((bytes(2304), "black picture"), (night, ""), (b"", ""), (b"junk", "")):
            for i in range(3):
                self.time.t += 10
                self.look(1, grey)
                got = trouble()
            self.assertEqual(got, want)
        after = 0
        while not trouble() and after < 200:         # the same picture, never quite the same as an encoder makes it
            self.time.t += 8
            after += 10
            self.look(1, bytes(g + (i + after) % 4 for i, g in enumerate(GREY)))
        self.assertIn(after, range(45, 75))
        self.assertEqual(self.desk.state()["cameras"][0]["trouble"], "picture stands still")
        self.look(1, bytes([GREY[0] + 60]) + GREY[1:])
        self.assertEqual(trouble(), "")
        self.assertEqual(c.look["no"], c.preview_no)

    def test_looks_without_the_page_and_what_they_may_cost(self):
        self.begin(3000, n=4)
        self.hide(4)
        looks = collections.Counter()

        def go(seconds):
            looks.clear()
            for _ in range(seconds):
                self.pass_time(1, 1, 2, 3, 4)
                while c := self.desk.look_at():
                    looks[c.n] += 1
                    self.desk.seen(c, JPEG, GREY)
        go(300)                                      # nobody at the page: only the approved ones, every 30 s
        self.assertEqual((set(looks), {n in range(9, 13) for n in looks.values()}), ({1, 2, 3}, {True}))
        self.desk.look_cost = 1.5                    # a very slow server: 60 s apart, so that it stays under 3 % of a core
        go(300)
        self.assertTrue(all(n * 1.5 / 300 < 0.03 for n in looks.values()) and len(looks) == 3, looks)


class Buttons(WebCase):
    """A security look at the new buttons."""

    def order(self, d, who=None, **k):
        return self.ask("POST", "/cam/api/auto", d, self.director if who is None else who, **k)

    def ready(self, n):
        self.desk.set_camera(n, {"caption": f"Secretroom{n}"})
        self.desk.hello(n, {"instance": f"Secretplace{n}", "operator": f"Secretname{n}", "version": "1.0.0-beta.2"})
        self.assertEqual(self.ask("POST", "/cam/api/beat", GOOD, self.ticket(n), ip=f"192.0.2.{n}")[0], 200)
        self.desk.seen(self.desk.cameras[n], JPEG, GREY)
        return {"do": "board", "on": True, "n": n, "id": self.desk.board_id(n)}

    def test_only_the_director(self):
        yes = self.ready(1)
        for i, who in enumerate(("", self.ticket(1), "Director", "Director x", f"Ticket {KEYS['director']}")):
            for d in (yes, {"do": "hide", "n": 1}, {"do": "auto", "on": False}, {"do": "away"}, {"do": "next"}, {"do": "hold", "on": True}):
                self.assertEqual(self.order(d, who, ip=f"198.51.100.{i}")[0], 401)
        self.assertEqual((self.desk.auto["auto"], self.desk.approved(self.desk.cameras[1])), (True, False))
        code, s = self.order(yes)
        self.assertEqual((code, s["cameras"][0]["approved"], len(s["said"])), (200, True, 1))
        self.assertEqual(self.ask("GET", "/cam/api/auto", auth=self.director)[0], 404)

    def test_another_page_cannot_press_them(self):
        """The key goes in a header that only our own page knows; there is no cookie, and nobody else gets permission to send it."""
        yes = self.ready(1)
        for method, headers in (("OPTIONS", [("Access-Control-Request-Method", "POST"), ("Access-Control-Request-Headers", "authorization")]), ("POST", [("Cookie", "key=" + KEYS["director"])])):
            code, _ = self.ask(method, "/cam/api/auto?key=" + KEYS["director"], json.dumps(yes), headers=[("Origin", "https://evil.example"), *headers])
            self.assertEqual(code, 401)
            self.assertFalse([h for h in self.headers if h.lower().startswith("access-control") or h.lower() == "set-cookie"])
        self.assertFalse(self.desk.approved(self.desk.cameras[1]))

    def test_sizes_junk_and_how_often(self):
        self.ready(1)
        self.assertEqual(self.order({"do": "hide", "n": 1, "x": "y" * 5000})[0], 413)
        for bad in ("", "[]", "7", "{", '{"do":' + "[" * 900, {"do": "hide", "n": 1e99}, {"do": "board", "on": True, "n": 1, "id": {"a": 1}}, {"do": "board", "on": True, "n": 1, "id": "x" * 3000}, {"do": None}):
            self.assertIn(self.order(bad)[0], (400, 409, 411), bad)
        codes = [self.order({"do": "next"}, ip="203.0.113.77")[0] for _ in range(180)]
        self.assertEqual((codes[0], set(codes)), (200, {200, 429}))          # not the last one: on a busy computer the allowance refills in between
        self.assertEqual(self.order({"do": "hide", "n": 1})[0], 200)         # from elsewhere it still works
        self.assertLessEqual(len(self.desk.orders), 1)

    def test_no_name_and_no_key_in_logs_or_new_files(self):
        with open(os.path.join(self.run_dir, "status.json"), "w") as f:
            json.dump({"can": ["shut"], "lead": 5.7, "wall_max": 4}, f)
        before = len(said.getvalue())
        for n in (1, 2, 3):
            self.assertEqual(self.order(self.ready(n))[0], 200)
        for d in ({"do": "hold", "on": True}, {"do": "next"}, {"do": "away"}, {"do": "auto", "on": False}, {"do": "auto", "on": True}, {"do": "hide", "n": 2}):
            self.assertEqual(self.order(d)[0], 200)
        log = said.getvalue()[before:]
        self.assertIn("Camera 2 is hidden", log)
        self.assertNotIn("Secretroom", log)
        self.assertNotIn("Secretname", log)
        with open(os.path.join(self.run_dir, "cameras_state.json"), encoding="utf-8") as f:
            state = json.load(f)
        self.assertEqual((state["shut"], len(state["auto"]["cams"])), (["cam/2"], 12))
        everything = json.dumps([state["auto"], state["shut"], state["can"]]) + log + json.dumps(self.ask("GET", "/cam/api/state", auth=self.director)[1])
        for c in KEYS["cameras"]:
            self.assertNotIn(c["key"], everything)
            self.assertNotIn(self.desk.keys[c["n"]][:16], everything)
        self.assertNotIn(KEYS["director"], everything)
        self.assertNotIn("Secret", json.dumps(state["auto"]))                # nobody is on screen: no caption either

    def test_hide_is_quick_while_everybody_talks(self):
        import threading
        yes = [self.ready(n) for n in range(1, 9)]
        for d in yes:
            self.order(d)
        stop = threading.Event()

        def camera(n):
            while not stop.is_set():
                self.ask("POST", "/cam/api/beat", GOOD, self.ticket(n), ip=f"192.0.2.{n}")
                time.sleep(0.7)
        crowd = [threading.Thread(target=camera, args=(n,), daemon=True) for n in range(1, 13)]
        [t.start() for t in crowd]
        with open(os.path.join(self.run_dir, "status.json"), "w") as f:
            json.dump({"can": ["shut"], "lead": 5.7, "wall_max": 4}, f)
        took = []
        for n in range(1, 9):
            began = time.perf_counter()
            self.assertEqual(self.order({"do": "hide", "n": n})[0], 200)
            took.append(time.perf_counter() - began)
            with open(os.path.join(self.run_dir, "live.json")) as f:
                self.assertIn(f"cam/{n}", json.load(f)["shut"])
        stop.set()
        [t.join() for t in crowd]
        self.assertLess(max(took), 0.25, took)

    def test_page(self):
        page = self.ask("GET", "/cam/")[1].decode()
        for word in ("Show this camera tonight", "HIDE NOW", "HOLD", "NEXT", "TRAIN AWAY", "AUTO"):
            self.assertIn(word, page)


class Scenes(Party):
    """Tokyo's extra visit is planned for eight minutes before midnight."""

    def first_on(self, until=-90):
        while self.at < until and not self.feeds():
            self.step()
        return self.at if self.feeds() else None

    def test_a_visit_waits_for_the_scene_of_the_plan(self):
        for scenes, want in (((), -480), (((TOKYO - 470, TOKYO - 410),), -395), (((TOKYO - 330, TOKYO - 300),), -285), (((TOKYO - 470, TOKYO - 230),), None)):
            self.scenes = scenes
            self.begin(505)
            at = self.first_on()
            self.assertTrue(at is None if want is None else at is not None and want <= at < want + 1, (scenes, at))

    def test_a_visit_waits_for_a_scene_that_came_late(self):
        self.begin(505)
        read = self.desk.read_screen
        with unittest.mock.patch.object(self.desk, "read_screen", lambda path: {**read(path), "scene_until": TOKYO - 420}):
            at = self.first_on()
        self.assertTrue(at is not None and -405 <= at < -404, at)

    def test_what_the_screen_may_say(self):
        self.begin(505)
        path = os.path.join(self.run_dir, "status.json")
        for says, want in ((TOKYO + 0.5, TOKYO + 0.5), (None, 0), ("soon", 0), (True, 0), (-5, 0)):
            with open(path, "w", encoding="utf-8") as f:
                json.dump({"wall": [], "can": ["shut"], "scene_until": says}, f)
            self.assertEqual(self.desk.read_screen(path)["scene_until"], want, says)

    def test_the_file(self):
        self.assertEqual(cameras.load_scenes(os.path.join(TOP, "scenes.json.example")), [])
        self.begin(505)
        for junk in ("", "{}", "[[1]]", '[["2026", 5]]', "[3]", '[["2026-12-31T10:00:00Z", "x"]]'):
            path = os.path.join(self.run_dir, "scenes.json")
            Path(path).write_text(junk)
            self.assertEqual(cameras.load_scenes(path), [], junk)
        self.assertEqual(cameras.load_scenes(os.path.join(self.run_dir, "nothing")), [])


