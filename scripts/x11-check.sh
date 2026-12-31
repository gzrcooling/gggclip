#!/usr/bin/env bash
# Use a fresh X server, bus and profile. Never send keystrokes to the host display.
set -eu
bin=$(realpath "${1:-/usr/bin/gggclip}")
test -x "$bin"
profile=$(mktemp -d)
trap 'rm -rf -- "$profile"' EXIT
mkdir -m 700 "$profile/run"
env -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS HOME="$profile" XDG_RUNTIME_DIR="$profile/run" \
  XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data" XDG_CACHE_HOME="$profile/cache" \
  XDG_SESSION_TYPE=x11 GDK_BACKEND=x11 xvfb-run -a -s "-screen 0 1280x860x24 -nolisten tcp" \
  dbus-run-session -- bash -se -- "$bin" <<'SESSION'
openbox > "$HOME/openbox.log" 2>&1 &
"$1" --autostart > "$HOME/desktop.log" 2>&1 &
app=$!
trap 'kill "$app" 2>/dev/null || true' EXIT
db="$XDG_DATA_HOME/com.ggzrcooling.gggclipboard/history.sqlite3"
# A fresh login must not open either the panel or the guide until requested.
for i in {1..100}; do
  if test -f "$db"; then break; fi
  sleep 0.2
done
test -f "$db" || { tail -10 "$HOME/desktop.log"; exit 1; }
sleep 2
if xdotool search --onlyvisible --name '^GGGclip($| )' >/dev/null; then exit 1; fi
test "$(sqlite3 "$db" "SELECT count(*) FROM local_state WHERE name='guide_pending'")" = 1
if test "${GGGCLIP_TEST_RELEASE:-0}" = 1; then
  grep -q '^Exec=.*--autostart' "$XDG_CONFIG_HOME/autostart/GGGclip.desktop"
fi
xdotool key ctrl+shift+v
guide=$(timeout 20 xdotool search --sync --onlyvisible --name '^GGGclip (Settings|设置)$' |head -1)
test -n "$guide" || { tail -10 "$HOME/desktop.log"; exit 1; }
xdotool windowactivate --sync "$guide" sleep 2 key Escape
window=$(timeout 20 xdotool search --sync --onlyvisible --name '^GGGclip$' |head -1)
test -n "$window" || { tail -10 "$HOME/desktop.log"; exit 1; }
sleep 3
test "$(sqlite3 "$db" "SELECT count(*) FROM local_state WHERE name='guide_pending'")" = 0
for item in one two three; do
  printf %s "$item" |xclip -selection clipboard
  sleep 1
done
actual=$(sqlite3 "$db" 'SELECT group_concat(text,",") FROM (SELECT text FROM clips ORDER BY id)')
test "$actual" = "one,two,three" || { echo "Unexpected capture sequence: $actual"; exit 1; }
xdotool key ctrl+shift+v sleep 1
if xdotool search --onlyvisible --name '^GGGclip$' >/dev/null; then exit 1; fi
xdotool key ctrl+shift+v sleep 1
xdotool search --onlyvisible --name '^GGGclip$' >/dev/null
xdotool key ctrl+f key space
timeout 12 xdotool search --sync --onlyvisible --name 'Item Preview|片段预览' >/dev/null
xdotool key Escape
echo "X11 background launch, first-run setup, clipboard capture, panel toggle and preview passed."
SESSION
