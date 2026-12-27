"""A pretend Anthropic API on this PC, as strict as the real one about what the server sends. Never sends anything out."""
import base64
import http.server
import json
import threading
import time

KEY = "sk-ant-api03-PRETEND-" + "k" * 40
GOOD = {"blocked": False, "aim": "ok", "shot": "faces", "direction": "none", "zoom": "in"}


class Pretend(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, port=0):
        self.seen, self.wrong, self.lock = [], [], threading.Lock()
        self.code, self.answer, self.usage, self.wait, self.headers, self.stop, self.raw = 200, GOOD, (1000, 50), 0, {}, "end_turn", None
        super().__init__(("127.0.0.1", port), Handler)
        threading.Thread(target=self.serve_forever, args=(0.05,), daemon=True).start()


    def handle_error(self, *args):                   # hung up on purpose in some tests
        pass


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_POST(self):
        s = self.server
        d = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        picture, words = d["messages"][0]["content"]
        fine = (self.path == "/v1/messages" and self.headers["x-api-key"] == KEY and self.headers["anthropic-version"] == "2026-10-21"
                and set(d) == {"model", "max_tokens", "system", "thinking", "output_config", "messages"} and d["model"] == "claude-haiku-5-5"
                and len(d["messages"]) == 1 and picture["source"]["media_type"] == "image/jpeg" and words["type"] == "text")
        with s.lock:
            s.seen.append((base64.b64decode(picture["source"]["data"]), words["text"], d))
            if not fine:
                s.wrong.append(d)
        time.sleep(s.wait)
        out = {"type": "error", "error": {"type": "x", "message": "about " + KEY}} if s.code != 200 else {
            "type": "message", "model": d["model"], "stop_reason": s.stop, "content": [{"type": "text", "text": s.answer if isinstance(s.answer, str) else json.dumps(s.answer)}]}
        if s.usage:
            out["usage"] = {"input_tokens": s.usage[0], "output_tokens": s.usage[1], "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0, "inference_geo": "global"}
        body = s.raw if s.raw is not None else json.dumps(out).encode()
        try:
            self.send_response(s.code)
            for k, v in s.headers.items():
                self.send_header(k, v)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        except OSError:
            pass
