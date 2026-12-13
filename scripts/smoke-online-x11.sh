#!/usr/bin/env bash
# Two real Macroquad clients, separate private X11 displays, one loopback Relay.
# Requires Xvfb, xdotool, Mesa GL, Python 3 and Pillow. No physical audio needed.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
out="$(realpath -m "${1:-$(mktemp -d -t dual-online-smoke.XXXXXX)}")"
mkdir -p "$out"
cd "$root"
export CARGO_TARGET_DIR="$root/target"
cargo build --locked --release -p dual-client -p dual-relay
export LIBGL_ALWAYS_SOFTWARE=1
pids=()
cleanup() {
    for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
    for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
}
trap cleanup EXIT
wait_log() {
    local file="$1" pattern="$2"
    for _ in {1..100}; do
        if grep -qF "$pattern" "$file"; then return 0; fi
        sleep .1
    done
    printf 'Expected log %s in %s\n' "$pattern" "$file" >&2
    return 1
}

"$root/target/release/dual-relay" 127.0.0.1:0 >"$out/relay.log" 2>&1 &
pids+=("$!")
wait_log "$out/relay.log" 'listening on'
export DUAL_RELAY_ADDR="$(sed -n 's/.*listening on \([^ ]*\).*/\1/p' "$out/relay.log")"
test -n "$DUAL_RELAY_ADDR"

start_display() {
    local name="$1"
    # TCP disabled; independent local display allows both clients to have focus.
    Xvfb -displayfd 3 -screen 0 1920x1080x24 +extension GLX -nolisten tcp -ac \
        3>"$out/$name.display" >"$out/$name.xlog" 2>&1 &
    pids+=("$!")
}
start_display one
start_display two
for _ in {1..100}; do
    [[ -s "$out/one.display" && -s "$out/two.display" ]] && break
    sleep .05
done
test -s "$out/one.display" && test -s "$out/two.display"
d1=":$(cat "$out/one.display")"
d2=":$(cat "$out/two.display")"
test "$d1" != "$d2"
DISPLAY="$d1" "$root/target/release/dual-client" >"$out/one.log" 2>&1 &
pids+=("$!")
DISPLAY="$d2" "$root/target/release/dual-client" >"$out/two.log" 2>&1 &
pids+=("$!")
one="$(DISPLAY="$d1" timeout 12 xdotool search --sync --onlyvisible --name '^Dual$' | head -n1)"
two="$(DISPLAY="$d2" timeout 12 xdotool search --sync --onlyvisible --name '^Dual$' | head -n1)"
for spec in "$d1 $one" "$d2 $two"; do
    read -r display wid <<< "$spec"
    DISPLAY="$display" xdotool windowsize --sync "$wid" 1280 720
    DISPLAY="$display" xdotool windowmove "$wid" 0 0
    DISPLAY="$display" xdotool windowfocus --sync "$wid"
done
sleep 1
snap() {
    for spec in "$d1 one" "$d2 two"; do
        read -r display name <<< "$spec"
        DISPLAY="$display" /usr/bin/python3 - "$out/$1-$name.png" <<'PY'
from PIL import ImageGrab
import sys
ImageGrab.grab(bbox=(0, 0, 1280, 720)).save(sys.argv[1])
PY
    done
}

# Cover direct shortcut and the transactional mode menu's online button.
DISPLAY="$d1" xdotool key --delay 100 5
sleep .25
snap connecting
DISPLAY="$d2" xdotool key --delay 100 Tab
sleep .25
snap menu
DISPLAY="$d2" xdotool mousemove --window "$two" 640 622 click 1
wait_log "$out/one.log" 'Dual online ready: side=1 generation=0 frame=0'
wait_log "$out/two.log" 'Dual online ready: side=2 generation=0 frame=0'
sleep .5
snap ready
DISPLAY="$d1" xdotool keydown d
sleep .4
DISPLAY="$d1" xdotool keyup d
sleep 1.0
snap moved-one
DISPLAY="$d2" xdotool keydown a
sleep .4
DISPLAY="$d2" xdotool keyup a
sleep 1.0
snap moved-two

DISPLAY="$d2" xdotool key --delay 100 Escape
wait_log "$out/one.log" 'Dual online closed: Remote(PeerDisconnected)'
sleep .3
snap left
DISPLAY="$d1" xdotool key --delay 100 Escape
sleep .5
snap restored

/usr/bin/python3 - "$out" <<'PY'
from pathlib import Path
from PIL import Image
import sys

out = Path(sys.argv[1])
def load(stage, side):
    return Image.open(out / f"{stage}-{side}.png").convert("RGB")

def center(img, color, y0, y1):
    crop = img.crop((150, y0, 1130, y1))
    points = [(i % crop.width + 150, i // crop.width + y0)
              for i, pixel in enumerate(crop.getdata()) if pixel == color]
    assert len(points) > 100, ("missing player body", color, len(points))
    return tuple(sum(p[j] for p in points) / len(points) for j in (0, 1))

def bodies(stage, side):
    img = load(stage, side)
    return (center(img, (244, 244, 244), 470, 635),
            center(img, (20, 20, 24), 90, 220))

for stage in ("ready", "moved-one", "moved-two"):
    a, b = bodies(stage, "one"), bodies(stage, "two")
    assert all(abs(a[i][j]-b[i][j]) <= 12 for i in range(2) for j in range(2)), (stage, a, b)
    print(stage, a, b)
    if stage == "ready":
        initial = a
        assert all(abs(x-639.5) <= 12 for x, _ in a), a
    elif stage == "moved-one":
        assert a[0][0] > initial[0][0] + 60 and abs(a[1][0]-initial[1][0]) <= 12, a
        after_one = a
    else:
        assert a[1][0] < after_one[1][0] - 60 and abs(a[0][0]-after_one[0][0]) <= 12, a

assert load("connecting", "one").getpixel((200, 200)) == (8, 12, 18)
assert load("left", "one").getpixel((200, 200)) == (8, 12, 18)
assert load("left", "two").getpixel((200, 200)) == (96, 96, 96)
assert load("restored", "one").getpixel((200, 200)) == (96, 96, 96)
print("Dual-window connection, assigned-side movement, disconnect and local restoration: PASS")
PY
printf 'Evidence: %s\n' "$out"
