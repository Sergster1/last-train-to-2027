# Last Train to 2027

A radio screen for VRChat worlds on New Year's Eve. A night train travels through all 37 New Year midnights, from Kiritimati to Baker Island,
while your internet radio plays. People in other instances can send a live view of their party, and the owner of the screen decides what is shown.

It draws 1280x720 at 30 frames per second on the processor of a small server; no graphics card. **No AI and no API key are needed** for any of it.

## What it does
- Now playing, a spectrum of the music, and a timetable of the midnights, each with its own landmark, fireworks and quiet sound
- New posts of two 4chan threads cross the screen (can be switched off)
- Live cameras from VRChat instances, with the sound of the party around midnight only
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
You need the program (download it under [Releases](https://github.com/Sergster1/last-train-to-2027/releases), or build it from `platform-camera/`) and the address
of a screen that takes cameras.
1. Start the program, type a name, press "Ask to join". It shows a code such as `NEON-OWL-42`.
2. Give the code to the owner, for example in the thread. The code is not a password.
3. Once the owner accepts, press send. You are on the screen only when the owner puts you there, and the program tells you when you are.

**Ask the people in your instance first.** They will be seen and, around midnight, heard.

## Run your own
You need a Linux server (3 older cores and 2 GB of memory are enough for the screen), a domain with HTTPS, nginx with its RTMP module, FFmpeg and
[MediaMTX](https://github.com/bluenviron/mediamtx). This is set up by hand and expects that you know your way around a server.
1. Build the screen: Rust, then `cargo build --release` in `screen/`. `screen/build.ps1` builds the Linux program on Windows.
2. Put the program, `assets/` and the files of `server/` into one folder on the server. Change the station and the addresses at the top of
   `radio_stream.py`, `radio` and `install-rtsp.sh`; `publish_key` is a file with a long random name that only you know.
3. `./radio on`, `./radio off`, `./radio status`.
4. Cameras: copy `camera-server/site.conf.example` to `site.conf`, fill it in and follow the comments in `install-cameras.sh`.

**Set `worker_processes 1;` in `nginx.conf`.** The RTMP module does not share a stream between workers, so with more than one,
a viewer who connects at a busy moment can get nothing. Restart nginx afterwards; a reload is not enough.

Sizes to plan with: each viewer takes about 2.5 Mbit/s, so 1 Gbit/s ends near 300 viewers. An incoming camera takes about 3 Mbit/s.

## Safety
[camera-server/SECURITY.md](camera-server/SECURITY.md) says in plain words what is stored, what guests can and cannot do, and what this cannot prevent.
Read the code before you run it. Found a problem? See [SECURITY.md](SECURITY.md).

## Help
Ideas, fixes, other landmarks, translations: see [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence
The code, pictures and sounds are under the [MIT licence](LICENSE). The font is Noto Sans JP by Adobe under the [SIL Open Font License](fonts/OFL.txt).
FFmpeg and MediaMTX are separate programs with their own licences. Most of the code and the pictures were made with AI tools and checked with
the tests in this repository. VRChat, r/a/dio and 4chan are names of their owners, who have nothing to do with this project.
