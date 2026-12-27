# Security, in plain words

**What the server keeps**
- For everybody who asks to join: the name, place and note they typed, the code, the time, the version of their program, and a sha256 hash of their key.
  When a request is refused, runs out after 48 hours, or the person leaves, the texts are deleted; only the code and the hash stay for two more days.
- For cameras in use also the instance name, the caption and the owner's settings. Photos wait in a folder until the owner decides. Approved ones are
  drawn again without their metadata, and the last 60 are kept. Video and sound are passed on, never recorded.
- For AI paid by the host: how much each guest has used, under the hash of their key.
- No internet addresses on disk. They are only held in memory, to limit how often somebody may ask.
- The owner's own keys and hand-made tickets are in one file that only the owner's user can read.

**What a guest's program sends**
- The picture of VRChat's camera and the sound of VRChat, only while the guest has pressed send; the texts above; frame rate, bit rate and loudness;
  photos when the guest or the owner asks for one. The key is made on the guest's PC; the server gets its hash when asking to join, and the key itself as the login after that.
- Everything except the video goes over HTTPS. **The video (RTSP) and its login are not encrypted**: somebody on the same network or on the way could read them
  and send video as that camera, until the owner throws it out. They could not get on air by themselves.

**What a guest can do**: ask, see the answer to their own request, leave, and once accepted send video, sound and photos as their own camera number.

**What a guest cannot do**: go on air (only the owner can), watch or replace other cameras, see other guests, send anything before being accepted, change the name
the owner accepted, or put text on the screen. The code in the thread is not a password; knowing it gives nothing. Previews on the owner's page are taken
from the real video; a preview that only the guest's program sent is marked "not checked".

**What this cannot prevent**: an accepted guest can change what their camera shows at any moment, also on air. The owner has an OFF AIR button and can throw anybody
out, which cuts the stream at once. A large flood from many addresses can block new requests; the owner can close the door and refuse all that wait.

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
