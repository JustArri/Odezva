#!/bin/sh
# Runs the end-to-end tests: starts an editor (its projects in a fresh
# temporary directory), a job service and the app on E2E_PORT (8194) and
# the two ports after it, runs Playwright with any arguments given, and
# stops the three servers again. Build first: `bunx vite build`, then
# `cargo build --release` (the app embeds the GUI).
set -eu
cd "$(dirname "$0")/.."
port=${E2E_PORT:-8194}
bin=../../target/release
data=$(mktemp -d)
logs=test-results/servers
mkdir -p "$logs"

XDG_DATA_HOME=$data "$bin/odezva-editor" --bind "127.0.0.1:$port" >"$logs/editor.log" 2>&1 &
editor=$!
"$bin/odezva-runtime" --bind "127.0.0.1:$((port + 1))" --workers 1 >"$logs/runtime.log" 2>&1 &
runtime=$!
"$bin/odezva-app" --bind "127.0.0.1:$((port + 2))" --editor "http://127.0.0.1:$port" \
    --runtime "http://127.0.0.1:$((port + 1))" >"$logs/app.log" 2>&1 &
app=$!
trap 'kill $editor $runtime $app 2>/dev/null; rm -rf "$data"' EXIT INT TERM

for url in "http://127.0.0.1:$port/api/projects" "http://127.0.0.1:$((port + 1))/api/jobs" \
    "http://127.0.0.1:$((port + 2))/"; do
    tries=0
    until curl -sf -o /dev/null "$url"; do
        tries=$((tries + 1))
        if [ "$tries" -gt 100 ]; then
            echo "no answer from $url; see $logs" >&2
            exit 1
        fi
        sleep 0.1
    done
done

E2E_PORT=$port bunx playwright test "$@"
