# Protocol between the program and the server
The server is reached by HTTPS; the video goes to the RTSP address it names.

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
Other answers: 400 bad field (`error` says which), 426 the program is too old (see "Version"), 403 the owner takes no requests at the moment, 409 this key was refused or removed, 413 body over 2 KB,
429 too often (10 tries a minute per address, 3 open requests per address, 60 in all): wait a minute. `error` is a short sentence
that says which of the three; show it.
Until accepted a key can send nothing: `/cam/api/*` answers 401 and the video server refuses it.
**When a guest's ticket gets 401** (from us, or RTSP says unauthorized): ask `GET /cam/join/CODE` once. `accepted`: try again in 5 s
(the video server learns new keys up to 5 s later). Otherwise stop sending and show the message.

## Program to server with a ticket, HTTPS JSON, header `Authorization: Ticket N-KEY`
- `POST /cam/api/hello` `{"instance":str<=40,"operator":str<=24,"version":str<=20}` ->
  `{"n":3,"rtsp":"rtsp://HOST:554/cam/3","user":"cam3","video":{"w":1280,"h":720,"fps":30,"kbps":3000}}`
- `POST /cam/api/beat` every 2 s: `{"state":"idle|sending|error","fps":float,"kbps":int,"audio_db":float,"music_warning":bool}` ->
  `{"tally":"off|ready|next|live","message":str,"midnight":{"name":str,"in":seconds}|null,"take_photo":int}`; `take_photo` rises by one each time the director asks for a photo.
  Also `"preview":bool`: send previews only while it is true (or missing). Nobody looks most of the time, and normally the server makes its own
  With `aboard` and `ride` it also carries the number of people in the instance, see "Passengers"; with `pause` and `place` what "Private instances" says
- `PUT /cam/api/preview` JPEG 320x180, at most 40 KB, every 4 s while sending and `preview` is not false. Only a stand-in, marked as unchecked on the page:
  the server takes single key frames from the video itself, because a preview made by the guest could show something else than the video
- `PUT /cam/api/photo?caption=` JPEG or PNG at most 6 MB -> waits for the director's approval, then becomes a postcard
- For somebody who joined, `operator` is ignored: the name the owner accepted stays. `instance` may change, and may be empty. From 1.0.0-beta.4 on it is the world's
  name and the instance's number from VRChat's log (`Test Bar #48213`), unless the person typed another one; the same goes for `place` in `/cam/join`
- From 1.0.0-beta.4 on a `message` that begins with `/cam ` is an order for the auto camera and is not shown: `back`, `faces`, `left`, `right`, `side`, `rise` (the next
  shot; `in` or `out` behind it, or alone, for nearer or wider), `stop`, `go` (only after `stop`), `glide N` (seconds of movement per shot without VRC+, 0 to 99). It counts once, when the
  message changes: a number at the end repeats it (`/cam faces 2`). Only while the person sends and lets the program film; what stood there before counts for nothing.
  Older programs show it as a text
- A picture should have a key frame at least every 2 s. More than 12 Mbit/s for 10 s switches the ticket off
- 401 wrong ticket, 403 ticket switched off by the director (ask `hello` every 10 s; when it is back on, the person presses START again),
  413 too big, 429 too often or enough photos waiting: `error` says it in a sentence
- When the server program restarts, or a key changes, a running video stream is cut once. Connect again after a second

## Version
The server takes part only with programs of version 1.0.0-beta.2 or newer, because older ones do not stop in private instances. `version` in `hello` and `program` in
`/cam/join` are `X.Y.Z` or `X.Y.Z-beta.N`, nothing else. The very first program called itself plain `1.0.0`, therefore that one is refused too and the version after the betas must be `1.0.1`. Everything older or unreadable gets 426 (from `/cam/join` 400, the only code for which beta 1 shows the sentence) and one sentence in `error`: show it, stop sending, ask `hello` again later.
A program that finds no `passengers` in the answer to `hello` has an older server before it: it says so and does nothing else.

## Private instances
The program watches VRChat's log and stops by itself, before anything is sent from there, when the person joins an invite or invite+ instance, or one of a kind it does not
know. That happens on the guest's PC; the server only hears that it is so.
- `"pause":true` in `beat`: stopped by the program, or the person is changing instance. It is sent at once, not only every 2 s, and stays in every `beat` until the person
  starts again. Which of the two it is, and why, is not told. The server treats the `state` as idle, takes the camera off the screen in that moment, keeps no
  preview, refuses photos (409) and does not take it back before it sends again
- `"place"`, only while a picture is sent: `public`, `group public`, `group+`, `group`, `friends+`, `friends`, `invite+`, `invite`, `unknown` (a new kind), `unseen` (the log cannot be
  read, so the program cannot notice private instances). The first eight are VRChat's kinds. With `invite`, `invite+` and `unknown` the person has said that everybody
  there knows about it; the director's page says "Sends from a private instance". Other words are ignored
- Never sent: the id of the instance, its owner or its group. A private instance is not named either: `instance` stays as it was, or is "Private instance" when the person sends anyway

## Passengers
One program per instance is enough to count everybody in it. Only the number leaves the PC, never a name, an id or the name of the instance.
- The answers to `hello` and to every `beat` have `"passengers":{"key":str,"host":str}`.
  `host` is the address of the radio. `key` is made by the server at every start and kept only in memory: always use the one from the latest answer
- In `beat`: `"aboard":0..100` (whole number) and `"ride":16 characters 0-9a-f`, the first 16 of HMAC-SHA256(`key` as the ASCII characters it was sent in, the full instance id
  as in VRChat's log, world included, UTF-8) in hex. So two programs in one instance send the same `ride`, and nobody can read from it which instance it is
- `"aboard":null`: there is no number (VRChat is closed, the radio was not opened in this instance, the person switched it off). It takes the last number back at once.
  A `beat` without `aboard`: nothing new, for example while the program is still reading. The last number stays until it is too old
- Count only while a video link of `host` was opened in this instance. Other videos later do not end that, going to another instance does
- It works in every `state`, also without sending a picture, and while paused. The director's page shows no number at a paused camera; it is only in the sum
- The server adds up: for each `ride` the highest number not older than 15 s, or else the last one until it is 45 s old. One camera has one number, so it can never add more than 100.
  Anything that is not such a number counts as null. The number in the first `beat` after a start of the server is ignored, because it was scrambled with the old key.
  The director can leave a camera out of the sum (`POST /cam/api/camera` `{"n":3,"counts":false}`)

**For the screen**, `run/passengers.json`, replaced as a whole, at most every 2 s and at least about every 10 s:
`{"aboard":84,"instances":3,"peak":112,"total_rides":5,"at":unix seconds}`. Missing or `at` older than 60 s: show nothing about passengers.
- `instances`: with at least one person now. `peak`: the highest `aboard`, survives a restart and starts anew at 2026-12-31 09:00 UTC
- `total_rides`: how many different instances had a camera for a minute or longer, since the last start of the server or 09:00 UTC, whichever was later. It cannot survive a
  restart, because a new key gives every instance a new code
- After a start the server waits 15 s before it writes, while the programs come back; the old file stays until then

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
