#!/usr/bin/env bash
# Runs the project editor, the job services and the GUI's dev server together,
# each line prefixed with its name. Ctrl+C stops all of them; a second Ctrl+C
# kills what is still running. When one exits, the others are stopped too.
#
#   scripts/dev.sh             # editor :8081, runtimes :8082 and :8083, GUI :5173
#   scripts/dev.sh --release   # the same, with optimized builds of the services
#
# --release (-r) builds and runs the editor, the job services and the solver
# programs optimized: slower to build, much faster to run and to serve
# results. The GUI's dev server is the same either way.
#
# The services are built once, together, and their programs run directly:
# `cargo run -p` per service would build each again with the features of
# its own dependencies alone (a different build, minutes in release), and
# the GUI's API specs come from the same programs rather than a debug build.
#
# RUNTIMES sets how many job services run (default 2), on consecutive ports
# from RUNTIME_BIND's; each after the first keeps its jobs in a folder of its
# own, ~/.local/share/odezva-dev/runtime-<n>. Other addresses: EDITOR_BIND,
# RUNTIME_BIND and GUI_PORT. The dev GUI finds the editor on its host's port
# 8081 and the job services on theirs.
#
# GPUS, such as GPUS=0,1 or GPUS=3090,3050, is given to every job service as
# --gpus: one worker per GPU, each stepping on its own, so two jobs, or the
# parts of a split one, run on two GPUs at once. WORKERS sets each job
# service's workers (default 1, or one per GPU).
#
# A split job (POST /api/jobs/split) may run its parts on any of the job
# services, each calling the others at the addresses the client gives.

set -uo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
editor_bind="${EDITOR_BIND:-0.0.0.0:8081}"
runtime_bind="${RUNTIME_BIND:-0.0.0.0:8082}"
gui_port="${GUI_PORT:-5173}"
runtimes="${RUNTIMES:-2}"
gpus=()
if [[ -n "${GPUS:-}" ]]; then
    gpus=(--gpus "$GPUS")
fi
if [[ -n "${WORKERS:-}" ]]; then
    gpus+=(--workers "$WORKERS")
fi
profile=()
runtime_host="${runtime_bind%:*}"
runtime_port="${runtime_bind##*:}"

for arg in "$@"; do
    case "$arg" in
        -r | --release)
            profile=(--release)
            ;;
        -h | --help)
            sed -n '2,17p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "unknown option: $arg (see --help)" >&2
            exit 2
            ;;
    esac
done


cd "$root" || exit 1
echo "building the services${profile:+ (release)}…"
# The runtime hosts the solver programs built beside it, so they share its
# profile. Not quiet, so that cargo shows what it compiles and its progress.
cargo build "${profile[@]}" -p odezva-editor -p odezva-runtime -p odezva-solver -p odezva-solvers-1d -p odezva-solvers-2d -p odezva-solvers-3d || exit 1
bin="${CARGO_TARGET_DIR:-$root/target}/$([[ ${#profile[@]} -gt 0 ]] && echo release || echo debug)"
editor=("$bin/odezva-editor")
runtime=("$bin/odezva-runtime")
runtime_options=("${gpus[@]}")

echo "generating the GUI's API clients…"
frontend="$root/odezva-app/frontend"
"${editor[@]}" --openapi "$frontend/openapi-editor.json" &&
    "${runtime[@]}" --openapi "$frontend/openapi-runtime.json" &&
    bun run --cwd "$frontend" generate:openapi > /dev/null || exit 1

# Own process groups, so each service gets the forwarded Ctrl+C (background
# jobs of a script otherwise ignore it) and the terminal's Ctrl+C reaches
# only this script.
set -m

names=()
pids=()

colors=(36 35 33 32 34 31 96 95 93 92)

start() {
    local name="$1"
    shift
    local color="${colors[${#names[@]} % ${#colors[@]}]}"
    local prefix
    prefix="$(printf '\033[%sm%-8s\033[0m│ ' "$color" "$name")"
    "$@" > >(sed -u "s/^/$prefix/") 2>&1 &
    names+=("$name")
    pids+=("$!")
}

start editor "${editor[@]}" --bind "$editor_bind"
ports=()
for ((n = 1; n <= runtimes; n++)); do
    port=$((runtime_port + n - 1))
    ports+=("$port")
    if ((runtimes == 1)); then
        start runtime "${runtime[@]}" --bind "$runtime_bind" "${runtime_options[@]}"
    elif ((n == 1)); then
        # The first keeps the usual jobs folder.
        start runtime-1 "${runtime[@]}" --bind "$runtime_host:$port" --name "runtime 1" \
            "${runtime_options[@]}"
    else
        start "runtime-$n" env XDG_DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}/odezva-dev/runtime-$n" \
            "${runtime[@]}" --bind "$runtime_host:$port" --name "runtime $n" "${runtime_options[@]}"
    fi
done
runtime_ports="$(IFS=,; echo "${ports[*]}")"
start gui env VITE_RUNTIME_PORTS="$runtime_ports" \
    bun run --cwd "$frontend" vite dev --host 0.0.0.0 --port "$gui_port"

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
