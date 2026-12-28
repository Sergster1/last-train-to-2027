#!/usr/bin/env python3
"""Tries the camera parts with the real MediaMTX and ffmpeg of the server, off air: as the normal user, on spare ports
18554 and 18997 (closed in the firewall), with throwaway keys. Touches neither the running MediaMTX nor nginx, OBS or
the radio. Takes about two minutes.      python3 test_on_server.py [path of mediamtx]
"""
import json
import os
import secrets
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cameras                                                              # noqa: E402
import guests                                                               # noqa: E402
import make_keys                                                            # noqa: E402
import video_server                                                         # noqa: E402

PORT, API, bad = 18554, 18997, []


def check(what, right):
    print("ok   " if right else "WRONG", what, flush=True)
    if not right:
        bad.append(what)


def send(address, login, path, seconds, wait=True, kbps=3000):
    p = subprocess.Popen(["nice", "-n", "15", "timeout", str(seconds + 8), "ffmpeg", "-nostdin", "-loglevel", "quiet", "-re", "-f", "lavfi", "-i",
                          "testsrc2=s=1280x720:r=30", "-re", "-f", "lavfi", "-i", "sine", "-t", str(seconds), "-c:v", "libx264", "-preset",
                          "ultrafast", "-tune", "zerolatency", "-b:v", f"{kbps}k", "-g", "30", "-pix_fmt", "yuv420p", "-c:a", "aac", "-ac", "2",
                          "-f", "rtsp", "-rtsp_transport", "tcp", f"rtsp://{login}{address}:{PORT}/{path}"], stdin=subprocess.DEVNULL)
    return p.wait() == 0 if wait else p


def watch(address, login, path):
    return subprocess.run(["timeout", "8", "ffprobe", "-v", "quiet", "-rtsp_transport", "tcp", f"rtsp://{login}{address}:{PORT}/{path}"],
                          stdin=subprocess.DEVNULL).returncode == 0


