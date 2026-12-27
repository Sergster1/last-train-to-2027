# radio-screen: what a new developer must know

Contract: nye/ENGINE.md. Look: nye/design/DESIGN.md. Differences and reasons: DEVIATIONS.md. What each build in nye/dist can do: STATUS.md.

## How a frame is made
main.rs `Engine::render(t)`, 30 times a second, one thread:
1. source.rs gives 1470 stereo samples of the station; signals.rs turns them into bars, bass and beats; mix.rs measures loudness.
2. window.rs steps the camera (live.rs): which view, how far the doors are closed, picture and sound of this frame.
3. scene.rs draws into one RGB frame that stays from frame to frame. Rows below 500 (the board) are converted to YUV only when
   `draw` returns true. Anything drawn there must make it return true, also in the frame after it has gone.
4. mix.rs adds our sounds (show.rs asks for them) and the instance under the music.

`t` is show time: UTC plus lead plus rehearsal offset. Midnights use `t`. Movement counts frames (`tick.n`). Song progress uses `tick.real`.

## Rules that are easy to break
- Whole or quarter pixels per frame, or movement judders.
- Text and shapes are baked into a `Sprite` once and drawn from it. Do not lay out text in every frame.
- `Frame::set_clip` before drawing outside your own area, and give the clip back.
- `drawing_faults` in status.json counts frames whose drawing panicked. It must stay 0.
- The music passes bit for bit when nothing of ours plays. Our sounds follow it down, never up. The sum stays 9 dB below it.
- New random things: seed them, so offline renders can be repeated.
- The Linux-only code in live.rs is tested by dist/radio-screen-tests on the server ("live:: source::"), nowhere else.

## Files that belong together
| Part | Files |
|---|---|
| Drawing tools, stable | gfx.rs, yuv.rs, text.rs |
| Time and stops | schedule.rs, clock.rs, consts.rs |
| Title, train, order of layers | scene.rs |
| Land behind and before the train, where the train is | journey.rs |
| Board | panel.rs |
| Midnights | show.rs |
| Posts | posts.rs |
| Cameras: which, doors, sound, echo | window.rs, live.rs |
| Party wall: drawing | wall.rs |
| Load of the server, how many cameras fit | load.rs |
| Sound | mix.rs, signals.rs, source.rs |
| Postcards | cards.rs |
| Photo call, wishes, backup sign: who may use the window when | scenes.rs (photocall.rs, lanterns.rs, lost.rs) |
| Backup player when the station is silent | backup.rs, tune.rs |
| Files in run/ | data.rs |

## The land (journey.rs, journey/)
scene.rs calls these and knows nothing else about it:
- `step(tick)` at the start of `draw`, in every view, also behind a camera: keeps the next land in memory.
- `sky(frame, tick)` after the stars and before the moon: northern lights.
- `behind(frame, tick, stops, floor)` after the sky, moon, clouds and fireworks: all that lies behind the train. It sets its own clip.
- `travelled(n, t)`: pixels the train has come at frame n, show time t. Cars, riders, stripes and the wave of a new song follow it, and
  ask for earlier frames too. It depends on the show clock only. The viaduct has come exactly half as far.
- `part(n, t)`: quarter pixels to the right of `travelled`, for smooth braking.
- `front(frame, tick)` after the train: viaduct, platforms, signs.
`patient` is true offline, in the bench and in tests: it waits for pictures. Live it stays false, and a late picture is left out.
assets/layers/land_*.png come from assets/build_layers4.py. Without them the old hills stay. Strips end only where nothing stands (every
480 px): new art must keep columns 0 and 480 free. The landmark of a stop is `landmark()` in journey.rs; it overrides stops.json for 8 stops.

## The wall (window.rs)
`want` is the list asked for, `goal` those of it that send a picture (first `max`), `tiles` what stands on screen. A source is one
`Input` per camera and size, so during a change of layout a camera runs in both sizes until the new one has a picture. With one camera
the old rules apply (`decide`), with several `decide_wall`. Tiles change only behind closed doors: all (`closing`), or one column (`split`).

## Working here
- `pwsh -NoProfile -File pin.ps1 cargo test` (CPUs 16-31, below normal). `build.ps1` tests, builds both targets and replaces nye/dist.
- `render.sh NAME ISO_UTC SECONDS --script FILE.jsonl [--live-test] [--png DIR --png-every 0.5]` makes a preview. Events: data.rs `Script`.
- test_restart.py, test_live_sound.py and test_lead.py need the Windows release build.
- sounds/audible.py compares each cue with real music per auditory band; sounds/measure.py measures the levels at every big midnight.

## Two developers
Safe split: a new scene lives in its own file with `step`, `showing` and `draw`, like cards.rs. The first developer
owns every file in the table. The second writes only new files (lanterns.rs, photocall.rs, lost.rs) with their own
constants and tests. The lines that connect them (`mod` and Engine in main.rs, the call in scene.rs `draw`, the event in data.rs) are
added by the first developer only. The wall is built (window.rs, wall.rs).
The second developer needs an own copy of nye/screen to compile in, so that half-written files never reach a build for nye/dist.
