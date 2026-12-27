#!/usr/bin/env python3
"""Controls OBS on this PC through its own WebSocket server (Tools > WebSocket Server Settings).

    python obs.py status        what OBS is doing
    python obs.py setup         make the "Radio" profile: 1080p30, light enough for the radio server
    python obs.py start|stop    stream with the Radio profile / stop and go back to the profile used before

The password and the stream key are read locally and never printed.
"""
import base64
import hashlib
import json
import os
import socket
import struct
import sys
import time

OBS = os.path.join(os.environ["APPDATA"], "obs-studio")
NOTE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "previous_profile.txt")
NAME = "Radio"


class Obs:
    def __init__(self):
        with open(os.path.join(OBS, "plugin_config", "obs-websocket", "config.json"), encoding="utf-8") as f:
            conf = json.load(f)
        self.s = socket.create_connection(("127.0.0.1", conf.get("server_port", 4455)), 5)
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall((f"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                        f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
                        f"Sec-WebSocket-Protocol: obswebsocket.json\r\n\r\n").encode())
        self.buf = b""
        while b"\r\n\r\n" not in self.buf:
            self.buf += self._recv()
        head, self.buf = self.buf.split(b"\r\n\r\n", 1)
        if b" 101 " not in head.split(b"\r\n")[0]:
            sys.exit("OBS refused the connection")
        hello = self._read()["d"]
        ident = {"rpcVersion": 1, "eventSubscriptions": 0}
        if "authentication" in hello:
            a = hello["authentication"]
            secret = base64.b64encode(hashlib.sha256((conf["server_password"] + a["salt"]).encode()).digest())
            ident["authentication"] = base64.b64encode(
                hashlib.sha256(secret + a["challenge"].encode()).digest()).decode()
        self._send({"op": 1, "d": ident})
        if self._read()["op"] != 2:
            sys.exit("OBS did not accept the password")
        self.n = 0

    def _recv(self):
        data = self.s.recv(65536)
        if not data:
            sys.exit("OBS closed the connection")
        return data

    def _take(self, n):
        while len(self.buf) < n:
            self.buf += self._recv()
        out, self.buf = self.buf[:n], self.buf[n:]
        return out

    def _read(self):
        whole = b""
        while True:
            b0, b1 = self._take(2)
            size = b1 & 127
            if size == 126:
                size = struct.unpack(">H", self._take(2))[0]
            elif size == 127:
                size = struct.unpack(">Q", self._take(8))[0]
            data, op = self._take(size), b0 & 15
            if op == 9:
                self._frame(10, data)
            elif op == 8:
                sys.exit("OBS closed the connection: " + data[2:].decode("utf-8", "replace"))
            elif op in (0, 1):
                whole += data
                if b0 & 128:
                    return json.loads(whole)

    def _frame(self, op, data):
        size = len(data)
        head = bytes([128 | op]) + (bytes([128 | size]) if size < 126 else
                                    b"\xfe" + struct.pack(">H", size) if size < 65536 else
                                    b"\xff" + struct.pack(">Q", size))
        mask = os.urandom(4)
        self.s.sendall(head + mask + bytes(c ^ mask[i & 3] for i, c in enumerate(data)))

    def _send(self, msg):
        self._frame(1, json.dumps(msg).encode())

    def ask(self, kind, **data):
        self.n += 1
        self._send({"op": 6, "d": {"requestType": kind, "requestId": str(self.n), "requestData": data}})
        while True:
            m = self._read()
            if m["op"] == 7 and m["d"]["requestId"] == str(self.n):
                st = m["d"]["requestStatus"]
                if not st["result"]:
                    sys.exit(f"OBS could not do {kind}: {st.get('comment', st['code'])}")
                return m["d"].get("responseData") or {}

    def profile(self, name):
        if self.ask("GetProfileList")["currentProfileName"] != name:
            self.ask("SetCurrentProfile", profileName=name)
            time.sleep(1.5)


def busy(o):
    return [n for n, k in (("streaming", "GetStreamStatus"), ("recording", "GetRecordStatus"))
            if o.ask(k)["outputActive"]]