def main(folder, mediamtx):
    # reached by its outside address this server looks like a visitor to MediaMTX, not like 127.0.0.1
    out = next(a for a in subprocess.run(["hostname", "-I"], capture_output=True, text=True).stdout.split() if ":" not in a)
    here = "127.0.0.1"
    with open(f"{folder}/site.conf", "w") as f:
        f.write(f"host = test.example.org\nrtsp_port = {PORT}\napi_port = {API}\n")
    with open(f"{folder}/publish_key", "w") as f:
        f.write("notthere")
    make_keys.main(["--tickets", "2"], f"{folder}/cameras.json")
    keys = cameras.load_keys(f"{folder}/cameras.json")
    key = {c["n"]: c["key"] for c in keys["cameras"]}
    with open(f"{folder}/yml", "wb") as f:
        f.write(subprocess.run([sys.executable, f"{HERE}/mediamtx_config.py", "--config", f"{folder}/site.conf"], stdout=subprocess.PIPE, check=True).stdout)
    log = open(f"{folder}/log", "w+")
    server = subprocess.Popen([mediamtx, f"{folder}/yml"], stdout=log, stderr=log)
    try:
        time.sleep(2)
        if server.poll() is not None:
            print(open(f"{folder}/log").read())
            return check("MediaMTX starts with this config", False)
        desk = cameras.Desk(f"{folder}/run", keys, [], data=folder)
        door, eyes = video_server.Door(desk, API, keys["api"], print), video_server.Eyes(desk, PORT, print)
        check("nobody may send before cameras.py says so", not send(out, f"cam1:{key[1]}@", "cam/1", 2))
        door.sync()
        check("a ticket may send", send(out, f"cam1:{key[1]}@", "cam/1", 2))
        check("a wrong key may not", not send(out, f"cam1:{key[2]}@", "cam/1", 2))
        check("nobody may without a key", not send(out, "", "cam/1", 2))
        check("a ticket may not send as another camera", not send(out, f"cam1:{key[1]}@", "cam/2", 2))
        check("a ticket may not send to the public links", not send(out, f"cam1:{key[1]}@", "live", 2))
        check("a visitor may not send to the public links", not send(out, "", "radio", 2))
        check("this server may", send(here, "", "radio", 2))
        for path, login in (("v3/config/global/get", None), ("v3/config/global/get", "desk:WRONG")):
            code = subprocess.run(["curl", "-s", "-o", "/dev/null", "-w", "%{http_code}", *(["-u", login] if login else []), f"http://{here}:{API}/{path}"],
                                  capture_output=True, text=True).stdout
            check("the control door is closed without its key", code == "401")

        guest = secrets.token_hex(32)
        code = desk.join({"key_sha256": guests.hashed(guest), "name": "Test"}, "x")["code"]
        door.sync()
        check("a guest may not send while waiting", not send(out, f"cam3:{guest}@", "cam/3", 2))
        desk.answer_request(code, True)
        n = desk.ask_request(code, guest)["n"]
        door.sync()
        running = send(out, f"cam{n}:{guest}@", f"cam/{n}", 60, wait=False)
        time.sleep(5)
        check("an accepted guest may send", running.poll() is None and watch(here, "", f"cam/{n}"))
        door.sync()
        time.sleep(2)
        check("and is left alone when nothing changed", running.poll() is None and watch(here, "", f"cam/{n}"))
        check("a visitor may not watch a camera", not watch(out, "", f"cam/{n}"))
        check("not even with its key", not watch(out, f"cam{n}:{guest}@", f"cam/{n}"))

        desk.state()
        desk.beat(n, {"state": "sending", "fps": 30, "kbps": 3000, "audio_db": -20})
        before, start = eyes.spent(), time.monotonic()
        pictures = [eyes.look(n) for _ in range(5)]
        took, cpu = (time.monotonic() - start) / 5, (eyes.spent() - before) / 5
        check("this server makes its own previews", all(cameras.image_size(p) == ("jpeg", 320, 180) and len(grey) == video_server.GREY for p, grey in pictures))
        print(f"      one preview: {cpu:.2f} s of one core, {took:.1f} s of waiting, {len(pictures[0][0])} bytes. "
              f"Each of 20 cameras gets one every {max(20, 20 * cpu / video_server.EYES_CPU, 20 * took / video_server.EYES):.0f} s, "
              f"for at most {video_server.EYES_CPU} cores")

        shown = subprocess.run(["timeout", "-s", "TERM", "14", "bash", "-c", 'exec bash "$0" "$1" 1280 460 3> "$2/v" > "$2/a"', f"{HERE}/live_source.sh", f"cam/{n}", folder],
                               env={**os.environ, "RADIO_RUN": f"{folder}/run", "PLATFORM_CAMERA_CONF": f"{folder}/site.conf"})
        frames, sound = os.path.getsize(f"{folder}/v") // 883200, os.path.getsize(f"{folder}/a") // 5880
        print(f"      live_source.sh in 14 s: {frames} frames, sound for {sound} frames, code {shown.returncode}")
        check("live_source.sh gives picture and sound", frames > 200 and abs(frames - sound) < 30)

        start = time.monotonic()
        desk.throw_out(n)
        door.sync()
        while running.poll() is None and time.monotonic() - start < 20:
            time.sleep(0.1)
        check(f"throwing somebody out cuts the stream ({time.monotonic() - start:.1f} s)", running.poll() is not None)
        check("and the key does not work any more", not send(out, f"cam{n}:{guest}@", f"cam/{n}", 2))

        loud = send(out, f"cam1:{key[1]}@", "cam/1", 60, wait=False, kbps=40000)
        for _ in range(8):
            time.sleep(3)
            door.sync()
        check("somebody who sends far too much is switched off", not desk.cameras[1].enabled and loud.poll() is not None)

        big = subprocess.run("ffmpeg -loglevel error -f lavfi -i testsrc=s=3840x2160 -frames:v 1 -c:v png -f image2pipe pipe:1".split(), capture_output=True).stdout
        check("a 4K photo becomes a 1280x720 PNG", cameras.image_size(cameras.to_png(big)) == ("png", 1280, 720))
        log.flush()
        said = open(f"{folder}/log").read()
        check("no key and no address in the MediaMTX log", not any(k in said for k in (*key.values(), guest, keys["api"], out)))
    finally:
        server.kill()


if __name__ == "__main__":
    temp = tempfile.mkdtemp()
    os.environ["PLATFORM_CAMERA_CONF"] = f"{temp}/site.conf"
    try:
        main(temp, sys.argv[1] if len(sys.argv) > 1 else "/usr/local/bin/mediamtx")
    finally:
        shutil.rmtree(temp, ignore_errors=True)
    print("ALL GOOD" if not bad else "Something is wrong, see above. Do not install yet.")
    sys.exit(bool(bad))
