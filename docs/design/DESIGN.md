# One stop till sunrise

The last train of 2026 carries the same song west through 37 local midnights. Watch the platform board count down, then look up as the moon becomes the clock and the town answers with fireworks. At Pago Pago the moon turns into the morning sun.

## Render contract

1280 × 720, square pixels, 30 fps. Coordinates start top left, text y is the baseline. Use source-over RGBA unless specified. Run python make_layers.py then python mock.py here. The mocks use sample metadata, spectrum and independently selected scroll phases. They are design stills. Use UTC presentation time for playback, compensating for known stream latency. Use seconds since 2026-12-31 10:00 UTC for t, positive modulo even before departure. All ramps use smoothstep u²(3−2u) with u clamped 0…1. Signals normalized 0…1 with exponential attack 80 ms, release 350 ms. No signal means zero.

### Stack, back first

PNG names omit extension. Each moving strip draws at x = −floor(speed × t mod 1920) and x+1920, clipped. Speed in pixels/s leftwards. No vertical camera motion. The destination silhouette holds still between station changes.

| Asset or primitive | Size | Origin | Motion or modulation |
|---|---|---|---|
| night or dawn |1280×720|0,0|opaque copy, blend only in E |
| stars |41 dots 5×5|x730…1278 y95…319|seed 9 as in mock, every sixth has 14×16 diamond rays, opacity .65 + .2 sin(t + index) + .15 treble, lilac dots and cream rays |
| night_moon or dawn_moon |282×282|884,123|fixed except E, veil below |
| cloud |1920×94|0,219|3 |
| C numeral or D shells |clip x730…1279 y87…400|see cues|clock |
| ridge |1920×128|0,332|8 |
| hill |1920×83|0,377|22 |
| place_<scene> |420×300|860,160|stop key from JSON, transition below |
| shade |840×450|0,0|fixed, protects type |
| train |954×59|−floor(116t mod 954),401|repeat every 954 px across entire frame |
| halo |64×64|center on each car at train x+79+159j,426 for j=0…5|add at .12 + .28 bass + .16 beat, clip below y400 |
| bridge |1920×60|0,442|64 |
| plinth |1280×221|0,499|solid #0C1026 |
| metadata, comments, board |below|fixed except posts and spectrum|always in front |

Crop hidden rows, cache text and sign, use opaque fills and preblend the two skies at 4 Hz during dawn. Moving strips together touch under 0.51 screen per frame. Cache the moon veil. Reuse spark masks. No full-frame bloom or noise. If over budget drop halos first, then halve star updates. Profile on target hardware.

### Through the window

Read scene directly from the focused record. Sydney Opera House sails, Tokyo Tower, Singapore’s rooftop park, Bangkok temple spires, Eiffel Tower, London clock tower, Halifax Town Clock, Empire State Building, Willis Tower and Seattle Space Needle mark the ten big stops. Small scenes are coast, desert, islands and mountains. These are stylized travel motifs. A cycles the four small scenes in that order every 180 s using floor(t/180) modulo 4. Preload islands at first −64 s. At each board handoff, over 4 s move outgoing x860→710 with opacity 1→0 during seconds 0…2, incoming x1280→860 with opacity 0→1 during seconds 1…4, including consecutive equal keys. Clip at x730. Hold islands throughout E.

Treat each six-car repeat as 42 meters. Window j=0…41 starts at train x + 159 floor(j/7) + 9 + 20(j mod 7). Fill 15 px wide upwards from y434 by round(5+14×band[floor(32j/42)]) px. Alternate mint and cream cars. With each rising beat above .6 (minimum interval .32 s), send a melon stripe along the train from right to left. At age a seconds its center is 1330−1850a, half-width 120, opacity .8 times triangular falloff, y442…446. Add car halos as in stack. Bass raises the entire bright window fill by up to 4 px of extra height, capped at 19. In A/B each new track ID starts a 2.4 s wave. At .14 s intervals from left to right, each visible car plus two entering cars turns all windows gold #FFCA78 for .45 s with .12 s ramps. Lock to car IDs at trigger. For the same 2.4 s replace left board header with NOW PLAYING in A, keep the countdown unchanged in B. Never trigger on metadata spelling corrections.

### Type and color

Use font.otf throughout. Cream #FFF1D7, melon #FF9878, mint #76E2D1, navy #10142B, lilac #C1C0DE. A/B night #191B38 to #AE5679, peach disc #FFE0A3 to #F46A68, mint board strip. C/D use melon strip, same sky. Big D adds #3A1743 at 126/255 on the disc only. E mint strip and dawn #302957 to #FFAC85, sun #FFF4C6 to #FFC28A. Metadata colors never change.

| Text | x,y | px | max width | color |
|---|---|---|---|---|
| R/a/dio plain type |48,157|42|180|melon|
| DJ plus two spaces and name |241,155|31|214|lilac|
| title upper |45,253|64|682|cream|
| title lower |46,331|61|686|cream|
| artist |49,383|37|665|melon|