def status(o):
    v, st = o.ask("GetVideoSettings"), o.ask("GetStreamStatus")
    print("OBS", o.ask("GetVersion")["obsVersion"], "| profile:", o.ask("GetProfileList")["currentProfileName"],
          "| scene:", o.ask("GetCurrentProgramScene").get("currentProgramSceneName"))
    print(f"picture: {v['outputWidth']}x{v['outputHeight']} at {v['fpsNumerator'] / v['fpsDenominator']:g} fps")
    print("streaming" if st["outputActive"] else "not streaming",
          f"| dropped {st['outputSkippedFrames']} of {st['outputTotalFrames']} frames" if st["outputActive"] else "")
    service = o.ask("GetStreamServiceSettings")
    print("goes to our server:", "ingest.example.org" in str(service["streamServiceSettings"].get("server")),
          "| stream key is 'test':", service["streamServiceSettings"].get("key") == "test")
    for i in o.ask("GetInputList")["inputs"]:
        if "wasapi" in i["inputKind"]:
            print(f"  sound: {i['inputName']}: {'muted' if o.ask('GetInputMute', inputName=i['inputName'])['inputMuted'] else 'ON'}")


def setup(o):
    if busy(o):
        sys.exit("OBS is " + " and ".join(busy(o)) + ", not changing profiles now")
    before = o.ask("GetProfileList")
    if NAME in before["profiles"]:
        sys.exit("The Radio profile already exists")
    old = before["currentProfileName"]
    service = o.ask("GetStreamServiceSettings")
    video = o.ask("GetVideoSettings")
    o.ask("CreateProfile", profileName=NAME)          # OBS switches to it
    time.sleep(1.5)
    o.ask("SetStreamServiceSettings", streamServiceType=service["streamServiceType"],
          streamServiceSettings=service["streamServiceSettings"])
    o.ask("SetVideoSettings", baseWidth=video["baseWidth"], baseHeight=video["baseHeight"],   # scenes keep their place
          outputWidth=1920, outputHeight=1080, fpsNumerator=30, fpsDenominator=1)
    for cat, key, val in (("Output", "Mode", "Advanced"), ("AdvOut", "Encoder", "obs_nvenc_h264_tex"),
                          ("AdvOut", "AudioEncoder", "ffmpeg_aac"), ("AdvOut", "TrackIndex", "1"),
                          ("AdvOut", "Track1Bitrate", "160"), ("AdvOut", "ApplyServiceSettings", "false"),
                          ("Audio", "SampleRate", "48000")):
        o.ask("SetProfileParameter", parameterCategory=cat, parameterName=key, parameterValue=val)
    o.profile(old)
    folder = os.path.join(OBS, "basic", "profiles", NAME)
    with open(os.path.join(folder, "streamEncoder.json"), "w", encoding="utf-8") as f:
        json.dump({"rate_control": "CBR", "bitrate": 4500, "keyint_sec": 1, "bf": 0, "profile": "high",
                   "preset": "p5", "tune": "ll", "multipass": "disabled"}, f)
    print("Radio profile made. Your profile is still", old)


def start(o):
    if busy(o):
        sys.exit("OBS is already " + " and ".join(busy(o)))
    now = o.ask("GetProfileList")
    if NAME not in now["profiles"]:
        sys.exit("run setup first")
    if now["currentProfileName"] != NAME:
        with open(NOTE, "w", encoding="utf-8") as f:
            f.write(now["currentProfileName"])
    o.profile(NAME)
    v = o.ask("GetVideoSettings")
    if v["outputWidth"] > 1920 or v["fpsNumerator"] / v["fpsDenominator"] > 60:
        sys.exit("The Radio profile is not at 1080p, not starting")
    o.ask("StartStream")
    for _ in range(20):
        time.sleep(0.5)
        if o.ask("GetStreamStatus")["outputActive"]:
            break
    status(o)


def stop(o):
    if o.ask("GetProfileList")["currentProfileName"] != NAME:
        sys.exit("OBS is not on the Radio profile, leaving it alone")
    if o.ask("GetStreamStatus")["outputActive"]:
        o.ask("StopStream")
        while o.ask("GetStreamStatus")["outputActive"]:
            time.sleep(0.5)
    if os.path.exists(NOTE):
        o.profile(open(NOTE, encoding="utf-8").read())
    status(o)


if __name__ == "__main__":
    what = {"status": status, "setup": setup, "start": start, "stop": stop}.get(sys.argv[1] if sys.argv[1:] else "")
    if not what:
        sys.exit(__doc__)
    what(Obs())
