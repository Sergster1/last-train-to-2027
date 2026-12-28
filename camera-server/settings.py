"""site.conf: the one place for everything that differs from server to server. See site.conf.example.

Lines are `name = value`; lines that begin with # are comments. Paths are relative to the folder of the file.
Looked for in: $PLATFORM_CAMERA_CONF, next to this program, one folder up, ~/platform-camera/site.conf
"""
import calendar
import decimal
import os
import re
import time
import types

HERE = os.path.dirname(os.path.abspath(__file__))
WORDS = {"host": "", "obs_stream": "test", "schedule": "", "form": "wall"}
PORTS = {"rtsp_port": 554, "page_port": 18770, "api_port": 9997, "rtmp_port": 1935}
PATHS = {"data": ".", "publish_key_file": "publish_key"}
MONEY = {"ai_limit_total": "200", "ai_limit_guest": "15", "ai_price_in": "0.10", "ai_price_out": "0.50"}
TIMES = {"ai_from": "2026-12-31 05:00", "ai_until": "2027-01-01 12:00"}
FOR_INSTALLER = {"nginx_site", "nginx_before", "mediamtx_config", "mediamtx_program", "backups"}


def find():
    places = [os.path.join(HERE, "site.conf"), os.path.join(HERE, "..", "site.conf"),
              os.path.expanduser(os.path.join("~", "platform-camera", "site.conf"))]
    if os.environ.get("PLATFORM_CAMERA_CONF"):
        places = [os.environ["PLATFORM_CAMERA_CONF"]]
    return next((os.path.abspath(p) for p in places if os.path.isfile(p)), None)


def read(path=None):
    """The settings with paths made absolute. Stops the program with a plain sentence if something is wrong."""
    path = path or find()
    if not path:
        raise SystemExit("There is no site.conf. Copy site.conf.example to site.conf and fill it in")
    given = {}
    try:
        with open(path, encoding="utf-8") as f:
            for i, line in enumerate(f, 1):
                line = line.strip()
                if line and not line.startswith("#"):
                    name, sign, value = line.partition("=")
                    given[name.strip()] = value.strip()
                    if not sign:
                        raise SystemExit(f"{path}: line {i} is not `name = value`")          # not shown: it may be a stray key
    except OSError as e:
        raise SystemExit(f"{path}: {e.strerror}") from None
    except ValueError:
        raise SystemExit(f"{path} is not a text file in UTF-8") from None
    every = {**WORDS, **PORTS, **PATHS, **MONEY, **TIMES}
    unknown = given.keys() - every.keys() - FOR_INSTALLER
    if unknown:
        raise SystemExit(f"{path}: unknown name: {', '.join(sorted(unknown))}")
    s = types.SimpleNamespace(path=os.path.abspath(path), **{**every, **given})
    if not re.fullmatch(r"[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?", s.host):
        raise SystemExit(f"{path}: host must be the name of your server, like camera.example.org")
    if not re.fullmatch(r"[A-Za-z0-9_-]+", s.obs_stream):
        raise SystemExit(f"{path}: obs_stream may only have letters, digits, - and _")
    if s.form not in ("wall", "train"):
        raise SystemExit(f"{path}: form must be wall or train")
    for name in PORTS:
        if not re.fullmatch(r"\d{1,5}", str(getattr(s, name))) or not 0 < int(getattr(s, name)) < 65536:
            raise SystemExit(f"{path}: {name} must be a port number")
        setattr(s, name, int(getattr(s, name)))
    for name in MONEY:
        try:
            value = decimal.Decimal(getattr(s, name))
            if not (0 if "limit" in name else decimal.Decimal("0.001")) <= value <= 10000:
                raise ValueError
        except (ValueError, decimal.DecimalException):
            raise SystemExit(f"{path}: {name} must be an amount in dollars, like 15 or 0.50") from None
        setattr(s, name, value)
    for name in TIMES:
        try:
            setattr(s, name, float(calendar.timegm(time.strptime(getattr(s, name), "%Y-%m-%d %H:%M"))))
        except ValueError:
            raise SystemExit(f"{path}: {name} must be a time in UTC like 2026-12-31 05:00") from None
    for name in PATHS:
        setattr(s, name, os.path.normpath(os.path.join(os.path.dirname(s.path), os.path.expanduser(getattr(s, name)))))
    return s
