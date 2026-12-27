#!/usr/bin/env python3
"""Makes cameras.json in the data folder of site.conf: the director's key, a key for the video server's control door,
and a few camera tickets to hand to friends. Everybody else joins by request and needs no ticket.

python3 make_keys.py               makes the file with tickets for cameras 1 to 4, prints no keys. If the file exists,
                                   only what an older version did not have yet is added
python3 make_keys.py --tickets 0   another number of tickets, up to 20. Numbers with a ticket are not given to guests
python3 make_keys.py --show        prints the director's key and the tickets
python3 make_keys.py --ai-key      asks for the Anthropic API key that pays for AI on the host; typing it shows nothing.
                                   Restart cameras.py afterwards. To end it for good: delete the file ai_key
"""
import getpass
import json
import os
import secrets
import sys
import warnings

import ai_host
import settings

CAMERAS = 20
LETTERS = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"         # A-Z 2-9 without I and O: 24 of these are 120 random bits


def key():
    return "".join(secrets.choice(LETTERS) for _ in range(24))


def make(tickets=4):
    return {"director": key(), "api": key(), "cameras": [{"n": n, "key": key(), "label": ""} for n in range(1, tickets + 1)]}


def write(path, keys):
    write_text(path, json.dumps(keys, indent=1))


def write_text(path, text):
    """Readable only for this user from the first moment on."""
    if os.path.lexists(path + ".new"):
        os.remove(path + ".new")
    fd = os.open(path + ".new", os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        f.write(text)
    os.replace(path + ".new", path)


def ai_key(folder, ask=getpass.getpass):
    """The key goes from the keyboard into its file and nowhere else."""
    with warnings.catch_warnings():
        warnings.simplefilter("error", getpass.GetPassWarning)       # no terminal that can hide it: do not ask at all
        try:
            given = ask("Anthropic API key (not shown while you type or paste, Enter alone changes nothing): ").strip()
        except (getpass.GetPassWarning, EOFError, OSError):
            sys.exit("This needs a real terminal, so that the key stays hidden. Nothing was changed")
    if not given:
        return print("Nothing was changed")
    if not ai_host.key_looks_right(given):
        sys.exit("That does not look like an ordinary Anthropic API key (sk-ant-..., no admin key). Nothing was changed")
    ledger = os.path.join(folder, "ai_ledger.json")
    if not os.path.exists(ledger):                   # an existing one stays: a new key does not reset what was spent
        write(ledger, {"spent": {}})
    write_text(os.path.join(folder, "ai_key"), given + "\n")
    print("Saved. AI on the host exists after the next start of cameras.py. Switch it on for single guests on the page")


def main(args, path=None):
    if args == ["--ai-key"]:
        folder = settings.read().data
        os.makedirs(folder, mode=0o700, exist_ok=True)
        return ai_key(folder)
    show, tickets = args == ["--show"], 4
    if len(args) == 2 and args[0] == "--tickets" and args[1].isdecimal() and int(args[1]) <= CAMERAS:
        tickets = int(args[1])
    elif args and not show:
        sys.exit(__doc__)
    if not path:
        folder = settings.read().data
        os.makedirs(folder, mode=0o700, exist_ok=True)
        path = os.path.join(folder, "cameras.json")
    if not os.path.exists(path):
        write(path, make(tickets))
        print(f"Made {path}")
    else:
        with open(path, encoding="utf-8") as f:
            keys = json.load(f)
        if "api" not in keys:
            write(path, {**keys, "api": key()})
            print(f"Added a key for the video server to {path}")
        elif not show:
            sys.exit(f"{path} exists already and was left alone. To see its keys: make_keys.py --show")
    if show:
        with open(path, encoding="utf-8") as f:
            keys = json.load(f)
        print("Director key:", keys["director"])
        for c in keys["cameras"]:
            print(f"Ticket {c['n']}-{c['key']}  {c['label']}")


if __name__ == "__main__":
    main(sys.argv[1:])
