#!/usr/bin/env bash
# Runs the launcher with conformance providers in debug and release builds and checks that refused,
# failed, slow and stopped launches leave no engine running, and that with no providers it starts and
# stops an engine as before. Linux and macOS; all folders are temporary.
set -euo pipefail
cd "$(dirname "$0")/../src-tauri"
fail() { echo "FAIL: $*" >&2; exit 1; }
for f in /etc/herd/required-extensions.json "/Library/Application Support/Herd/required-extensions.json"; do
  [ ! -e "$f" ] || fail "remove $f first: a machine launch policy refuses every start"; done
port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
setup() {
  home=$(mktemp -d)
  if [ "$(uname)" = Darwin ]; then cfg="$home/Library/Application Support/com.herd.app"; data=$cfg; else cfg=$home/config/com.herd.app; data=$home/data/com.herd.app; fi
  mkdir -p "$cfg" "$data"; record=$data/policy-stop.json
  if [ "$(uname)" = Darwin ]; then
    mkdir -p "$home/traveller-referee-env/bin" "$home/py/mlx_lm" "$home/model"; ln -s "$(command -v python3)" "$home/traveller-referee-env/bin/python"
    : > "$home/py/mlx_lm/__init__.py"
    printf 'import os, time\nopen(os.environ["HERD_FAKE_ENGINE_PID"], "w").write(str(os.getpid()))\ntime.sleep(300)\n' > "$home/py/mlx_lm/server.py"
    model=$home/model; printf '{"recommended_flags":false}' > "$cfg/settings.json"
  else
    model=$home/model.gguf; : > "$model"
    printf '{"llama_server_path":"%s","recommended_flags":false}' "$PWD/target/$1/examples/fake_engine" > "$cfg/settings.json"
  fi
  printf '{"presets":[{"id":"check","name":"check","model_path":"%s","host":"127.0.0.1","port":%s,"created_at":0}],"default_id":"check"}' "$model" "$port" > "$cfg/presets.json"
}
run() {  # profile mode args... ; prints the exit status
  local profile=$1 mode=$2; shift 2; set +e
  HOME=$home XDG_CONFIG_HOME=$home/config XDG_DATA_HOME=$home/data PYTHONPATH=$home/py HERD_CONFORMANCE=$mode \
    HERD_FAKE_ENGINE_PID=$home/engine.pid "target/$profile/examples/launch_policy_conformance" "$@" >/dev/null 2>&1
  local status=$?; set -e; echo "$status"
}
start() {  # mode: the debug launcher in the background, as the auto-start service runs it
  HOME=$home XDG_CONFIG_HOME=$home/config XDG_DATA_HOME=$home/data PYTHONPATH=$home/py HERD_CONFORMANCE=$1 \
    HERD_FAKE_ENGINE_PID=$home/engine.pid target/debug/examples/launch_policy_conformance --serve-preset check >/dev/null 2>&1 & bg=$!; }
stop_bg() { kill -TERM "$bg"; set +e; wait "$bg"; status=$?; set -e; }
engine_gone() { local pid; pid=$(cat "$home/engine.pid" 2>/dev/null) || return 0
  for _ in $(seq 50); do kill -0 "$pid" 2>/dev/null || return 0; sleep 0.1; done; return 1; }
cargo build --locked --example launch_policy_conformance --example fake_engine
cargo build --locked --release --example launch_policy_conformance --example fake_engine
setup debug
[ "$(run debug refuse --serve-preset check)" = 6 ] || fail "a refusal must exit 6"
[ ! -e "$home/engine.pid" ] || fail "a refused launch started an engine"
for mode in malformed panic-admission; do   # debug builds unwind, so a panic is caught and refuses
  [ "$(run debug $mode --serve-preset check)" = 6 ] || fail "$mode must exit 6 before start"
  [ ! -e "$home/engine.pid" ] || fail "$mode started an engine"; done
start slow; timed_out='^\[herd] Not started yet: A launch policy extension did not answer in time\.'
for _ in $(seq 450); do grep -q "$timed_out" "$data/logs/autostart.log" 2>/dev/null && break; sleep 0.1; done   # its call times out at 30 s
grep -q "$timed_out" "$data/logs/autostart.log" 2>/dev/null || fail "a provider that does not answer within 30 s must refuse the start; no 'did not answer in time' line was logged within 45 s"
[ ! -e "$home/engine.pid" ] || fail "a slow provider let an engine start"
stop_bg; [ "$status" = 0 ] || fail "a stop while a provider is slow must exit 0"
[ "$(run debug watch-panic --serve-preset check)" = 7 ] || fail "a watch that dies must stop its engine with exit 7"
engine_gone || fail "the engine outlived its stopped watch"; [ -e "$record" ] || fail "no policy-stop record"
rm -f "$home/engine.pid"; [ "$(run debug watch-panic --serve-preset check)" = 6 ] || fail "a recorded stop must refuse the same launch"
[ ! -e "$home/engine.pid" ] || fail "the recorded stop started an engine"
{ [ "$(run debug watch-panic --acknowledge-policy-stop)" = 0 ] && [ ! -e "$record" ]; } || fail "acknowledging must clear the record"
start none; for _ in $(seq 100); do [ -e "$home/engine.pid" ] && break; sleep 0.1; done
[ -e "$home/engine.pid" ] || fail "with no providers the engine must start"
stop_bg; [ "$status" = 0 ] || fail "with no providers a stop must exit 0"
engine_gone || fail "with no providers the engine outlived the stop"; [ ! -e "$record" ] || fail "no providers wrote a policy-stop record"
if [ "$(uname)" != Darwin ]; then   # macOS retries an exit 1 four times, 60 s apart
  rm -f "$home/engine.pid"; export HERD_FAKE_ENGINE_EXIT=23
  [ "$(run debug none --serve-preset check)" = 1 ] || fail "an engine exit of 23 must give 1"; unset HERD_FAKE_ENGINE_EXIT; fi
setup release
[ "$(run release panic-admission --serve-preset check)" = 134 ] || fail "a panicking provider must abort a release build"
[ ! -e "$home/engine.pid" ] || fail "a panicking provider let an engine start"
[ "$(run release watch-panic --serve-preset check)" = 134 ] || fail "a panicking watch must abort a release build"
{ [ -e "$home/engine.pid" ] && engine_gone; } || fail "an engine survived the aborted launcher"
echo "launch policy conformance passed"
