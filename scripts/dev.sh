#!/usr/bin/env bash
# Runs the project editor, the job service and the GUI's dev server together,
# each line prefixed with its name. Ctrl+C stops all of them; a second Ctrl+C
# kills what is still running. When one exits, the others are stopped too.
#
#   scripts/dev.sh                    # editor :8081, runtime :8082, GUI :5173
#   scripts/dev.sh --no-test-solver   # the runtime without the test solvers
#
# The runtime hosts the test solvers next to the real ones by default.
#
# Other addresses: EDITOR_BIND, RUNTIME_BIND and GUI_PORT. The dev GUI expects
# the services on its host's ports 8081 and 8082.

set -uo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
editor_bind="${EDITOR_BIND:-0.0.0.0:8081}"
runtime_bind="${RUNTIME_BIND:-0.0.0.0:8082}"
gui_port="${GUI_PORT:-5173}"
test_solver=1

for arg in "$@"; do
    case "$arg" in
        --test-solver) test_solver=1 ;;
        --no-test-solver) test_solver=0 ;;
        -h | --help)
            sed -n '2,13p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "unknown option: $arg (see --help)" >&2
            exit 2
            ;;
    esac
done

runtime_args=()
if ((test_solver)); then
    runtime_args+=(--test-solver --test-solver-step-ms 50)
fi

cd "$root" || exit 1
echo "building the services…"
# The runtime hosts the solver programs built beside it.
cargo build -q -p odezva-editor -p odezva-runtime -p odezva-solver -p odezva-solvers-1d || exit 1

# Own process groups, so each service gets the forwarded Ctrl+C (background
# jobs of a script otherwise ignore it) and the terminal's Ctrl+C reaches
# only this script.
set -m

names=()
pids=()

colors=(36 35 33)

start() {
    local name="$1"
    shift
    local color="${colors[${#names[@]}]}"
    local prefix
    prefix="$(printf '\033[%sm%-8s\033[0m│ ' "$color" "$name")"
    "$@" > >(sed -u "s/^/$prefix/") 2>&1 &
    names+=("$name")
    pids+=("$!")
}

start editor cargo run -q -p odezva-editor -- --bind "$editor_bind"
start runtime cargo run -q -p odezva-runtime -- --bind "$runtime_bind" "${runtime_args[@]}"
start gui bun run --cwd odezva-app/frontend dev --port "$gui_port"

stopping=0

stop() {
    local signal=INT
    if ((stopping)); then
        signal=KILL
        echo "killing what is still running…"
    else
        echo "stopping…"
    fi
    stopping=1
    for pid in "${pids[@]}"; do
        kill "-$signal" -- "-$pid" 2>/dev/null
    done
}

trap stop INT TERM

# Waits for the first to exit, then stops the rest.
wait -n "${pids[@]}"
if ((!stopping)); then
    for i in "${!pids[@]}"; do
        if ! kill -0 "${pids[$i]}" 2>/dev/null; then
            echo "${names[$i]} exited; stopping the others…"
        fi
    done
    stop
fi
# `wait` returns early when a signal arrives, so wait until none is left.
while :; do
    alive=0
    for pid in "${pids[@]}"; do
        kill -0 "$pid" 2>/dev/null && alive=1
    done
    ((alive)) || break
    wait "${pids[@]}" 2>/dev/null
done
echo "all stopped"
