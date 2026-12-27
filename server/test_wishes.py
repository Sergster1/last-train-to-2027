import json, os, sys, tempfile
sys.dont_write_bytecode = True
d = tempfile.mkdtemp(); os.environ["RADIO_RUN"] = d
try: import radio_stream as r
except ImportError as e: sys.exit(f"needs Linux: {e}")
out = {}; r.put = lambda n, t: out.__setitem__(n, t)
f = os.path.join(d, "keep", "wishes.jsonl"); w = r.Wishes(f)
yes = ["wish: good health", "Wish:a cat", "WISH : more sleep", "wishes: peace", "\uff57ish: no"[1:] and "wish\uff1a \u4e16\u754c\u5e73\u548c", ">wish: green"]
no = ["I wish: no", "wishing you well", "wish", "wish:", "wish:   ", "best wishes: all"]
assert [w.add("vrg", i, t, 1000.5) for i, t in enumerate(yes)] == [True] * 6
assert [w.add("vrg", 50 + i, t, 1000.5) for i, t in enumerate(no)] == [False] * 6
w.add("vrg", 0, "wish: again", 1001); w.add("a", 0, "wish: other board", 1001)
assert len(w.all) == 7 and len(set(x["id"] for x in w.all)) == 7
again = r.Wishes(f); assert again.all == w.all and out["wishes.jsonl"].count("\n") == 7
posts = [{"no": 101, "com": "op"}, {"no": 102, "com": "<a href=\"#p1\" class=\"quotelink\">&gt;&gt;1</a><br>wish: 2027 &amp; you", "time": 5}, {"no": 103, "com": "hi", "time": 6}]
r.get_json = lambda *a: ({"posts": posts}, "m"); t = r.Thread("vrg", lambda: ("vg", "1"), again)
got = t.new_posts(); assert got == [] and again.all[-1]["text"] == "2027 & you", (got, again.all[-1], r.post_text(posts[1]))
posts.append({"no": 104, "com": "wish: b", "time": 7}); assert [p[1] for p in t.new_posts()] == [104] and ("vrg", 104) in again.seen
print("wishes: all checks passed,", len(again.all), "wishes")
