#!/bin/bash
# render.sh NAME ISO_UTC SECONDS [extra radio-screen options]: one offline preview as MP4 (and PNGs when asked) in nye/preview.
set -e
here="$(cd "$(dirname "$0")" && pwd -W)"; out="$here/../preview"; name=$1; at=$2; secs=$3; shift 3
exe="$here/target/release/radio-screen.exe"
"$exe" --assets "$here/../assets" --offline --pcm "$here/../server/sample.pcm" --at "$at" --seconds "$secs" \
  --video-out - --audio-out "$out/$name.pcm.tmp" "$@" |
ffmpeg -hide_banner -loglevel error -y -f rawvideo -pix_fmt yuv420p -s 1280x720 -r 30 -color_range tv -colorspace bt709 -color_primaries bt709 -color_trc bt709 -i - \
  -c:v libx264 -preset superfast -profile:v main -crf 23 -maxrate 2300k -bufsize 4600k -g 60 -threads 4 "$out/$name.v.tmp.mp4"
ffmpeg -hide_banner -loglevel error -y -i "$out/$name.v.tmp.mp4" -f s16le -ar 44100 -ac 2 -i "$out/$name.pcm.tmp" -c:v copy -c:a aac -b:a 192k -movflags +faststart "$out/$name.mp4"
rm -f "$out/$name.v.tmp.mp4" "$out/$name.pcm.tmp"
ls -la "$out/$name.mp4"
