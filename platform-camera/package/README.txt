PLATFORM CAMERA
Shows your VRChat instance live on the New Year radio screen. Windows 10 or 11, VRChat on PC. No account, no key, no AI needed.

START
1. Right-click the zip, "Extract All". Keep all files together in one folder.
2. Open PlatformCamera.exe. Windows will say "Windows protected your PC": the program is not signed, because a
   signature costs money and we are not a company. Do not just trust it: compare the SHA-256 sum of the zip with the
   one in the thread (PowerShell: Get-FileHash PlatformCamera.zip), read the source code, or build it yourself.
   If you are happy with it: "More info", then "Run anyway". If not, do not run it.
3. Write your name and a name for your instance, press ASK TO JOIN and read the page. You get a code such as
   NEON-OWL-42. Post this code in the thread and wait until the director accepts it. The program tells you.
4. In VRChat: Action Menu > Options > OSC > Enabled. Open the camera and choose "Stream".
5. When the list on the right is ticked, press START SENDING. The big sign says OFF, READY, NEXT or ON AIR.

WHO FILMS
Gentle or Party: the program drives your VRChat camera and films the whole crowd from fixed places. Stand in the
middle of the crowd, face the stage, press MARK. It keeps within 18 m of that spot; your thumbsticks stay yours.
STOP NOW ends it at once. When a wall is in the way it looks for another place, and viewers see a card meanwhile.
I hold it: the program only sends the picture and controls nothing.

PRIVATE INSTANCES
When you join an invite or invite+ instance, the camera stops by itself, before anything from there is sent.
You can start it again with "Send anyway", for that one instance only, if everyone there knows.

PASSENGERS
The radio screen shows how many people ride along in all instances. Once you are accepted, the program counts the people in
your instance while the radio plays there, also when you do not film. For that it reads VRChat's own log on your PC.
Only the number is sent, never a name. To switch it off, press COUNT under the preview. If it cannot count, switch on
Logging in VRChat's settings.

BE FAIR
Everybody in your instance may be seen by anyone watching, and recorded. Tell them; the program has a line to copy.
Sound is off until you switch it on. Then all voices in VRChat are sent, and you should mute the world's video player
for yourself. Never sent: names of the people around you, your microphone, Discord, other windows, files.

STOP
Press STOP SENDING, or right-click the lamp next to the clock, or close the program.
If VRChat closes, sending stops by itself. The passengers are counted until you switch that off or close the program.

GOOD TO KNOW
It writes only to %APPDATA%\PlatformCamera (settings, your encrypted key, log.txt without secrets). No autostart, no
updates, no usage statistics, no admin rights. To remove everything: press Leave, then delete this folder and that one.

AI (YOU DO NOT NEED IT)
A vision AI can pick the shots. It is off at every start, sees a small still picture now and then, and can do nothing
else. The preview always says who is looking now. See "Advanced":
- My own AI, key: your own API key, with a spending limit; or a model on your PC, then no picture leaves it.
- My own AI, my AI app: Claude Code, Codex or another app that speaks MCP, with the plan you already have. The program
  shows the line that connects it (once) and the sentence to tell it. You start and stop it in that app; this program
  never starts it, logs in or sets it up. The pictures go to that app's company, the app may keep them on your PC, and
  every look uses up your plan's limits. Check your plan's rules, above all before you let it film for hours. A small
  model and a fresh conversation every hour make it last longer.
- From the host: if the host offers it. The pictures go through the host's server to Anthropic, and the host pays.
If the host's AI runs out, the normal camera goes on, or a stand-in that you chose and agreed to before.
To disconnect your app: claude mcp remove platform-camera, or codex mcp remove platform-camera.
