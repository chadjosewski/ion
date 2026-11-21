#!/usr/bin/env bash
# Exercise saved-preset launch policy in debug and release builds with real fixture processes,
# with conformance providers declaring surface version 2 and surface version 3.
# Linux and macOS; no model downloads. Set HERD_CONFORMANCE_SKIP_BUILD=1 to use existing builds.
set -euo pipefail
cd "$(dirname "$0")/../src-tauri"
for policy_path in /etc/herd/required-extensions.json "/Library/Application Support/Herd/required-extensions.json"; do
  if [[ -e "$policy_path" || -L "$policy_path" ]]; then
    echo "FAIL: an existing machine policy prevents an isolated conformance run: $policy_path" >&2
    exit 1
  fi
done
ulimit -c 0
if [[ ${HERD_CONFORMANCE_SKIP_BUILD:-0} != 1 ]]; then
  examples=(--example launch_policy_conformance_v2 --example launch_policy_conformance_v3 --example fake_engine)
  cargo build --locked "${examples[@]}"
  cargo build --locked --release "${examples[@]}"
fi
target_dir=$(python3 -c 'import os; print(os.path.abspath(os.environ.get("CARGO_TARGET_DIR", "target")))')
runner_pid=
cleanup_runner() {
  if [[ -n "$runner_pid" ]]; then
    kill -TERM "$runner_pid" 2>/dev/null || true
    wait "$runner_pid" 2>/dev/null || true
  fi
}
trap cleanup_runner EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
python3 - "$target_dir" <<'PY' &
import ctypes
import datetime
import json
import os
from pathlib import Path
import resource
import signal
import subprocess
import sys
import tempfile
import time

TARGET = Path(sys.argv[1])
MAC = sys.platform == "darwin"
resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
# Reap the real engine after an aborted launcher instead of leaving it to an
# arbitrary container/service PID 1. No process outside this harness is adopted.
if sys.platform.startswith("linux"):
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.prctl(36, 1, 0, 0, 0) != 0:  # PR_SET_CHILD_SUBREAPER
        raise OSError(ctypes.get_errno(), "could not enable fixture child reaping")


def interrupted(signum, _frame):
    raise KeyboardInterrupt(f"interrupted by signal {signum}")


signal.signal(signal.SIGTERM, interrupted)
signal.signal(signal.SIGINT, interrupted)


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def until(predicate, seconds, message, process=None):
    deadline = time.monotonic() + seconds
    while True:
        if predicate():
            return
        if process is not None and process.poll() is not None:
            raise AssertionError(f"{message}: launcher exited {process.returncode}")
        if time.monotonic() >= deadline:
            raise AssertionError(message)
        time.sleep(0.05)


def identity(pid):
    """A birth identity so cleanup cannot signal a recycled fixture PID."""
    if sys.platform.startswith("linux"):
        try:
            fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
            return fields[19]  # starttime, field 22
        except FileNotFoundError:
            return None
    result = subprocess.run(["ps", "-p", str(pid), "-o", "lstart="],
                            capture_output=True, text=True, timeout=2)
    return result.stdout.strip() or None


