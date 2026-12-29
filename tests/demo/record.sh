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
service() { exec "$@" >/dev/null 2>&1; } # for the background: exec, so that the trap ends the program and not just a shell around it
ogb() { quiet "$BIN/ogb" "$@"; }
press() { quiet xdotool keydown "$1"; sleep 0.15; quiet xdotool keyup "$1"; } # as long as a finger does
mark() { echo "$(date +%s.%N) $*" >>"$T/marks"; } # what the viewer reads from now on

service Xvfb $DISPLAY -screen 0 1280x720x24 & sleep 1; mkdir -p "$T/config"
service openbox & MANAGER=$!; service picom --backend xrender --config /dev/null &
service dbus-daemon --session --address=$DBUS_SESSION_BUS_ADDRESS --nofork &
service pulseaudio --exit-idle-time=-1 -n -L "module-native-protocol-unix" -L "module-null-sink sink_name=out" & sleep 1
convert "$HERE/scene.png" -resize 1440x810! "$T/scene.png"; convert "$T/scene.png" -modulate 45,40 -resize 1280x720! "$T/desk.png"
ffplay -v error -loop 0 -noborder -left 0 -top 0 "$T/desk.png" >/dev/null 2>&1 &
cp "$(which pacat)" "$T/spotify"; "$T/spotify" --playback /dev/zero 2>/dev/null &
echo Playing >"$T/status"; : >"$T/talking"
sed -e 's/"Song"/"Night Drive"/' -e 's/"Band"/"The Example Band"/' "$HERE/../fake-player.py" >"$T/player.py"; python3 "$T/player.py" "$T/status" & python3 "$HERE/teamspeak.py" "$T/talking" &
cp "$(which ffplay)" "$T/example-game"
ogb game add example-game; ogb set teamspeak_key DEMO overlay_anchor top-right overlay_scale 1.15 language en restore_seconds 1.5; ogb overlay set Music off
ogb bind add Ctrl+F7 VolumeUp --app music --step 10; ogb bind add Ctrl+F6 Menu; ogb bind add Ctrl+F9 Screenshot; ogb messages add signal
notify() { quiet dbus-send --session --type=method_call --dest=org.freedesktop.Notifications /org/freedesktop/Notifications org.freedesktop.Notifications.Notify \
  string:Signal uint32:0 string: string:"$1" string:"$2" array:string: dict:string:string: int32:-1; }
"$BIN/opengamebar" 2>"$T/log" & sleep 4
pactl set-sink-input-volume 0 80%; quiet xdotool search --name '^OpenGameBar$' windowminimize; sleep 1.5
while sleep 0.04; do echo "$(date +%s.%N) $(pactl list sink-inputs | awk '/binary/{b=$3} /Volume:/{v=$5} END{print v}')"; done >"$T/volume" &

# a recording of the example game, for the clip editor
CLIPS="$HOME/Videos/OpenGameBar/Example-game"; mkdir -p "$CLIPS"
ffmpeg -v error -loop 1 -framerate 30 -i "$T/scene.png" -t 24 -vf "crop=1280:720:80+80*sin(t/3):45+30*sin(t/2)" -c:v libx264 -preset veryfast -pix_fmt yuv420p "$T/clip.mp4"
"$T/example-game" -v error -loop 0 -noborder -left 0 -top 0 -vf "crop=1280:720:80+80*sin(t/6):45+20*sin(t/4)" "$T/scene.png" >/dev/null 2>&1 & GAME=$!
sleep 1.5; game() { quiet xdotool search --pid $GAME windowactivate; }
# places are counted from the top left corner of the named window
place() { read -r X Y < <(xwininfo -name "$1" | awk '/Absolute/ {printf "%s ", $NF}'); }
click() { quiet xdotool mousemove $((X + $1)) $((Y + $2)); sleep 0.25; quiet xdotool click 1; }
drag() { quiet xdotool mousemove $((X + $1)) $((Y + $3)) mousedown 1; for i in $(seq 12); do quiet xdotool mousemove $((X + $1 + ($2 - $1) * i / 12)) $((Y + $3)); sleep 0.06; done; quiet xdotool mouseup 1; }

mark start
ffmpeg -v error -f x11grab -framerate 30 -video_size 1280x720 -draw_mouse 1 -i $DISPLAY -t 60 -c:v libx264 -qp 0 -preset ultrafast "$T/raw.mkv" & GRAB=$!
quiet xdotool mousemove 1279 719
mark "Your music plays while you play. Nothing changes until it has to."; sleep 3.5
echo Alex >"$T/talking"; mark "A friend talks. The music makes room."; sleep 4
: >"$T/talking"; mark "Alex is done. It comes back by itself."; sleep 3.5
mark "Keys for one app. Turn the music, not the game."; for i in 1 2; do press ctrl+F7; sleep 1.1; done; sleep 1
notify "Anna" "Are you still playing? Pizza is here"; mark "Messages over the game. Only from the apps you pick."; sleep 4.5
press ctrl+F6; mark "Quick menu. Alt+G, or a key you pick."; sleep 4.5; quiet xdotool key Escape; sleep 0.8; game
press ctrl+F9; mark "Screenshots and recordings. One key."; sleep 3
# cut out of the video: the change to the window, and its note with the path of the temporary folder
mark cut; kill $GAME; sleep 0.3
mkdir -p "$CLIPS"; cp "$T/clip.mp4" "$CLIPS/Goal.mp4"
quiet xdotool search --name '^OpenGameBar$' windowmap; sleep 0.3; quiet xdotool search --name '^OpenGameBar$' windowsize 940 660 windowmove 170 25 windowactivate; sleep 6
mark uncut
mark "Everything you captured. In one place, by game."; place OpenGameBar; click 90 352; sleep 2.5
click 325 412; sleep 1.5; quiet xdotool search --onlyvisible --name '^Example-game' windowsize 1180 680 windowmove 50 14 windowactivate; sleep 1
mark "Clip editor. Cut the good part out."; place 'Example-game – OpenGameBar'; sleep 1; click 255 653; sleep 2
drag 22 400 469; sleep 0.8; drag 1158 800 469; sleep 1.5
mark "Pick a size for the chat. It is copied, ready to paste."; sleep 1; click 168 617; sleep 1; click 168 653; sleep 3.5
wait $GRAB; mark end
cp "$T/raw.mkv" "$T/marks" "$T/volume" "$OUT"
echo "recorded; now run: python3 tests/demo/compose.py $OUT docs"
