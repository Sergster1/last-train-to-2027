"""People who ask to join: friendly codes, open requests, and who was accepted. No keys here, only their sha256.

A guest's program makes its own random key (64 characters 0-9a-f, 256 bits) and sends only the sha256 of it. The code
it gets back is public and proves nothing; whoever asks about a request or uses a camera must show the key itself.
"""
import hashlib
import hmac
import re
import secrets

REQUEST_LIFE = 48 * 3600
OPEN_EACH = 3          # open requests per address
OPEN_ALL = 60
REMEMBER = 300         # finished requests kept for a while, so the program can be told what happened

FIRST = """AMBER ARCTIC AUTUMN BRIGHT BRONZE CALM CANDY CEDAR CIDER COPPER CORAL COSMIC COZY CRISP DAWN DUSK EMBER FROST
GOLDEN INDIGO IVORY JADE LILAC LUNAR MAPLE MELLOW MINT MISTY NEON NORTH OCEAN OPAL PEARL PIXEL POLAR QUIET RAPID RETRO
RUBY SILVER SNOWY SOLAR STARRY STORM SUNNY TEAL VELVET VIOLET WINTER ZEN""".split()
SECOND = """BADGER BISON CRANE DEER EAGLE FALCON FERRET FINCH FOX GECKO HARE HERON IBIS KOALA KOI LARK LEMUR LLAMA LYNX
MARTEN MOOSE MOTH NEWT ORCA OTTER OWL PANDA PUFFIN QUAIL RAVEN ROBIN SEAL SLOTH STORK SWAN TAPIR TIGER TOAD TROUT TURTLE
WALRUS WOMBAT WREN YAK ZEBRA""".split()
NUMBERS = [n for n in range(10, 100) if n not in (14, 18, 28, 69, 88)]          # numbers some people read as a message
CODE = re.compile(r"[A-Z]{3,6}-[A-Z]{3,6}-[1-9][0-9]", re.A)
NOBODY = hashlib.sha256(secrets.token_bytes()).hexdigest()


def hashed(key):
    return hashlib.sha256(key.encode("utf-8", "replace")).hexdigest()


def new_code(used):
    while True:
        code = f"{secrets.choice(FIRST)}-{secrets.choice(SECOND)}-{secrets.choice(NUMBERS)}"
        if code not in used:
            return code


def without_codes(text):
    """A name must not look like somebody's code."""
    return re.sub(r"[A-Za-z]{3,6}\W{1,3}[A-Za-z]{3,6}\W{1,3}\d\d(?!\d)", "...", text)


class Book:
    """The requests, oldest first. Belongs to the Desk, which holds the lock.
    Each: {"code","key": sha256 hex,"name","place","note","program","at","state","n","message","ended"}"""

    def __init__(self):
        self.entries, self.open = [], True           # open: whether new requests are taken
        self.addresses = {}                          # code -> address, only in memory, never on disk

    def waiting(self):
        return [r for r in self.entries if r["state"] == "waiting"]

    def find(self, code):
        return next((r for r in self.entries if r["code"] == code), None)

    def with_key(self, code, key):
        """The request, only for whoever holds its key. Takes the same time and gives the same answer otherwise."""
        r = self.find(code)
        right = hmac.compare_digest(hashed(key), r["key"] if r else NOBODY)
        return r if r and right and re.fullmatch(r"[0-9a-f]{64}", key, re.A) else None

    def end(self, r, state, message, now):
        """Refused or gone. What the person wrote is forgotten; the hash stays a while, so this key cannot ask again."""
        r.update(state=state, message=message, ended=now, n=None, name="", place="", note="", program="")
        self.addresses.pop(r["code"], None)

    def tidy(self, now):
        """True if something ran out."""
        old = [r for r in self.waiting() if now - r["at"] >= REQUEST_LIFE]
        for r in old:
            self.end(r, "gone", "Nobody answered this request within 48 hours. You can ask again", now)
        ended = [r for r in self.entries if r["state"] in ("refused", "gone")]
        drop = {r["code"] for i, r in enumerate(reversed(ended)) if i >= REMEMBER or now - r["ended"] >= REQUEST_LIFE}
        self.entries = [r for r in self.entries if r["code"] not in drop]
        return bool(old or drop)

    def load(self, saved):
        entries = []
        for r in saved["requests"]:
            if not (CODE.fullmatch(r["code"]) and re.fullmatch(r"[0-9a-f]{64}", r["key"], re.A)
                    and r["state"] in ("waiting", "accepted", "refused", "gone")):
                raise ValueError("damaged request")
            entries.append({"code": r["code"], "key": r["key"], "at": float(r["at"]), "state": r["state"], "n": r["n"],
                            "ended": float(r["ended"]), **{k: str(r[k]) for k in ("name", "place", "note", "program", "message")}})
        self.entries, self.open = entries, saved["open"] is True