Measure advance and ink. Prefer a Japanese/Latin boundary when both parts fit, otherwise wrap greedily at legal Japanese breaks or spaces, then whole graphemes. One line uses lower slot. Reduce both title sizes together up to 10 px before ellipsizing line two. Artist and DJ floors 30 and 26 px then ellipsis. Hide missing fields including DJ prefix. Swap whole text atomically, no fades.

32 spectrum bars at x470+7j, center y143, width 4, radius 2, height round(5+21×band[j]). First floor(32×song fraction) melon, rest #635472. Unknown duration uses all melon.

### Flying posts

No backing strip. Baselines 43 and 94, size 40, white with 5 px navy outline including prefixes. /a/ prefix melon, /vrg/ mint, body offsets 96 and 132 px. Prefer top for /a/ and lower for /vrg/, lend idle lane after 3 s without queued home posts. Clip to y0…108. Deduplicate (board, number), keep FIFO within board, replace line breaks with spaces and otherwise preserve raw text. Cache glyph runs in 1024 px tiles. Enter x1280, speed 158 px/s left, next launch when preceding right edge passes x1184. Include prefix and award in measured width. At 150 posts/hour one lane supports 3696 px mean width. When oldest age exceeds 20 s ramp both lanes to 202 px/s in 2 s, reverse over 2 s when clear. Never truncate long posts or pause at midnight.

Count equal trailing decimal digits of the post number. For runs ≥2 append the repeated digits in brackets after a 24 px gap, 38 px gold with same outline. Trips or higher emit 8 gold 7 px sparks radially at 55 px/s over .6 s, fading linearly from the badge center as it crosses x640. Clip to lane. The first new /vrg/ post received at or after 00:00 UTC Jan 1 gets a gold [FIRST 2027] before its body, same style. Use server receipt order, exclude startup backlog, persist winner across restarts. UTC is the shared game clock.

### Platform board

Cream rounded rectangle x44…1235 y515…687 radius 20, colored strip y631…687 square top, bottom radius 18. Divider x879…882 y535…611 #C4BDAE. All type navy unless noted. Left header x76 baseline 548 size 22 width 745, place x73 baseline 613 size 58 width 745. Right header and figure right-aligned x1199/1202 baselines 548/614 sizes 22/64 width 300. Shrink place or figure 1 px at a time to fit. Center each timer digit in a fixed digit cell (the measured advance of “0”).

Route strip shows previous and following places with outward arrows at x74 left and x1203 right, baseline 669 size 25 width 290 each, shrink to fit. Use 2026 and 2027 beyond endpoints. Center 37 ticks j=0…36 at left x395+11j, width 7 y653…665, focused tick y649…669. Navy for midnight reached, white otherwise. Focus is next in B/C and current in D/E. Print one-based focus index NN / 37 at 820,668 size 23 width 106. Only the focused tick changes color at zero.

## Cue sheet

Use stops.json in order. First departure pre-roll starts 60 s before Kiritimati. At a seek reconstruct current state, skip past audio triggers. schedule.py checks the named zones and companions against local Python zoneinfo and verifies the distinct offsets, including quarter hours. The Eucla line is a dedication.

* A outside the run and its bookends. ON AIR over 夜行列車  /  Night Train, LISTENERS over comma-grouped count. Strip elapsed and duration MM:SS x76 and right x1201 baseline 669 size 25 width 100. Track x180…1098 y655…663 #51ADA9, navy played portion with radius 9 head at y659. Unknown time shows dashes and empty track. Continuous parallax, passing cars and spectrum.
* B from previous sign release until next −60. NEXT STOP over name, MIDNIGHT IN over ceiling of remaining seconds as MM:SS. At handoff replace sign text together. Never advance the dark ticks early.
* C −60…−58 change strip to melon. At −30 fade star opacity to half over 2 s. At −10…0 repeat the ceiling integer 10 through 1 in navy on the moon, above the landmark, centered x991 baseline 294 size 133 max width 180 with 5 px #FFE0A3 outline. Each integer scales from 94% to full over .16 s anchored at baseline. Chassis clicks at −3, −2, −1.
* D at 0 remove numeral, play bell, fill tick, show HAPPY NEW YEAR over name and LOCAL TIME over 00:00. Restore stars over 2 s. Print all also entries joined by centered dots, right aligned at 852,548 navy 25 px width 546, shrink to fit. Big stops ramp veil in over .45 s and out at +66…70. Eucla alone adds “A whole train just for you.” x274 baseline 606 size 29 width 560 #824541. Hold sign to +40 for small or +72 for big, return strip to mint during last 2 s. Then B or E.
* E after Pago Pago +40…50 blend to dawn, lower disc top from 123 to 175 and fade stars away. LAST STOP over Pago Pago and ALL 37 ARRIVED over 2027. All ticks navy. Hold through +150, reverse sky, disc and stars +150…160 then A.

