#!/bin/bash
# Pictures of all pages and the overlay on virtual screens.
# Usage: tests/linux-shots.sh <opengamebar built with --features shots> <ogb> <target folder>
set -u
SHOTS=$1; OGB=$2; OUT=$3; mkdir -p "$OUT"; T=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null; wait 2>/dev/null; rm -rf "$T"' EXIT
export LIBGL_ALWAYS_SOFTWARE=1
pages() { # language, display
  local d=$T/pages-$1; mkdir -p "$d/run" "$d/home" "$d/ogb"; chmod 700 "$d/run"
  export HOME=$d/home XDG_RUNTIME_DIR=$d/run OPENGAMEBAR_DIR=$d/ogb DISPLAY=:$2
  Xvfb :$2 -screen 0 1400x1700x24 >/dev/null 2>&1 & local x=$!
  sleep 1; "$OGB" set language "$1" >/dev/null; "$OGB" game add cs2 >/dev/null; "$OGB" set replay on >/dev/null
  timeout 80 "$SHOTS" 2>"$OUT/pages-$1.log"
  for f in "$d"/ogb/shot-*.ppm; do convert "$f" "$OUT/$1-$(basename "${f%.ppm}").png"; done
  kill $x
}
overlay() { # resolution, corner, display, game
  local d=$T/overlay-$1; mkdir -p "$d/run" "$d/home" "$d/ogb"; chmod 700 "$d/run"
  export HOME=$d/home XDG_RUNTIME_DIR=$d/run OPENGAMEBAR_DIR=$d/ogb DISPLAY=:$3 LANG=C.UTF-8
  Xvfb :$3 -screen 0 "$1x24" >/dev/null 2>&1 & local x=$!
  sleep 1; openbox >/dev/null 2>&1 & local o=$!
  xsetroot -solid '#6f7a62'
  picom --backend xrender --config /dev/null >/dev/null 2>&1 & local c=$!
  "$OGB" set overlay on overlay_anchor "$2" >/dev/null 2>&1
  for p in Volume Music VoiceChat Performance; do "$OGB" overlay set $p always >/dev/null 2>&1; done
  [ $4 = dota2 ] && "$OGB" overlay place dota2 anchor "$2" detail icon >/dev/null 2>&1
  OPENGAMEBAR_SHOT_OVERLAY=$4 "$SHOTS" 2>"$OUT/overlay-$1.log" & local a=$!
  sleep 4; import -window root "$OUT/overlay-$1.png"; xwininfo -root -tree | grep OpenGameBar >"$OUT/overlay-$1.txt"
  kill $a $c $o $x
}
pages en 81 & pages de 82 &
overlay 1920x1080 top-center 83 cs2 & overlay 1280x720 top-right 84 dota2 & overlay 3440x1440 bottom-center 85 none & overlay 3840x2160 top-center 86 none & overlay 800x600 top-left 87 none &
wait
