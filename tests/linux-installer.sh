#!/bin/bash
# Installs from a folder like the finished package into an empty home, updates and removes it again.
# tests/linux-installer.sh <folder with install.sh and the programs>
set -eu
package="$(cd "$1" && pwd)"
HOME="$(mktemp -d /tmp/ogb-home.XXXXXX)"
export HOME
unset XDG_DATA_HOME XDG_CONFIG_HOME OPENGAMEBAR_DIR
app="$HOME/.local/share/opengamebar"
check() { if eval "$2"; then echo "ok      $1"; else echo "FAILED  $1"; exit 1; fi; }
"$package/install.sh"
check "the command works" '"$HOME/.local/bin/ogb" version | grep -q version'
check "the menu entry starts the program" 'grep -qx "Exec=\"$app/opengamebar\"" "$HOME/.local/share/applications/opengamebar.desktop"'
check "it has an icon" '[ -s "$HOME/.local/share/icons/hicolor/scalable/apps/opengamebar.svg" ]'
"$HOME/.local/bin/ogb" set drunk on > /dev/null
"$package/install.sh" > /dev/null
check "a second time keeps the settings" '"$HOME/.local/bin/ogb" get drunk | grep -q true'
"$package/install.sh" --remove
check "removed" '[ ! -e "$app" ] && [ ! -e "$HOME/.local/bin/ogb" ] && [ ! -L "$HOME/.local/bin/ogb" ] && [ ! -e "$HOME/.local/share/applications/opengamebar.desktop" ]'
check "the settings are still there" '[ -s "$HOME/.config/opengamebar/config.json" ]'
echo foreign > "$HOME/.local/bin/ogb"
"$package/install.sh" > /dev/null; "$package/install.sh" --remove > /dev/null
check "a foreign program of the same name stays" '[ "$(cat "$HOME/.local/bin/ogb")" = foreign ]'
echo "ALL OK"
