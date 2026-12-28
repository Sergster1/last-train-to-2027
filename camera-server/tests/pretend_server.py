"""cameras.py as it is, except that its looks at the cameras need no video: they come from the folder PRETEND_PICTURES (cam_N_*.jpg, one after the
other; a camera in PRETEND_BLACK is black, one in PRETEND_STILL stands still) or are drawn by ffmpeg.   python pretend_server.py --run ... --config ..."""
import glob
import os
import random
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import cameras                                                              # noqa: E402
import video_server                                                         # noqa: E402


def look(_, n):
    files, k = sorted(glob.glob(os.path.join(os.environ.get("PRETEND_PICTURES", "?"), f"cam_{n}_*.jpg"))), int(time.time() / 8)
    if str(n) in os.environ.get("PRETEND_STILL", "").split():
        k = 0
    if files:
        with open(files[k % len(files)], "rb") as f:
            jpeg = f.read()
    else:
        jpeg = subprocess.run(["ffmpeg", "-loglevel", "error", "-threads", "1", "-f", "lavfi", "-i", f"gradients=s=320x180:seed={n * 7 + k % 3}:n=2", "-frames:v", "1",
                               "-c:v", "mjpeg", "-f", "image2pipe", "pipe:1"], capture_output=True).stdout
    if str(n) in os.environ.get("PRETEND_BLACK", "").split():
        return jpeg, bytes(video_server.GREY)
    return jpeg, random.Random(n * 100 + k % 3).randbytes(video_server.GREY)


def put(self, name, text, folder=None, real=cameras.Desk.put):
    for i in range(50):                              # Windows refuses to replace a file that somebody reads in that moment, Linux does not
        try:
            return real(self, name, text, folder)
        except PermissionError:
            time.sleep(0.004)
    return real(self, name, text, folder)


def install():
    cameras.Desk.put, video_server.Eyes.look = put, look


if __name__ == "__main__":
    install()
    cameras.main()
