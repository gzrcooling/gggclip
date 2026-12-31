#!/usr/bin/env bash
# X11 release checks in a disposable profile / display. Requires x11-check.sh
# dependencies, python3-gi, python3-xlib and gir1.2-gtk-3.0. Exit 1 means a regression.
set -eu
bin=$(realpath "${1:-/usr/bin/gggclip}")
test -x "$bin"
profile=$(mktemp -d)
trap 'rm -r -- "$profile"' EXIT
mkdir -m 700 "$profile/run"
env -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS HOME="$profile" XDG_RUNTIME_DIR="$profile/run" \
  XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data" XDG_CACHE_HOME="$profile/cache" \
  LC_ALL=C XDG_SESSION_TYPE=x11 GDK_BACKEND=x11 xvfb-run -a -s "-screen 0 1280x860x24 -nolisten tcp" \
  dbus-run-session -- bash -se -- "$bin" <<'SESSION'
set -eu
openbox >"$HOME/openbox.log" 2>&1 &
wm=$!
cleanup() {
  for pid in "${app:-}" "${editor_pid:-}" "$wm"; do
    if test -n "$pid"; then
      kill "$pid" 2>/dev/null || true
      wait "$pid" 2>/dev/null || true
    fi
  done
}
trap cleanup EXIT
wait_for_window() {
  local id
  id=$(timeout 12 xdotool search --sync --onlyvisible --name "$1" | head -1)
  test -n "$id" || { echo "Window not found: $1" >&2; return 2; }
  echo "$id"
}
failures=0
db="$XDG_DATA_HOME/com.ggzrcooling.gggclipboard/history.sqlite3"
"$1" --autostart >"$HOME/first.log" 2>&1 &
app=$!
for i in {1..100}; do
  test -f "$db" && break
  sleep 0.2
done
test -f "$db" || exit 2
sleep 2
xdotool key ctrl+shift+v
guide=$(wait_for_window '^GGGclip (Settings|设置)$')
xdotool windowactivate --sync "$guide" sleep 1.5
# Default settings size, 570 x 540. Step two puts focus on its heading.
xdotool mousemove --window "$guide" 526 515 click 1 sleep 0.5
xdotool key Tab sleep 0.2 key space sleep 0.4 key ctrl+Return sleep 0.8
shortcut=$(sqlite3 "$db" "SELECT json_extract(settings,'$.shortcut') FROM preferences")
xdotool key Escape sleep 1
wait_for_window '^GGGclip$' >/dev/null
xdotool key Escape sleep 0.6
if xdotool search --onlyvisible --name '^GGGclip$' >/dev/null; then exit 2; fi
xdotool key ctrl+Return sleep 0.7
if xdotool search --onlyvisible --name '^GGGclip$' >/dev/null; then
  echo "FAIL Ctrl+Enter opened the panel. Saved shortcut was $shortcut"
  failures=1
else
  xdotool key ctrl+shift+v
  wait_for_window '^GGGclip$' >/dev/null
  echo "PASS Ctrl+Enter did not replace the global shortcut"
fi
kill "$app"
wait "$app" || true
app=
sleep 0.7
# Change only this virtual session's temporary database while the app is stopped.
sqlite3 "$db" <<'SQL'
INSERT INTO preferences(id,settings) VALUES(1,'{}') ON CONFLICT DO NOTHING;
UPDATE preferences SET settings=json_set(settings,'$.autoPaste',json('false'),'$.shortcut','Control+Shift+KeyV') WHERE id=1;
SQL
python3 - <<'PY' >"$HOME/editor.log" 2>&1 &
import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk
from pathlib import Path
win = Gtk.Window(title="QA editor")
win.set_default_size(390, 250)
text = Gtk.TextView()
def changed(buf):
    Path.home().joinpath("written.txt").write_text(buf.get_text(*buf.get_bounds(), True))
