#!/bin/bash
# Ende-zu-Ende-Test auf einem unsichtbaren Bildschirm. Spotify, Discord und das Spiel sind
# umbenannte Hilfsprogramme. Aufruf: tests/linux-e2e.sh <Ordner mit opengamebar und ogb> [Teil]
# Ohne Teil laufen alle Teile gleichzeitig, jeder mit eigenem Bildschirm, Ton und Port.
set -u
PARTS=(regeln drunk musik tasten sprechen absturz filter stimme cs2musik)
if [ $# -lt 2 ]; then
  LOGS=$(mktemp -d); PIDS=(); FAILED=0
  # jeder Teil zeichnet mit Software-Grafik; auf kleinen Rechnern deshalb weniger zugleich
  ATONCE=$(($(nproc) / 2)); [ $ATONCE -lt 2 ] && ATONCE=2
  for i in "${!PARTS[@]}"; do
    while [ "$(jobs -rp | wc -l)" -ge $ATONCE ]; do sleep 0.2; done
    NUMBER=$i bash "$0" "$1" "${PARTS[$i]}" >"$LOGS/$i" 2>&1 & PIDS+=($!)
  done
  for i in "${!PIDS[@]}"; do wait "${PIDS[$i]}" || FAILED=1; echo "== ${PARTS[$i]}"; cat "$LOGS/$i"; done
  rm -rf "$LOGS"; [ $FAILED = 0 ] && echo "ALLES OK"
  exit $FAILED
fi
BIN=$(realpath "$1"); T=$(mktemp -d); FAILED=0; NUMBER=${NUMBER:-0}
export OPENGAMEBAR_PORT=$((3740 + NUMBER))
export XDG_RUNTIME_DIR=$T/run HOME=$T/home XDG_CONFIG_HOME=$T/config OPENGAMEBAR_DIR=$T/ogb DISPLAY=:$((60 + NUMBER)) LANG=C.UTF-8
mkdir -p "$XDG_RUNTIME_DIR" "$HOME" "$XDG_CONFIG_HOME" "$OPENGAMEBAR_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
export PULSE_SERVER=unix:$XDG_RUNTIME_DIR/pulse/native
trap 'kill $(jobs -p) 2>/dev/null; wait 2>/dev/null; rm -rf "$T"' EXIT
ogb() { "$BIN/ogb" "$@"; }
check() { # Beschreibung, erwartetes Ergebnis, Kommando
  local got i
  for i in $(seq 200); do got=$("${@:3}" 2>&1); [ "$got" = "$2" ] && break; sleep 0.1; done
  if [ "$got" = "$2" ]; then echo "ok    $1"; else echo "FEHLER $1: erwartet '$2', bekommen '$got'"; FAILED=1; fi
}
field() { # sink-inputs|source-outputs, Programm, jq-aehnlicher Ausdruck in Python
  pactl -f json list "$1" 2>/dev/null | python3 -c "
import json,sys
for s in json.load(sys.stdin):
    if s['properties'].get('application.process.binary')=='$2': print($3); break"
}
volume() { field sink-inputs "$1" "max(int(c['value_percent'].strip().strip('%')) for c in s['volume'].values())"; }
muted() { field source-outputs "$1" "s['mute']"; }
press() { xdotool keydown "$1"; sleep 0.08; xdotool keyup "$1"; } # so lange wie ein Mensch
press_until() { # Taste, alter Wert, Kommando: die App uebernimmt ein neues Kuerzel mit etwas Verzoegerung
  local i j
  for i in 1 2 3 4 5; do press "$1"; for j in $(seq 15); do [ "$("${@:3}")" != "$2" ] && return; sleep 0.1; done; done
}
game_front() { # wie beim Spielen: das Fenster der App ist nicht im Weg
  xdotool search --name '^OpenGameBar$' windowminimize >/dev/null 2>&1; xdotool search --pid $GAME windowactivate >/dev/null 2>&1; sleep 0.2; xdotool getactivewindow getwindowpid; }
room() { # nachgestelltes Mikrofon, in das der Test hineinspielt
  pactl load-module module-null-sink sink_name=room >/dev/null
  pactl load-module module-remap-source master=room.monitor source_name=headset >/dev/null; pactl set-default-source headset
}
play() { ffmpeg -v error "$@" -ar 48000 -ac 1 -f f32le - | pacat --playback --raw --format=float32le --rate=48000 --channels=1 --latency-msec=20 --device=room --client-name=Test; }
windows() { xwininfo -root -tree | grep -c "OpenGameBar $1"; }

Xvfb $DISPLAY -screen 0 "${SCREEN:-1920x1080x24}" >/dev/null 2>&1 &
sleep 0.7; openbox >/dev/null 2>&1 &
pulseaudio --exit-idle-time=-1 -n -L "module-native-protocol-unix" -L "module-null-sink sink_name=out" -L "module-null-source source_name=mic" >/dev/null 2>&1 &
for i in $(seq 30); do pactl info >/dev/null 2>&1 && break; sleep 0.1; done
# Ausgabegeraet, seine Lautstaerke und Stummschaltung gehoeren dem Nutzer
output() { pactl get-default-sink; pactl get-sink-volume out; pactl get-sink-mute out; }
pactl set-default-sink out; pactl set-sink-volume out 63%; OUTPUT=$(output)
cp "$(realpath "$(which pacat)")" "$T/spotify"; cp "$T/spotify" "$T/discord"; cp "$(which xterm)" "$T/fakegame"
"$T/spotify" --playback /dev/zero 2>/dev/null & "$T/discord" --record >/dev/null 2>&1 &
sleep 0.5; pactl set-sink-input-volume "$(field sink-inputs spotify "s['index']")" 80%

if [ $2 = drunk ] || [ $2 = musik ]; then # ein Musik-Player, der sich wie jeder andere beim System meldet, und ein Spiel mit Ton
  export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
  dbus-daemon --session --address=$DBUS_SESSION_BUS_ADDRESS --nofork >/dev/null 2>&1 &
  sleep 0.5; echo Playing >"$T/status"; /usr/bin/python3 "$(dirname "$0")/fake-player.py" "$T/status" &
  cp "$T/spotify" "$T/dota2"; "$T/dota2" --playback /dev/zero 2>/dev/null &
  # the window of the same game: a report only counts for the game in front
  mkdir "$T/window"; cp "$(which xterm)" "$T/window/dota2"; ogb game add dota2 >/dev/null
fi
if [ $2 = cs2musik ]; then # nachgestellter Steam-Ordner
  STEAM=$HOME/.local/share/Steam; KITS=$STEAM/steamapps/common/Counter-Strike\ Global\ Offensive/game/csgo/cfg/opengamebar_music.cfg; ACCOUNT=$STEAM/userdata/1
  mkdir -p "$(dirname "$KITS")" "$ACCOUNT/730/local/cfg" "$ACCOUNT/config"
  volumes() { printf '"x"\n{\n"snd_mvp_volume$4" "%s"\n"snd_roundend_volume$4" "%s"\n"snd_tensecondwarning_volume$4" "0.3"\n}\n' "$1" "$2" >"$ACCOUNT/730/local/cfg/cs2_machine_convars.vcfg"; }
  launch() { printf '"UserLocalConfigStore"\n{\n"apps"\n{\n"730"\n{\n"LaunchOptions" "%s"\n}\n}\n}\n' "$1" >"$ACCOUNT/config/localconfig.vdf"; }
  volumes 0.16 0.2; launch -novid
fi
ogb game add fakegame >/dev/null; ogb set voice V >/dev/null; ogb mute add discord >/dev/null; ogb rule add Playing game 50 >/dev/null
"$BIN/opengamebar" 2>"$T/log" &
APP=$!
check "App laeuft" true sh -c "'$BIN/ogb' check | grep -c '\"app_running\": true' | sed 's/1/true/'"
check "Fenster ist offen" 1 sh -c "xwininfo -name OpenGameBar | grep -c IsViewable"; sleep 0.3
"$BIN/opengamebar"; check "zweiter Start beendet sich" 0 echo $?

case $2 in
regeln)
ogb game report dota2 playing >/dev/null; check "Runde laeuft: Musik auf 40 %" 32 volume spotify
ogb bind add Ctrl+F7 VolumeUp --app music --step 10 >/dev/null; sleep 1; press_until ctrl+F7 32 volume spotify
check "in der Runde lauter gestellt" 42 volume spotify; sleep 2.5; check "und es bleibt so" 42 volume spotify
ogb game report dota2 idle >/dev/null; check "Runde vorbei: Musik wie vorher" 80 volume spotify
ogb game report dota2 playing >/dev/null; check "naechste Runde: so laut wie eingestellt" 42 volume spotify
ogb rule preset Standard >/dev/null; ogb game report dota2 idle >/dev/null; check "wieder normal" 80 volume spotify
ogb game report dota2 playing >/dev/null; check "in a round again" 32 volume spotify; sleep 2.5
pactl set-sink-input-volume "$(field sink-inputs spotify "s['index']")" 50%; sleep 2.5; check "set in the system mixer: it stays" 50 volume spotify
ogb game report dota2 idle >/dev/null; check "and outside a round it is as before" 80 volume spotify
ogb rule preset Standard >/dev/null; sleep 0.5
check "fremde Meldung wird abgelehnt" 403 curl -s -o /dev/null -w '%{http_code}' -d '{"token":"x","game":"a","playing":true}' http://127.0.0.1:$OPENGAMEBAR_PORT
ogb game report dota2 playing >/dev/null; check "wieder leiser" 32 volume spotify
ogb set auto_mix off >/dev/null; check "Regeln aus: sofort normal, ohne Neustart der App" 80 volume spotify
ogb set auto_mix on >/dev/null; ogb game report dota2 idle >/dev/null; sleep 1
;;
drunk)
both() { echo "$(volume spotify) $(volume dota2)"; }
ogb game report dota2 playing >/dev/null; check "ohne Drunk Mode: Musik leise, Spiel nach eigener Regel" "32 50" both
ogb set drunk on >/dev/null; check "Drunk Mode: Musik vorn, Spiel zurueck" "60 45" both
ogb rule --drunk preset FiftyFifty >/dev/null; check "50/50" "52 65" both
curl -s -d "{\"token\":\"$(python3 -c "import json;print(json.load(open('$OPENGAMEBAR_DIR/config.json'))['gsi_token'])")\",\"game\":\"dota2\",\"playing\":true,\"tight\":true}" http://127.0.0.1:$OPENGAMEBAR_PORT >/dev/null
check "es wird eng: Musik faellt stark ab" "12 65" both
echo Paused >"$T/status"; check "keine Musik: das Spiel tritt nicht zurueck" 50 volume dota2
echo Playing >"$T/status"; ogb game report dota2 playing >/dev/null; check "Musik wieder an" "52 65" both
"$T/window/dota2" 2>/dev/null & GAME=$!; sleep 0.7; game_front >/dev/null
ogb game report dota2 watching >/dev/null; check "aus der Runde: Musik voll" 100 volume spotify
ogb bind add Ctrl+F8 VolumeDown --app music --step 30 >/dev/null; sleep 1; press_until ctrl+F8 100 volume spotify
check "beim Zuschauen leiser gestellt" 70 volume spotify; sleep 2.5; check "und es bleibt so" 70 volume spotify
ogb game report dota2 playing >/dev/null; check "naechste Runde: wie vorher" "52 65" both
ogb game report dota2 watching >/dev/null; check "wieder aus der Runde: wie dort eingestellt" 70 volume spotify
ogb set music_watching off >/dev/null; check "ausgeschaltet: normale Lautstaerke" 80 volume spotify
ogb set drunk off >/dev/null; ogb game report dota2 idle >/dev/null; check "alles wieder wie vorher" "80 100" both; sleep 1
pactl set-sink-input-volume "$(field sink-inputs spotify "s['index']")" 100%; ogb set music_watching on music_watching_volume 1 >/dev/null; sleep 1
ogb game report dota2 watching >/dev/null; sleep 2; press_until ctrl+F8 100 volume spotify
check "auch bei voller normaler Lautstaerke leiser gestellt" 70 volume spotify; sleep 2.5; check "und auch das bleibt" 70 volume spotify
ogb game report dota2 idle >/dev/null; check "die normale ist noch die alte" 100 volume spotify
kill $GAME
;;
musik)
status() { cat "$T/status"; }
stays() { sleep 2; check "$1" "$2" status; } # hat die App nichts daran geaendert?
ogb rule preset Focus >/dev/null; ogb bind add Ctrl+F6 PlayPause >/dev/null; sleep 1
press_until ctrl+F6 Playing status; check "ausserhalb des Spiels anhalten" Paused status
press_until ctrl+F6 Paused status; check "und wieder starten" Playing status
ogb game report dota2 playing >/dev/null; check "Runde beginnt: Pause" Paused status
ogb game report dota2 idle >/dev/null; check "Runde vorbei: laeuft weiter" Playing status
echo Paused >"$T/status"; ogb game report dota2 playing >/dev/null; sleep 1; ogb game report dota2 idle >/dev/null; stays "vorher selbst angehalten: bleibt aus" Paused
echo Playing >"$T/status"; sleep 1; ogb game report dota2 playing >/dev/null; check "naechste Runde: Pause" Paused status; sleep 1.5
"$T/window/dota2" 2>/dev/null & GAME=$!; sleep 0.7; game_front >/dev/null; press_until ctrl+F6 Paused status; stays "im Spiel selbst gestartet: laeuft in der Runde weiter" Playing
press_until ctrl+F6 Playing status; ogb game report dota2 idle >/dev/null; stays "im Spiel wieder angehalten: bleibt nach der Runde aus" Paused
echo Playing >"$T/status"; sleep 1; ogb game report dota2 playing >/dev/null; check "wieder Pause zur Runde" Paused status; sleep 1.5
echo Playing >"$T/status"; sleep 1.5; echo Paused >"$T/status"; sleep 1.5; ogb game report dota2 idle >/dev/null; stays "direkt im Player gestartet und angehalten: bleibt aus" Paused
ogb set drunk on >/dev/null; echo Playing >"$T/status"; sleep 1.5; ogb game report dota2 playing >/dev/null; stays "Drunk Mode: die Musik laeuft in der Runde weiter" Playing
kill $GAME
;;
tasten)
press ctrl+alt+F9; ogb bind add Ctrl+F8 VolumeDown --app spotify --step 10 >/dev/null; sleep 1
press_until ctrl+F8 80 volume spotify; check "Kuerzel regelt Spotify" 70 volume spotify
press F8; sleep 0.3; check "ohne Strg passiert nichts" 70 volume spotify
ogb bind add Ctrl+F7 VolumeUp --app spotify --step 10 >/dev/null; sleep 1; press_until ctrl+F7 70 volume spotify; check "und zurueck" 80 volume spotify
sed -i 's/"loud_limit": [0-9.]*/"loud_limit": "kaputt"/' "$OPENGAMEBAR_DIR/config.json"
check "kaputtes Feld kostet nur sich selbst" '"Ctrl+F8"' sh -c "'$BIN/ogb' bind list | grep -o '\"Ctrl+F8\"'"
;;
sprechen)
xdotool keydown v; sleep 0.5; check "ohne Spiel im Vordergrund bleibt Discord offen" False muted discord; xdotool keyup v
"$T/fakegame" 2>/dev/null & GAME=$!; check "Spiel ist vorne" $GAME game_front; sleep 0.5
xdotool keydown v; check "Sprachtaste im Spiel: Discord stumm" True muted discord
check "Overlay ist da" 1 windows Overlay
xdotool keyup v; check "losgelassen: Discord wieder offen" False muted discord
TOKEN=$(python3 -c "import json;print(json.load(open('$OPENGAMEBAR_DIR/config.json'))['gsi_token'])")
say() { curl -s -o /dev/null -d "{\"token\":\"$TOKEN\",\"game\":\"fakegame\",\"playing\":true,\"typing\":$1}" http://127.0.0.1:$OPENGAMEBAR_PORT; sleep 0.3; }
say true; xdotool keydown v; sleep 0.5; check "im Chat ist die Sprachtaste nur ein Buchstabe" False muted discord; xdotool keyup v
say false; xdotool keydown v; check "Chat zu: sie gilt wieder" True muted discord; xdotool keyup v; check "und losgelassen" False muted discord
ogb mute remove discord >/dev/null; ogb set mute_all on >/dev/null; sleep 0.6
xdotool keydown v; check "ein Schalter fuer alle: Discord stumm" True muted discord; xdotool keyup v; check "und wieder offen" False muted discord
ogb set mute_all off >/dev/null; ogb mute add discord >/dev/null; sleep 0.6
pactl set-source-output-mute "$(field source-outputs discord "s['index']")" 1
xdotool keydown v; sleep 0.5; xdotool keyup v; sleep 0.6; check "eigene Stummschaltung bleibt" True muted discord
pactl set-source-output-mute "$(field source-outputs discord "s['index']")" 0
press alt+F9; check "Bildschirmfoto" 1 sh -c "ls '$HOME'/Pictures/OpenGameBar/*.png 2>/dev/null | wc -l"
press alt+F10; check "Aufnahme beginnt" 1 sh -c "ls '$HOME'/Videos/OpenGameBar/*.mp4 2>/dev/null | wc -l"; sleep 2; press alt+F10; sleep 1
check "Aufnahme mit Bild und Ton" "audio video" sh -c "ffprobe -v error -show_entries stream=codec_type -of csv=p=0 '$HOME'/Videos/OpenGameBar/*.mp4 | sort | xargs"
;;
absturz)
"$T/fakegame" 2>/dev/null & GAME=$!; check "Spiel ist vorne" $GAME game_front; sleep 0.5
ogb game report fakegame playing >/dev/null; check "leiser" 32 volume spotify
xdotool keydown v; check "stumm" True muted discord
kill -9 $APP; wait $APP 2>/dev/null; xdotool keyup v; kill $GAME
check "nach dem Absturz noch stumm" True muted discord
"$BIN/opengamebar" 2>>"$T/log" & APP=$!
check "Neustart hebt Stummschaltung auf" False muted discord
check "Neustart stellt Lautstaerke her" 80 volume spotify
"$T/fakegame" 2>/dev/null & GAME=$!; check "Spiel ist wieder vorne" $GAME game_front; sleep 0.5
ogb game report fakegame playing >/dev/null; check "wieder leiser" 32 volume spotify
check "ogb restore stoert die laufende App nicht" 1 sh -c "'$BIN/ogb' restore >/dev/null 2>&1; echo \$?"
xdotool keydown v; check "wieder stumm" True muted discord
kill -9 $APP; wait $APP 2>/dev/null; xdotool keyup v; kill $GAME; ogb restore >/dev/null
check "ogb restore ohne die App: Lautstaerke zurueck" 80 volume spotify; check "und das Mikrofon" False muted discord
"$BIN/opengamebar" 2>>"$T/log" & APP=$!; sleep 1
;;
filter)
room
level() { # Quelle: Lautstaerke in dB ueber 1,5 s
  timeout 1.5 parec --raw --format=float32le --rate=48000 --channels=1 --latency-msec=20 --device="$1" | python3 -c "
import sys,array,math
d=sys.stdin.buffer.read(); a=array.array('f',d[:len(d)//4*4])[9600:]
print(int(10*math.log10(sum(x*x for x in a)/max(len(a),1)+1e-10)))"
}
source_there() { pactl list short sources | grep -c opengamebar_mic; }
ogb set noise_filter on >/dev/null; check "virtuelles Mikrofon erscheint" 1 source_there
measure() { # Beschreibung, noetige Daempfung in dB (min max), ffmpeg-Quelle
  play "${@:4}" & sleep 0.8; level headset >"$T/a" & level opengamebar_mic >"$T/b"; wait $!; local drop=$(($(cat "$T/a") - $(cat "$T/b")))
  if [ $drop -ge "$2" ] && [ $drop -le "$3" ]; then echo "ok    $1: $drop dB leiser"; else echo "FEHLER $1: $drop dB leiser, erwartet $2 bis $3"; FAILED=1; fi
}
measure "Pfeifen" 30 200 -f lavfi -i "sine=1500:duration=3.5"
sleep 0.5; measure "Luefter" 20 200 -f lavfi -i "anoisesrc=amplitude=0.05:duration=3.5"
[ -f "${SPEECH:-}" ] && sleep 0.5 && measure "Stimme bleibt" -3 3 -i "$SPEECH" -t 3.5
# das Mikrofon im Voice-Chat geht nur beim Sprechen auf
ogb mute remove discord >/dev/null; ogb set voice_gate on >/dev/null; check "still: Mikrofon zu, auch ohne Auswahl" True muted discord
"$T/fakegame" 2>/dev/null & GAME=$!; sleep 0.7; game_front >/dev/null
xdotool keydown v; sleep 1; check "Sprechtaste im Spiel: Mikrofon bleibt zu" True muted discord; xdotool keyup v; sleep 0.5; check "und danach auch" True muted discord
kill $GAME
if [ -f "${SPEECH:-}" ]; then
  play -i "$SPEECH" -t 3.5 & P=$!; check "ich rede: Mikrofon offen" False muted discord
  wait $P; check "wieder still: Mikrofon zu" True muted discord
fi
ogb set voice_gate off >/dev/null; check "ausgeschaltet: Mikrofon offen" False muted discord
pactl set-default-source opengamebar_mic; kill -9 $APP; wait $APP 2>/dev/null; "$BIN/opengamebar" 2>>"$T/log" & APP=$!; sleep 2.5
check "nach Absturz genau ein Mikrofon, nicht mit sich selbst verbunden" 1 source_there
check "hoert weiter aufs echte Mikrofon" 1 sh -c "pactl -f json list source-outputs | python3 -c \"import json,sys; print(sum(s['properties'].get('application.name')=='OpenGameBar' for s in json.load(sys.stdin)))\""
ogb set noise_filter off >/dev/null; check "ausgeschaltet: Mikrofon verschwindet" 0 source_there
;;
stimme) # das Mikrofon geht nur beim Reden auf, und die Musik macht Platz
room
# Vokal mit Obertoenen und leicht schwankender Hoehe; braucht keine Aufnahme und laeuft deshalb immer
VOICE="0.25*(sin(2*PI*150*t+3*sin(2*PI*2*t))+0.7*sin(4*PI*150*t+6*sin(2*PI*2*t))+0.5*sin(6*PI*150*t+9*sin(2*PI*2*t))+0.3*sin(8*PI*150*t+12*sin(2*PI*2*t)))"
talk() { play -f lavfi -i "aevalsrc='$VOICE':s=48000:d=$1"; }
stays_closed() { # Beschreibung, laeuft waehrenddessen
  local open=0; "${@:2}" & local p=$!; while kill -0 $p 2>/dev/null; do [ "$(muted discord)" = True ] || open=$((open + 1)); sleep 0.05; done
  if [ $open = 0 ]; then echo "ok    $1"; else echo "FEHLER $1: $open-mal offen"; FAILED=1; fi
}
ogb mute remove discord >/dev/null; sleep 1; check "ausgeschaltet: Mikrofon immer offen" False muted discord
ogb set voice_gate on >/dev/null; check "still: Mikrofon zu" True muted discord; check "still: Musik normal" 80 volume spotify
talk 5 & P=$!; check "ich rede: Mikrofon offen" False muted discord; check "ich rede: Musik leiser" 16 volume spotify; wait $P
check "wieder still: Mikrofon zu" True muted discord; check "wieder still: Musik wie vorher" 80 volume spotify
talk 1.5; O=0; for i in 1 2 3 4 5 6; do [ "$(muted discord)" = False ] || O=1; sleep 0.05; done; talk 1.5 & P=$!; sleep 0.5; [ "$(muted discord)" = False ] || O=1
check "kurze Pause im Satz: bleibt offen" 0 echo $O; wait $P; check "danach zu" True muted discord
stays_closed "Pfeifen oeffnet nicht" play -f lavfi -i "sine=1500:duration=2"
stays_closed "Luefter oeffnet nicht" play -f lavfi -i "anoisesrc=amplitude=0.05:duration=2"
if [ -f "${SPEECH:-}" ]; then play -i "$SPEECH" -t 3.5 & P=$!; check "echte Aufnahme: Mikrofon offen" False muted discord; wait $P; check "und wieder zu" True muted discord; fi
"$T/fakegame" 2>/dev/null & GAME=$!; sleep 0.7; game_front >/dev/null; xdotool keydown v; sleep 0.3
stays_closed "mit Sprechtaste zum Team geredet: Voice-Chat hoert nichts" talk 2.5; xdotool keyup v; kill $GAME; sleep 1.5
kill -9 $APP; wait $APP 2>/dev/null; check "Absturz bei geschlossenem Mikrofon" True muted discord
ogb set voice_gate off >/dev/null; "$BIN/opengamebar" 2>>"$T/log" & APP=$!; check "naechster Start macht es wieder auf" False muted discord
pactl set-source-output-mute "$(field source-outputs discord "s['index']")" 1; ogb set voice_gate on >/dev/null; sleep 1.5
stays_closed "selbst stummgeschaltet: Reden oeffnet nicht" talk 2.5; check "und die Musik blieb normal" 80 volume spotify
ogb set voice_gate off >/dev/null; sleep 1; check "eigene Stummschaltung bleibt auch danach" True muted discord
;;
cs2musik) # Musikkits aus, solange die eigene Musik laeuft
kits() { [ -f "$KITS" ] && grep -v '^//' "$KITS" | tr -d '"' | sed 's/snd_//;s/_volume//' | xargs; }
loaded() { ogb check | python3 -c "import json,sys; print(json.load(sys.stdin)['cs2_music_kits_file_loaded'])"; }
sleep 6; check "ausgeschaltet: keine Datei angelegt" 1 sh -c "[ -f '$KITS' ]; echo \$?"
ogb set cs2_kits_off on >/dev/null; check "Musik laeuft: Musikkits stumm, 10-Sekunden-Musik nicht" "mvp 0 roundend 0" kits
check "Startoption fehlt" False loaded; launch "-novid +exec opengamebar_music"; check "Startoption eingetragen" True loaded
volumes 0 0; sleep 6; check "CS2 hat die Nullen uebernommen: bleibt stumm" "mvp 0 roundend 0" kits
pkill -f "$T/spotify"; check "Player beendet: alte Lautstaerken zurueck" "mvp 0.16 roundend 0.2" kits
volumes 0.16 0.2; check "zurueckgestellt: nichts mehr zu tun" "" kits
"$T/spotify" --playback /dev/zero 2>/dev/null & check "Player wieder an: wieder stumm" "mvp 0 roundend 0" kits
volumes 0.5 0; sleep 6; ogb set cs2_kits_off off >/dev/null; check "im Spiel einen Regler geaendert: der andere kommt trotzdem zurueck" "mvp 0.5 roundend 0.2" kits
volumes 0.5 0.2; sleep 6; ogb set cs2_kits_off on >/dev/null; check "wieder eingeschaltet" "mvp 0 roundend 0" kits; volumes 0 0
kill $APP; wait $APP 2>/dev/null; check "App beendet: Musikkits kommen zurueck" "mvp 0.5 roundend 0.2" kits
;;
esac
check "Ausgabegeraet unveraendert" "$OUTPUT" output
kill $APP; sleep 0.3
check "auch nach dem Beenden" "$OUTPUT" output
grep -v -i -E "^$|libEGL|MESA|xkbcommon" "$T/log" | head -20
exit $FAILED
