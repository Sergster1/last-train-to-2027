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