text.get_buffer().connect("changed", changed)
win.add(text)
win.show_all()
text.grab_focus()
Gtk.main()
PY
editor_pid=$!
editor=$(wait_for_window '^QA editor$')
xdotool windowactivate --sync "$editor" sleep 0.5
"$1" --autostart >"$HOME/second.log" 2>&1 &
app=$!
sleep 2
for item in red-apple blue-berry; do
  printf %s "$item" | xclip -selection clipboard
  sleep 0.8
done
test "$(sqlite3 "$db" 'SELECT count(*) FROM clips')" = 2
test "$(sqlite3 "$db" "SELECT json_extract(settings,'$.autoPaste') FROM preferences")" = 0
xdotool windowactivate --sync "$editor" sleep 0.55 key ctrl+shift+v
main=$(wait_for_window '^GGGclip$')
xdotool windowactivate --sync "$main" sleep 0.6 mousemove --window "$main" 106 196 click 1 sleep 0.2
xdotool keydown ctrl mousemove --window "$main" 393 196 click 1 keyup ctrl sleep 0.3 key Return sleep 1.5
if test -s "$HOME/written.txt"; then
  printf 'FAIL autoPaste=false but Enter wrote to the editor: '
  paste -sd , "$HOME/written.txt"
  failures=1
else
  # Checking the combined clipboard rules out a false pass from a missed click.
  test "$(timeout 3 xclip -o -selection clipboard)" = "$(printf 'blue-berry\nred-apple')" || exit 2
  echo "PASS copied both clips without writing to the editor"
fi
# Exercise a single X11 clipboard window that offers rich text, then replaces
# it with concealed text during the multi-request format negotiation.
python3 - "$db" <<'PY'
from pathlib import Path
import select
import sqlite3
import sys
import time

from Xlib import X, Xatom, display, protocol

db = sqlite3.connect(Path(sys.argv[1]).as_uri() + "?mode=ro", uri=True)
d = display.Display()
window = d.screen().root.create_window(0, 0, 1, 1, 0, X.CopyFromParent, X.InputOutput, X.CopyFromParent)
clipboard, targets, text, html, concealed = map(d.intern_atom, [
    "CLIPBOARD", "TARGETS", "UTF8_STRING", "text/html", "application/x-kde-passwordmanagerhint",
])


def offer(formats, replace=False):
    window.set_selection_owner(clipboard, X.CurrentTime)
    d.sync()
    queries = 0
    deadline = time.monotonic() + 2.0
    while time.monotonic() < deadline:
        if not d.pending_events() and not select.select([d.fileno()], [], [], 0.1)[0]:
            continue
        event = d.next_event()
        if event.type != X.SelectionRequest:
            continue
        prop = event.property or event.target
        if event.target == targets:
            event.requestor.change_property(prop, Xatom.ATOM, 32, [targets, *formats])
            queries += 1
        elif event.target in formats:
            event.requestor.change_property(prop, event.target, 8, formats[event.target])
        else:
            prop = X.NONE
        event.requestor.send_event(protocol.event.SelectionNotify(
            time=event.time, requestor=event.requestor, selection=clipboard, target=event.target, property=prop,
        ))
        # First TARGETS probes for plain text. Second starts the full read.
        if replace and event.target == targets and queries == 2:
            formats = {text: b"qa-concealed", concealed: b"secret"}
            window.set_selection_owner(clipboard, X.CurrentTime)
        d.flush()
    assert queries >= (2 if replace else 1), "selection negotiation did not run"


rich = {text: b"qa-rich", html: b"<b>qa-rich</b>"}
offer(rich, replace=True)
offer(rich)
offer({text: "测试🌱".encode()})
assert not db.execute("SELECT 1 FROM clips WHERE text='qa-concealed'").fetchone(), "concealed data stored"
assert db.execute("SELECT html FROM clips WHERE text='qa-rich'").fetchone() == ("<b>qa-rich</b>",)
assert db.execute("SELECT 1 FROM clips WHERE text='测试🌱'").fetchone()
print("PASS concealed X11 replacement excluded, HTML and UTF-8 preserved")
PY
exit "$failures"
SESSION