### Firework choreography

Each tuple is center x,y, radius, spoke count, color. P=(873,209,109,26,melon), Q=(1160,193,94,25,mint), R=(1014,184,80,20,#FFFBD9), S=(792,323,52,14,cream), T=(868,221,65,16,cream). Big stops run 72 s. Fire P Q R S together at 0, 24, 48 and 66. In each intervening gap take rising beats above .6 from 3 s after volley until 3 s before next. Cycle P Q S R, minimum separation 1.5 s, force one after 3 s of silence. Scale these single radii by .85+.3×bass. Use shared event times for sound. Center cream 2027 at 1010,256 size 91 with 5 px navy outline, over the scenery from 0…70 with .4 s entrance and 2 s exit fades.

Across the full width, launch a second ring of streamers every 3 s through +66. Centers (22,189), (415,94), (728,365), (1237,137), (1160,426). Each emits 20 equally spaced 5×16 strokes cycling melon, mint, cream. At age a=0…2.7 use radius 104×min(1,a) and vertical drift 40a(a−1), fade over final .9 s. Clip to y0…498, excluding x36…722 y108…401. Composite below posts and year. Peak 270 moving particles including shell dots, plus 85 line segments. Ordinary stops T at 0, Q at 8, P at 18, T at 28. Eucla gets just T at 0 and 18, like a reply. No sound on repeats.

For age a in 0…2.8 s use u=1−(1−min(a,1))³. For each equally spaced angle θ choose radius r uniformly .76…1 times nominal, seeded by stop and burst. Point at fraction f is center + r f u (cos θ,sin θ) + (0,14 a² f²). Draw 4 px stroke from f=.46 to .81 in shell color and two 7 px spark.png dots at .94 cream and 1.11 shell color. Fade in over .12 s, fade out from 1.1 to 2.8. Center halo at full opacity through 1 s then fade to zero at 1.6. 

## F • The carriage window

Independent operator overlay lasting 20…1800 s. Keep the route clock running underneath. Center crop source x0…1279 y130…589 to screen y0…459 with one opaque copy. Mint sill y456…461. Visible picture before overlays is 63.3% of canvas. Ask camera operators to frame faces in the central 900×280. Never put unoutlined text directly on video. Skip hidden scenery and use the same flying posts over the live picture.

On open wait for decoded frames. At t0 switch lower panel and metadata atomically, retain landscape above with original metadata suppressed. Slide two navy train doors with 8 px mint leading edges apart from x640 to edges over .85 s, revealing video in the gap. Close in reverse, restoring full scenic layout at .85 then opening doors over scenery in .65 s. For handoff close over .55 s, swap caption and source at full cover, reopen over .55 s. Require incoming frame before closing. No simultaneous video blits. Posts and lower panel remain on top throughout. Fade instance audio in/out with door openness, see SOUNDS.md.

* Navy below sill. Caption navy rounded box x25…414 y390…447 radius 14, mint ● LIVE / operator name at 44,429 size 28 width 350. Ellipsize name. Station 29,504 melon 30 width 148, DJ 187,503 lilac 26 width 490. Cream title x28 baselines 558/611 size 44 width 656. Artist 30,666 melon 33 width 650. Same wrapping rules.
* Cream board x712…1257 y480…699 radius 17. State strip y640…699. Navy header 735,517 size 25 width 500, place 733,577 size 50 width 500, detail 735,619 size 26 width 490. Shrink to fit. Detail is MIDNIGHT IN, all companion places on arrival or Eucla note, ALL 37 ARRIVED in E. Strip index 735,683 size 32 width 200 and timer right 1231,687 size 48 width 280. A uses ON AIR, Night Train, LISTENERS, listener count and song elapsed respectively. E timer reads 2027.
* Last ten seconds use 140 px peach disc centered (1145,204), navy 88 px centered baseline 236. During D replace each volley with two edge shells at (20,213) and (1260,213), 24 cream spokes radius 122, singles alternate edges. Small stops use one edge at ordinary shell times. Clip y0…448, retain big streamers outside central x180…1100 y110…360. Move outlined 2027 to 1010,423. Keep caption above all effects.
* At .5 s stale, freeze last good frame and fade audio out over .2 s. At 1 s close doors over .55 s, reopen onto moving landscape with caption RECONNECTING and compact panel. After .5 s continuous good frames use handoff to recover. At 10 s stale exit F. Never expose decoder black or replay a midnight.

## Postcards

FIFO operator-approved stills in A/B only, ≥120 s between starts, at least 75 s until midnight. F preempts and requeues interrupted cards. Cream frame x746…1254 y111…456 radius 14, opaque 480×270 photo at 760,125, navy caption 766,436 size 29 width 468 ellipsized. Cache at display size. Move frame left from x1280 to 746 in .65 s, hold 9 s, reverse in .65 s. Above scenery, behind posts. The included club.png is an illustrated test source for both modes.
