# Platform Camera

A small Windows program that puts your VRChat instance on a shared New Year radio screen: it takes the picture of VRChat's
Stream camera, optionally VRChat's sound, and sends both to the server of the person who runs the radio (the director).
What it does for the person using it is in [package/README.txt](package/README.txt).

## Check it yourself
| Question | Where to look |
|---|---|
| What goes to the server? | `src/net.rs` (name, instance, status every 2 s with the number of people, small preview, photos), `src/encode.rs` and `src/relay.rs` (video and sound) |
| When does it start? | `Shared::start` in `src/shared.rs`, called only after the page in `App::trust` (`src/ui.rs`). The number of people: as soon as the director has accepted you, while COUNT is on |
| What is read from VRChat's log? | `src/passengers.rs`: which kind of instance, who joins and leaves, whether the radio plays there. Only the number and one word such as "friends+" are sent; the test `only_a_number_leaves` checks it |
| When does it stop by itself? | `src/place.rs` (which instances are private), `Shared::arrive` and `Shared::may_leave` in `src/shared.rs`. `tools/private_test.py` proves with a real receiver that nothing leaves |
| Which picture and sound? | `src/spout.rs`, `src/wgc.rs` (VRChat's camera or window), `src/sound.rs` (only the VRChat process, only when switched on) |
| What does it do to VRChat? | `src/oscio.rs`: OSC messages below `/usercamera/` and `/dolly/`. A test makes sure it never writes files there and never touches movement |
| Where do the shots come from? | `src/cameraman.rs` (geometry), `src/eye.rs` (is something in the way?) |
| What is stored? | `src/config.rs`: `%APPDATA%\PlatformCamera\settings.json`; keys are encrypted for the Windows user (DPAPI) |
| Where does the key come from? | `src/join.rs`: 32 random bytes from Windows. The server sees its hash first, the key itself only from this PC over HTTPS |
| Optional AI | `src/ai.rs`: off at every start. Either your own key (or a model on your PC) with a spending limit, or, if the host allows it, a small picture to the host's server, which asks Anthropic; no key of the host is in the program or ever sent to it |
| Your own AI app | `src/mcp.rs`, `src/link.rs`, `src/pipe.rs`: see "Your own AI app" below. The program never starts, installs, logs in or sets up an AI app |

It has no autostart, no updater, no usage statistics, and asks for no admin rights.
One weak point to know: the video itself travels by RTSP without encryption, as is usual for such streams.

## Private instances stop the camera
When you join an invite or invite+ instance, the camera stops by itself, on your PC, before a single picture or sound from there is sent. The window comes back and says
so, with two buttons: **Keep it off** and **Send anyway**. The second one asks whether everyone there knows they can be seen on the stream.

- Your yes counts for this one instance. The next private one stops the camera again. There is no "always".
- When you are back in another instance it does not start by itself: one press on START THE CAMERA AGAIN.
- While you change instance nothing is sent. From one open instance to another it goes on by itself.
- How it works: VRChat writes the kind of instance into its log when you begin to join. Every picture and sound waits a moment (0.15 s) and leaves only when the log was
  read after it was made and there was still nothing about a private instance. If the log cannot be read for a moment, nothing leaves either.
- A kind of instance that this program does not know counts as private.
- If VRChat writes no log (its settings, Logging), the program cannot notice private instances. It says so before you start, and you decide.
- The stream shows its usual closed doors, nobody is told why. While you send with "Send anyway", the director sees "Sends from a private instance", to be able to hide it.

## Counting the passengers
The radio screen shows how many people ride along, in all instances together. One person per instance with this program is enough.

- The program reads the log that VRChat writes on your PC and counts who comes and goes. **Only the number leaves your PC**, with a scrambled code of the instance, so that two
  cameras in the same place are not counted twice. Names and user ids are never sent, stored or shown.
- It counts only while the radio plays in your world, and also when you do not film: open the program, be accepted, done.
- You see the number under the preview. Press COUNT there to switch it off; then only the lines about the instance itself are read, to notice private ones. It is remembered.
- If it says it cannot count, switch on Logging in VRChat's settings. Everything else works without it.

## Who looks at your pictures
Nobody but the director, until you switch an AI on; it is off at every start. Then the preview always says which one is looking now.

| Choice | Pictures go to | Who pays |
|---|---|---|
| My own AI: key | the company whose address you typed in, with your key | you, up to the amount you set |
| My own AI: on this PC | nobody, if the address is this PC | nobody |
| My own AI: my AI app | your AI app, and from there to its company | your plan's limits |
| From the host | the host's server, from there to Anthropic | the host |

If the host's AI runs out, the normal auto camera goes on. You can choose a stand-in for that moment (your key, your PC model or your AI app). It has
its own notice, needs its own yes, and is forgotten when the program closes. It takes over when the host's AI is refused, or has been gone for 10 seconds, and
hands back when the host's AI has been there again for 60 seconds. Your spending limit counts for a stand-in too.

### Your own AI app
Claude Code, Codex and other apps that speak MCP can film with the plan you already have. You stay in charge of the app: you connect it once, you start
it, you tell it to film, you stop it there.

1. In the program: Advanced, "My own AI", "My AI app". Copy the line for your app and run it in a terminal. It looks like this, with the real folder:
   ```
   claude mcp add --scope user platform-camera "C:\folder\PlatformCamera.exe" mcp
   codex mcp add platform-camera "C:\folder\PlatformCamera.exe" mcp
   ```
   If you move the folder later, remove the entry (`claude mcp remove platform-camera`, `codex mcp remove platform-camera`) and add it again.
2. Read the notice in the program, tick it, switch it on. Start sending with the auto camera on Gentle or Party.
3. Start your AI app and say: `Film the party: keep calling film until I stop you.` When it asks whether it may use `film`, allow it.

What it costs: every look is one more turn in the same conversation. In our short test a look added about 470 tokens with Claude Code (Haiku), and the app
read everything before it again each time, mostly from its cache. So a small model, low effort and a fresh conversation every hour save a lot. Whether your plan
allows filming for hours is up to the company: **check your plan's rules**. Waiting as a stand-in uses a little too.

What the app can do: call one tool, `film`. It picks one of five moves (with direction, zoom and height) and gets the next small picture (640x360) when that
is due. It cannot start or stop sending, change settings, read files or write anything on the screen, and no name, instance, address or code is in what it gets.
Its answers go through the same strict reader as those of every other AI.

## Security notes
- `PlatformCamera.exe mcp` (or `--mcp`) is the small part that your AI app starts. It has no window and opens no network connection; it talks to the running
  program through a Windows named pipe that lets in only your own Windows account and refuses other computers. Both ends check this, and there are tests for it.
- Programs that run under your own Windows account could use that pipe as well, as they could read your screen. They get pictures only while you send, the
  auto camera is on, and you have switched on "My AI app".
- Only one app films at a time; a second one is told so.
- Your AI app may keep the pictures it got on your PC, in its own folder (Claude Code does), and its company treats them by its own rules.
- What an AI reads in a picture, such as signs or name plates, cannot do more than pick a wrong camera move.

## Build
On a fresh Windows 10 or 11 PC (64 bit):
1. Install [Rust](https://rustup.rs) (stable, the MSVC version). Its installer offers the Visual Studio C++ Build Tools; they are needed.
2. Get a 64-bit FFmpeg build with `libx264` and unpack it, for example the "full" build from https://www.gyan.dev/ffmpeg/builds/.
   The folder must hold `bin\ffmpeg.exe`, `LICENSE` and `README.txt`.
3. In this folder, in PowerShell:
   ```
   powershell -ExecutionPolicy Bypass -File build.ps1 -Ffmpeg C:\path\to\ffmpeg -Server https://radio.example.org
   ```
   `-Server` is optional: without it people type the address in. `-Out FOLDER` puts the result somewhere else. The result is `..\dist\PlatformCamera.zip` with its SHA-256 sum
   in `..\dist\SHA256SUMS.txt`. Your own zip will have another sum than somebody else's; compare the behaviour and the source, not the sum.

`cargo test` runs the tests. `tools/` holds a fake VRChat, a fake server and helpers (`tools/fakes.sh`, Git Bash, Python with numpy), so that everything
can be tried without the real game or a real server. `tools/private_test.py` checks that nothing leaves from a private instance, `tools/start_test.py` that a slow start is
no fault while a stuck line is noticed at once. The fake game plays a quiet tone: set `FAKE_DEVICE` to a sound output that nobody hears.

## Protocol
See [PROTOCOL.md](PROTOCOL.md). Any program that speaks it can take part.

## Licences
This program: MIT, see [LICENSE](../LICENSE). The zip also holds **ffmpeg.exe**, a separate program under the **GPL version 3** when it is a GPL build
such as the one above; see [package/LICENSES.txt](package/LICENSES.txt) for the build used and its source. Rust libraries:

| Library | Used for | Licence |
|---|---|---|
| eframe, egui | window | MIT or Apache-2.0 (its built-in fonts: OFL-1.1, UFL-1.0 and others) |
| windows, wasapi | Windows interfaces, sound | MIT or Apache-2.0; MIT |
| ureq, native-tls | HTTPS with Windows' own TLS | MIT or Apache-2.0 |
| image | JPEG, PNG | MIT or Apache-2.0 |
| rustfft | music warning | MIT or Apache-2.0 |
| serde, serde_json, md-5 | data | MIT or Apache-2.0 |

`build.ps1` writes the complete list with all licence texts to `THIRD-PARTY.txt` in the zip. VRChat and Spout are names of their owners, who do not endorse this program.
