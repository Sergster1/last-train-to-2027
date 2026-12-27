#!/bin/bash
# Renders the whole preview set and bench numbers. Run it through pin.ps1.
cd "$(dirname "$0")"; P=../preview
r() { name=$1; at=$2; secs=$3; shift 3; rm -rf "$P/png_$name"; ./render.sh "$name" "$at" "$secs" --script "$P/$name.jsonl" --png "$P/png_$name" --png-every 0.5 "$@" </dev/null; }
r ordinary 2026-12-28T20:00:00Z 30
r tokyo 2026-12-31T14:58:45Z 165
r eastern_live 2027-01-01T04:58:45Z 165 --live-test
r eucla 2026-12-31T15:14:45Z 60
r camera 2027-01-01T04:31:00Z 80 --live-test
r postcard 2026-12-31T21:20:00Z 45 --live-test
r ending 2027-01-01T10:59:30Z 160
