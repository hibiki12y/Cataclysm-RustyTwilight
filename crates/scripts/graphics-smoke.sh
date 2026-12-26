#!/usr/bin/env bash
# Exercise the real SDL event loop on an isolated X server. The same two
# turns, split at a save boundary, must match the headless replay.
set -euo pipefail

binary=$(realpath "${1:-target/release/crt}")
data=$(realpath "${2:-data/json}")
sandbox=$(mktemp -d)
pid=
cleanup() {
    if [[ -n "$pid" ]]; then
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    fi
    rm -rf -- "$sandbox"
}
trap cleanup EXIT

export SDL_RENDER_DRIVER=software SDL_AUDIODRIVER=dummy
export XDG_DATA_HOME="$sandbox/settings"
mkdir -p "$XDG_DATA_HOME"
cd "$sandbox"
"$binary" --data-dir "$data" --graphics --campaign --lang ko --save window.json &
pid=$!
# Some SDL drivers replace the initial window during renderer setup.
# Send each sequence only after the same visible window keeps focus.
focus_game() {
    local window
    for ((attempt = 0; attempt < 600; ++attempt)); do
        kill -0 "$pid" || { wait "$pid"; return 1; }
        window=$(xdotool search --onlyvisible --all --pid "$pid" --name 'Rusty Twilight' 2>/dev/null | tail -n 1) || true
        if [[ -n "$window" ]] && xdotool windowfocus "$window" 2>/dev/null; then
            sleep 0.3
            if [[ $(xdotool getwindowname "$window" 2>/dev/null) == *'Rusty Twilight'* &&
                  $(xdotool getwindowfocus 2>/dev/null) == "$window" ]]; then
                return 0
            fi
        fi
        sleep 0.1
    done
    echo 'SDL window did not open or keep focus' >&2
    return 1
}
wait_for_save() {
    local attempt
    for ((attempt = 0; attempt < 600; ++attempt)); do
        [[ -s window.json ]] && return 0
        kill -0 "$pid" || { wait "$pid"; return 1; }
        sleep 0.1
    done
    echo 'SDL save was not written' >&2
    return 1
}
# F2 opens the language list. Select English from Korean and confirm.
focus_game
xdotool key --delay 120 F2 Left Return p
wait_for_save
# Only interactive campaigns enable pickup capacity by default. Replay
# both paths from the same initial rules, before the first game action.
mv window.json start.json
focus_game
xdotool key --delay 120 period p
wait_for_save
focus_game
xdotool key q
wait "$pid"
pid=
"$binary" --data-dir "$data" --load start.json --replay . --save first.json >/dev/null
cmp first.json window.json
"$binary" --data-dir "$data" --load window.json --replay d --save resumed.json >resumed.txt
"$binary" --data-dir "$data" --load start.json --replay .d --save direct.json >direct.txt
cmp direct.txt resumed.txt
cmp direct.json resumed.json
echo 'SDL input, saved state and resumed CLI replay agree.'
