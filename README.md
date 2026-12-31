# Last Train to 2027

A radio screen for VRChat worlds on New Year's Eve. A night train travels through all 37 New Year midnights, from Kiritimati to Baker Island,
while your internet radio plays. People in other instances can send a live view of their party, and the owner of the screen decides what is shown.

It draws 1280x720 at 30 frames per second on the processor of a small server; no graphics card. **No AI and no API key are needed** for any of it.

## What it does
- Now playing, a spectrum of the music, and a timetable of the midnights, each with its own landmark, fireworks and quiet sound
- New posts of two 4chan threads cross the screen (can be switched off)
- Live cameras from VRChat instances, with the sound of the party around midnight only (at the moment not with every part from here, see "Run your own")
- One link that keeps working, for VRChat's video players on PC

## Parts
| Folder | What it is | Runs on |
|---|---|---|
| `screen/`, `echo/` | the program that draws the screen and mixes the sound (Rust); `echo/` removes the radio from a party's sound | server (Linux), tests also on Windows |
| `server/` | reads the station and the threads, starts and stops everything, sets up the RTSP links | server |
| `camera-server/` | lets people ask to join with a camera; page for the owner: accept, preview, put on air, throw out | server |
| `platform-camera/` | the program for people who want to show their instance | Windows PC with VRChat |
| `cameraman/` | the owner's own tools for OBS and VRChat's camera; optional, made for one PC, take what you need | Windows PC |
| `assets/`, `sounds/` | pictures, font, generated sounds and the scripts that make them | |
| `docs/` | how cameras join, and the design with all sizes and timings | |

## Show your instance
You need Windows 10 or 11, VRChat on PC, the program (download it under [Releases](https://github.com/Sergster1/last-train-to-2027/releases), or build it from
`platform-camera/`). The download knows the address of the New Year's screen; with your own build you need the address of a screen that takes cameras.

**The program is a test version (1.0.0-beta.5).** It has passed its own tests, and a few people have used it in real VRChat so far. Please try it before New Year's Eve,
not on it. If you have the first test version, please download the new one: the first does not stop in private instances, and a screen with the new camera server refuses it.

1. Start the program, type a name, press "ASK TO JOIN". It shows a code such as `NEON-OWL-42`.
2. Give the code to the owner, for example in the thread. The code is not a password.
3. Once the owner accepts, press send. You are on the screen only when the owner puts you there, and the program tells you when you are.

**Ask the people in your instance first.** They will be seen and, around midnight, heard.

Good to know:
- **Private instances stop the camera.** When you join an invite or invite+ instance, the program stops by itself before a picture or sound from there is sent.
  "Send anyway" is there for the case that everyone in it knows. Tried in real VRChat from a friends+ to an own invite instance.
  Invite+ has not been tried there yet: look at the lamp, it must show OFF. In group and friends instances the camera goes on.
- **It counts passengers.** The program reads VRChat's own log on your PC and sends how many people are in your instance while the radio plays there, also when you do not film.
  Also in private instances. Only the number and a scrambled code of the instance are sent, never a name. COUNT behind "More..." switches it off.

## Run your own
You need a Linux server (3 older cores and 2 GB of memory are enough for the screen), a domain with HTTPS, nginx with its RTMP module, FFmpeg and
[MediaMTX](https://github.com/bluenviron/mediamtx). This is set up by hand and expects that you know your way around a server.
1. Build the screen: Rust, then `cargo build --release` in `screen/`. `screen/build.ps1` builds the Linux program on Windows.
2. Put the program, `assets/` and the files of `server/` into one folder on the server. Change the station and the addresses at the top of
   `radio_stream.py`, `radio` and `install-rtsp.sh`; `publish_key` is a file with a long random name that only you know.
3. `./radio on`, `./radio off`, `./radio status`.
4. Cameras: copy `camera-server/site.conf.example` to `site.conf`, fill it in and follow the comments in `install-cameras.sh`.

**Cameras on your own screen have to wait a little.** `camera-server/` and `platform-camera/` are newer here than `screen/`. The new camera server shows a guest's camera only
on a screen that can hide a single camera at once, and the screen in this repository cannot do that yet. So guests can join and you see their pictures on your page, but on the
screen only your own OBS picture can be shown. The newer screen comes after New Year. The parts of
[v1.0.0-beta.1](https://github.com/Sergster1/last-train-to-2027/tree/v1.0.0-beta.1) fit each other, but the camera program there does not stop in private instances.
[docs/CAMERAS.md](docs/CAMERAS.md) still describes that first version; what the program and the server say to each other now is in
[platform-camera/PROTOCOL.md](platform-camera/PROTOCOL.md).

**Set `worker_processes 1;` in `nginx.conf`.** The RTMP module does not share a stream between workers, so with more than one,
a viewer who connects at a busy moment can get nothing. Restart nginx afterwards; a reload is not enough.

Sizes to plan with: each viewer takes about 2.5 Mbit/s, so 1 Gbit/s ends near 300 viewers. An incoming camera takes about 3 Mbit/s.

## Safety
[camera-server/SECURITY.md](camera-server/SECURITY.md) says in plain words what is stored, what guests can and cannot do, and what this cannot prevent.
Read the code before you run it. Found a problem? See [SECURITY.md](SECURITY.md).

## Help
Ideas, fixes, other landmarks, translations: see [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence
The code, pictures and sounds are under the [MIT licence](LICENSE), except the folder `platform-camera`, which has [its own](platform-camera/LICENSE). The font is Noto Sans JP by Adobe under the [SIL Open Font License](fonts/OFL.txt).
FFmpeg and MediaMTX are separate programs with their own licences. Most of the code and the pictures were made with AI tools and checked with
the tests in this repository. VRChat, r/a/dio and 4chan are names of their owners, who have nothing to do with this project.
