# Where radio-screen differs from design/ and why

## Movement
- Layers move at whole or quarter pixels per frame, so nothing judders: ridge 3.75, hill 7.5, clouds 30, train 120, bridge 60 px/s.
- Posts: 5, 7 or 9 px per frame (150, 210, 270 px/s), chosen by length, with one faster step when many wait.
- Every spectrum bar has its own automatic gain between its usual low and high level, rises in 20 ms, falls in 170 ms, and uses up to 34 px.
- The glow of the moon follows the bass. The stripe that runs along the train on a beat is peach.
- Streamers ease out, tumble and start at slightly different times. They fade towards the title instead of being cut there.
- Halo on the middle windows is weaker than drawn; at full strength it looked like stains.

## Picture
- Layers are rendered at four times the size and reduced, for smooth edges (assets/build_layers.py runs design/make_layers.py).
- 2027 and the numerals 10 to 1 stand in front of the landmark (coordinator's correction). 2027 has an extra melon ring and sits at x 1022.
- A new song or page fades out before the next fades in. A crossfade put two texts on top of each other.
- Titles: two lines down to 50 px, then three lines from 50 to 44 px, then pages of 8 s. Nothing is cut.
- During a live DJ set the station gives no length: the strip shows the elapsed time, a line that ticks once a second, and LIVE.
- A silent station shows "still travelling…" in place of the spectrum, with sleepy lights in the train.
- The font has no emoji: eight small drawings stand for the common ones. Scripts it lacks become □.

## Live camera
- The picture is the middle of a 1280x720 camera (rows 130 to 589), cropped by live_source.sh, never squashed.
- The lower panel changes first, then the doors close, so the title is always readable somewhere. The doors have two window panes.
- A child has 20 s for its first picture, not 12: live_source.sh looks at the stream twice before it decodes.
- The echo canceller turns a feed down until it knows the delay. The level control does not work against that, and boosts less
  when most of what it hears was our own radio.

- An "off" must stand 2.5 s, a camera stays at least 8 s, the landscape at least 10 s. The source runs on for 60 s after closing.

## Sound
- The live window is heard only from 60 s before to 45 s after the ten big midnights (run/live_sound: midnight, on, off).
- Voices come 3 dB closer from 4 to 19 s after our midnight, not during our countdown: the crowd's own countdown and cheer reach us
  about 7 s after our bell. The music keeps its level.
- ENGINE.md replaces the levels of SOUNDS.md. The voice is 10.5 dB below the music, not 10, because it rings on top of the bell.
  The sum of our sounds is held near 9 dB below it: measured 9.1 to 9.3 at the loudest moment (the bell is at 10.2).
- Tokyo (148 Hz) and Atlantic (124 Hz) carry more upper partials: headsets give back little below 200 Hz.
- Crackle sits around 3 kHz instead of 1.3 kHz. At 17 dB below the music it is still only heard in quieter moments.
- Thumps come in three pitches and crackle in six variants made beforehand, instead of a seed per shell.
- The limiter acts on what we add. Peaks of the music itself are left as the station sends them.

## Added
- Lead: 5.7 s (measured), run/lead changes it by 0.15 s per second, never within 95 s of a midnight.

## The sign before and after the trip (the owner's wish, 27 December)
- The Japanese name and "Night Train" are gone. Before the trip: FIRST STOP, Kiritimati, DEPARTS IN with the time left ("3d 21h 04m", on the last
  day "23:59:59"), listeners in the companion slot. From 59:59 on it is the usual NEXT STOP sign, which used to come only 60 s before.
- NOW PLAYING is gone with ON AIR; a new song still runs through the train.
- Beside a camera there is no room for the played time as well: the strip shows listeners and the countdown.
- After the sunrise: HAPPY NEW YEAR, 2027, LISTENERS.

## Party wall
- From one camera to three or four the full doors go directly to the final layout, without the layouts between. That saves decoders.
- A tile that is taken off because it is lost, a change from or to one camera, and a change of the main room next to others that change too use the
  doors the text asks for; a change in one column only uses that column's doors.
- No change of layout from 13 s before a midnight (10 s plus the time the doors need).
- The second lane of posts glides to its lower place in 0.6 s.
- At a midnight on the wall a wish is shown at baseline 229 as designed, and covers the lower half of the names in the upper row for 2 s.
- GROUP PHOTO stands where the name of the lower left camera is, during its last ten seconds.
- How many cameras fit is decided from the measured load, see load.rs: 1.8 cores for the whole broadcast, 1.65 from 150 s to 60 s before a midnight.
  During the last minute and the arrival only late frames or a full machine take a camera away, and none comes back.
- The clocks of London and Halifax stand at five to twelve and reach twelve during the last minute.

## The hint "Start a post with wish:"
- Over a single camera it shows for 12 s in every 3 minutes, over the landscape for 20 s in every 2 minutes, by the show clock, so a restart changes nothing.
  Never within a minute of a midnight, nor during a countdown, photo or wish. Around a midnight one showing in the landscape drops out. On the wall it stays.

## When the station is lost
- Tries after 2, 4 and then every 8 s during the first 10 minutes, later up to every 20 s. Only 10 s of steady sound (above -60 dBFS, no pause over 2 s)
  start this over; a connection that drops earlier or sends only silence does not.