class Case:
    def __init__(self, profile):
        self.profile = profile
        self.folder = tempfile.TemporaryDirectory(prefix="herd-policy-conformance-")
        self.task_home = Path(self.folder.name)
        self.children = []
        self.engine = None
        # No client connects to this fake engine. Port zero lets Herd's bind
        # check ask the OS for an ephemeral port, avoiding both collisions with
        # a held reservation and a choose-then-release free-port race.
        port = 0
        if MAC:
            self.cfg = self.task_home / "Library/Application Support/com.herd.app"
            self.data = self.cfg
        else:
            self.cfg = self.task_home / "config/com.herd.app"
            self.data = self.task_home / "data/com.herd.app"
        self.cfg.mkdir(parents=True)
        self.data.mkdir(parents=True, exist_ok=True)
        self.record = self.data / "policy-stop.json"
        self.pidfile = self.task_home / "engine.pid"
        self.log = self.data / "logs/autostart.log"
        self.env = dict(os.environ, HOME=str(self.task_home),
                        XDG_CONFIG_HOME=str(self.task_home / "config"),
                        XDG_DATA_HOME=str(self.task_home / "data"),
                        PYTHONPATH=str(self.task_home / "py"),
                        HERD_FAKE_ENGINE_PID=str(self.pidfile))
        for key in ("HERD_FAKE_ENGINE_EXIT", "HERD_FAKE_HELP_READY", "HERD_FAKE_HELP_CALLS",
                    "HERD_CONFORMANCE_BLOCK_STOP_PATH", "HERD_FAKE_ENGINE_ARGS",
                    "HERD_CONFORMANCE_PROPOSAL", "HERD_CONFORMANCE_HERD_DEFAULT", "LLAMA_ARG_CTX_SIZE"):
            self.env.pop(key, None)
        settings = {"recommended_flags": False}
        if MAC:
            # A real interpreter executes the same module/bootstrap path as MLX.
            interpreter = self.task_home / "traveller-referee-env/bin/python"
            interpreter.parent.mkdir(parents=True)
            interpreter.symlink_to(sys.executable)
            package = self.task_home / "py/mlx_lm"
            package.mkdir(parents=True)
            (package / "__init__.py").write_text("")
            (package / "server.py").write_text(
                "import os, sys, time\n"
                "if '--help' in sys.argv: print('--model MODEL --host HOST --port PORT'); sys.exit(0)\n"
                "with open(os.environ['HERD_FAKE_ENGINE_PID'], 'w') as out: out.write(str(os.getpid()))\n"
                "time.sleep(300)\n")
            model = self.task_home / "model"
            model.mkdir()
        else:
            model = self.task_home / "model.gguf"
            model.touch()
            settings["llama_server_path"] = str(TARGET / profile / "examples/fake_engine")
        (self.cfg / "settings.json").write_text(json.dumps(settings))
        (self.cfg / "presets.json").write_text(json.dumps({"presets": [{
            "id": "check", "name": "check", "model_path": str(model),
            "host": "127.0.0.1", "port": port, "created_at": 0}], "default_id": "check"}))

    def __enter__(self):
        return self

    def __exit__(self, typ, error, _trace):
        # Stop only launchers this case started; preserve diagnostic tails before
        # removing the temporary home. Every subprocess wait has a deadline.
        for child in self.children:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(child.pid, signal.SIGKILL)
                    child.wait(timeout=5)
        if self.pidfile.exists() and self.engine is None:
            self.observe_engine()
        if self.engine is not None:
            pid, born = self.engine
            if born is not None and identity(pid) == born:
                try:
                    os.kill(pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                try:
                    until(self.engine_ended, 5, "fixture cleanup could not reap the engine")
                except AssertionError as cleanup_error:
                    print(cleanup_error, file=sys.stderr)
        if error is not None and self.log.exists():
            print(self.log.read_text(errors="replace")[-4000:], file=sys.stderr)
        self.folder.cleanup()

    def update(self, settings=None, preset=None):
        """Change the saved settings or the saved preset before a launch."""
        for path, change, pick in ((self.cfg / "settings.json", settings, lambda d: d),
                                   (self.cfg / "presets.json", preset, lambda d: d["presets"][0])):
            if change:
                document = json.loads(path.read_text())
                pick(document).update(change)
                path.write_text(json.dumps(document))

    def launch(self, mode, *args, version=2):
        # The same providers, declaring surface version 2 or 3.
        command = [str(TARGET / self.profile / f"examples/launch_policy_conformance_v{version}")]
        self.last_stderr = self.task_home / f"launcher-{len(self.children)}.stderr"
        with self.last_stderr.open("wb") as stderr:
            child = subprocess.Popen(command + list(args or ("--serve-preset", "check")),
                                     env=dict(self.env, HERD_CONFORMANCE=mode),
                                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                     stderr=stderr, start_new_session=True)
        self.children.append(child)
        return child

    def run(self, mode, *args, seconds=20, version=2):
        status = self.launch(mode, *args, version=version).wait(timeout=seconds)
        return 128 - status if status < 0 else status

    def observe_engine(self):
        require(self.pidfile.exists(), "expected engine never wrote its PID")
        pid = int(self.pidfile.read_text())
        require(pid > 1, "invalid fixture PID")
        if self.engine is None:
            self.engine = (pid, identity(pid))
        return pid

    def wait_engine(self, child, seconds=10):
        until(self.pidfile.exists, seconds, "engine did not start within the bound", child)
        self.observe_engine()
        require(child.poll() is None, "launcher exited after starting the engine")

    def engine_ended(self):
        pid = self.observe_engine()
        try:
            if os.waitpid(pid, os.WNOHANG)[0] == pid:
                return True
        except ChildProcessError:
            pass
        born = self.engine[1]
        return born is None or identity(pid) != born

    def engine_gone(self):
        self.observe_engine()  # A missing PID is a failure, never evidence of cleanup.
        until(self.engine_ended, 5, "the engine survived the launcher")

    def stop(self, child):
        child.terminate()
        require(child.wait(timeout=10) == 0, "graceful launcher stop did not exit 0")

    def logged(self, text):
        return self.log.exists() and text in self.log.read_text(errors="replace")

    def check_record(self):
        require(self.record.exists(), "no policy-stop record")
        record = json.loads(self.record.read_text())
        require(record["version"] == 1, "invalid stop version")
        fingerprint = record["fingerprint"]
        require(len(fingerprint) == 16 and all(c in "0123456789abcdef" for c in fingerprint),
                "invalid stop fingerprint")
        require(record["reason"]["headline"], "empty stop reason")
        require(record["reason"]["source"] == "conformance.check", "wrong stop source")
        datetime.datetime.fromisoformat(record["stopped_at"].replace("Z", "+00:00"))
        return self.record.read_bytes()

    def retry_is_refused(self, mode):
        original = self.check_record()
        self.pidfile.unlink(missing_ok=True)
        self.engine = None
        require(self.run(mode) == 6, "recorded stop did not refuse the same launch")
        require(not self.pidfile.exists(), "recorded stop allowed an engine to start")
        require(self.record.read_bytes() == original, "retry replaced the stop record")

    def retry_and_acknowledge(self, mode):
        self.retry_is_refused(mode)
        require(self.run(mode, "--acknowledge-policy-stop") == 0, "acknowledgement failed")
        require(not self.record.exists(), "acknowledgement did not remove the stop")


try:
    for version in (2, 3):
        for mode in ("refuse", "malformed", "panic-admission"):
            with Case("debug") as case:
                require(case.run(mode, version=version) == 6, f"v{version} {mode} did not refuse with exit 6")
                require(not case.pidfile.exists(), f"v{version} {mode} started an engine")
    with Case("debug") as case:
        child = case.launch("slow")
        until(lambda: case.logged("A launch policy extension did not answer in time."), 45,
              "slow provider did not log its refusal within 45 seconds", child)
        require(not case.pidfile.exists(), "slow provider allowed an engine to start")
        case.stop(child)
    for profile in ("debug", "release"):
        with Case(profile) as case:
            settings_path, presets_path = case.cfg / "settings.json", case.cfg / "presets.json"
            settings = json.loads(settings_path.read_text())
            presets = json.loads(presets_path.read_text())
            settings["extensions"] = {"conformance.check": {"settings_marker": "from-settings"}}
            presets["presets"][0]["extensions"] = {"conformance.check": {"preset_marker": "from-preset"}}
            previous_fingerprint = None
            for changed_scope in ("initial", "settings", "preset"):
                if changed_scope == "settings":
                    settings["extensions"]["conformance.check"]["revision"] = 2
                if changed_scope == "preset":
                    presets["presets"][0]["extensions"]["conformance.check"]["revision"] = 2
                settings_path.write_text(json.dumps(settings))
                presets_path.write_text(json.dumps(presets))
                child = case.launch("extension-values")
                case.wait_engine(child)
                require(child.wait(timeout=20) == 7, f"{changed_scope} values did not admit and stop")
                case.engine_gone()
                record = json.loads(case.check_record())
                require(record["reason"]["headline"] == "Conformance extension values reached admission and watch.",
                        "extension values did not reach the actual admission/watch path")
                require(record["fingerprint"] != previous_fingerprint,
                        f"changing only {changed_scope} extension values did not change the launch fingerprint")
                previous_fingerprint = record["fingerprint"]
                case.retry_is_refused("extension-values")
            case.retry_and_acknowledge("extension-values")
        for mode in ("watch-panic", "watch-stop"):
            with Case(profile) as case:
                child = case.launch(mode)
                case.wait_engine(child)
                status = child.wait(timeout=20)
                expected = -signal.SIGABRT if profile == "release" and mode == "watch-panic" else 7
                require(status == expected, f"{profile} {mode}: exit {status}, expected {expected}")
                case.engine_gone()
                case.retry_and_acknowledge(mode)
        with Case(profile) as case:
            child = case.launch("none")
            case.wait_engine(child)
            case.stop(child)
            case.engine_gone()
            require(not case.record.exists(), "no providers wrote a policy-stop record")
        if not MAC:
            with Case(profile) as case:
                case.env["HERD_FAKE_HELP_READY"] = str(case.task_home / "help-ready")
                calls = case.task_home / "help-calls"
                case.env["HERD_FAKE_HELP_CALLS"] = str(calls)
                child = case.launch("help-recovery")
                until(lambda: case.logged("[herd] Not started yet:"), 15,
                      "failed help probe did not produce a transient refusal", child)
                require(calls.exists() and len(calls.read_text().splitlines()) == 1,
                        "expected exactly one initially failed help probe")
                require(not case.pidfile.exists(), "engine started before help recovery")
                Path(case.env["HERD_FAKE_HELP_READY"]).touch()
                case.wait_engine(child, seconds=90)  # Includes the production 30-second failed-probe TTL.
                require(len(calls.read_text().splitlines()) >= 2, "help was not probed again")
                case.stop(child)
                case.engine_gone()
                require(not case.record.exists(), "recovered help probe wrote a stop record")
            # The proposal rule. The case's settings leave the context at Herd's
            # shipped default: only a version-3 advisor may replace it.
            for version in (2, 3):
                with Case(profile) as case:
                    case.env["HERD_CONFORMANCE_PROPOSAL"] = "--ctx-size 4096"
                    engine_args = case.task_home / "engine-args"
                    case.env["HERD_FAKE_ENGINE_ARGS"] = str(engine_args)
                    if version == 2:
                        require(case.run("propose", version=2) == 6, "a version-2 advisor replaced a Herd default")
                        require(not case.pidfile.exists(), "a refused proposal started an engine")
                        require(case.logged("already set by this launch (conformance.check)."),
                                "the version-2 refusal does not name the set option")
                        continue
                    child = case.launch("propose", version=3)
                    case.wait_engine(child)
                    words = engine_args.read_text().splitlines()
                    require(words.count("--ctx-size") == 1 and words[words.index("--ctx-size") + 1] == "4096",
                            f"the version-3 proposal did not replace the Herd default: {words}")
                    require(case.logged("Arguments from launch policy extension: --ctx-size 4096")
                            and case.logged("(replaces Herd default --ctx-size "),
                            "the launch record does not show the replaced Herd default")
                    require(not case.logged("Arguments from Herd default: --ctx-size"),
                            "the replaced Herd default is still in the launch record")
                    case.stop(child)
                    case.engine_gone()
                    require(not case.record.exists(), "an admitted proposal wrote a stop record")
            # A proposal for an unset option is applied at both versions. Only a
            # version-3 provider is given the context as a Herd default; an
            # earlier one is given it as Settings, as before Herd defaults.
            for version, seen in ((2, "unseen"), (3, "seen")):
                with Case(profile) as case:
                    case.env.update(HERD_CONFORMANCE_PROPOSAL="--threads 1", HERD_CONFORMANCE_HERD_DEFAULT=seen)
                    engine_args = case.task_home / "engine-args"
                    case.env["HERD_FAKE_ENGINE_ARGS"] = str(engine_args)
                    child = case.launch("propose", version=version)
                    case.wait_engine(child)
                    words = engine_args.read_text().splitlines()
                    require("--threads" in words and "--ctx-size" in words,
                            f"the version-{version} proposal for an unset option was not applied: {words}")
                    require(case.logged("Arguments from Herd default: --ctx-size"),
                            "the launch record does not show the context as a Herd default")
                    case.stop(child)
                    case.engine_gone()
                    require(not case.record.exists(), "an admitted proposal wrote a stop record")
            # Every other source of a set option is refused at both versions.
            set_option = "already set by this launch (conformance.check)."
            sources = [
                ("this launch", "--ctx-size 4096", {}, {"ctx_size": 8192}, {}, set_option, set_option),
                ("Settings", "--ctx-size 4096", {"ctx_size": 12345, "herd_defaults": {}}, {}, {}, set_option, set_option),
                ("Extra arguments in Settings", "--ctx-size 4096", {"extra_args": "-c 2048"}, {}, {}, set_option, set_option),
                ("Extra arguments", "--ctx-size 4096", {}, {"extra_args": "-c 2048"}, {}, set_option, set_option),
                ("environment", "--ctx-size 4096", {}, {}, {"LLAMA_ARG_CTX_SIZE": "2048"}, set_option,
                 "already set by this launch's environment (conformance.check)."),
                ("Recommended flags", "--log-prefix", {"recommended_flags": True}, {}, {}, set_option, set_option),
                ("Herd", "--port 1", {}, {}, {}, "managed by Herd (conformance.check).",
                 "managed by Herd (conformance.check)."),
            ]
            for source, proposal, settings, preset, env, why_v2, why_v3 in sources:
                for version, why in ((2, why_v2), (3, why_v3)):
                    with Case(profile) as case:
                        case.update(settings=settings, preset=preset)
                        case.env.update(env, HERD_CONFORMANCE_PROPOSAL=proposal)
                        require(case.run("propose", version=version) == 6,
                                f"a version-{version} advisor replaced a value from {source}")
                        require(not case.pidfile.exists(), f"a refused proposal over {source} started an engine")
                        require(case.logged(why), f"the version-{version} refusal over {source} does not say: {why}")
    if not MAC:  # macOS intentionally retries engine failure at 60-second intervals.
        with Case("debug") as case:
            case.env["HERD_FAKE_ENGINE_EXIT"] = "23"
            require(case.run("none") == 1, "engine exit 23 was not remapped to exit 1")
            case.engine_gone()
    with Case("release") as case:
        require(case.run("panic-admission") == 134, "release admission panic did not abort")
        require(not case.pidfile.exists(), "panicking admission started an engine")
        case.retry_and_acknowledge("panic-admission")
    with Case("release") as case:
        child = case.launch("slow-panic")
        until(lambda: case.logged("A launch policy extension did not answer in time."), 40,
              "delayed panic did not first time out during admission", child)
        require(child.wait(timeout=20) == -signal.SIGABRT, "timed-out provider did not abort")
        require(not case.pidfile.exists(), "timed-out provider started an engine")
        case.retry_and_acknowledge("slow-panic")
    with Case("release") as case:
        case.env["HERD_CONFORMANCE_BLOCK_STOP_PATH"] = str(case.record)
        require(case.run("panic-record-failure") == 134, "unwritable stop destination did not abort")
        require(case.record.is_dir(), "fixture did not block the stop-record destination")
        require(not case.pidfile.exists(), "record-write failure allowed an engine to start")
        stderr = case.last_stderr.read_text()
        require("Could not record the launch policy extension crash." in stderr,
                "record-write failure did not emit its generic diagnostic")
        require("conformance: stop destination" not in stderr, "provider panic payload leaked")
        require(case.run("panic-record-failure") == 6, "unreadable stop destination did not refuse")
        require(not case.pidfile.exists(), "unreadable stop destination allowed an engine to start")
    print("launch policy conformance passed (debug and release, surface versions 2 and 3)")
except (AssertionError, OSError, ValueError, subprocess.TimeoutExpired, KeyboardInterrupt) as error:
    print(f"FAIL: {error}", file=sys.stderr)
    sys.exit(1)
PY
runner_pid=$!
wait "$runner_pid"
runner_pid=
