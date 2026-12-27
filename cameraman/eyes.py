"""Asks Claude what the camera sees, through the owner's own Claude Code login (plan usage, no API key)."""
import base64, io, json, os, subprocess, sys, tempfile, time
def ask(images, text, schema, model="haiku", timeout=40, system="You are a camera operator's eyes. Answer only with the requested data."):
    parts = []
    for im in images:
        b = io.BytesIO(); im.save(b, "JPEG", quality=80)
        parts.append({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": base64.b64encode(b.getvalue()).decode()}})
    parts.append({"type": "text", "text": text})
    env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ANTHROPIC"))}
    r = subprocess.run(["claude", "-p", "--model", model, "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
                        "--strict-mcp-config", "--setting-sources", "", "--tools", "", "--no-session-persistence",
                        "--system-prompt", system, "--json-schema", json.dumps(schema)],
                       input=json.dumps({"type": "user", "message": {"role": "user", "content": parts}}) + "\n",
                       capture_output=True, text=True, encoding="utf-8", timeout=timeout, env=env, cwd=tempfile.gettempdir(),
                       creationflags=0x08000000 | 0x00004000)          # no window, below normal priority
    for line in reversed(r.stdout.splitlines()):
        m = json.loads(line)
        if m.get("type") == "result":
            if m.get("structured_output") is not None: return m["structured_output"], m
            raise RuntimeError(str(m.get("result"))[:300])
    raise RuntimeError((r.stderr or r.stdout)[-300:])
