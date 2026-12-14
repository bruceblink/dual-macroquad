#!/usr/bin/env bash
# Real Macroquad clients on independent X11 displays with one loopback Relay.
# --full-match additionally requires PulseAudio/parec/pactl and ALSA pulse plugins.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
out="$(realpath -m "${1:-$(mktemp -d -t dual-online-smoke.XXXXXX)}")"
mode="${2:---basic}"
case "$mode" in
    --basic|--full-match) ;;
    *) echo "usage: $0 [output-directory] [--basic|--full-match]" >&2; exit 2 ;;
esac
if (( $# > 2 )); then exit 2; fi
mkdir -p "$out"
if [[ -n "${DUAL_SMOKE_BIN_DIR:-}" ]]; then
    # Exercise extracted native package binaries without rebuilding or running
    # from the source checkout. The caller verifies package integrity first.
    bin_dir="$(realpath "$DUAL_SMOKE_BIN_DIR")"
    test -x "$bin_dir/dual-client" && test -x "$bin_dir/dual-relay"
    cd "$out"
else
    cd "$root"
    export CARGO_TARGET_DIR="$root/target"
    cargo build --locked --release -p dual-client -p dual-relay
    bin_dir="$root/target/release"
fi
export LIBGL_ALWAYS_SOFTWARE=1
# Keep test processes independent of actual user preferences.
export DUAL_SETTINGS_PATH=""
pids=()
recorders=()
pulse_runtime=""
stop_recorders() {
    for pid in "${recorders[@]}"; do kill "$pid" 2>/dev/null || true; done
    for pid in "${recorders[@]}"; do wait "$pid" 2>/dev/null || true; done
    recorders=()
}
cleanup() {
    stop_recorders
    for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done
    for pid in "${pids[@]}"; do wait "$pid" 2>/dev/null || true; done
    if [[ -n "$pulse_runtime" ]]; then
        pactl exit >/dev/null 2>&1 || true
        rm -rf -- "$pulse_runtime"
    fi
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
"$bin_dir/dual-relay" 127.0.0.1:0 >"$out/relay.log" 2>&1 &
pids+=("$!")
wait_log "$out/relay.log" 'listening on'
export DUAL_RELAY_ADDR="$(sed -n 's/.*listening on \([^ ]*\).*/\1/p' "$out/relay.log")"
test -n "$DUAL_RELAY_ADDR"
start_display() {
    local name="$1" pid
    Xvfb -displayfd 3 -screen 0 1920x1080x24 +extension GLX -nolisten tcp -ac \
        3>"$out/$name.display" >"$out/$name.xlog" 2>&1 &
    pid=$!
    pids+=("$pid")
    # Wait for the displayfd readiness handshake before starting the next
    # server. This avoids racing X11 socket creation in a fresh namespace.
    for _ in {1..100}; do
        if ! kill -0 "$pid" 2>/dev/null; then
            cat "$out/$name.xlog" >&2
            return 1
        fi
        if [[ -s "$out/$name.display" ]] &&
            grep -Eq '^[0-9]+$' "$out/$name.display"; then
            return 0
        fi
        sleep .05
    done
    printf 'Xvfb readiness deadline: %s\n' "$name" >&2
    cat "$out/$name.xlog" >&2
    return 1
}
start_display one
start_display two
d1=":$(cat "$out/one.display")"
d2=":$(cat "$out/two.display")"
test "$d1" != "$d2"
if [[ "$mode" == --full-match ]]; then
    pulse_runtime="$(mktemp -d -t dual-online-pulse.XXXXXX)"
    export XDG_RUNTIME_DIR="$pulse_runtime"
    export PULSE_SERVER="unix:$pulse_runtime/pulse/native"
    pulseaudio -n --daemonize=yes --exit-idle-time=-1 \
        --log-target="file:$out/pulse.log" --load="module-native-protocol-unix" \
        --load="module-null-sink sink_name=dual_one rate=44100 channels=2" \
        --load="module-null-sink sink_name=dual_two rate=44100 channels=2"
    pactl set-default-sink dual_one
    for side in one two; do
        cat > "$out/$side.asound.conf" <<ALSA
pcm.!default {
    type pulse
    device "dual_$side"
}
ctl.!default {
    type pulse
}
ALSA
    done
    DISPLAY="$d1" ALSA_CONFIG_PATH="$out/one.asound.conf" PULSE_SINK=dual_one \
        "$bin_dir/dual-client" >"$out/one.log" 2>&1 &
    pids+=("$!")
    DISPLAY="$d2" ALSA_CONFIG_PATH="$out/two.asound.conf" PULSE_SINK=dual_two \
        "$bin_dir/dual-client" >"$out/two.log" 2>&1 &
    pids+=("$!")
else
    DISPLAY="$d1" "$bin_dir/dual-client" >"$out/one.log" 2>&1 &
    pids+=("$!")
    DISPLAY="$d2" "$bin_dir/dual-client" >"$out/two.log" 2>&1 &
    pids+=("$!")
fi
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

if [[ "$mode" == --full-match ]]; then
    for round in 1 2 3; do
        generation=$((round - 1))
        for side in one two; do
            parec -d "dual_$side.monitor" --raw --format=s16le --rate=44100 --channels=2 \
                >"$out/round-$round-$side.pcm" &
            recorders+=("$!")
        done
        sleep .3
        DISPLAY="$d1" xdotool mousemove --window "$one" 640 100 keydown x
        sleep 1.6
        DISPLAY="$d1" xdotool keyup x
        wait_log "$out/one.log" "Dual online terminal: generation=$generation "
        wait_log "$out/two.log" "Dual online terminal: generation=$generation "
        sleep .8
        snap "round-$round"
        stop_recorders
        DISPLAY="$d1" xdotool key --delay 100 r
        wait_log "$out/one.log" "Dual online reset requested: generation=$generation "
        sleep .65
        for spec in "one 1" "two 2"; do
            read -r name side <<< "$spec"
            if grep -qF "Dual online ready: side=$side generation=$round " "$out/$name.log"; then
                echo "Unauthorized unilateral reset" >&2; exit 1
            fi
        done
        snap "unilateral-$round"
        DISPLAY="$d2" xdotool key --delay 100 r
        wait_log "$out/two.log" "Dual online reset requested: generation=$generation "
        wait_log "$out/one.log" "Dual online ready: side=1 generation=$round frame=0"
        wait_log "$out/two.log" "Dual online ready: side=2 generation=$round frame=0"
        sleep .5
        snap "reset-$round"
    done
    DISPLAY="$d2" xdotool keydown a
    sleep .35
    DISPLAY="$d2" xdotool keyup a
    sleep .9
    snap rematch-moved
else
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
fi
DISPLAY="$d2" xdotool key --delay 100 Escape
wait_log "$out/one.log" 'Dual online closed: Remote(PeerDisconnected)'
sleep .3
snap left
DISPLAY="$d1" xdotool key --delay 100 Escape
sleep .5
snap restored

if [[ "$mode" == --full-match ]]; then
    # A lone graphical client must time out, return to local mode, and join
    # a fresh session without recycling the previous generation or score.
    DISPLAY="$d1" xdotool key --delay 100 5
    wait_log "$out/one.log" 'Dual online closed: Remote(Timeout)'
    sleep .35
    snap pairing-timeout
    DISPLAY="$d1" xdotool key --delay 100 Escape
    sleep .5
    DISPLAY="$d1" xdotool key --delay 100 5
    sleep .3
    DISPLAY="$d2" xdotool key --delay 100 5
    for _ in {1..100}; do
        if [[ "$(grep -cF 'Dual online ready: side=1 generation=0 frame=0' "$out/one.log")" == 2 &&
              "$(grep -cF 'Dual online ready: side=2 generation=0 frame=0' "$out/two.log")" == 2 ]]; then
            break
        fi
        sleep .1
    done
    test "$(grep -cF 'Dual online ready: side=1 generation=0 frame=0' "$out/one.log")" == 2
    test "$(grep -cF 'Dual online ready: side=2 generation=0 frame=0' "$out/two.log")" == 2
    sleep .5
    snap reconnected
    DISPLAY="$d2" xdotool keydown a
    sleep .35
    DISPLAY="$d2" xdotool keyup a
    sleep .9
    snap reconnected-moved
    DISPLAY="$d2" xdotool key --delay 100 Escape
    for _ in {1..100}; do
        [[ "$(grep -cF 'Dual online closed: Remote(PeerDisconnected)' "$out/one.log")" == 2 ]] && break
        sleep .1
    done
    test "$(grep -cF 'Dual online closed: Remote(PeerDisconnected)' "$out/one.log")" == 2
    DISPLAY="$d1" xdotool key --delay 100 Escape
    sleep .5
    snap final-restored
fi

/usr/bin/python3 - "$out" "$mode" <<'PY'
from pathlib import Path
from PIL import Image
import array
import math
import re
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

if sys.argv[2] == "--full-match":
    ready_pattern = re.compile(
        r"Dual online ready: side=(\d+) generation=(\d+) frame=(\d+) "
        r"session=([0-9a-f]{32}) seed=(\d+) digest=([0-9a-f]{16}) score=(\d+):(\d+)"
    )
    terminal_pattern = re.compile(
        r"Dual online terminal: generation=(\d+) frame=(\d+) score=(\d+):(\d+) "
        r"complete=(true|false) digest=([0-9a-f]{16})"
    )
    request_pattern = re.compile(r"Dual online reset requested: generation=(\d+) frame=(\d+)")
    logs = [(out / f"{side}.log").read_text() for side in ("one", "two")]
    ready = [ready_pattern.findall(log) for log in logs]
    terminals = [terminal_pattern.findall(log) for log in logs]
    requests = [request_pattern.findall(log) for log in logs]
    assert [len(values) for values in ready] == [5, 5], ready
    assert terminals[0] == terminals[1] and len(terminals[0]) == 3, terminals
    assert requests[0] == requests[1] == [r[:2] for r in terminals[0]], requests
    assert all(a[0] == "1" and b[0] == "2" and a[1:] == b[1:]
               for a, b in zip(*ready)), ready
    initial_seed = int(ready[0][0][4])
    session_id = ready[0][0][3]
    for i, row in enumerate(ready[0][:4]):
        side, generation, frame, sid, seed, digest, one, two = row
        assert (int(generation), int(frame), sid) == (i, 0, session_id), row
        assert int(seed) == (initial_seed if i < 3 else (initial_seed + 1) % (1 << 64)), row
        assert (int(one), int(two)) == (i if i < 3 else 0, 0), row
        print("ready", i, "seed", seed, "score", one+":"+two, "digest", digest)
    for i, row in enumerate(terminals[0], 1):
        generation, frame, one, two, complete, digest = row
        assert (int(generation), int(one), int(two), complete) == (
            i-1, i, 0, str(i==3).lower()
        ) and int(frame) > 0, row
        print("terminal", i, "frame", frame, "score", one+":"+two, "digest", digest)
        for side in ("one", "two"):
            terminal_pixel = load(f"round-{i}", side).getpixel((200,200))
            waiting_pixel = load(f"unilateral-{i}", side).getpixel((200,200))
            assert terminal_pixel == waiting_pixel and terminal_pixel not in (
                (8,12,18),(96,96,96)
            ), (i, side, terminal_pixel, waiting_pixel)
            assert load(f"reset-{i}", side).getpixel((200,200)) == (96,96,96)
            samples = array.array("h")
            samples.frombytes((out / f"round-{i}-{side}.pcm").read_bytes())
            if sys.byteorder != "little":
                samples.byteswap()
            peak = max((abs(sample) for sample in samples), default=0)
            rms = math.sqrt(sum(sample * sample for sample in samples) / max(len(samples), 1))
            assert len(samples) > 44100 and peak > 100, (i, side, len(samples), peak)
            print("PCM", i, side, "samples", len(samples), "peak", peak, "rms", round(rms,2))
    after = [bodies("rematch-moved", side) for side in ("one","two")]
    assert all(abs(after[0][i][j] - after[1][i][j]) <= 12 for i in range(2) for j in range(2)), after
    assert abs(after[0][0][0]-639.5) <= 12 and after[0][1][0] < 579.5, after
    assert logs[0].count("Dual online closed: Remote(PeerDisconnected)") == 2
    assert logs[0].count("Dual online closed: Remote(Timeout)") == 1
    assert load("pairing-timeout", "one").getpixel((200,200)) == (8,12,18)
    reconnect = ready[0][4]
    assert reconnect[1:3] == ("0", "0") and reconnect[3] != session_id
    assert reconnect[6:] == ("0", "0"), reconnect
    print("reconnected new session", reconnect[3], "digest", reconnect[5])
    for stage in ("reconnected", "reconnected-moved"):
        a, b = bodies(stage, "one"), bodies(stage, "two")
        assert all(abs(a[i][j]-b[i][j]) <= 12 for i in range(2) for j in range(2)), (stage,a,b)
        assert abs(a[0][0]-639.5) <= 12, a
        if stage == "reconnected":
            assert abs(a[1][0]-639.5) <= 12, a
        else:
            assert a[1][0] < 579.5, a
    assert all(load("final-restored",side).getpixel((200,200)) == (96,96,96) for side in ("one","two"))
    assert not any("Audio feedback is unavailable" in log for log in logs), logs
    print("Pairing timeout, fresh session identity, renewed input and local restoration: PASS")
    print("Full three-round match, bilateral reset, rematch and per-client PCM: PASS")
else:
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
print("Dual-window connection, disconnect and local restoration: PASS")
PY
printf 'Evidence: %s\n' "$out"
