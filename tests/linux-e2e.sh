#!/bin/bash
# End-to-end test on a virtual screen. Spotify, Discord and the game are
# renamed helper programs. Usage: tests/linux-e2e.sh <folder with opengamebar and ogb> [part]
# Without a part, all parts run at once, each with its own screen, audio and port.
set -u
PARTS=(rules party music shortcuts talking crash filter voice cs2music arrange menu messages gallery replay matches)
if [ $# -lt 2 ]; then
  LOGS=$(mktemp -d); PIDS=(); FAILED=0
  # each part renders in software, so run fewer at once on small machines
  ATONCE=$(($(nproc) / 2)); [ $ATONCE -lt 2 ] && ATONCE=2
  for i in "${!PARTS[@]}"; do
    while [ "$(jobs -rp | wc -l)" -ge $ATONCE ]; do sleep 0.2; done
    NUMBER=$i bash "$0" "$1" "${PARTS[$i]}" >"$LOGS/$i" 2>&1 & PIDS+=($!)
  done
  for i in "${!PIDS[@]}"; do wait "${PIDS[$i]}" || FAILED=1; echo "== ${PARTS[$i]}"; cat "$LOGS/$i"; done
  rm -rf "$LOGS"; [ $FAILED = 0 ] && echo "ALL OK"
  exit $FAILED
fi
BIN=$(realpath "$1"); T=$(mktemp -d); FAILED=0; NUMBER=${NUMBER:-0}
export OPENGAMEBAR_PORT=$((3740 + NUMBER))
export XDG_RUNTIME_DIR=$T/run HOME=$T/home XDG_CONFIG_HOME=$T/config OPENGAMEBAR_DIR=$T/ogb DISPLAY=:$((60 + NUMBER)) LANG=C.UTF-8
mkdir -p "$XDG_RUNTIME_DIR" "$HOME" "$XDG_CONFIG_HOME" "$OPENGAMEBAR_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export PULSE_SERVER=unix:$XDG_RUNTIME_DIR/pulse/native
trap 'kill $(jobs -p) 2>/dev/null; wait 2>/dev/null; rm -rf "$T"' EXIT
ogb() { "$BIN/ogb" "$@"; }
check() { # description, expected result, command
  local got i
  for i in $(seq 200); do got=$("${@:3}" 2>&1); [ "$got" = "$2" ] && break; sleep 0.1; done
  if [ "$got" = "$2" ]; then echo "ok    $1"; else echo "FAILED $1: expected '$2', got '$got'"; FAILED=1; fi
}
field() { # sink-inputs|source-outputs, program, jq-like expression in Python
  pactl -f json list "$1" 2>/dev/null | python3 -c "
import json,sys
for s in json.load(sys.stdin):
    if s['properties'].get('application.process.binary')=='$2': print($3); break"
}
volume() { field sink-inputs "$1" "max(int(c['value_percent'].strip().strip('%')) for c in s['volume'].values())"; }
muted() { field source-outputs "$1" "s['mute']"; }
press() { xdotool keydown "$1"; sleep 0.08; xdotool keyup "$1"; } # as long as a human
press_until() { # key, old value, command: the app picks up a new shortcut with a slight delay
  local i j
  for i in 1 2 3 4 5; do press "$1"; for j in $(seq 15); do [ "$("${@:3}")" != "$2" ] && return; sleep 0.1; done; done
}
game_front() { # as when playing: the app's window is out of the way
  xdotool search --name '^OpenGameBar$' windowminimize >/dev/null 2>&1; xdotool search --pid $GAME windowactivate >/dev/null 2>&1; sleep 0.2; xdotool getactivewindow getwindowpid; }
room() { # simulated microphone that the test plays into
  pactl load-module module-null-sink sink_name=room >/dev/null
  pactl load-module module-remap-source master=room.monitor source_name=headset >/dev/null; pactl set-default-source headset
}
play() { ffmpeg -v error "$@" -ar 48000 -ac 1 -f f32le - | pacat --playback --raw --format=float32le --rate=48000 --channels=1 --latency-msec=20 --device=room --client-name=Test; }
windows() { xwininfo -root -tree | grep -c "OpenGameBar $1"; }

Xvfb $DISPLAY -screen 0 "${SCREEN:-1920x1080x24}" >/dev/null 2>&1 &
sleep 0.7; openbox >/dev/null 2>&1 &
pulseaudio --exit-idle-time=-1 -n -L "module-native-protocol-unix" -L "module-null-sink sink_name=out" -L "module-null-source source_name=mic" >/dev/null 2>&1 &
for i in $(seq 30); do pactl info >/dev/null 2>&1 && break; sleep 0.1; done
# the output device, its volume and mute state belong to the user
output() { pactl get-default-sink; pactl get-sink-volume out; pactl get-sink-mute out; }
pactl set-default-sink out; pactl set-sink-volume out 63%; OUTPUT=$(output)
cp "$(realpath "$(which pacat)")" "$T/spotify"; cp "$T/spotify" "$T/discord"; cp "$(which xterm)" "$T/fakegame"
"$T/spotify" --playback /dev/zero 2>/dev/null & "$T/discord" --record >/dev/null 2>&1 &
sleep 0.5; pactl set-sink-input-volume "$(field sink-inputs spotify "s['index']")" 80%

if [ $2 = party ] || [ $2 = music ] || [ $2 = matches ]; then # a music player registered with the system like any other, and a game with sound
  export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
  dbus-daemon --session --address=$DBUS_SESSION_BUS_ADDRESS --nofork >/dev/null 2>&1 &
  sleep 0.5; echo Playing >"$T/status"; /usr/bin/python3 "$(dirname "$0")/fake-player.py" "$T/status" &
  cp "$T/spotify" "$T/dota2"; "$T/dota2" --playback /dev/zero 2>/dev/null &
  # the window of the same game: a report only counts for the game in front
  mkdir "$T/window"; cp "$(which xterm)" "$T/window/dota2"; ogb game add dota2 >/dev/null
fi
if [ $2 = talking ]; then # the disk can be told to be almost full
  mkdir "$T/tools"; export PATH=$T/tools:$PATH
  printf '#!/bin/sh\n[ -f "%s" ] || exec /usr/bin/df "$@"\necho header; echo "disk 9 9 $(cat "%s") 99%% /"\n' "$T/free" "$T/free" >"$T/tools/df"; chmod +x "$T/tools/df"
fi
if [ $2 = voice ]; then # recording the microphone can be made impossible
  mkdir "$T/tools"; export PATH=$T/tools:$PATH
  printf '#!/bin/sh\ncase "$*" in *amix*) [ -f "%s" ] && { echo no microphone >&2; exit 1; };; esac\nexec /usr/bin/ffmpeg "$@"\n' "$T/nomic" >"$T/tools/ffmpeg"; chmod +x "$T/tools/ffmpeg"
fi
if [ $2 = messages ]; then # notifications travel over the session bus
  export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
  dbus-daemon --session --address=$DBUS_SESSION_BUS_ADDRESS --nofork >/dev/null 2>&1 & sleep 0.5
fi
if [ $2 = matches ]; then # Rocket League as Steam installs it, with a port of its own for the tests
  LEAGUE=$HOME/.local/share/Steam/steamapps/common/rocketleague/TAGame/Config; mkdir -p "$LEAGUE"
  printf '[TAGame.MatchStatsExporter_TA]\r\nPort=%s\r\nWebPort=0\r\nPacketSendRate=0\r\n' $((49200 + NUMBER)) >"$LEAGUE/DefaultStatsAPI.ini"; cp "$LEAGUE/DefaultStatsAPI.ini" "$T/shipped.ini"
  cp "$(which xterm)" "$T/window/rocketleague"; cp "$T/spotify" "$T/chrome"; ogb game add rocketleague >/dev/null
fi
if [ $2 = cs2music ]; then # fake Steam folder
  STEAM=$HOME/.local/share/Steam; KITS=$STEAM/steamapps/common/Counter-Strike\ Global\ Offensive/game/csgo/cfg/opengamebar_music.cfg; ACCOUNT=$STEAM/userdata/1
  mkdir -p "$(dirname "$KITS")" "$ACCOUNT/730/local/cfg" "$ACCOUNT/config"
  volumes() { printf '"x"\n{\n"snd_mvp_volume$4" "%s"\n"snd_roundend_volume$4" "%s"\n"snd_tensecondwarning_volume$4" "0.3"\n}\n' "$1" "$2" >"$ACCOUNT/730/local/cfg/cs2_machine_convars.vcfg"; }
  launch() { printf '"UserLocalConfigStore"\n{\n"apps"\n{\n"730"\n{\n"LaunchOptions" "%s"\n}\n}\n}\n' "$1" >"$ACCOUNT/config/localconfig.vdf"; }
  volumes 0.16 0.2; launch -novid
fi
ogb game add fakegame >/dev/null; ogb set voice V >/dev/null; ogb mute add discord >/dev/null; ogb rule preset Standard >/dev/null; ogb rule add Playing game 50 >/dev/null
"$BIN/opengamebar" 2>"$T/log" &
APP=$!
check "app is running" true sh -c "'$BIN/ogb' check | grep -c '\"app_running\": true' | sed 's/1/true/'"
check "window is open" 1 sh -c "xwininfo -name OpenGameBar | grep -c IsViewable"; sleep 0.3
"$BIN/opengamebar"; check "a second start exits" 0 echo $?

case $2 in
rules)
ogb game report dota2 playing >/dev/null; check "round on: music at 40 %" 32 volume spotify
ogb bind add Ctrl+F7 VolumeUp --app music --step 10 >/dev/null; sleep 1; press_until ctrl+F7 32 volume spotify
check "turned up during the round" 42 volume spotify; sleep 2.5; check "and it stays that way" 42 volume spotify
ogb game report dota2 idle >/dev/null; check "round over: music as before" 80 volume spotify
ogb game report dota2 playing >/dev/null; check "next round: as loud as it was set" 42 volume spotify
ogb rule preset Standard >/dev/null; ogb game report dota2 idle >/dev/null; check "back to normal" 80 volume spotify
ogb game report dota2 playing >/dev/null; check "in a round again" 32 volume spotify; sleep 2.5
pactl set-sink-input-volume "$(field sink-inputs spotify "s['index']")" 50%; sleep 2.5; check "set in the system mixer: it stays" 50 volume spotify
ogb game report dota2 idle >/dev/null; check "and outside a round it is as before" 80 volume spotify
ogb rule preset Standard >/dev/null; sleep 0.5
check "a foreign report is rejected" 403 curl -s -o /dev/null -w '%{http_code}' -d '{"token":"x","game":"a","playing":true}' http://127.0.0.1:$OPENGAMEBAR_PORT
ogb game report dota2 playing >/dev/null; check "quieter again" 32 volume spotify
ogb set auto_mix off >/dev/null; check "rules off: normal at once, without restarting the app" 80 volume spotify
ogb set auto_mix on >/dev/null; ogb game report dota2 idle >/dev/null; sleep 1
;;
party)
both() { echo "$(volume spotify) $(volume dota2)"; }
ogb game report dota2 playing >/dev/null; check "without Party Mode: music quiet, game follows its own rule" "32 50" both
ogb set party on >/dev/null; check "Party Mode: music in front, game behind" "60 45" both
ogb rule --party preset FiftyFifty >/dev/null; check "50/50" "52 65" both
curl -s -d "{\"token\":\"$(python3 -c "import json;print(json.load(open('$OPENGAMEBAR_DIR/config.json'))['gsi_token'])")\",\"game\":\"dota2\",\"playing\":true,\"tight\":true}" http://127.0.0.1:$OPENGAMEBAR_PORT >/dev/null
check "it gets tight: music drops sharply" "12 65" both
echo Paused >"$T/status"; check "no music: the game does not step back" 50 volume dota2
echo Playing >"$T/status"; ogb game report dota2 playing >/dev/null; check "music on again" "52 65" both
"$T/window/dota2" 2>/dev/null & GAME=$!; sleep 0.7; game_front >/dev/null
ogb game report dota2 watching >/dev/null; check "out of the round: music at full" 100 volume spotify
ogb bind add Ctrl+F6 VolumeDown --app music --step 30 >/dev/null; sleep 1; press_until ctrl+F6 100 volume spotify
check "turned down while watching" 70 volume spotify; sleep 2.5; check "and it stays that way" 70 volume spotify
ogb game report dota2 playing >/dev/null; check "next round: as before" "52 65" both
ogb game report dota2 watching >/dev/null; check "out of the round again: as set there" 70 volume spotify
ogb set music_watching off >/dev/null; check "switched off: normal volume" 80 volume spotify
ogb set party off >/dev/null; ogb game report dota2 idle >/dev/null; check "everything as before again" "80 100" both; sleep 1
pactl set-sink-input-volume "$(field sink-inputs spotify "s['index']")" 100%; ogb set music_watching on music_watching_volume 1 >/dev/null; sleep 1
ogb game report dota2 watching >/dev/null; sleep 2; press_until ctrl+F6 100 volume spotify
check "turned down even with full normal volume" 70 volume spotify; sleep 2.5; check "and that stays too" 70 volume spotify
ogb game report dota2 idle >/dev/null; check "the normal volume is unchanged" 100 volume spotify
# one slider for the game against the voice chat
"$T/discord" --playback /dev/zero 2>/dev/null &
sides() { echo "$(volume dota2) $(volume discord)"; }
check "game and voice chat as they are" "100 100" sides
ogb set chat_mix 40 >/dev/null; check "more voice chat: the game steps back" "60 100" sides
ogb set chat_mix -50 >/dev/null; check "more game: the voice chat steps back" "100 50" sides
ogb bind add Ctrl+F5 MoreChat --step 20 >/dev/null; sleep 1; press_until ctrl+F5 "100 50" sides; check "with a key" "100 70" sides
sleep 1; pactl set-sink-input-volume "$(field sink-inputs discord "s['index']")" 90%; sleep 2.5; check "turned up by hand: it stays" "100 90" sides
ogb set chat_mix 0 >/dev/null; check "in the middle again: both as before" "100 100" sides
kill $GAME
;;
music)
status() { cat "$T/status"; }
stays() { sleep 2; check "$1" "$2" status; } # did the app leave it alone?
ogb rule preset Focus >/dev/null; ogb bind add Ctrl+F6 PlayPause >/dev/null; sleep 1
press_until ctrl+F6 Playing status; check "pause outside the game" Paused status
press_until ctrl+F6 Paused status; check "and start again" Playing status
ogb game report dota2 playing >/dev/null; check "round starts: pause" Paused status
ogb game report dota2 idle >/dev/null; check "round over: keeps playing" Playing status
echo Paused >"$T/status"; ogb game report dota2 playing >/dev/null; sleep 1; ogb game report dota2 idle >/dev/null; stays "paused by hand before: stays off" Paused
echo Playing >"$T/status"; sleep 1; ogb game report dota2 playing >/dev/null; check "next round: pause" Paused status; sleep 1.5
"$T/window/dota2" 2>/dev/null & GAME=$!; sleep 0.7; game_front >/dev/null; press_until ctrl+F6 Paused status; stays "started by hand in game: keeps playing in the round" Playing
press_until ctrl+F6 Playing status; ogb game report dota2 idle >/dev/null; stays "paused again in game: stays off after the round" Paused
echo Playing >"$T/status"; sleep 1; ogb game report dota2 playing >/dev/null; check "pause for the round again" Paused status; sleep 1.5
echo Playing >"$T/status"; sleep 1.5; echo Paused >"$T/status"; sleep 1.5; ogb game report dota2 idle >/dev/null; stays "started and paused in the player: stays off" Paused
ogb set party on >/dev/null; echo Playing >"$T/status"; sleep 1.5; ogb game report dota2 playing >/dev/null; stays "Party Mode: music keeps playing in the round" Playing
kill $GAME
;;
matches)
status() { cat "$T/status"; }
stays() { sleep 2; check "$1" "$2" status; }
ogb rule preset Focus >/dev/null; ogb set pause_without_rounds 40 >/dev/null
"$T/window/rocketleague" 2>/dev/null & GAME=$!; check "game is in front" $GAME game_front
check "it reports nothing: music at 40 % instead of a pause" 32 volume spotify; stays "and it keeps playing" Playing
ogb set pause_without_rounds 0 >/dev/null; check "unless the user wants the pause" Paused status
ogb set pause_without_rounds 40 >/dev/null; check "back again" Playing status
ogb connect-rocket-league >/dev/null; check "the game is told to report" 1 grep -c '^PacketSendRate=5' "$LEAGUE/DefaultStatsAPI.ini"
echo menu >"$T/match"; python3 "$(dirname "$0")/fake-rocket-league.py" $((49200 + NUMBER)) "$T/match" & LEAGUE_SERVER=$!
check "in the menu: music as before" 80 volume spotify
echo play >"$T/match"; check "the ball is in play: pause" Paused status
echo replay >"$T/match"; check "goal and replay: music" Playing status; check "at full" 100 volume spotify
echo play >"$T/match"; check "next kick-off: pause" Paused status
echo end >"$T/match"; check "the match is over: music" Playing status
ogb disconnect-rocket-league >/dev/null; check "the file is as before" "" cmp "$LEAGUE/DefaultStatsAPI.ini" "$T/shipped.ini"
kill $LEAGUE_SERVER $GAME; sleep 1
ogb rule add Video music pause >/dev/null; stays "no video: music plays" Playing
"$T/chrome" --playback /dev/zero 2>/dev/null & VIDEO=$!; check "a video in the browser: pause" Paused status
kill $VIDEO; check "the video is over: music" Playing status
ogb rule add Desktop spotify 50 >/dev/null; check "no game in front: quieter" 40 volume spotify
;;
shortcuts)
press ctrl+alt+F9; ogb bind add Ctrl+F6 VolumeDown --app spotify --step 10 >/dev/null; sleep 1
press_until ctrl+F6 80 volume spotify; check "shortcut controls Spotify" 70 volume spotify
press F8; sleep 0.3; check "without Ctrl nothing happens" 70 volume spotify
ogb bind add Ctrl+F7 VolumeUp --app spotify --step 10 >/dev/null; sleep 1; press_until ctrl+F7 70 volume spotify; check "and back" 80 volume spotify
sed -i 's/"loud_limit": [0-9.]*/"loud_limit": "broken"/' "$OPENGAMEBAR_DIR/config.json"
check "a broken field only costs itself" '"Ctrl+F6"' sh -c "'$BIN/ogb' bind list | grep -o '\"Ctrl+F6\"'"
;;
talking)
xdotool keydown v; sleep 0.5; check "without a game in front Discord stays open" False muted discord; xdotool keyup v
"$T/fakegame" 2>/dev/null & GAME=$!; check "game is in front" $GAME game_front; sleep 0.5
xdotool keydown v; check "voice key in game: Discord muted" True muted discord
check "overlay is there" 1 windows Overlay
xdotool keyup v; check "released: Discord open again" False muted discord
TOKEN=$(python3 -c "import json;print(json.load(open('$OPENGAMEBAR_DIR/config.json'))['gsi_token'])")
say() { curl -s -o /dev/null -d "{\"token\":\"$TOKEN\",\"game\":\"fakegame\",\"playing\":true,\"typing\":$1}" http://127.0.0.1:$OPENGAMEBAR_PORT; sleep 0.3; }
say true; xdotool keydown v; sleep 0.5; check "in chat the voice key is just a letter" False muted discord; xdotool keyup v
say false; xdotool keydown v; check "chat closed: it counts again" True muted discord; xdotool keyup v; check "and released" False muted discord
ogb mute remove discord >/dev/null; ogb set mute_all on >/dev/null; sleep 0.6
xdotool keydown v; check "one switch for all: Discord muted" True muted discord; xdotool keyup v; check "and open again" False muted discord
ogb set mute_all off >/dev/null; ogb mute add discord >/dev/null; sleep 0.6
pactl set-source-output-mute "$(field source-outputs discord "s['index']")" 1
xdotool keydown v; sleep 0.5; xdotool keyup v; sleep 0.6; check "the user's own mute stays" True muted discord
pactl set-source-output-mute "$(field source-outputs discord "s['index']")" 0
press ctrl+F9; check "screenshot in the folder of the game" 1 sh -c "ls '$HOME'/Pictures/OpenGameBar/Fakegame/*.png 2>/dev/null | wc -l"
press ctrl+F10; check "recording starts" 1 sh -c "ls '$HOME'/Videos/OpenGameBar/Fakegame/*.mp4 2>/dev/null | wc -l"; sleep 2; press ctrl+F10; sleep 1
check "recording has video and audio" "audio video" sh -c "ffprobe -v error -show_entries stream=codec_type -of csv=p=0 '$HOME'/Videos/OpenGameBar/Fakegame/*.mp4 | sort | xargs"
videos() { ls "$HOME"/Videos/OpenGameBar/Fakegame/*.mp4 2>/dev/null | wc -l; }
encoders() { pgrep -c -P $APP ffmpeg; }
press ctrl+F10; check "second recording" 2 videos; echo 500000 >"$T/free"; check "disk almost full: it ends by itself" 0 encoders
check "and the file is complete" 2 sh -c "for f in '$HOME'/Videos/OpenGameBar/Fakegame/*.mp4; do ffprobe -v error \"\$f\" && echo; done | wc -l"
press ctrl+F10; sleep 1; check "no new one without space" 2 videos; rm "$T/free"
for p in Loud MicMuted Volume Status Music VoiceChat Recording; do ogb overlay set $p off >/dev/null; done; check "no notice" 0 windows Overlay
pactl load-module module-null-sink sink_name=headset sink_properties=device.description=Headset >/dev/null; pactl set-default-sink headset; check "another output device: a notice" 1 windows Overlay
pactl set-default-sink out; sleep 4; check "read and gone" 0 windows Overlay
pactl set-default-source headset.monitor; check "another microphone: a notice" 1 windows Overlay; pactl set-default-source mic; sleep 4
check "gone again" 0 windows Overlay; ogb overlay set Clock always >/dev/null; check "the clock shows" 1 windows Overlay
;;
crash)
"$T/fakegame" 2>/dev/null & GAME=$!; check "game is in front" $GAME game_front; sleep 0.5
ogb game report fakegame playing >/dev/null; check "quieter" 32 volume spotify
xdotool keydown v; check "muted" True muted discord
kill -9 $APP; wait $APP 2>/dev/null; xdotool keyup v; kill $GAME
check "still muted after the crash" True muted discord
"$BIN/opengamebar" 2>>"$T/log" & APP=$!
check "restart unmutes" False muted discord
check "restart restores the volume" 80 volume spotify
"$T/fakegame" 2>/dev/null & GAME=$!; check "game is in front again" $GAME game_front; sleep 0.5
ogb game report fakegame playing >/dev/null; check "quieter again" 32 volume spotify
check "ogb restore does not disturb the running app" 1 sh -c "'$BIN/ogb' restore >/dev/null 2>&1; echo \$?"
xdotool keydown v; check "muted again" True muted discord
kill -9 $APP; wait $APP 2>/dev/null; xdotool keyup v; kill $GAME; ogb restore >/dev/null
check "ogb restore without the app: volume back" 80 volume spotify; check "and the microphone" False muted discord
"$BIN/opengamebar" 2>>"$T/log" & APP=$!; sleep 1
;;
filter)
room
level() { # source: loudness in dB over 1.5 s
  timeout 1.5 parec --raw --format=float32le --rate=48000 --channels=1 --latency-msec=20 --device="$1" | python3 -c "
import sys,array,math
d=sys.stdin.buffer.read(); a=array.array('f',d[:len(d)//4*4])[9600:]
print(int(10*math.log10(sum(x*x for x in a)/max(len(a),1)+1e-10)))"
}
source_there() { pactl list short sources | grep -c opengamebar_mic; }
ogb set noise_filter on >/dev/null; check "virtual microphone appears" 1 source_there
measure() { # description, required attenuation in dB (min max), ffmpeg source
  # up to three times: the sound of a virtual machine that is busy with something else stutters
  local try drop
  for try in 1 2 3; do
    play "${@:4}" & local p=$!; sleep 1.8; # the filter needs a moment to learn the noise
    level headset >"$T/a" & level opengamebar_mic >"$T/b"; wait $!; drop=$(($(cat "$T/a") - $(cat "$T/b"))); wait $p
    if [ $drop -ge "$2" ] && [ $drop -le "$3" ]; then echo "ok    $1: $drop dB quieter"; return; fi
    echo "again $1: $drop dB quieter, expected $2 to $3"; sleep 0.5
  done
  echo "FAILED $1: $drop dB quieter, expected $2 to $3"; FAILED=1
}
measure "whistling" 30 200 -f lavfi -i "sine=1500:duration=4.5"
# what the filter achieves is measured in filter.rs; here it only has to work on the way through the system
sleep 0.5; measure "fan" 15 200 -f lavfi -i "anoisesrc=amplitude=0.05:duration=4.5:seed=1"
sleep 0.5; measure "deeper fan" 15 200 -f lavfi -i "anoisesrc=color=pink:amplitude=0.2:duration=4.5:seed=1"
[ -f "${SPEECH:-}" ] && sleep 0.5 && measure "voice stays" -3 3 -i "$SPEECH" -t 4.5
ogb set noise_filter_strong on >/dev/null; sleep 1.5; check "stronger level: the microphone is still there" 1 source_there
measure "whistling, stronger level" 30 200 -f lavfi -i "sine=1500:duration=4.5"
ogb set noise_filter_strong off >/dev/null; sleep 1.5; check "and back" 1 source_there
# the microphone in voice chat only opens when talking
ogb mute remove discord >/dev/null; ogb set voice_gate on >/dev/null; check "silent: microphone closed, even with nothing selected" True muted discord
"$T/fakegame" 2>/dev/null & GAME=$!; sleep 0.7; game_front >/dev/null
xdotool keydown v; sleep 1; check "push-to-talk key in game: microphone stays closed" True muted discord; xdotool keyup v; sleep 0.5; check "and afterwards too" True muted discord
kill $GAME
if [ -f "${SPEECH:-}" ]; then
  play -i "$SPEECH" -t 3.5 & P=$!; check "I talk: microphone open" False muted discord
  wait $P; check "silent again: microphone closed" True muted discord
fi
ogb set voice_gate off >/dev/null; check "switched off: microphone open" False muted discord
pactl set-default-source opengamebar_mic; kill -9 $APP; wait $APP 2>/dev/null; "$BIN/opengamebar" 2>>"$T/log" & APP=$!; sleep 2.5
check "after a crash exactly one microphone, not connected to itself" 1 source_there
check "still listens to the real microphone" 1 sh -c "pactl -f json list source-outputs | python3 -c \"import json,sys; print(sum(s['properties'].get('application.name')=='OpenGameBar' for s in json.load(sys.stdin)))\""
ogb set noise_filter off >/dev/null; check "switched off: microphone disappears" 0 source_there
;;
voice) # the microphone only opens when talking, and the music makes room
room
# vowel with overtones and slightly wavering pitch; needs no recording, so it always runs
VOICE="0.25*(sin(2*PI*150*t+3*sin(2*PI*2*t))+0.7*sin(4*PI*150*t+6*sin(2*PI*2*t))+0.5*sin(6*PI*150*t+9*sin(2*PI*2*t))+0.3*sin(8*PI*150*t+12*sin(2*PI*2*t)))"
talk() { play -f lavfi -i "aevalsrc='$VOICE':s=48000:d=$1"; }
stays_closed() { # description, runs meanwhile
  local open=0; "${@:2}" & local p=$!; while kill -0 $p 2>/dev/null; do [ "$(muted discord)" = True ] || open=$((open + 1)); sleep 0.05; done
  if [ $open = 0 ]; then echo "ok    $1"; else echo "FAILED $1: open $open times"; FAILED=1; fi
}
loudness() { ffmpeg -v info -i "$(ls "$HOME"/Videos/OpenGameBar/*/*.mp4 "$HOME"/Videos/OpenGameBar/*.mp4 2>/dev/null | tail -1)" -vn -af volumedetect -f null - 2>&1 | grep -a -o 'max_volume: -*[0-9]*' | cut -d' ' -f2; }
film() { press ctrl+F10; sleep 1; talk 2; press ctrl+F10; sleep 1.5; local db; db=$(loudness); if [ "${db:--99}" -gt -40 ]; then echo heard; else echo silent; fi; }
check "recording: the own voice stays out" silent film; ogb set record_voice on >/dev/null; sleep 1; check "wanted: the own voice is in it" heard film
touch "$T/nomic"; ffmpeg -v error -f lavfi -i "sine=440:duration=8" -f s16le -ar 48000 -ac 1 - | pacat --playback --raw --rate=48000 --channels=1 --device=out --client-name=Tone & P=$!; sleep 0.5
check "microphone not available: the other sound is recorded all the same" heard film; wait $P; rm "$T/nomic"
ogb mute remove discord >/dev/null; sleep 1; check "switched off: microphone always open" False muted discord
ogb set voice_gate on >/dev/null; check "silent: microphone closed" True muted discord; check "silent: music normal" 80 volume spotify
talk 5 & P=$!; check "I talk: microphone open" False muted discord; check "I talk: music quieter" 16 volume spotify; wait $P
check "silent again: microphone closed" True muted discord; check "silent again: music as before" 80 volume spotify
talk 1.5; O=0; for i in 1 2 3 4 5 6; do [ "$(muted discord)" = False ] || O=1; sleep 0.05; done; talk 1.5 & P=$!; sleep 0.5; [ "$(muted discord)" = False ] || O=1
check "short pause in a sentence: stays open" 0 echo $O; wait $P; check "closed afterwards" True muted discord
stays_closed "whistling does not open it" play -f lavfi -i "sine=1500:duration=2"
stays_closed "a fan does not open it" play -f lavfi -i "anoisesrc=amplitude=0.05:duration=2"
if [ -f "${SPEECH:-}" ]; then play -i "$SPEECH" -t 3.5 & P=$!; check "real recording: microphone open" False muted discord; wait $P; check "and closed again" True muted discord; fi
"$T/fakegame" 2>/dev/null & GAME=$!; sleep 0.7; game_front >/dev/null; xdotool keydown v; sleep 0.3
stays_closed "talking to the team with push-to-talk: voice chat hears nothing" talk 2.5; xdotool keyup v; kill $GAME; sleep 1.5
kill -9 $APP; wait $APP 2>/dev/null; check "crash with the microphone closed" True muted discord
ogb set voice_gate off >/dev/null; "$BIN/opengamebar" 2>>"$T/log" & APP=$!; check "the next start opens it again" False muted discord
pactl set-source-output-mute "$(field source-outputs discord "s['index']")" 1; ogb set voice_gate on >/dev/null; sleep 1.5
stays_closed "muted by the user: talking does not open it" talk 2.5; check "and the music stayed normal" 80 volume spotify
ogb set voice_gate off >/dev/null; sleep 1; check "the user's own mute stays afterwards too" True muted discord
;;
arrange) # move and resize the overlay over the game with the mouse
setting() { ogb get "$1" | python3 -c "import json,sys; print(json.load(sys.stdin)['$1']${2:-})"; }
drag() { xdotool mousemove "$1" "$2"; sleep 0.3; xdotool mousedown 1; for i in 1 2 3 4 5 6 7 8; do xdotool mousemove $(($1 + ($3 - $1) * i / 8)) $(($2 + ($4 - $2) * i / 8)); sleep 0.05; done; sleep 0.2; xdotool mouseup 1; }
ogb bind add Ctrl+F6 Arrange >/dev/null; sleep 1
open() { for i in 1 2 3 4; do press ctrl+F6; sleep 1; [ "$(windows arranging)" = 1 ] && break; done; windows arranging; }
check "outside a game: the shortcut opens it" 1 open; sleep 0.5
[ -n "${PICTURES:-}" ] && import -window root "$PICTURES/arrange.png"
drag 100 60 1750 860; check "dropped at the bottom right" bottom-right setting overlay_anchor
xdotool mousemove 1800 800; for i in 1 2 3 4 5 6; do xdotool click 5; sleep 0.1; done; check "the wheel makes it smaller" True setting overlay_scale "<1"
[ -n "${PICTURES:-}" ] && import -window root "$PICTURES/arranged.png"
xdotool key Escape; check "Escape ends it" 0 windows arranging
"$T/fakegame" 2>/dev/null & GAME=$!; check "game is in front" $GAME game_front; sleep 0.5
check "over a game" 1 open; sleep 0.5; drag 1800 950 960 150
check "the game gets its own place" 1 setting overlay_games "['fakegame']['anchor']"; check "and the general one stays" bottom-right setting overlay_anchor
xdotool key Return; check "Enter ends it" 0 windows arranging; check "the game is in front again" $GAME game_front
check "once more" 1 open; sleep 1.5; check "it stays while it has the focus" 1 windows arranging
xdotool windowactivate "$(xdotool search --pid $GAME | tail -1)"; check "going to another window ends it" 0 windows arranging
kill $GAME
;;
menu) # quick menu over the game
ogb bind add Ctrl+F7 Menu >/dev/null; ogb set replay on >/dev/null; sleep 1
"$T/fakegame" 2>/dev/null & GAME=$!; check "game is in front" $GAME game_front; sleep 0.5
open() { for i in 1 2 3 4; do press ctrl+F7; sleep 1; [ "$(windows 'quick menu')" = 1 ] && break; done; windows 'quick menu'; }
check "the shortcut opens it" 1 open; sleep 1.5
[ -n "${PICTURES:-}" ] && import -window root "$PICTURES/menu.png"
check "it stays while it has the focus" 1 windows 'quick menu'
xdotool key Escape; check "Escape closes it" 0 windows 'quick menu'; check "the game is in front again" $GAME game_front
check "once more" 1 open; press ctrl+F7; check "the shortcut closes it too" 0 windows 'quick menu'
check "and again" 1 open; sleep 0.8; xdotool windowactivate "$(xdotool search --pid $GAME | tail -1)"; check "going back to the game closes it" 0 windows 'quick menu'
kill $GAME
;;
messages) # what messengers send shows over the game, only from chosen programs
for p in Loud MicMuted Volume Status Music VoiceChat Recording Notices; do ogb overlay set $p off >/dev/null; done
notify() { dbus-send --session --type=method_call --dest=org.freedesktop.Notifications /org/freedesktop/Notifications org.freedesktop.Notifications.Notify \
  string:"$1" uint32:0 string: string:"$2" string:"$3" array:string: dict:string:string: int32:-1; }
never() { # description, runs first
  local i seen=0; "${@:2}"; for i in $(seq 20); do [ "$(windows Overlay)" = 0 ] || seen=1; sleep 0.1; done
  if [ $seen = 0 ]; then echo "ok    $1"; else echo "FAILED $1"; FAILED=1; fi
}
monitors() { pgrep -c -P $APP dbus-monitor; }
"$T/fakegame" 2>/dev/null & GAME=$!; check "game is in front" $GAME game_front
sleep 1.5; check "nothing listens by default" 0 monitors
never "nothing shows by default" notify Signal Anna "Are you coming?"
ogb messages add signal >/dev/null; check "chosen: listens" 1 monitors; sleep 1
never "another program stays out" notify SignalRGB Lights "New effect"
notify Signal Anna "Are you <b>coming</b>?"; check "a message shows" 1 windows Overlay
sleep 0.5; [ -n "${PICTURES:-}" ] && import -window root "$PICTURES/messages.png"
check "and the game stays in front" $GAME game_front; check "it goes by itself" 0 windows Overlay
kill $GAME; check "without a game nothing listens" 0 monitors
never "and nothing shows" notify Signal Anna "Desktop"
"$T/fakegame" 2>/dev/null & GAME=$!; check "back in the game" $GAME game_front; check "listens again" 1 monitors
ogb messages remove signal >/dev/null; check "switched off: stops at once" 0 monitors
check "no message in the settings or the log" 0 sh -c "grep -rlE 'Anna|coming' '$OPENGAMEBAR_DIR' '$T/log' | wc -l"
kill $GAME
;;
cs2music) # music kits off while the user's own music is playing
kits() { [ -f "$KITS" ] && grep -v '^//' "$KITS" | tr -d '"' | sed 's/snd_//;s/_volume//' | xargs; }
loaded() { ogb check | python3 -c "import json,sys; print(json.load(sys.stdin)['cs2_music_kits_file_loaded'])"; }
muted() { ogb check | python3 -c "import json,sys; print(json.load(sys.stdin)['cs2_music_kits_muted'])"; }
sleep 6; check "switched off: no file created" 1 sh -c "[ -f '$KITS' ]; echo \$?"; echo "bind x y" > "${KITS%/*}/autoexec.cfg"
ogb set cs2_kits_off on >/dev/null; check "music playing: music kits muted, 10 second music not" "mvp 0 roundend 0" kits
check "the game loads the file on start" True loaded; check "and the own autoexec is still there" "bind x y" head -1 "${KITS%/*}/autoexec.cfg"
volumes 0 0; sleep 6; check "CS2 picked up the zeros: stays muted" "mvp 0 roundend 0" kits; check "and that is what the check says" True muted
pkill -f "$T/spotify"; check "player quit: old volumes back" "mvp 0.16 roundend 0.2" kits
volumes 0.16 0.2; check "restored: nothing left to do" "" kits; check "audible again, says the check" False muted
"$T/spotify" --playback /dev/zero 2>/dev/null & check "player back: muted again" "mvp 0 roundend 0" kits
volumes 0.5 0; sleep 6; ogb set cs2_kits_off off >/dev/null; check "one slider changed in game: the other still comes back" "mvp 0.5 roundend 0.2" kits; check "and the autoexec is as before" "bind x y" cat "${KITS%/*}/autoexec.cfg"
volumes 0.5 0.2; sleep 6; ogb set cs2_kits_off on >/dev/null; check "switched on again" "mvp 0 roundend 0" kits; volumes 0 0
kill $APP; wait $APP 2>/dev/null; check "app quit: music kits come back" "mvp 0.5 roundend 0.2" kits
;;
gallery) # screenshots and clips of Steam, and parts of videos
export TMPDIR=$T/tmp; ACCOUNT=$HOME/.local/share/Steam/userdata/1; CLIP=$ACCOUNT/gamerecordings/clips/clip_44_20260101_200000; PIECES=$CLIP/video/bg_44
mkdir -p "$TMPDIR" "$PIECES" "$ACCOUNT/760/remote/730/screenshots" "$HOME/.local/share/Steam/steamapps" "$HOME/Videos/OpenGameBar/Some Game"
printf '"appid" "730"\n"name" "Counter-Strike 2"\n' > "$HOME/.local/share/Steam/steamapps/appmanifest_730.acf"
sound=(-f lavfi -i sine=frequency=440:sample_rate=48000); picture=(-f lavfi -i testsrc2=size=640x360:rate=30)
ffmpeg -v error "${picture[@]}" -frames:v 1 "$ACCOUNT/760/remote/730/screenshots/1.jpg"
ffmpeg -v error "${picture[@]}" "${sound[@]}" -t 6 -c:v libx264 -preset ultrafast -c:a aac "$HOME/Videos/OpenGameBar/Some Game/a.mp4"
(cd "$PIECES" && ffmpeg -v error "${picture[@]}" "${sound[@]}" -t 9 -c:v libx264 -preset fast -bf 2 -g 60 -c:a aac -f dash -seg_duration 2 -use_template 1 -use_timeline 0 \
  -init_seg_name 'init-stream$RepresentationID$.m4s' -media_seg_name 'chunk-stream$RepresentationID$-$Number%05d$.m4s' session.mpd)
sed -i -E 's/mediaPresentationDuration="[^"]*"/mediaPresentationDuration="PT5S"/; s/(<Period[^>]*start=)"[^"]*"/\1"PT1.5S"/' "$PIECES/session.mpd"
state() { find "$HOME/.local/share/Steam" -type f -printf '%p %s %T@\n' | sort | md5sum; }; BEFORE=$(state)
seconds() { ffprobe -v error -show_entries format=duration -of csv=p=0 "$1" | cut -c1-3; }
written() { ogb gallery clip "$@" | python3 -c "import json,sys; print(json.load(sys.stdin)['written'])"; }
check "all games are found" "['Counter-Strike 2', 'Some Game', 'Steam 44']" sh -c "'$BIN/ogb' gallery | python3 -c \"import json,sys; print(sorted(g['game'] for g in json.load(sys.stdin)))\""
NEW=$(written "$HOME/Videos/OpenGameBar/Some Game/a.mp4" 1.5 4); check "a part of a recording" 2.5 seconds "$NEW"
check "goes into the folder of the game" "Some Game" sh -c "basename \"\$(dirname '$NEW')\""; check "the original stays" 6.0 seconds "$HOME/Videos/OpenGameBar/Some Game/a.mp4"
NEW=$(written "$CLIP" 0 0:03); check "a part of a Steam clip" 3.0 seconds "$NEW"
ALL=$TMPDIR/opengamebar-clips/clip_44_20260101_200000.mp4; check "the whole clip is as long as Steam says" 5.0 seconds "$ALL"
check "every picture and sound in it can be decoded" "" ffmpeg -v error -i "$ALL" -f null -
check "it begins where Steam says" same sh -c "ffmpeg -v error -i '$ALL' -frames:v 1 '$T/a.png'; ffmpeg -v error -f lavfi -i testsrc2=size=640x360:rate=30 -ss 1.5 -frames:v 1 '$T/b.png'; ffmpeg -i '$T/a.png' -i '$T/b.png' -lavfi ssim -f null - 2>&1 | grep -oE 'All:[0-9.]+' | awk -F: '{print (\$2 > 0.95) ? \"same\" : \"other \" \$2}'"
SMALL=$(ogb gallery clip "$HOME/Videos/OpenGameBar/Some Game/a.mp4" 0 5 --size 2 | python3 -c "import json,sys; print(json.load(sys.stdin)['written'])")
check "a clip for a chat is small enough" ok sh -c "[ \$(stat -c %s '$SMALL') -le 2000000 ] && echo ok"; check "and as long as wanted" 5.0 seconds "$SMALL"
codec() { ffprobe -v error -select_streams v -show_entries stream=codec_name,codec_tag_string -of csv=p=0 "$1"; }
check "a clip is H.264, which plays everywhere" "h264,avc1" codec "$SMALL"
ogb set clip_hevc on >/dev/null; NEW=$(ogb gallery clip "$HOME/Videos/OpenGameBar/Some Game/a.mp4" 0 5 --size 2 | python3 -c "import json,sys; print(json.load(sys.stdin)['written'])")
check "or H.265 if wanted" "hevc,hvc1" codec "$NEW"; check "which is also small enough" ok sh -c "[ \$(stat -c %s '$NEW') -le 2000000 ] && echo ok"; ogb set clip_hevc off >/dev/null
# never the real service: a server on this computer that keeps what it gets
python3 -c "
import http.server
class Service(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        open('$T/sent','wb').write(self.rfile.read(int(self.headers['Content-Length'])))
        self.send_response(200); self.end_headers(); self.wfile.write(b'https://litter.catbox.moe/abc123.mp4')
    def log_message(self, *a): pass
http.server.HTTPServer(('127.0.0.1', $((3840 + NUMBER))), Service).handle_request()" & sleep 0.5
LINK=$(OPENGAMEBAR_UPLOAD=http://127.0.0.1:$((3840 + NUMBER))/ ogb gallery link "$SMALL" | python3 -c "import json,sys; print(json.load(sys.stdin)['link'])")
check "a link for friends" https://litter.catbox.moe/abc123.mp4 echo "$LINK"
check "the whole clip was sent, without its name" "True False" python3 -c "d=open('$T/sent','rb').read(); print(open('$SMALL','rb').read() in d, b' clip.mp4' in d)"
check "a file outside is refused" 1 sh -c "'$BIN/ogb' gallery clip /etc/passwd 0 1 2>/dev/null; echo \$?"
check "nothing half done is left" 0 sh -c "find '$T' -name '*.part.*' | wc -l"; check "Steam's files are untouched" "$BEFORE" state
# the window that shows and cuts them; places inside of it are fixed for its first size
place() { read -r X Y < <(xwininfo -name "$1" | awk '/Absolute/ {printf "%s ", $NF}'); }; at() { xdotool mousemove $((X + $1)) $((Y + $2)) click 1; }
shot() { [ -z "${PICTURES:-}" ] || ffmpeg -v error -y -f x11grab -video_size 1920x1080 -i "$DISPLAY" -frames:v 1 "$PICTURES/$1.png"; }
place OpenGameBar; at 90 352; sleep 1.5; shot capture; at 325 530
look() { xdotool search --onlyvisible --name '^Some Game' 2>/dev/null | wc -l; }; newest() { seconds "$(ls -t "$HOME/Videos/OpenGameBar/Some Game"/*.mp4 | head -1)"; }
check "a click on a video opens a window for it" 1 look; sleep 1; check "it plays with sound" OpenGameBar field sink-inputs ffmpeg "s['properties']['application.name']"; shot viewer
xdotool key space; sleep 0.5; check "the space bar stops it" "" field sink-inputs ffmpeg "s['index']"
place 'Some Game – OpenGameBar'; at 255 793; sleep 1.5; for key in shift+Left shift+Left shift+Left shift+Left shift+Left shift+Right i shift+Right shift+Right o; do xdotool key $key; sleep 0.3; done
sleep 0.5; shot cut; at 80 793; check "a clip from the first to the third second" 2.0 newest
drag() { local x; xdotool mousemove $((X + $1)) $((Y + 609)) mousedown 1; for i in 1 2 3 4 5 6 7 8; do x=$(($1 + ($2 - $1) * i / 8)); xdotool mousemove $((X + x)) $((Y + 609)); sleep 0.05; done; sleep 0.2; xdotool mouseup 1; sleep 0.5; }
sleep 1; at 255 793; sleep 1; drag 1158 592; shot dragged; at 80 793; check "or by dragging its end to the middle" 2.5 newest
# Ctrl and the wheel at the left edge: two of five seconds are left, the wheel alone goes to the last two
sleep 1; at 255 793; sleep 1; xdotool mousemove $((X + 30)) $((Y + 609)) keydown ctrl; for i in 1 2 3 4 5 6 7 8; do xdotool click 4; sleep 0.05; done; xdotool keyup ctrl; sleep 1; shot closer
drag 22 590; for i in $(seq 25); do xdotool click 5; sleep 0.05; done; sleep 1; shot further; drag 1158 590; shot both; at 80 793; check "zoomed in and moved with the wheel: both ends where they were put" 3.0 newest
sleep 0.5; xdotool key f; check "full screen" 1920x1080 sh -c "xwininfo -name 'Some Game – OpenGameBar' | awk '/Width|Height/ {print \$2}' | paste -sd x"; shot full
xdotool key Escape; sleep 0.5; xdotool key Escape; check "Escape leaves it and then closes the window" 0 look
;;
replay) # the last seconds of the game, saved after they happened
buffering() { pgrep -c -P $APP ffmpeg; }; clips() { find "$HOME/Videos" -name '*.mp4' 2>/dev/null; }
color() { ffmpeg -v error -ss "$1" -i "$(clips | tail -1)" -frames:v 1 -vf crop=20:20:1880:1040,scale=1:1 -f rawvideo -pix_fmt rgb24 - | od -An -tu1 | awk '{print ($1 > 150) ? "red" : ($3 > 150) ? "blue" : "other"}'; }
"$T/fakegame" 2>/dev/null & GAME=$!; check "game is in front" $GAME game_front; xsetroot -solid '#0000ff'
sleep 1.5; check "nothing is kept unless the user wants it" 0 buffering
ogb set replay on replay_seconds 10 >/dev/null; check "with the game in front it begins" 1 buffering
sleep 11; check "nothing is written yet" "" clips
xsetroot -solid '#ff0000'; sleep 4; press ctrl+F8; check "the key saves a video" 1 sh -c "find '$HOME/Videos' -name '*.mp4' | wc -l"
check "it has a readable end" ok sh -c "ffprobe -v error '$(sleep 2; clips)' && echo ok"
check "as long as chosen" 10.0 sh -c "ffprobe -v error -show_entries format=duration -of csv=p=0 '$(clips)' | cut -c1-4"
check "picture and sound can be decoded" "" ffmpeg -v error -i "$(clips)" -f null -; check "with sound" aac ffprobe -v error -select_streams a -show_entries stream=codec_name -of csv=p=0 "$(clips)"
check "it begins before the moment" blue color 1; check "and ends after it" red color 9
ogb bind add Ctrl+F7 Menu >/dev/null; kill $GAME; check "on the desktop nothing is recorded" 0 buffering; sleep 1
for i in 1 2 3 4; do press ctrl+F7; sleep 1.5; [ "$(windows 'quick menu')" = 1 ] && break; done
# the button lies across the whole menu, above the switches; the others do nothing to the files
eval "$(xdotool search --name 'quick menu' getwindowgeometry --shell | grep -E '^(X|Y|WIDTH)=')"; xdotool mousemove $((X + WIDTH / 2)) $((Y + 300)) click 1
check "its last seconds can still be saved from the quick menu" 2 sh -c "find '$HOME/Videos' -name '*.mp4' | wc -l"
;;
esac
check "output device unchanged" "$OUTPUT" output
kill $APP; sleep 0.3
check "also after quitting" "$OUTPUT" output
grep -v -i -E "^$|libEGL|MESA|xkbcommon" "$T/log" | head -20
exit $FAILED
