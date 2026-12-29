PLATFORM CAMERA
Shows your VRChat instance live on the New Year radio screen. Windows 10 or 11, VRChat on PC. No account, no key, no AI needed.

START
1. Right-click PlatformCamera.zip, "Extract All".
2. Open PlatformCamera.exe in the new folder. Windows warns because the program is not signed: "More info", then "Run anyway".
3. Type your name, press ASK TO JOIN, read the short page, press OK, ASK TO JOIN.
4. Your code is copied by itself. Paste it to the host, where you got this program from (thread or DM), and wait for
   YOU ARE IN.
5. In VRChat, in any instance except invite and invite+ (there the program stops by itself): press START SENDING, then take
   out your camera (Action Menu > Tools > Camera). The program does the rest and films the crowd. If it asks for OSC:
   Action Menu > Options > OSC > Enabled.
6. The big word tells you: READY the host sees you, ON AIR everyone does.
   To end it: STOP SENDING stops at once. If you close the window, it asks first; without an answer it stops after
   15 seconds.

=============================================== DETAILS ===============================================

IS IT SAFE?
The program is not signed, because a signature costs money. Do not just trust it: compare the SHA-256 sum of the zip with
the one on the page you got it from (PowerShell: Get-FileHash PlatformCamera.zip).
Licence: see LICENSE.txt.

THE CAMERA
THE PROGRAM FILMS: it films the whole crowd from places around you. With VRC+ the camera flies, up to 18 m away. Without VRC+
it is put to a new place for every shot, up to 10 m away, and zooms slowly; your thumbsticks may miss a fifth of a second then.
If VRChat does not allow even that, it stays where you put it and only zooms: hang it so that it sees the crowd.
YOU HOLD IT: you move the camera, the program only sends its picture. HOLD STILL: the camera stops moving, the picture is
still sent. Only STOP SENDING ends that.
"Send a photo to the host" sends one still picture; the host decides whether to show it.
The middle is where you stand, without VRC+ where your camera hangs when it begins: "Set the middle here" changes it.
When a wall is in the way it looks for another place, and viewers see a card meanwhile.
The host can choose the next shot or hold the camera still. Your own HOLD STILL and YOU HOLD IT always win.
To stop being filmed press STOP SENDING. Do not rely on putting the camera away: VRChat goes on sharing its picture, and the
program can only leave it out when VRChat tells it that the camera is closed.
If it says "Move your camera a little": take the camera in your hand in VRChat once and let go.
Without OSC: take out the camera, choose Stream, switch on "Spout Stream" there, and move it yourself.

X AND THE LAMP
X asks while you are being sent: stop and close, or keep sending in the background. After 15 seconds without an answer it
stops sending, and the window stays. In the background a round lamp next to the
clock shows how it is: click it to open the window, right-click it to stop.

PRIVATE INSTANCES
When you join an invite or invite+ instance, the program stops sending by itself, before a picture or sound from there leaves your PC.
The number of people is still sent while the radio plays there; COUNT (More...) switches that off.
You can start it again with "Send anyway", for that one instance only, if everyone there knows.

PASSENGERS
The radio screen shows how many people ride along in all instances. Once you are accepted, the program counts the people in
your instance while the radio plays there, also when you do not film. For that it reads VRChat's own log on your PC.
Only the number and a scrambled code of the instance are sent, never anybody's name. To switch it off: More..., COUNT. If it cannot count: VRChat's
Settings > Debug > Logging: Full, then start VRChat again.

BE FAIR
Everybody in your instance may be seen by anyone watching, and recorded. Tell them: "Copy the heads-up for your
friends", above START SENDING and behind More..., gives you a line for VRChat's chat.
The host gets your nickname, the world's name and the instance number; type another name on the plate if you like.
Sound is off until you switch it on (More...). Then all voices in VRChat are sent, and you should mute the world's video player
for yourself. Never sent: names of the people around you, your microphone, Discord, other windows, files.

STOP
Press STOP SENDING, or right-click the lamp next to the clock, or close the window and choose STOP AND CLOSE.
If VRChat closes, sending stops by itself. The passengers are counted until you switch that off or close the program.

GOOD TO KNOW
It writes only to %APPDATA%\PlatformCamera (settings, your encrypted key, log.txt without secrets). No autostart, no
updates, no usage statistics, no admin rights. To remove everything: More..., Leave for good, then delete this folder and that one.

AI (YOU DO NOT NEED IT)
A vision AI can pick the shots. It is off at every start, sees a small still picture now and then, and can do nothing
else. The preview always says who is looking now. See "More...":
- My own AI, key: your own API key, with a spending limit; or a model on your PC, then no picture leaves it.
- My own AI, my AI app: Claude Code, Codex or another app that speaks MCP, with the plan you already have. The program
  shows the line that connects it (once) and the sentence to tell it. You start and stop it in that app; this program
  never starts it, logs in or sets it up. The pictures go to that app's company, the app may keep them on your PC, and
  every look uses up your plan's limits. Check your plan's rules, above all before you let it film for hours. A small
  model and a fresh conversation every hour make it last longer.
- From the host: if the host offers it, the program asks you once. The pictures go through the host's server to Anthropic, and the host pays.
If the host's AI runs out, the normal camera goes on, or a stand-in that you chose and agreed to before.
To disconnect your app: claude mcp remove platform-camera, or codex mcp remove platform-camera.
