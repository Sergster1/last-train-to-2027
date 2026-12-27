"""Fake vision model (OpenAI style), tests only. python -I fake_ai.py PORT LOG"""
import sys, json, time, base64
from http.server import ThreadingHTTPServer, BaseHTTPRequestHandler
n = 0
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_POST(self):
        global n; n += 1
        q = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        u = q["messages"][1]["content"]; pic = base64.b64decode(u[1]["image_url"]["url"].split(",", 1)[1])
        open(sys.argv[2], "a").write(json.dumps({"n": n, "path": self.path, "auth": self.headers.get("Authorization"), "jpeg": len(pic), "text": u[0]["text"], "keys": list(q)}) + "\n")
        open(sys.argv[2] + ".jpg", "wb").write(pic)
        w = lambda b, shot, d, why, aim="ok": json.dumps(dict(blocked=b, aim=aim, shot=shot, direction=d, zoom="same", reason=why))
        a = [w(False, "sweep", "left", "more people on the left", "low"), w(True, "faces", "none", "brick wall"), w(True, "faces", "none", "brick wall again"), "```json\n" + w(False, "rise", "none", "show the whole crowd") + "\n```", "I would do a backflip", None][(n - 1) % 6]
        if a is None: self.send_response(500); self.end_headers(); return
        b = json.dumps({"choices": [{"message": {"content": a}}], "usage": {"prompt_tokens": 1000, "completion_tokens": 50}}).encode()
        self.send_response(200); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
