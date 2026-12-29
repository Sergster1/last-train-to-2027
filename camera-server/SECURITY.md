# Security, in plain words

**What the server keeps**
- For everybody who asks to join: the name, place and note they typed, the code, the time, the version of their program, and a sha256 hash of their key.
  When a request is refused, runs out after 48 hours, or the person leaves, the texts are deleted; only the code and the hash stay for two more days.
- For cameras in use also the instance name, the caption and the owner's settings. Photos wait in a folder until the owner decides. Approved ones are
  drawn again without their metadata, and the last 60 are kept. Video and sound are passed on, never recorded.
- For AI paid by the host: how much each guest has used, under the hash of their key.
- The number of people in the instance of each camera, only in memory, and their sum in a file for the screen. Which instance it is arrives scrambled with a key that
  the server makes at every start and never writes down; neither the key nor the scrambled code is logged or shown on the page. No names or user ids ever arrive.
- While a camera sends, the kind of instance it is in (one word such as "friends+"), only in memory, so that the owner's page can say "Sends from a private instance".
- No internet addresses on disk. They are only held in memory, to limit how often somebody may ask.
- The owner's own keys and hand-made tickets are in one file that only the owner's user can read.

**What a guest's program sends**
- The picture of VRChat's camera and the sound of VRChat, only while the guest has pressed send; the texts above; frame rate, bit rate and loudness;
  photos when the guest or the owner asks for one. Also without sending a picture, unless the guest switched it off: how many people are in the instance. The program stops by itself when the guest joins a private (invite) instance; the server then hears only that it is paused, takes it off the screen
  at once and keeps no picture of it. The guest can overrule that for one instance. The key is made on the guest's PC; the server gets its hash when asking to join, and the key itself as the login after that.
- Everything except the video goes over HTTPS. **The video (RTSP) and its login are not encrypted**: somebody on the same network or on the way could read them
  and send video as that camera, until the owner throws it out. A camera that the owner has
  not approved yet cannot get on air that way. One that is approved already can, because the approval belongs to the key.

**What a guest can do**: ask, see the answer to their own request, leave, and once accepted send video, sound and photos as their own camera number.

**What a guest cannot do**: go on air (only the owner can, by approving the camera once or by taking it by hand), watch or replace other cameras, see other guests, send anything before being accepted, change the name
the owner accepted, or put text on the screen. The code in the thread is not a password; knowing it gives nothing. Previews on the owner's page are taken
from the real video; a preview that only the guest's program sent is marked "not checked".

**What this cannot prevent**: somebody can change their own program so that it does not stop in private instances or says nothing about it. A guest can claim a wrong number of passengers, at most 100; the owner can leave a camera out of the sum. An accepted guest can change what their camera shows at any moment, also on air. The owner has HIDE NOW on every camera, an OFF AIR button, and can throw anybody
out, which cuts the stream at once. What has already gone out cannot be called back: viewers still see it for as long as the stream's own delay. A large flood from many addresses can block new requests; the owner can close the door and refuse all that wait.

**The automatic director**
- **A camera nobody approved is never shown by it.** The owner approves each camera once. The page allows that only while the server's own picture of that camera is on
  the screen in front of the owner, and the server checks the same again: a picture it took itself, at most 60 s old, from a camera that is switched on. The approval belongs to the
  guest's key, not to the number: a new owner of a number starts without one, and an approval pressed for the one before is refused.
- **HIDE NOW, a pause in a private instance, a ticket switched off and "Throw out"** write the camera on a list of doors to shut, in the same moment. HIDE also
  takes the approval away. The screen shuts that door in about 0.3 s and never opens it while the camera is on the list. A pause does not take the approval away.
- **No guest's camera goes on a screen that cannot do that**, not by itself, not by hand and not by schedule. If the screen is exchanged for an older one, all of them go off.
- After a crash or restart approvals, hidden cameras and the list are still there. If the file with them cannot be read, nobody is approved. If the automatic has a fault, the
  screen goes empty for 5 s, and it starts again with the same approvals. If the disk is full, the screen's file is removed, which also means nobody.
- To notice black or frozen pictures the server looks at approved cameras also while nobody has the page open: one small picture about every 30 s, in memory only.
  It keeps the last picture and the same in 64x36 grey dots, and forgets both at a pause.
- The buttons (`POST /cam/api/auto`) need the director's key in a header that only the page knows. There is no cookie, so another page the owner has open cannot press them. A guest's
  ticket is refused. Requests are limited in size and in number per address. The answer and the state hold a short code per camera (12 characters of a second hash), not the key's hash.
- What the automatic writes to the log says "Camera 3", never a name or a key. Its part of the state file holds the short codes, minutes shown and, while a camera
  is on the screen, its caption, as the screen's own file does.
- What this does not stop: an approved guest can point the camera at something else later. Then it needs HIDE NOW.

**AI paid by the host (optional)**
- The host's API key is in one file on the server that only the service's user can read. It is not in the page, the logs, error messages or this code, and no
  guest's program ever gets it. Without the file the feature does not exist.
- Only guests the owner switched on can use it, one small picture every 8 seconds, only inside the time window. The server writes the whole request itself
  and returns only four words from fixed lists and one yes or no, so it cannot be used to ask the model anything else. Metadata is cut out of the picture first.
- Those pictures go to Anthropic. The server does not store them.
- There is a limit for the evening and one per guest. The highest possible price is written down before each request; if the account book cannot be read or
  written, nothing is asked. One button on the page stops all of it.
- What remains: whoever gets into the server as the service's user, or as root, can read the key. **So use a separate key in its own workspace of the Claude
  Console, with a spend limit on that workspace.** That is a second lock which does not depend on this program. Delete the key after the event.
  Keep the files `ai_key` and `ai_ledger.json` out of copies and backups of the folder.

**Found a problem?** Please do not post it in the thread. Use "Report a vulnerability" on the Security tab of this repository. If that button is missing, open an
issue that only says you found something, without details.
