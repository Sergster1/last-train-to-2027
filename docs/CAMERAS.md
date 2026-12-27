# Platform Camera: live views from VRChat instances into the radio screen

People in several VRChat instances (PC only) run a small Windows program. It sends the in-game camera's picture and the instance's sound to our server.
The director (the radio's owner) decides what goes on screen. Nothing is ever shown or publicly watchable before the director puts it on air.

## Parts
1. `camera/`: **PlatformCamera.exe**, Windows, Rust. Handed out as a zip.
2. `cameras_server/cameras.py`: runs on the VPS on 127.0.0.1:18770, Python 3.10 standard library only, behind nginx at `https://HOST/cam/`.
   Everything about one's own server (HOST, ports, folders) is in one file, `site.conf`, see `site.conf.example`.
3. MediaMTX (already running, RTSP over TCP on port 554) receives the video at path `cam/N`. Only the server itself may read `cam/*`.
4. `radio-screen` shows a feed when `run/live.json` names it (see ENGINE.md).

## Keys and numbers
Twenty cameras, `cam/1` to `cam/20`. There are two ways to get one:
- **Ticket**, made by the owner and given to somebody by hand: `N-KEY`, e.g. `3-ABCD...`, KEY is 24 characters of A-Z2-9.
- **Joining** (next section): the program makes its own key, the owner accepts. The program then has a ticket too: `N-KEY` with its own key.

The key is also that camera's RTSP password (user `camN`, may publish only `cam/N`). Keys never appear in logs, URLs or error messages.

## Joining without a secret
1. The program makes KEY once: 32 random bytes from the system, written as 64 characters `0-9a-f`. It is stored encrypted for the Windows user and never
   shown, sent to anybody but this server, or logged. `key_sha256` is the sha256 of these 64 characters (as ASCII), also as 64 characters `0-9a-f`.
2. `POST /cam/join` `{"key_sha256":hex,"name":str 1..24,"place":str<=40,"note":str<=80,"program":str<=20}` (no Authorization) ->
   `{"state":"waiting","code":"NEON-OWL-42","poll":10,"expires_in":172800}`. The program shows the code; the guest posts it in the thread.
   Sending the same key again gives the same code and changes nothing (safe after a crash). To change the name: withdraw, then ask again.
3. `GET /cam/join/NEON-OWL-42` with `Authorization: Guest KEY` ->
   - `{"state":"waiting","expires_in":s}`: ask again after `poll` (10) seconds, never more often than every 5
   - `{"state":"accepted","n":7,"rtsp":"rtsp://HOST:554/cam/7","user":"cam7","video":{...}}`: from now on it is ticket `7-KEY`, everything below works as with any ticket
   - `{"state":"refused","message":str}`: the owner said no. This key cannot ask again
   - `{"state":"gone","message":str}`: ran out after 48 h, withdrawn, left, or removed by the owner. `message` says which, show it.
     An unknown code or a wrong key gives the same state with HTTP 404 (so nobody can try out codes)
4. `DELETE /cam/join/NEON-OWL-42`, same header -> `{"state":"gone",...}`: withdraws the request, or leaves for good and frees the number.
   What was sent and not yet shown (photos waiting) is deleted. To come back: a new key and a new request.

Requests with an `Origin` header (web pages) are refused with 403. "NEON-OWL-42" like texts inside name, place or note are replaced by "...".
Codes: `^[A-Z]{3,6}-[A-Z]{3,6}-[1-9][0-9]$`. A code is not a secret, it only says which request is meant.
Other answers: 400 bad field (`error` says which), 403 the owner takes no requests at the moment, 409 this key was refused or removed, 413 body over 2 KB,
429 too often (10 tries a minute per address, 3 open requests per address, 60 in all): wait a minute. `error` is a short sentence
that says which of the three; show it.
Until accepted a key can send nothing: `/cam/api/*` answers 401 and the video server refuses it.
**When a guest's ticket gets 401** (from us, or RTSP says unauthorized): ask `GET /cam/join/CODE` once. `accepted`: try again in 5 s
(the video server learns new keys up to 5 s later). Otherwise stop sending and show the message.

## Program to server with a ticket, HTTPS JSON, header `Authorization: Ticket N-KEY`
- `POST /cam/api/hello` `{"instance":str<=40,"operator":str<=24,"version":str}` ->
  `{"n":3,"rtsp":"rtsp://HOST:554/cam/3","user":"cam3","video":{"w":1280,"h":720,"fps":30,"kbps":3000}}`
- `POST /cam/api/beat` every 2 s: `{"state":"idle|sending|error","fps":float,"kbps":int,"audio_db":float,"music_warning":bool}` ->
  `{"tally":"off|ready|next|live","message":str,"midnight":{"name":str,"in":seconds}|null,"take_photo":int}`; `take_photo` rises by one each time the director asks for a photo.
  Also `"preview":bool`: send previews only while it is true (or missing). Nobody looks most of the time, and normally the server makes its own
- `PUT /cam/api/preview` JPEG 320x180, at most 40 KB, every 4 s while sending and `preview` is not false. Only a stand-in, marked as unchecked on the page:
  the server takes single key frames from the video itself, because a preview made by the guest could show something else than the video
- `PUT /cam/api/photo?caption=` JPEG or PNG at most 6 MB -> waits for the director's approval, then becomes a postcard
- For somebody who joined, `operator` is ignored: the name the owner accepted stays. `instance` may change
- A picture should have a key frame at least every 2 s. More than 12 Mbit/s for 10 s switches the ticket off
- 401 wrong ticket, 403 ticket switched off by the director (ask `hello` every 10 s; when it is back on, the person presses START again),
  413 too big, 429 too often or enough photos waiting: `error` says it in a sentence
- When the server program restarts, or a key changes, a running video stream is cut once. Connect again after a second

## AI paid by the host (optional)
The host may let single guests use the AI cameraman on the host's account. The API key stays on the server; a guest's program never sees it.
Only for people who joined with a code and were switched on by the owner ("AI on the host" on their card; off for everybody at first).
- The answer to every `beat` has `"ai":bool`: true means the program may ask now. False or missing: do not ask (not switched on, taken back, outside the
  time window, or used up). Follow it at once; the program's own key and the normal auto camera are not affected
- `POST https://HOST/ai/look`, `Authorization: Ticket N-KEY`, body: one JPEG and nothing else, `Content-Length` at most 200 KB (204800), each side 64 to
  1280 pixels, baseline or progressive, 8 bit. 640x360 is right: larger costs the host more. No words, moves, model or options: they are not read.
  Allow 25 s for the answer. Send one at a time, and wait at least 8 s from one start to the next (use 10; earlier gives 429)
- 200: `{"blocked":bool,"aim":"high|low|ok","shot":"back|faces|sweep|side|rise","direction":"left|right|none","zoom":"in|out|same"}`. There is no
  `reason` on purpose: free text would let somebody ask the model anything through a picture. `sweep` always comes with left or right.
  The server remembers this guest's last shots itself, to avoid repeats
- Everything else: `{"error":sentence to show,"state":word,"wait":seconds}`, `wait` only where it helps:
  - 404 without `state`: this server has no such feature
  - 401 as everywhere, 403 without `state`: ticket switched off
  - 403 `off` not switched on or taken back, `stopped` the owner stopped all AI, `closed` outside the time window, `spent` a limit is reached.
    Stop asking until `beat` says `"ai":true` again
  - 429 `wait`: too early, or the last one is still running
  - 400 `picture`, 411, 413: this picture was not accepted; do not send the same one again
  - 502 `failed` no useful answer, 503 `failed` the AI service or the server's account book is not available: go on with the normal auto camera and ask again
    after `wait` (at least 10 s)
- The pictures go to Anthropic. The program must say so before the first one, also when the host pays
- The server rebuilds the JPEG without metadata, writes the whole request itself, reserves the highest possible price before each request and corrects it
  afterwards. Limits, prices and the time window are in `site.conf`

## Director page `GET /cam/` (phone and desktop browser, also usable inside a VR overlay: big buttons, dark)
Login with the director key (stored in the browser, sent as `Authorization: Director KEY`). Requests to join on top: code, name, place, note, **Accept** or **Refuse**. Shows every connected camera with preview, instance, operator, sound level,
health and a tag, `party` or `concert`, chosen by the owner; search and filters; buttons: **Take** (go live / hand over), **Off air**, Next, edit caption, Ask for a photo, Switch off ticket / back on, Throw out (cuts a running stream). Photo inbox: approve or
reject. With an API key on the server also: AI on the host per guest, money spent and limits, **Stop all AI**. Sound level of the instance: slider writing `run/live_gain`. Schedule: "open camera N at <stop> minus S seconds, stay M minutes", with a prefilled one for Eastern
midnight (2027-01-01 05:00Z, 75 s before, 6 minutes), off until switched on. The special feed `obs` (the owner's own OBS stream) can be taken like a camera.
If the live camera's program stops beating or its video drops for 20 s, go off air by itself.

## The party wall: up to four cameras at once
Agreed between radio-screen and the camera server. Written by the server side:

`run/live.json`: `{"feed":"cam/3","caption":"Rooftop 03","since":unix,"wall":[{"feed":"cam/3","caption":"Rooftop 03"},{"feed":"cam/5","caption":"Night Market","pan":-20}],"focus":{"feed":"cam/5","n":7}}`
- `wall` missing, empty or with one entry: one camera, as before. With 2 to 4 entries their order is the order on screen: two side by side; three with
  the first tall on the left; four in two rows, 1 2 above 3 4. The first entry is the main room, the only one heard, and must be the same as `feed`.
  The same feed twice counts once, entries after the fourth are ignored.
- `pan` -100..100 (0 if missing): which part stays when a picture is cut to its tile, sideways in tall tiles, up and down in flat ones. Read when a tile starts.
- `focus`: whenever `n` changes, that tile gets a golden frame for 5 s.
- Taking an entry out closes that tile only. `{}` or no file closes everything.
- Names on the wall have room for 16 characters.

What radio-screen does by itself:
- A tile without a new picture closes its doors after 1 s and says RECONNECTING. After 10 s it leaves the wall and the others close up. If its picture comes
  back while it is still listed, it returns after 5 s of steady picture. If the main room is lost, the next healthy one moves up.
- Too busy a server: the last entry is left out first, then the third. Two always stay.
- No change of layout in the last 13 s before a midnight.
- `run/status.json`: `"wall":[{"feed":"cam/3","state":"live|reconnecting|starting|lost|left_out"}]`, `"wall_max":2..4`, `"cores"` (used by the whole
  broadcast), `"machine_busy"` (0 to 1).

What cameras.py and the director page do:
- **Add to wall** on 2 to 4 cameras that are sending (also the owner's OBS), then put them in order: the tiles on the page stand like on the screen, the first is
  the main room. **TAKE** puts the wall on air, also a changed one; nothing is seen before. **OFF AIR** closes everything; **Off the wall** takes out one camera at once,
  **Only this one** goes back to one, **Highlight** sends `focus`. The page shows each tile's state from `status.json` and how many the screen can carry
- Throwing out or switching off a camera takes it off the wall, the others stay. A lost one stays listed for 120 s, so the screen can bring it back by itself, then it is
  taken out. All lost for 20 s: off air. With one camera left it is an ordinary single view
- Schedule: an entry may name up to three more cameras (`more`). It opens with those that are there; late ones join until it closes. One the owner took out stays out
- `focus.n` is new and larger each time; `pan` is not written yet
- By hand on the server: `radio live wall cam/3="Rooftop" cam/5 obs`. The page does not know about that, so use one or the other

**`radio on` / `radio off`** also start and stop cameras.py if it finds cameras.py with a site.conf, in `~/platform-camera`, next to `radio`, or in the folder `camera-server`
beside it. The radio comes first: if cameras.py does not start, the radio plays and says so. `radio on` again starts only what is missing.
`run/` holds cameras.py's schedule and waiting photos (`cameras_state.json`, `photos*`): keep them when the radio's folder is replaced.

`live_source.sh FEED W H PAN` is called with the size of the tile (636 456 or 636 224, alone 1280 460). During a change of layout the same feed runs twice
for a few seconds, in two sizes.

## Program behaviour (facts about VRChat from official docs unless marked)
- OSC to 127.0.0.1:9000: `/usercamera/Mode` int (0 off, 1 photo, 2 stream), `/usercamera/Streaming` bool, `/usercamera/Pose` 6 floats (x,y,z metres, left-handed Y up; euler degrees
  x pitch down+, y yaw right+, z roll; order ZXY), `/usercamera/Zoom` 20..150, `/usercamera/SmoothMovement` bool, `/usercamera/SmoothingStrength` 0.1..10, `/usercamera/Capture`,
  `/usercamera/LookAtMe` bool, `/usercamera/Flying`, `/usercamera/ShowUIInCamera` bool, `/usercamera/AutoLevelRoll`. VRChat reports back on 9001 (Pose only when it changes).
  Uncertain: whether the camera must be opened by hand first, whether it all works in VR, whether Pose writes are clamped (treat 5 m from the start pose as the limit).
  Send changes at most 20 times a second; sending Zoom fast can desync VRChat. Port 9001 may be taken by another OSC app: then use OSCQuery (mDNS) or work without read-back.
- Picture: VRChat's Stream camera is a Spout sender (named like `VRCSender1`, but list the senders). Fallback: capture the VRChat window (Windows Graphics Capture).
- Sound: process loopback of VRChat.exe only (crate `wasapi`), so Discord and music players are never sent. The person's own microphone is not part of it.
- The room plays our radio through a video player, seconds late. Sent back to us it would echo. The operator must mute the world's video player for themselves; the
  program explains this and warns when it hears music (`music_warning`).
- People in the instance may be heard and seen by everyone watching. The program must say so before the first send and ask the operator to tell their instance.
