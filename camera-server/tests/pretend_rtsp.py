"""A very small RTSP server for the tests: ffmpeg makes RTP, this passes it on over TCP like MediaMTX does.
    python pretend_rtsp.py PORT FILE [WRONG]     serves FILE on every path, from now on, to any number of viewers. The clock of the sound is WRONG seconds off"""
import os
import re
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time


def main(port, file, wrong=0):
    udp, viewers, turn, clock = [], [], threading.Lock(), {}
    for i in range(4):                               # picture, its RTCP, sound, its RTCP
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4 << 20)
        s.bind(("127.0.0.1", port + 10 + i))
        udp.append(s)
    sdp = os.path.join(tempfile.mkdtemp(), "sdp")
    player = subprocess.Popen(["ffmpeg", "-nostdin", "-loglevel", "error", "-y", "-re", "-i", file, "-c", "copy", "-map", "0:v", "-f", "rtp",
                      f"rtp://127.0.0.1:{port + 10}", "-c", "copy", "-map", "0:a", "-f", "rtp", f"rtp://127.0.0.1:{port + 12}", "-sdp_file", sdp])

    def until_closed():                              # the test closes our input: everything ends, ffmpeg too
        sys.stdin.read()
        player.kill()
        os._exit(0)
    threading.Thread(target=until_closed, daemon=True).start()

    def passing(i):
        while True:
            data = udp[i].recv(65536)
            if i % 2:                                # RTCP: which moment belongs to which time stamp
                if i == 3 and data[1] == 200:
                    data = data[:8] + struct.pack(">I", struct.unpack(">I", data[8:12])[0] + wrong) + data[12:]
                clock[i] = data
            for v in list(viewers):
                try:
                    with turn:
                        v.sendall(struct.pack(">cBH", b"$", i, len(data)) + data)
                except OSError:
                    try:
                        viewers.remove(v)
                    except ValueError:               # the other thread noticed it as well
                        pass
    for i in range(4):
        threading.Thread(target=passing, args=(i,), daemon=True).start()
    while not os.path.exists(sdp) or not os.path.getsize(sdp):
        time.sleep(0.05)
    n = [0]

    def control(line):
        n[0] += 1
        return f"{line}a=control:track{n[0]}\r\n"
    with open(sdp) as f:
        text = re.sub(r"m=(\w+) \d+ [^\n]*\n(?:[bc]=[^\n]*\n)*", lambda m: control(re.sub(r" \d+ ", " 0 ", m[0], count=1)), f.read()).replace("SDP:\n", "")

    def serve(c):
        try:
            f = c.makefile("rb")
            while line := f.readline():
                if line[:1] == b"$":
                    f.read(struct.unpack(">H", (line + f.read(4))[2:4])[0])
                    continue
                head = {}
                while (h := f.readline().strip()):
                    k, _, v = h.decode().partition(":")
                    head[k.lower()] = v.strip()
                method, extra, body = line.split()[0].decode(), "", ""
                if method == "DESCRIBE":
                    body, extra = text, "Content-Type: application/sdp\r\n"
                elif method == "SETUP":
                    extra = f"Transport: {head['transport']}\r\nSession: 1\r\n"
                elif method == "OPTIONS":
                    extra = "Public: DESCRIBE, SETUP, PLAY, TEARDOWN\r\n"
                c.sendall(f"RTSP/1.0 200 OK\r\nCSeq: {head['cseq']}\r\n{extra}Content-Length: {len(body)}\r\n\r\n{body}".encode())
                if method == "PLAY":                 # from now on picture and sound go out on this line too
                    # MediaMTX tells every new viewer at once how the two clocks belong together. ffmpeg as a sender says it only every 5 s, and
                    # until then a reader takes the first packet of each for the same moment, and jumps when it learns better.
                    with turn:
                        for i, data in sorted(clock.items()):
                            c.sendall(struct.pack(">cBH", b"$", i, len(data)) + data)
                        viewers.append(c)
        except (OSError, ValueError, struct.error):
            pass
    server = socket.create_server(("127.0.0.1", port))
    print("ready", flush=True)
    while True:
        threading.Thread(target=serve, args=(server.accept()[0],), daemon=True).start()


if __name__ == "__main__":
    main(int(sys.argv[1]), sys.argv[2], int((sys.argv[3:] or [0])[0]))
