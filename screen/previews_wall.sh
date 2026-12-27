#!/bin/bash
# The party wall previews. Run it through pin.ps1. Each is rendered from the landscape on and then cut to the part that matters;
# the long version stays in target/ and is overwritten by the next one.
cd "$(dirname "$0")"
w() { # name, start, seconds to skip, seconds to keep
  ./render.sh ../screen/target/long "$2" $(($3 + $4)) --script "../preview/$1.jsonl" --live-test </dev/null
  ffmpeg -hide_banner -loglevel error -y -ss "$3" -i target/long.mp4 -c:v libx264 -preset superfast -crf 20 -threads 4 -c:a copy "../preview/$1.mp4" </dev/null
}
w wall_2 2026-12-31T23:33:00Z 6 5
w wall_3 2026-12-31T23:33:00Z 6 5
w wall_4 2026-12-31T23:33:00Z 6 5
w wall 2026-12-31T23:33:00Z 6 84
w wall_dying 2026-12-31T23:33:00Z 9 18
w wall_midnight 2026-12-31T23:59:30Z 10 45
