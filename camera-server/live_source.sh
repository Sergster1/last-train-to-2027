#!/bin/bash
# live_source.sh FEED W H [PAN]    for radio-screen --live-source: one live feed as raw picture and sound
#   fd 3    yuv420p frames of exactly W x H, 30 per second
#   stdout  s16le 44100 Hz stereo
#   Frame n belongs to the samples from n x 1470 on. At the start a second or so arrives at once (what came in while
#   ffmpeg looked at the stream): skip to the newest frame and skip the same time in the sound.
# live_source.sh FEED check  only looks whether the feed is there and small enough
# PAN -100..100, default 0: which part stays when the picture is cut, from left or top to right or bottom.
# The same feed may run twice for a moment, in two sizes: what one run says never hides that another one is running.
# FEED is cam/N (MediaMTX, only readable from this server) or obs (the owner's OBS, nginx-rtmp stream "test").
# Exit: 1 the feed ended, 2 wrong use, 3 nothing is being sent, 4 refused: too big or too fast for this server.
# What happened goes in plain words to run/source/FEED.json, which the director page shows. Keys never do.
#
# Picture: cut to the shape of W x H from the middle, then scaled. From a 1280x720 camera a 1280x460 picture is rows
# 130..589 as they are: cutting only moves a pointer and nothing is scaled. Cutting first also makes 1080p cheaper.
set -u
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
FEED=${1:-}; W=${2:-}; H=${3:-}; PAN=${4:-0}
RUN=${RADIO_RUN:-run}; case $RUN in /*|?:*) ;; *) RUN=$HERE/$RUN ;; esac
MAX_W=1920 MAX_H=1080 MAX_FPS=60
KEY=-

# Ports and names come from the environment, else from site.conf (see settings.py), else they are the usual ones.
CONF=${PLATFORM_CAMERA_CONF:-}
for f in "$HERE/site.conf" "$HERE/../site.conf" "${HOME:-/}/platform-camera/site.conf"; do [ -z "$CONF" ] && [ -f "$f" ] && CONF=$f; done
setting() {  # variable, name in site.conf, otherwise. Without starting other programs, so it is quick on a slow server.
  local line_ value_=
  if [ -n "$CONF" ] && [ -r "$CONF" ]; then
    while IFS= read -r line_ || [ -n "$line_" ]; do
      if [[ $line_ =~ ^\ *$2\ *=[[:space:]]*(.*)$ ]]; then value_=${BASH_REMATCH[1]}; value_=${value_%"${value_##*[![:space:]]}"}; fi
    done < "$CONF"
  fi
  printf -v "$1" '%s' "${value_:-$3}"
}

another_runs() {  # is the same feed also running in another copy of this script?
  local f
  for f in "$RUN/source/${FEED//\//_}".running.*; do
    [ -e "$f" ] && [ "${f##*.}" != $$ ] || continue
    kill -0 "${f##*.}" 2>/dev/null && return 0
    rm -f "$f"                       # left behind by a copy that was killed
  done
  return 1
}
note() {  # state, reason
  [ -d "$RUN/source" ] || mkdir -p "$RUN/source"
  local now f="$RUN/source/${FEED//\//_}.json"; printf -v now '%(%s)T' -1
  [ "$1" = running ] && : > "${f%.json}.running.$$"
  if [ "$1" != running ]; then       # own mark away first: of two copies that end together, the last one still writes
    rm -f "${f%.json}.running.$$"
    another_runs && return
  fi
  printf '{"state":"%s","reason":"%s","at":%s}\n' "$1" "${2:-}" "$now" > "$f.$$" && mv -f "$f.$$" "$f"
}
fail() {  # exit code, reason
  note failed "$2"; echo "live source $FEED: $2" >&2; exit "$1"
}
errors() {  # ffmpeg's complaints, without the private publish name, and never enough to fill the log
  local line n=0
  while IFS= read -r line; do
    [ $((n += 1)) -le 20 ] && printf 'live source %s: %s\n' "$FEED" "${line//"$KEY"/[key]}" >&2
  done
}

if [[ $FEED =~ ^cam/([1-9]|1[0-9]|20)$ ]]; then
  WHO="Camera ${FEED#cam/}"
  # ffmpeg 4.4 calls the network time limit of rtsp "stimeout"; from 5.0 it is "timeout", which in 4.4 means "listen"
  LIMIT=timeout; ffmpeg -hide_banner -h demuxer=rtsp 2>/dev/null | grep -q -- '-stimeout' && LIMIT=stimeout
  setting port rtsp_port 554
  IN=(-rtsp_transport tcp "-$LIMIT" 5000000 -i "rtsp://127.0.0.1:${RTSP_PORT:-$port}/$FEED")
elif [ "$FEED" = obs ]; then
  WHO=OBS
  setting f publish_key_file publish_key; f=${OBS_KEY_FILE:-$f}
  setting port rtmp_port 1935; setting name obs_stream test
  case $f in /*|?:*) ;; *) [ -n "$CONF" ] && f=$(dirname "$CONF")/$f ;; esac
  for f in "$f" "$HERE/publish_key" "$HERE/../publish_key"; do [ -r "$f" ] && read -r KEY < "$f" && break; done
  [ "$KEY" != - ] || fail 2 "The server has no publish_key file for OBS"
  IN=(-rw_timeout 5000000 -i "rtmp://127.0.0.1:${RTMP_PORT:-$port}/$KEY/${LIVE_STREAM:-$name}")
else
  echo "usage: live_source.sh cam/N|obs W H" >&2; exit 2
fi
if [ "$W" != check ]; then
  [[ $W =~ ^[1-9][0-9]{1,3}$ && $H =~ ^[1-9][0-9]{1,3}$ ]] && ((W % 2 == 0 && H % 2 == 0)) && [[ $PAN =~ ^-?[0-9]{1,3}$ ]] &&
    PAN=${PAN%%[0-9]*}$((10#${PAN#-})) && ((PAN >= -100 && PAN <= 100)) ||
    { echo "usage: live_source.sh cam/N|obs W H [PAN] (even numbers, PAN -100..100)" >&2; exit 2; }
  note starting
fi

# ---- look before decoding: 3840x2160 at 120 fps would take this whole server, music included
LOOK=(-probesize 5000000 -analyzeduration 4000000)      # shorter sometimes finds the sound and misses the picture
GONE="$WHO is not sending a picture"
FOUND=$(nice -n 5 timeout 9 ffprobe -v quiet -threads 1 -skip_loop_filter all "${LOOK[@]}" "${IN[@]}" \
  -show_entries stream=codec_type,codec_name,width,height,avg_frame_rate,r_frame_rate,start_time -of compact=p=0)
FOUND=${FOUND//$'\r'/} VIDEO= AUDIO=
while IFS= read -r line; do
  [[ -z $VIDEO && $line == *codec_type=video* ]] && VIDEO="|$line|"; [[ -z $AUDIO && $line == *codec_type=audio* ]] && AUDIO="|$line|"
done <<< "$FOUND"
[ -n "$VIDEO" ] || fail 3 "$GONE"
get() {  # variable, name
  local rest=; [[ $VIDEO == *"|$2="* ]] && { rest=${VIDEO#*"|$2="}; rest=${rest%%|*}; }
  printf -v "$1" '%s' "$rest"
}
get w width; get h height; get rate avg_frame_rate
[ "$rate" != 0/0 ] || get rate r_frame_rate
[[ $w =~ ^[0-9]+$ && $h =~ ^[0-9]+$ && $rate =~ ^[0-9]+/[1-9][0-9]*$ ]] && [ "$w" -gt 0 ] || fail 3 "$GONE"
fps=$(( (${rate%/*} + ${rate#*/} / 2) / ${rate#*/} ))
FIX="Change it to 1280x720 or 1920x1080 at 30 or 60 fps"
[ "$FEED" = obs ] && FIX="In OBS: stop streaming, Settings, Video: set Output Resolution to 1280x720 or 1920x1080 and FPS to 30 or 60, then stream again"
if [ "$w" -gt $MAX_W ] || [ "$h" -gt $MAX_H ]; then
  fail 4 "$WHO sends ${w}x$h at $fps fps, too big for the server. $FIX."
fi
# A camera's rate is measured from arriving packets and may look a little high; OBS states its own.
if [ $fps -gt $((MAX_FPS + (${#FEED} > 3 ? 15 : 2))) ]; then
  fail 4 "$WHO sends ${w}x$h at $fps fps, too fast for the server. $FIX."
fi
get codec codec_name
[ "$codec" = h264 ] || fail 4 "$WHO sends $codec video. The server only takes H.264 (x264 or NVENC H.264)."
# The sender's own clock says which sound belongs to which picture (useAbsoluteTimestamp, see mediamtx_config.py). Normally the first sound
# and the first whole picture are less than 2 s apart. A clock that is wrong by minutes would make ffmpeg fill the gap with pictures.
if [[ $VIDEO =~ \|start_time=(-?[0-9]+)\. ]]; then
  gap=${BASH_REMATCH[1]}
  if [[ $AUDIO =~ \|start_time=(-?[0-9]+)\. ]]; then
    gap=$((gap - BASH_REMATCH[1])); [ ${gap#-} -le 5 ] || fail 4 "The sound and the picture of $WHO are ${gap#-} s apart. Stop sending and start again."
  fi
fi
if [ "$W" = check ]; then note ok "$WHO sends ${w}x$h at $fps fps"; exit 0; fi

# ---- one ffmpeg, two outputs that start at the same instant
# -max_pixels: if the sender changes to a bigger picture later on, decoding stops instead of eating the server.
# -skip_loop_filter noref: leaves out smoothing on frames no other frame is built from. Skipping it everywhere would
#   save more, but the errors add up until the next key frame and show as smears.
# Without output_corrupt nothing grey is shown while waiting for the first key frame.
# fps start_time=0 and aresample first_pts=0 begin both outputs at time zero of the stream; async fills gaps with
#   silence, so sound and picture cannot drift apart after a hiccup.
# -dts_error_threshold: a time stamp that suddenly jumps by more than 10 s is not believed.
THREADS=1; [ $((w * h * fps)) -gt 70000000 ] && THREADS=2          # above about 1080p30 one old core is not enough
CUT="crop=w='min(iw,2*floor(ih*$W/$H/2))':h='min(ih,2*floor(iw*$H/$W/2))'"
[ "$PAN" = 0 ] || CUT="$CUT:x='(iw-ow)*($PAN+100)/200':y='(ih-oh)*($PAN+100)/200'"
SOUND=(); MUTE=; [ -e "$RUN/live_quiet" ] && MUTE=,volume=0     # run/live_quiet: picture only
if [[ $FOUND == *codec_type=audio* ]]; then
  SOUND=(-map 0:a:0 -af "aresample=44100:async=1000:first_pts=0$MUTE" -ac 2 -c:a pcm_s16le -flush_packets 1 -f s16le "${AUDIO_OUT:-pipe:1}")
fi
nice -n 2 ffmpeg -hide_banner -nostdin -loglevel error -y -dts_error_threshold 10 -threads $THREADS -max_pixels $((1920 * 1088)) \
  -flags -output_corrupt -skip_loop_filter noref "${LOOK[@]}" "${IN[@]}" \
  -map 0:v:0 -vf "fps=30:start_time=0,$CUT,scale=$W:$H:flags=bilinear,format=yuv420p" -c:v rawvideo -flush_packets 1 \
  -f rawvideo "${VIDEO_OUT:-pipe:3}" "${SOUND[@]}" 2> >(errors) &
PID=$!
QUIET=
if [ ${#SOUND[@]} = 0 ]; then        # a feed without a sound track: silence at normal speed, so the screen gets both
  ffmpeg -nostdin -loglevel quiet -y -re -f lavfi -i anullsrc=r=44100:cl=stereo -f s16le "${AUDIO_OUT:-pipe:1}" 3>&- &
  QUIET=$!
fi
end() { kill $PID $QUIET 2>/dev/null; rm -f "$RUN/source/${FEED//\//_}.running.$$"; }
trap 'end; note stopped; exit 0' TERM INT HUP
trap end EXIT
exec >&- 3>&-                        # only ffmpeg holds the pipes now: when it ends, the screen sees the end at once
for _ in {1..14}; do kill -0 $PID 2>/dev/null || break; sleep 0.5; done
kill -0 $PID 2>/dev/null && note running "$WHO sends ${w}x$h at $fps fps"   # it outlived its 5 s network time limit
wait $PID
fail 1 "$WHO stopped sending"
