"""Minimal OSC for VRChat: send to 9000, listen on 9001. Used for trying out the camera controls."""
import socket, struct, sys, time
def pad(b): return b + b"\0" * (4 - len(b) % 4)
def pack(addr, *args):
    tags, data = ",", b""
    for a in args:
        if a is True or a is False: tags += "T" if a else "F"
        elif isinstance(a, str): tags += "s"; data += pad(a.encode())
        elif isinstance(a, int): tags += "i"; data += struct.pack(">i", a)
        else: tags += "f"; data += struct.pack(">f", a)
    return pad(addr.encode()) + pad(tags.encode()) + data
def unpack(m):
    def s(i):
        e = m.index(b"\0", i); return m[i:e].decode("utf-8", "replace"), e + 4 - (e % 4)
    addr, i = s(0); tags, i = s(i); out = []
    for t in tags[1:]:
        if t in "TF": out.append(t == "T")
        elif t == "i": out.append(struct.unpack_from(">i", m, i)[0]); i += 4
        elif t == "f": out.append(round(struct.unpack_from(">f", m, i)[0], 3)); i += 4
        elif t == "s": v, i = s(i); out.append(v)
    return addr, out
tx = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
def send(name, *args): tx.sendto(pack("/usercamera/" + name, *args), ("127.0.0.1", 9000))
def dolly(name, *args): tx.sendto(pack("/dolly/" + name, *args), ("127.0.0.1", 9000))
def listen(seconds, want="/usercamera/"):
    rx = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); rx.bind(("127.0.0.1", 9001)); rx.settimeout(0.2)
    got, n, end = {}, 0, time.time() + seconds
    while time.time() < end:
        try: m = rx.recv(8192)
        except socket.timeout: continue
        n += 1
        try: a, v = unpack(m)
        except Exception: continue
        if a.startswith(want): got.setdefault(a, []).append(v)
    rx.close(); return n, got
