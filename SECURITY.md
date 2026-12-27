# Security

What is stored, what a guest's program sends and what guests can do: [camera-server/SECURITY.md](camera-server/SECURITY.md).

**If you connect your own AI app** to Platform Camera, the two talk through a Windows pipe that only your own Windows account can open. The app can
only choose camera moves and receive small still pictures, and only while you send, the auto camera is on and you have allowed it. The pictures go to
that app's company, and the app may keep copies on your PC.

**Found a problem?** Use "Report a vulnerability" on the Security tab of this repository. If that button is missing, open an issue that only says you
found something, without details. Please do not post details in a thread.

This is a hobby project for one night a year. There is no promise of support, but reports are read.
