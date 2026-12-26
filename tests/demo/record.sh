#!/bin/bash
# Records the demo of the README: the real app on an invisible screen, reacting to an example game.
# Usage: tests/demo/record.sh <folder with opengamebar and ogb> <target folder>
# Needs Xvfb, openbox, picom, xdotool, pulseaudio, ffmpeg, ImageMagick and python3 with gi. Then compose.py makes the video.
set -u
if [ -z "${DEMO_ALONE:-}" ]; then DEMO_ALONE=1 exec unshare -n bash "$0" "$@"; fi # own network: the port belongs to TeamSpeak
ip link set lo up
BIN=$(realpath "$1"); OUT=$(realpath -m "$2"); HERE=$(realpath "$(dirname "$0")"); T=$(mktemp -d); mkdir -p "$OUT"
export XDG_RUNTIME_DIR=$T/run HOME=$T/home XDG_CONFIG_HOME=$T/config OPENGAMEBAR_DIR=$T/ogb DISPLAY=:97 LANG=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1
mkdir -p "$T"/{run,home,config,ogb}; chmod 700 "$T/run"
export PULSE_SERVER=unix:$T/run/pulse/native DBUS_SESSION_BUS_ADDRESS=unix:path=$T/run/bus
trap 'kill $(jobs -p) 2>/dev/null; wait 2>/dev/null; rm -rf "$T"' EXIT
quiet() { "$@" >/dev/null 2>&1; }
ogb() { quiet "$BIN/ogb" "$@"; }
mark() { echo "$(date +%s.%N) $*" >>"$T/marks"; } # what the viewer reads from now on

quiet Xvfb $DISPLAY -screen 0 1280x720x24 & sleep 1; mkdir -p "$T/config/openbox"
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"><applications><application name="*"><decor>no</decor></application></applications></openbox_config>' >"$T/config/openbox/rc.xml"
quiet openbox --config-file "$T/config/openbox/rc.xml" & quiet picom --backend xrender --config /dev/null &
quiet dbus-daemon --session --address=$DBUS_SESSION_BUS_ADDRESS --nofork &
quiet pulseaudio --exit-idle-time=-1 -n -L "module-native-protocol-unix" -L "module-null-sink sink_name=out" & sleep 1
convert "$HERE/scene.png" -resize 1440x810! "$T/scene.png"; convert "$T/scene.png" -modulate 45,40 -resize 1280x720! "$T/desk.png"
ffplay -v error -loop 0 -noborder -left 0 -top 0 "$T/desk.png" >/dev/null 2>&1 &
cp "$(which pacat)" "$T/spotify"; "$T/spotify" --playback /dev/zero 2>/dev/null &
echo Playing >"$T/status"; : >"$T/talking"
sed -e 's/"Song"/"Night Drive"/' -e 's/"Band"/"The Example Band"/' "$HERE/../fake-player.py" >"$T/player.py"; python3 "$T/player.py" "$T/status" & python3 "$HERE/teamspeak.py" "$T/talking" &
cp "$(which ffplay)" "$T/example-game"
ogb game add example-game; ogb set teamspeak_key DEMO overlay_anchor top-right overlay_scale 1.15 language en restore_seconds 1.5; ogb overlay set Music off
ogb bind add Ctrl+F7 VolumeUp --app music --step 10
"$BIN/opengamebar" 2>"$T/log" & sleep 4
pactl set-sink-input-volume 0 80%; quiet xdotool search --name '^OpenGameBar$' windowminimize; sleep 1.5
while sleep 0.04; do echo "$(date +%s.%N) $(pactl list sink-inputs | awk '/binary/{b=$3} /Volume:/{v=$5} END{print v}')"; done >"$T/volume" &

mark start
ffmpeg -v error -f x11grab -framerate 30 -video_size 1280x720 -draw_mouse 0 -i $DISPLAY -t 36 -c:v libx264 -qp 0 -preset ultrafast "$T/raw.mkv" & GRAB=$!
mark "Your music plays."; sleep 3
"$T/example-game" -v error -loop 0 -noborder -left 0 -top 0 -vf "crop=1280:720:80+80*sin(t/6):45+20*sin(t/4)" "$T/scene.png" >/dev/null 2>&1 & GAME=$!
sleep 0.6; mark "You start a game. The music steps back."; sleep 4.5
echo Alex >"$T/talking"; mark "A friend talks. It gets quieter still."; sleep 4.5
: >"$T/talking"; mark "Then it comes back by itself."; sleep 4
mark "Your own volume keys, for any app."; for i in 1 2; do quiet xdotool key ctrl+F7; sleep 1.3; done; sleep 1.4
ogb game report example-game watching; mark "Out of the round? Full volume."; sleep 4.5
ogb game report example-game playing; mark "Next round. Quiet again."; sleep 3.5
kill $GAME; ogb game report example-game idle; mark "Game over. Everything is as loud as before."; sleep 2.2
quiet xdotool search --name '^OpenGameBar$' windowmap windowsize 960 680 windowmove 160 20 windowraise; mark "Every part can be changed or switched off."; sleep 4
wait $GRAB; mark end
cp "$T/raw.mkv" "$T/marks" "$T/volume" "$OUT"
echo "recorded; now run: python3 tests/demo/compose.py $OUT docs"
