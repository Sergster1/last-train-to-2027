"""A made-up AI app for tests: starts `PlatformCamera.exe mcp --pipe NAME` and films. python -I mcp_client.py EXE PIPE SECONDS LOG [NAME] [LONGEST_THINK]"""
import sys, json, time, base64, subprocess, threading, itertools
exe, pipe, secs, log = sys.argv[1], sys.argv[2], float(sys.argv[3]), open(sys.argv[4], "w", buffering=1)
name = sys.argv[5] if len(sys.argv) > 5 else "test-app"
think = float(sys.argv[6]) if len(sys.argv) > 6 else 2
p = subprocess.Popen([exe, "mcp", "--pipe", pipe], stdin=subprocess.PIPE, stdout=subprocess.PIPE, creationflags=0x08000000)
t0 = time.time()
def ask(i, method, params):
    p.stdin.write((json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params}) + "\n").encode()); p.stdin.flush()
    return json.loads(p.stdout.readline())
def say(*a): print(f"{time.time():.1f} {time.time() - t0:6.1f}", *a, file=log)
ask(0, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": name, "version": "1"}})
choice = {}
for i, shot in zip(itertools.count(1), itertools.cycle(["sweep", "faces", "back", "rise"])):
    if time.time() - t0 > secs: break
    a = time.time()
    r = ask(i, "tools/call", {"name": "film", "arguments": choice})["result"]
    pic = [base64.b64decode(c["data"]) for c in r["content"] if c["type"] == "image"]
    if pic: open(sys.argv[4] + ".jpg", "wb").write(pic[0])
    say(f"waited {time.time() - a:5.1f}", f"PICTURE {len(pic[0])}" if pic else "words", r["isError"], "|", r["content"][-1]["text"])
    choice = {"shot": shot, "direction": "left" if shot == "sweep" else "none"} if pic else {}
    time.sleep(think)
p.stdin.close(); say("exit", p.wait(5))
