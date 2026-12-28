#!/usr/bin/env python3
"""All tests side by side, each class (of the slow ones: each test) in its own process:   python tests/run_all.py [processes at once, 12]
The slowest tests are listed at the end. `python -m unittest discover -s tests` does the same one after the other."""
import concurrent.futures
import os
import re
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
SLOW = ("LiveSource", "Installer", "RadioSwitch", "Midnight")        # real scripts and real time, or a whole night
LIMIT = 180            # seconds for one class; every single test has its own, shorter limit
ONE = """import sys, time, unittest
sys.path.insert(0, sys.argv[1])
class Result(unittest.TextTestResult):
    def startTest(self, test):
        self.since = time.time(); super().startTest(test)
    def stopTest(self, test):
        print("TIME %.1f %s" % (time.time() - self.since, test.id()), file=sys.__stdout__, flush=True); super().stopTest(test)
suite = unittest.defaultTestLoader.loadTestsFromName(sys.argv[2])
sys.exit(not unittest.TextTestRunner(resultclass=Result).run(suite).wasSuccessful())"""


def run(name):
    since = time.time()
    try:
        r = subprocess.run([sys.executable, "-B", "-c", ONE, HERE, name], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=LIMIT)
        good, out = r.returncode == 0, r.stdout
    except subprocess.TimeoutExpired as e:
        good, out = False, (e.stdout or b"") + b"\ndid not finish in time"
    return name, good, time.time() - since, out.decode("utf-8", "replace")


def main():
    since = time.time()
    sys.stdout.reconfigure(errors="replace")
    if os.name == "nt" and (os.cpu_count() or 1) >= 32:                  # the PC it is made on: the user's half of the processor stays free
        import ctypes
        k = ctypes.windll.kernel32
        k.GetCurrentProcess.restype = ctypes.c_void_p
        me = ctypes.c_void_p(k.GetCurrentProcess())
        k.SetProcessAffinityMask(me, ctypes.c_size_t(0xFFFF0000))
        k.SetPriorityClass(me, 0x4000)
    names = []
    for file in ("test_cameras", "test_auto"):
        with open(os.path.join(HERE, file + ".py"), encoding="utf-8") as f:
            text = f.read()
        for m in re.finditer(r"^class (\w+).*?(?=^class |\Z)", text, re.M | re.S):
            tests = re.findall(r"^    def (test_\w+)", m[0], re.M)
            names = [f"{file}.{m[1]}.{t}" for t in tests] + names if m[1] in SLOW else names + [f"{file}.{m[1]}"] * bool(tests)
    all_good, tests = True, []
    with concurrent.futures.ThreadPoolExecutor(int(sys.argv[1]) if len(sys.argv) > 1 else 12) as crowd:
        for job in concurrent.futures.as_completed([crowd.submit(run, n) for n in names]):
            name, good, took, out = job.result()
            all_good &= good
            mine = [(float(m[1]), m[2]) for m in re.finditer(r"^\.?TIME (\S+) (\S+)", out, re.M)]
            tests += mine
            print(f"{'ok    ' if good else 'FAILED'} {name:70} {len(mine):3} tests {took:6.1f} s", flush=True)
            if not good:
                print(re.sub(r"^\.?TIME .*\n", "", out, flags=re.M))
    print("Slowest:", ", ".join(f"{n.split('.', 1)[1]} {t:.0f} s" for t, n in sorted(tests, reverse=True)[:8]))
    print(f"{len(tests)} tests in {time.time() - since:.0f} s:", "all good" if all_good else "NOT GOOD")
    sys.exit(not all_good)


if __name__ == "__main__":
    main()
