"""The part of MediaMTX 1.23.0's control API that video_server.py uses, written after internal/api/api.go, defs/api_rtsp.go,
auth/manager.go and conf/hashable_credential.go. Strict: anything the real one would refuse is refused here too."""
import base64
import datetime
import hashlib
import http.server
import json
import re
import threading
import urllib.parse
import uuid

CAMERAS = "~%5Ecam%2F%28%5B1-9%5D%7C1%5B0-9%5D%7C20%29%24"


class Pretend(http.server.ThreadingHTTPServer):
    daemon_threads = True
    config_has_clocks = False                        # a config from before Dec 28: "useAbsoluteTimestamp" is not in it. None: not even the cameras' paths

    def __init__(self, port, password):
        self.login = "Basic " + base64.b64encode(b"desk:" + password.encode()).decode()
        self.lock, self.sessions, self.calls = threading.Lock(), {}, []
        self.restart()
        super().__init__(("127.0.0.1", port), Handler)
        threading.Thread(target=self.serve_forever, args=(0.05,), daemon=True).start()

    def restart(self):
        """Everything added through the API is forgotten."""
        self.users = {str(uuid.uuid4()): {"user": "any", "pass": "", "ips": [], "permissions": [{"action": "read", "path": "~^(live|radio)$"}]}}
        self.sessions, self.clocks = {}, self.config_has_clocks

    def may_publish(self, user, password, path):
        """authenticateInternal, for a visitor."""
        secret = "sha256:" + base64.b64encode(hashlib.sha256(password.encode()).digest()).decode()
        return any((u["user"] == "any" or (u["user"], u["pass"]) == (user, secret)) and
                   any(p["action"] == "publish" and p["path"] == path for p in u["permissions"]) for u in self.users.values())

    def publish(self, user, password, path):
        """A session id, or None if refused."""
        with self.lock:
            if not self.may_publish(user, password, path):
                return None
            sid = str(uuid.uuid4())
            now = datetime.datetime.now(datetime.timezone.utc).isoformat().replace("+00:00", "123Z")               # nanoseconds
            self.sessions[sid] = {"id": sid, "created": now, "state": "publish", "path": path, "user": user, "inboundBytes": 0}
            return sid


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do(self):
        s = self.server
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        code, out = 404, {"status": "error", "error": "not found"}
        path, _, query = self.path.partition("?")
        with s.lock:
            s.calls.append((self.command, path))
            m = re.fullmatch(r"/v3/config/internal-users/delete/([0-9a-f-]{36})", path)
            k = re.fullmatch(r"/v3/rtsp/sessions/kick/([0-9a-f-]{36})", path)
            if self.headers.get("Authorization") != s.login:
                code, out = 401, {"status": "error", "error": "authentication error"}
            elif self.command == "GET" and path == "/v3/config/internal-users/list":
                code, out = 200, self.page([{"id": i, "pos": n, **u, "pass": u["pass"] and "<redacted>"} for n, (i, u) in enumerate(s.users.items())], query)
            elif path in ("/v3/config/paths/get/" + CAMERAS, "/v3/config/paths/patch/" + CAMERAS) and s.clocks is not None:
                if self.command == "PATCH":          # as measured with the real one: a change cuts whoever sends there
                    s.clocks, s.sessions = json.loads(body)["useAbsoluteTimestamp"], {}
                code, out = 200, {"useAbsoluteTimestamp": s.clocks} if self.command == "GET" else {"status": "ok"}
            elif self.command == "GET" and path == "/v3/rtsp/sessions/list":
                code, out = 200, self.page(list(s.sessions.values()), query)
            elif self.command == "POST" and path == "/v3/config/internal-users/add":
                u = json.loads(body)
                good = set(u) == {"user", "pass", "ips", "permissions"} and re.fullmatch(r"sha256:[a-zA-Z0-9+/=]+", u["pass"])
                i = str(uuid.uuid4())
                if good:
                    s.users[i] = u
                code, out = (200, {"status": "ok", "id": i}) if good else (400, {"status": "error", "error": "bad user"})
            elif self.command == "DELETE" and m and m[1] in s.users:
                del s.users[m[1]]
                code, out = 200, {"status": "ok"}
            elif self.command == "POST" and k and k[1] in s.sessions:
                del s.sessions[k[1]]
                code, out = 200, {"status": "ok"}
        data = json.dumps(out).encode()
        self.send_response(code)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    do_GET = do_POST = do_DELETE = do_PATCH = do

    @staticmethod
    def page(items, query):
        q = dict(urllib.parse.parse_qsl(query))
        each, page = int(q.get("itemsPerPage", 100)), int(q.get("page", 0))
        return {"itemCount": len(items), "pageCount": -(-len(items) // each), "items": items[page * each:(page + 1) * each]}
