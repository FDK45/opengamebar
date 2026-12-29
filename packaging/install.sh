#!/bin/sh
# Installs OpenGameBar for the current user, without root. Start it from the unpacked folder:
#   ./install.sh            install or update
#   ./install.sh --remove   uninstall; your settings stay in ~/.config/opengamebar
set -eu
: "${HOME:?}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
app="${data:?}/opengamebar"
bin="${HOME:?}/.local/bin"
entry="${data:?}/applications/opengamebar.desktop"
autostart="${XDG_CONFIG_HOME:-${HOME:?}/.config}/autostart/opengamebar.desktop"
icon="${data:?}/icons/hicolor/scalable/apps/opengamebar.svg"
files="opengamebar ogb README.md AGENTS.md LICENSE"

if [ "${1:-}" = --remove ]; then
  if [ -x "$app/ogb" ]; then
    "$app/ogb" restore > /dev/null 2>&1 || true
    "$app/ogb" disconnect-cs2 > /dev/null 2>&1 || true
    "$app/ogb" disconnect-rocket-league > /dev/null 2>&1 || true
  fi
  for name in $files; do
    for end in "" .old .old1 .old2 .old3; do rm -f "${app:?}/${name:?}$end"; done
  done
  for name in opengamebar ogb; do
    if [ "$(readlink "$bin/$name" 2> /dev/null || true)" = "$app/$name" ]; then rm "${bin:?}/${name:?}"; fi
  done
  rm -f "${entry:?}" "${icon:?}" "${autostart:?}"
  rmdir "${app:?}" 2> /dev/null || true
  echo "OpenGameBar is removed. If it is still running, quit it now."
  exit 0
fi

here="$(cd "$(dirname "$0")" && pwd)"
"$here/ogb" version > /dev/null || { echo "This version does not run on your system." >&2; exit 1; }
mkdir -p "$app" "$bin" "$(dirname "$entry")" "$(dirname "$icon")"
for name in $files; do
  # a running program cannot be overwritten, but it can be replaced
  cp "$here/$name" "$app/$name.new"
  mv -f "$app/$name.new" "$app/$name"
done
for name in opengamebar ogb; do
  # leave a program of the same name alone that is not ours
  if [ ! -L "$bin/$name" ] && [ ! -e "$bin/$name" ]; then ln -sfn "$app/$name" "$bin/$name"; fi
done
cp "$here/logo.svg" "$icon"
cat > "$entry" <<END
[Desktop Entry]
Type=Application
Name=OpenGameBar
Comment=Music and volume that follow your game
Comment[de]=Alles rund um dein Spiel
Exec="$app/opengamebar"
Icon=opengamebar
Categories=Game;Utility;
END
# whoever had it start with the system from another folder gets the installed one
if [ -e "$autostart" ]; then
  printf '[Desktop Entry]\nType=Application\nName=OpenGameBar\nExec="%s" --tray\n' "$app/opengamebar" > "$autostart"
fi
echo "OpenGameBar is installed. Find it in your application menu or start $app/opengamebar"
