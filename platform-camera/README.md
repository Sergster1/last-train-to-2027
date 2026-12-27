# Platform Camera

A small Windows program that puts your VRChat instance on a shared New Year radio screen: it takes the picture of VRChat's
Stream camera, optionally VRChat's sound, and sends both to the server of the person who runs the radio (the director).
What it does for the person using it is in [package/README.txt](package/README.txt).

## Check it yourself
| Question | Where to look |
|---|---|
| What goes to the server? | `src/net.rs` (name, instance, status every 2 s, small preview, photos), `src/encode.rs` and `src/relay.rs` (video and sound) |
| When does it start? | `Shared::start` in `src/shared.rs`, called only after the page in `App::trust` (`src/ui.rs`) |
| Which picture and sound? | `src/spout.rs`, `src/wgc.rs` (VRChat's camera or window), `src/sound.rs` (only the VRChat process, only when switched on) |
| What does it do to VRChat? | `src/oscio.rs`: OSC messages below `/usercamera/` and `/dolly/`. A test makes sure it never writes files there and never touches movement |
| Where do the shots come from? | `src/cameraman.rs` (geometry), `src/eye.rs` (is something in the way?) |
| What is stored? | `src/config.rs`: `%APPDATA%\PlatformCamera\settings.json`; keys are encrypted for the Windows user (DPAPI) |
| Where does the key come from? | `src/join.rs`: 32 random bytes from Windows. The server sees its hash first, the key itself only from this PC over HTTPS |
| Optional AI | `src/ai.rs`: off at every start. Either your own key (or a model on your PC) with a spending limit, or, if the host allows it, a small picture to the host's server, which asks Anthropic; no key of the host is in the program or ever sent to it |

It has no autostart, no updater, no telemetry, and asks for no admin rights.
One weak point to know: the video itself travels by RTSP without encryption, as is usual for such streams.

## Build
On a fresh Windows 10 or 11 PC (64 bit):
1. Install [Rust](https://rustup.rs) (stable, the MSVC version). Its installer offers the Visual Studio C++ Build Tools; they are needed.
2. Get a 64-bit FFmpeg build with `libx264` and unpack it, for example the "full" build from https://www.gyan.dev/ffmpeg/builds/.
   The folder must hold `bin\ffmpeg.exe`, `LICENSE` and `README.txt`.
3. In this folder, in PowerShell:
   ```
   powershell -ExecutionPolicy Bypass -File build.ps1 -Ffmpeg C:\path\to\ffmpeg -Server https://radio.example.org
   ```
   `-Server` is optional: without it people type the address in. The result is `..\dist\PlatformCamera.zip` with its SHA-256 sum
   in `..\dist\SHA256SUMS.txt`. Your own zip will have another sum than somebody else's; compare the behaviour and the source, not the sum.

`cargo test` runs the tests. `tools/` holds a fake VRChat, a fake server and helpers (`tools/fakes.sh`, Git Bash, Python with numpy), so that everything
can be tried without the real game or a real server.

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
