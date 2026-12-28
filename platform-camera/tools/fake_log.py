"""An artificial VRChat log, tests only:   python -I fake_log.py FOLDER PEOPLE [INSTANCE] [KIND] [none]
   Makes a new output_log file with that many people in the instance; "none": the radio is not opened there. PlatformCamera reads it with --test-log FOLDER."""
import os, sys, time
ROOM = "wrld_11111111-2222-3333-4444-555555555555:%s~%s(usr_99999999-aaaa-bbbb-cccc-dddddddddddd)~region(us)"
class Log:
    def __init__(self, folder):
        os.makedirs(folder, exist_ok=True)
        while os.path.exists(path := os.path.join(folder, time.strftime("output_log_%Y-%m-%d_%H-%M-%S.txt"))): time.sleep(.2)
        self.f = open(path, "ab", buffering=0)
    def add(self, *lines): self.f.write("".join(time.strftime("%Y.%m.%d %H:%M:%S") + f" Debug      -  {l}\r\n\r\n" for l in lines).encode())
    def enter(self, instance, kind="hidden"): self.add("[Behaviour] Joining or Creating Room: Test Bar", "[Behaviour] Joining " + ROOM % (instance, kind), "[Behaviour] Successfully joined room")
    def person(self, n, what="Joined"): self.add(f"[Behaviour] OnPlayer{what} Tester {n} (usr_{n:08x}-0000-4000-8000-000000000000)")
    def radio(self, url="https://radio.example.org/radio/index.m3u8"): self.add(f"[Video Playback] Attempting to resolve URL '{url}'")
if __name__ == "__main__":
    log = Log(sys.argv[1]); log.enter((sys.argv[3:] or ["1"])[0], next((k for k in ("private", "friends") if k in sys.argv), "hidden"))
    for i in range(int(sys.argv[2])): log.person(i)
    if "none" not in sys.argv: log.radio()
