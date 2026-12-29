#!/usr/bin/env bash
# Exercise saved-preset launch policy in debug and release builds with real fixture processes,
# with conformance providers declaring surface versions 2, 3 and 4.
# Linux, macOS and Windows (Git Bash); no model downloads. Needs Python 3.11 or later,
# under Git Bash a 64-bit Windows Python.
# Set ION_CONFORMANCE_SKIP_BUILD=1 to use existing builds.
set -euo pipefail
cd "$(dirname "$0")/../src-tauri"
for policy_path in /etc/ion-llm/required-extensions.json "/Library/Application Support/Ion/required-extensions.json"; do
  if [[ -e "$policy_path" || -L "$policy_path" ]]; then
    echo "FAIL: an existing machine policy prevents an isolated conformance run: $policy_path" >&2
    exit 1
  fi
done
ulimit -c 0
# The first of python3 and python that is 3.11 or later: Windows often names it python only.
# Under Git Bash, MSYS2 or Cygwin only a 64-bit Windows Python will do. An MSYS2 or Cygwin
# Python would take the harness's Unix branch, and a 32-bit one would read the wrong
# Program Files folder; neither would keep the launcher off the user's real folders.
python_ok='import sys; sys.exit(sys.version_info < (3, 11))'
need="Python 3.11 or later"
windows_shell=0
case "${OSTYPE:-}:$(uname -s)" in
  msys*|cygwin*|*:MINGW*|*:MSYS*|*:CYGWIN*)
    windows_shell=1
    python_ok='import struct, sys; sys.exit(sys.version_info < (3, 11) or sys.platform != "win32" or struct.calcsize("P") != 8)'
    need="a 64-bit Windows Python 3.11 or later (sys.platform win32) as python3 or python"
    ;;
esac
python=
for candidate in python3 python; do
  if "$candidate" -c "$python_ok" 2>/dev/null; then
    python=$candidate
    break
  fi
done
if [[ -z $python ]]; then
  echo "FAIL: the conformance check needs $need; nothing was built or started" >&2
  exit 1
fi
if [[ ${ION_CONFORMANCE_SKIP_BUILD:-0} != 1 ]]; then
  examples=(--example launch_policy_conformance_v2 --example launch_policy_conformance_v3 --example launch_policy_conformance_v4 --example fake_engine)
  cargo build --locked -p ion-llm "${examples[@]}"
  cargo build --locked --release -p ion-llm "${examples[@]}"
fi
# The workspace at desktop/ owns the target directory unless CARGO_TARGET_DIR moves it.
if [[ -n ${CARGO_TARGET_DIR:-} ]]; then
  target_dir=$("$python" -c 'import os; print(os.path.abspath(os.environ["CARGO_TARGET_DIR"]))')
else
  target_dir=$(cargo metadata --locked --format-version 1 --no-deps | "$python" -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
fi
runner_pid=
cleanup_runner() {
  if [[ -n "$runner_pid" ]]; then
    # On Windows kill hard-ends the native runner, so first give it a few seconds
    # to finish the cleanup a console interrupt starts. Launchers it leaves behind
    # die with its job object; their temporary folders may stay.
    if [[ $windows_shell == 1 ]]; then
      for _ in {1..50}; do
        kill -0 "$runner_pid" 2>/dev/null || break
        sleep 0.1
      done
    fi
    kill -TERM "$runner_pid" 2>/dev/null || true
    wait "$runner_pid" 2>/dev/null || true
  fi
}
trap cleanup_runner EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
"$python" - "$target_dir" <<'PY' &
import ctypes
import datetime
import json
import os
from pathlib import Path
import re
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time

TARGET = Path(sys.argv[1])
MAC = sys.platform == "darwin"
WINDOWS = sys.platform == "win32"
# The Windows branch is what isolates the launcher there: refuse any Python that
# would take the other branch on Windows, or read 32-bit known folders.
if (sys.platform.startswith(("msys", "cygwin")) or (os.name == "nt") != WINDOWS
        or (WINDOWS and struct.calcsize("P") != 8)):
    print(f"FAIL: this Python ({sys.platform}, {struct.calcsize('P') * 8}-bit) cannot isolate "
          "the launcher on Windows; use a 64-bit Windows Python", file=sys.stderr)
    sys.exit(1)
EXE = ".exe" if WINDOWS else ""
ENGINE_LINE = "[ion] raw fixture engine HF_TOKEN=output-canary"
# How the release launcher ends when a provider panics under panic = "abort":
# SIGABRT, or on Windows the fail-fast status Rust's abort raises.
ABORT = 0xC0000409 if WINDOWS else -signal.SIGABRT
# Windows stops a launcher from outside only through its user's session-wide stop
# event, which would also stop a real sign-in launcher, so cases that stop the
# launcher from outside run on Linux and macOS only. (Popen.terminate on Windows
# ends a launcher at once.) A stop a provider asks for runs everywhere. The event
# couples the other way too: a real Stop, the installer's hook or the task's stop
# during a Windows run also stops this run's launchers, and their cases fail.
GRACEFUL_STOP = not WINDOWS
if WINDOWS:
    from ctypes import wintypes
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.OpenProcess.restype = wintypes.HANDLE
    kernel32.OpenProcess.argtypes = (wintypes.DWORD, wintypes.BOOL, wintypes.DWORD)
    kernel32.QueryFullProcessImageNameW.argtypes = (
        wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD))
    kernel32.WaitForSingleObject.argtypes = (wintypes.HANDLE, wintypes.DWORD)
    kernel32.TerminateProcess.argtypes = (wintypes.HANDLE, wintypes.UINT)
    kernel32.CloseHandle.argtypes = (wintypes.HANDLE,)
    # Children inherit this: a loader or crash dialog must never wait on the desktop.
    kernel32.SetErrorMode(0x0001 | 0x0002)  # SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX

    class JobLimits(ctypes.Structure):  # JOBOBJECT_EXTENDED_LIMIT_INFORMATION
        _fields_ = [("user_time", ctypes.c_int64 * 2), ("flags", wintypes.DWORD),
                    ("working_set", ctypes.c_size_t * 2), ("active", wintypes.DWORD),
                    ("affinity", ctypes.c_size_t), ("priority", wintypes.DWORD * 2),
                    ("io", ctypes.c_uint64 * 6), ("memory", ctypes.c_size_t * 4)]

    # Every launcher joins this job, which ends them when this runner ends, even
    # when it is killed outright; each engine dies with its launcher's own job.
    kernel32.CreateJobObjectW.restype = wintypes.HANDLE
    kernel32.CreateJobObjectW.argtypes = (ctypes.c_void_p, wintypes.LPCWSTR)
    kernel32.SetInformationJobObject.argtypes = (wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p,
                                                 wintypes.DWORD)
    kernel32.AssignProcessToJobObject.argtypes = (wintypes.HANDLE, wintypes.HANDLE)
    LAUNCHERS = kernel32.CreateJobObjectW(None, None)
    limits = JobLimits(flags=0x2000)  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    if not LAUNCHERS or not kernel32.SetInformationJobObject(
            LAUNCHERS, 9, ctypes.byref(limits), ctypes.sizeof(limits)):  # ExtendedLimitInformation
        print(f"FAIL: could not create the launchers' job object (Windows error "
              f"{ctypes.get_last_error()}); nothing was started", file=sys.stderr)
        sys.exit(1)

    # The known folders ion resolves, as a child with `env` sees them.
    KNOWN_FOLDERS = r'''
import ctypes, uuid
from ctypes import wintypes
shell32 = ctypes.WinDLL("shell32")
shell32.SHGetKnownFolderPath.argtypes = (ctypes.c_char_p, wintypes.DWORD, wintypes.HANDLE,
                                         ctypes.POINTER(ctypes.c_wchar_p))
for folder in ("3EB685DB-65F9-4CF6-A03A-E3EF65729F3D", "F1B32785-6FBA-4FCF-9D55-7B8E7F157091",
               "905E63B6-C1BF-494E-B29C-65B732D3D21A"):  # RoamingAppData, LocalAppData, ProgramFiles
    path = ctypes.c_wchar_p()
    if shell32.SHGetKnownFolderPath(uuid.UUID(folder).bytes_le, 0, None, ctypes.byref(path)):
        raise SystemExit(f"no known folder {folder}")
    print(path.value)
'''
else:
    import resource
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


def known_folders(env):
    result = subprocess.run([sys.executable, "-I", "-c", KNOWN_FOLDERS], env=env,
                            capture_output=True, text=True, timeout=10)
    require(result.returncode == 0, f"known folder lookup failed: {result.stderr.strip()}")
    return [Path(line) for line in result.stdout.splitlines()]


def open_engine(pid, image, launcher_running):
    """A handle on the fixture engine, so a recycled PID is never waited on or
    ended; None when that PID is already gone. Once every launcher has exited,
    the engine has too, so a PID that now names another program is also None."""
    access = 0x0001 | 0x1000 | 0x00100000  # TERMINATE, QUERY_LIMITED_INFORMATION, SYNCHRONIZE
    handle = kernel32.OpenProcess(access, False, pid)
    if not handle:
        return None
    size = wintypes.DWORD(32768)
    name = ctypes.create_unicode_buffer(size.value)
    found = kernel32.QueryFullProcessImageNameW(handle, 0, name, ctypes.byref(size))
    if not found or os.path.normcase(os.path.realpath(name.value)) != os.path.normcase(str(image)):
        kernel32.CloseHandle(handle)
        require(not launcher_running, f"the engine PID names another program: {name.value if found else pid}")
        return None
    return handle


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
        self.folder = tempfile.TemporaryDirectory(prefix="ion-llm-policy-conformance-")
        # Long names on Windows, where TEMP may be an 8.3 path; Windows reports
        # the known folders and the engine image in long form.
        self.task_home = Path(os.path.realpath(self.folder.name) if WINDOWS else self.folder.name)
        self.children = []
        self.engine = None
        self.event_offsets = {}
        # No client connects to this fake engine. Port zero lets ion's bind
        # check ask the OS for an ephemeral port, avoiding both collisions with
        # a held reservation and a choose-then-release free-port race.
        port = 0
        if MAC:
            self.cfg = self.task_home / "Library/Application Support/com.ion-llm.app"
            self.data = self.cfg
        elif WINDOWS:
            self.cfg = self.task_home / "AppData/Roaming/com.ion-llm.app"
            self.data = self.task_home / "AppData/Local/com.ion-llm.app"
        else:
            self.cfg = self.task_home / "config/com.ion-llm.app"
            self.data = self.task_home / "data/com.ion-llm.app"
        self.cfg.mkdir(parents=True)
        self.data.mkdir(parents=True, exist_ok=True)
        self.record = self.data / "policy-stop.json"
        self.pidfile = self.task_home / "engine.pid"
        self.log = self.data / "logs/autostart.log"
        self.json_dir = (self.task_home / "Library/Logs/com.ion-llm.app" if MAC else
                         self.data / "logs" if WINDOWS else
                         self.task_home / "state/com.ion-llm.app/logs")
        self.env = dict(os.environ, HOME=str(self.task_home),
                        XDG_CONFIG_HOME=str(self.task_home / "config"),
                        XDG_DATA_HOME=str(self.task_home / "data"),
                        XDG_STATE_HOME=str(self.task_home / "state"),
                        ION_FAKE_ENGINE_LINE=ENGINE_LINE,
                        PYTHONPATH=str(self.task_home / "py"),
                        ION_FAKE_ENGINE_PID=str(self.pidfile))
        if WINDOWS:
            # ion's config and local data are the Roaming and Local AppData known
            # folders, which follow USERPROFILE; the log folder reads LOCALAPPDATA.
            # The profile folder itself does not follow it, so the Hugging Face
            # folder is moved too. Refuse the case unless every lookup is isolated.
            self.env.update(USERPROFILE=str(self.task_home),
                            APPDATA=str(self.task_home / "AppData/Roaming"),
                            LOCALAPPDATA=str(self.task_home / "AppData/Local"),
                            HF_HOME=str(self.task_home / "hf"))
            roaming, local, _ = known_folders(self.env)
            require(roaming == self.cfg.parent and local == self.data.parent,
                    f"ion's folders would not be isolated: {roaming}, {local}")
        for key in ("ION_FAKE_ENGINE_EXIT", "ION_FAKE_HELP_READY", "ION_FAKE_HELP_CALLS",
                    "ION_CONFORMANCE_BLOCK_STOP_PATH", "ION_FAKE_ENGINE_ARGS",
                    "ION_CONFORMANCE_PROPOSAL", "ION_CONFORMANCE_ION_DEFAULT", "LLAMA_ARG_CTX_SIZE"):
            self.env.pop(key, None)
        settings = {"recommended_flags": False}
        if MAC:
            # A real interpreter executes the same module/bootstrap path as MLX,
            # from ion's default environment.
            interpreter = self.task_home / ".ion-llm/mlx-venv/bin/python"
            interpreter.parent.mkdir(parents=True)
            interpreter.symlink_to(sys.executable)
            package = self.task_home / "py/mlx_lm"
            package.mkdir(parents=True)
            (package / "__init__.py").write_text("")
            # ion runs `python -m mlx_lm server`, as mlx-lm's own __main__ dispatches it.
            (package / "__main__.py").write_text(
                "import importlib, sys\n"
                "importlib.import_module('mlx_lm.' + sys.argv.pop(1))\n")
            (package / "server.py").write_text(
                "import os, sys, time\n"
                "if '--help' in sys.argv: print('--model MODEL --host HOST --port PORT'); sys.exit(0)\n"
                "print(os.environ['ION_FAKE_ENGINE_LINE'], flush=True)\n"
                "with open(os.environ['ION_FAKE_ENGINE_PID'], 'w') as out: out.write(str(os.getpid()))\n"
                "time.sleep(300)\n")
            model = self.task_home / "model"
            model.mkdir()
            for name in ("config.json", "model.safetensors"):  # ion starts no folder without them
                (model / name).write_text("{}")
        elif WINDOWS:
            model = self.task_home / "model.gguf"
            model.touch()
            # The fixture prints the engine line itself on Windows.
            self.engine_image = self.task_home / "llama-server.exe"
            shutil.copyfile(TARGET / profile / "examples/fake_engine.exe", self.engine_image)
            settings["llama_server_path"] = str(self.engine_image)
        else:
            model = self.task_home / "model.gguf"
            model.touch()
            engine = self.task_home / "llama-server"
            self.env["ION_REAL_FAKE_ENGINE"] = str(TARGET / profile / "examples/fake_engine")
            engine.write_text(
                '#!/bin/sh\n'
                'case "${1-}" in --help|--version|--list-devices) '
                'exec "$ION_REAL_FAKE_ENGINE" "$@";; esac\n'
                'printf "%s\\n" "$ION_FAKE_ENGINE_LINE"\n'
                'exec "$ION_REAL_FAKE_ENGINE" "$@"\n')
            engine.chmod(0o700)
            settings["llama_server_path"] = str(engine)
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
                    child.kill() if WINDOWS else os.killpg(child.pid, signal.SIGKILL)
                    child.wait(timeout=5)
        lookup_error = None
        if self.pidfile.exists() and self.engine is None:
            try:
                self.observe_engine()
            except (AssertionError, OSError, ValueError) as cleanup_error:
                # Raised after cleanup when the case has no error of its own, so a
                # broken pidfile cannot let a case pass.
                lookup_error = cleanup_error
                if error is not None:
                    print(cleanup_error, file=sys.stderr)
        if WINDOWS and self.engine is not None and self.engine[1] is not None:
            kernel32.TerminateProcess(self.engine[1], 1)
            try:
                until(self.engine_ended, 5, "fixture cleanup could not end the engine")
            except AssertionError as cleanup_error:
                print(cleanup_error, file=sys.stderr)
        elif self.engine is not None:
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
        try:
            if error is None:
                self.events()
                if self.log.exists():
                    require(all(line == ENGINE_LINE for line in self.log.read_text().splitlines()),
                            "autostart.log contained bytes other than fixture engine output")
        finally:
            self.folder.cleanup()
        if error is None and lookup_error is not None:
            raise lookup_error

    def update(self, settings=None, preset=None):
        """Change the saved settings or the saved preset before a launch."""
        for path, change, pick in ((self.cfg / "settings.json", settings, lambda d: d),
                                   (self.cfg / "presets.json", preset, lambda d: d["presets"][0])):
            if change:
                document = json.loads(path.read_text())
                pick(document).update(change)
                path.write_text(json.dumps(document))

    def launch(self, mode, *args, version=2):
        # The same providers, declaring surface version 2, 3 or 4.
        command = [str(TARGET / self.profile / f"examples/launch_policy_conformance_v{version}{EXE}")]
        self.event_offsets = {path: len(entries) for path, entries in self.all_events().items()}
        self.last_stderr = self.task_home / f"launcher-{len(self.children)}.stderr"
        with self.last_stderr.open("wb") as stderr:
            child = subprocess.Popen(command + list(args or ("--serve-preset", "check")),
                                     env=dict(self.env, ION_CONFORMANCE=mode),
                                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                     stderr=stderr, start_new_session=True)
        self.children.append(child)
        # A launcher that has already exited has no process left for the job to end.
        if (WINDOWS and not kernel32.AssignProcessToJobObject(LAUNCHERS, int(child._handle))
                and child.poll() is None):
            raise OSError(ctypes.get_last_error(), "could not add the launcher to the job object")
        return child

    def run(self, mode, *args, seconds=20, version=2):
        status = self.launch(mode, *args, version=version).wait(timeout=seconds)
        self.events()
        return status

    def observe_engine(self):
        require(self.pidfile.exists(), "expected engine never wrote its PID")
        pid = int(self.pidfile.read_text())
        require(pid > 1, "invalid fixture PID")
        if self.engine is None:
            running = any(child.poll() is None for child in self.children)
            self.engine = (pid, open_engine(pid, self.engine_image, running) if WINDOWS else identity(pid))
        return pid

    def wait_engine(self, child, seconds=10):
        until(self.pidfile.exists, seconds, "engine did not start within the bound", child)
        self.observe_engine()
        require(child.poll() is None, "launcher exited after starting the engine")

    def engine_ended(self):
        pid = self.observe_engine()
        if WINDOWS:
            handle = self.engine[1]
            return handle is None or kernel32.WaitForSingleObject(handle, 0) == 0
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

    def all_events(self):
        live = any(child.poll() is None for child in self.children)
        events = {}
        for path in sorted(self.json_dir.glob("ion-llm.*.jsonl")):
            if not path.is_file() or not re.fullmatch(r"ion-llm\.\d{4}-\d{2}-\d{2}\.jsonl", path.name):
                continue
            data = path.read_bytes()
            lines = data.split(b"\n")
            if lines.pop():
                require(live, f"incomplete diagnostic line after exit in {path.name}")
            events[path] = [json.loads(line) for line in lines]
            for event in events[path]:
                require(isinstance(event, dict)
                        and {"ts", "level", "component", "message"} <= event.keys()
                        and event.keys() <= {"ts", "level", "component", "message", "server_id", "fields"},
                        f"unexpected diagnostic schema in {path.name}")
                require("output-canary" not in json.dumps(event), "raw engine output entered JSON diagnostics")
        return events

    def events(self):
        return [event for path, events in self.all_events().items()
                for event in events[self.event_offsets.get(path, 0):]]

    def logged(self, message, **fields):
        return any(event["message"] == message
                   and all(event.get("fields", {}).get(key) == value for key, value in fields.items())
                   for event in self.events())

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
        require(self.logged("Launch refused.", stage="policy_stop"), "recorded stop did not produce a refusal event")
        require(not self.pidfile.exists(), "recorded stop allowed an engine to start")
        require(self.record.read_bytes() == original, "retry replaced the stop record")

    def retry_and_acknowledge(self, mode):
        self.retry_is_refused(mode)
        require(self.run(mode, "--acknowledge-policy-stop") == 0, "acknowledgement failed")
        require(self.logged("Policy stop acknowledged."), "acknowledgement event missing")
        require(not self.record.exists(), "acknowledgement did not remove the stop")


try:
    if WINDOWS:
        policy = known_folders(os.environ)[2] / "ion/required-extensions.json"
        require(not os.path.lexists(policy),
                f"an existing machine policy prevents an isolated conformance run: {policy}")
    with Case("debug") as case:
        command = TARGET / f"debug/examples/launch_policy_conformance_v2{EXE}"
        # The fixture's provider dispatch panics on an unknown mode before
        # run_with, so name the no-provider mode explicitly.
        diagnostic = subprocess.run([str(command), "--ion-llm-draft-vocab-check-v1"],
                                    env=dict(case.env, ION_CONFORMANCE="none"),
                                    capture_output=True, timeout=5)
        require(diagnostic.returncode == 2 and not diagnostic.stderr, "diagnostic protocol status changed")
        require(json.loads(diagnostic.stdout) == {
            "protocol": 1, "revision": "cd959bae99ff4bed22bef2604f45241c09bbb8c8",
            "status": "unavailable", "reason": "arguments",
        }, "diagnostic protocol output changed")
        require(not case.json_dir.exists() and not case.log.exists(), "diagnostic initialized logging")
    for version in (2, 3, 4):
        for mode in ("refuse", "malformed", "panic-admission"):
            with Case("debug") as case:
                require(case.run(mode, version=version) == 6, f"v{version} {mode} did not refuse with exit 6")
                require(not case.pidfile.exists(), f"v{version} {mode} started an engine")
                require(case.logged("Launch refused.", stage="admission"), f"v{version} {mode} produced no refusal event")
    if GRACEFUL_STOP:
        with Case("debug") as case:
            child = case.launch("slow")
            until(lambda: case.logged("Launch is temporarily refused.", stage="admission", transient=True), 45,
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
                expected = ABORT if profile == "release" and mode == "watch-panic" else 7
                require(status == expected, f"{profile} {mode}: exit {status}, expected {expected}")
                case.engine_gone()
                if profile == "release" and mode == "watch-panic":
                    require(case.logged("Launch policy extension panicked.", stop_record="persisted"),
                            "provider panic outcome missing")
                else:
                    require(case.logged("Engine stopped by launch policy."), "policy stop event missing")
                case.retry_and_acknowledge(mode)
        if GRACEFUL_STOP:
            with Case(profile) as case:
                child = case.launch("none")
                case.wait_engine(child)
                # Both Unix fakes print the line before writing the pid file that
                # wait_engine waits for; on Windows the engine exit case checks it.
                require(case.log.read_text().splitlines() == [ENGINE_LINE],
                        "engine output did not reach autostart.log")
                case.stop(child)
                case.engine_gone()
                require(not case.record.exists(), "no providers wrote a policy-stop record")
        if not MAC:
            if GRACEFUL_STOP:
                with Case(profile) as case:
                    case.env["ION_FAKE_HELP_READY"] = str(case.task_home / "help-ready")
                    calls = case.task_home / "help-calls"
                    case.env["ION_FAKE_HELP_CALLS"] = str(calls)
                    child = case.launch("help-recovery")
                    until(lambda: case.logged("Launch is temporarily refused.", stage="admission", transient=True), 15,
                          "failed help probe did not produce a transient refusal", child)
                    require(calls.exists() and len(calls.read_text().splitlines()) == 1,
                            "expected exactly one initially failed help probe")
                    require(not case.pidfile.exists(), "engine started before help recovery")
                    Path(case.env["ION_FAKE_HELP_READY"]).touch()
                    case.wait_engine(child, seconds=90)  # Includes the production 30-second failed-probe TTL.
                    require(len(calls.read_text().splitlines()) >= 2, "help was not probed again")
                    case.stop(child)
                    case.engine_gone()
                    require(not case.record.exists(), "recovered help probe wrote a stop record")
            # The proposal rule. The case's settings leave the context at ion's
            # shipped default: only an advisor of version 3 or later may replace it.
            # An admitted proposal is stopped from outside.
            for version in (2, 3, 4) if GRACEFUL_STOP else (2,):
                with Case(profile) as case:
                    case.env["ION_CONFORMANCE_PROPOSAL"] = "--ctx-size 4096"
                    engine_args = case.task_home / "engine-args"
                    case.env["ION_FAKE_ENGINE_ARGS"] = str(engine_args)
                    if version == 2:
                        require(case.run("propose", version=2) == 6, "a version-2 advisor replaced an ion default")
                        require(not case.pidfile.exists(), "a refused proposal started an engine")
                        require(case.logged("Launch refused.", stage="admission"), "version-2 refusal event missing")
                        continue
                    child = case.launch("propose", version=version)
                    case.wait_engine(child)
                    words = engine_args.read_text().splitlines()
                    require(words.count("--ctx-size") == 1 and words[words.index("--ctx-size") + 1] == "4096",
                            f"the version-{version} proposal did not replace the ion default: {words}")
                    require(case.logged("Engine launch arguments."), "projected launch arguments missing")
                    reviewed = {"--api-key", "--api-key-file", "--hf-token", "--hf_token",
                                "--port", "--host", "--ctx-size", "[redacted]"}
                    projected = [event["fields"]["args"] for event in case.events()
                                 if event["message"] == "Engine launch arguments."]
                    require(projected and all(set(args) <= reviewed for args in projected),
                            f"launch arguments carried an unreviewed word: {projected}")
                    sources = [event["fields"]["sources"] for event in case.events()
                               if event["message"] == "Engine launch arguments."]
                    require(all(len(source) == len(args) and "extension" in source
                                for source, args in zip(sources, projected)),
                            f"launch argument sources do not show the extension's words: {sources}")
                    require(not any("4096" in json.dumps(event.get("fields", {})) for event in case.events()),
                            "proposed argument value entered JSON diagnostics")
                    case.stop(child)
                    case.engine_gone()
                    require(not case.record.exists(), "an admitted proposal wrote a stop record")
            # A proposal for an unset option is applied at every version. Only a
            # provider of version 3 or later is given the context as an ion default; an
            # earlier one is given it as Settings, as before ion defaults.
            if GRACEFUL_STOP:
                for version, seen in ((2, "unseen"), (3, "seen"), (4, "seen")):
                    with Case(profile) as case:
                        case.env.update(ION_CONFORMANCE_PROPOSAL="--threads 1", ION_CONFORMANCE_ION_DEFAULT=seen)
                        engine_args = case.task_home / "engine-args"
                        case.env["ION_FAKE_ENGINE_ARGS"] = str(engine_args)
                        child = case.launch("propose", version=version)
                        case.wait_engine(child)
                        words = engine_args.read_text().splitlines()
                        require("--threads" in words and "--ctx-size" in words,
                                f"the version-{version} proposal for an unset option was not applied: {words}")
                        require(case.logged("Engine launch arguments."), "projected launch arguments missing")
                        # The stand-in engine cannot limit web pages: it starts, and the log says so.
                        require("--cors-origins" not in words and "--allowed-origins" not in words
                                and any(event["level"] == "WARN" and "web page" in event["message"]
                                        for event in case.events()),
                                f"an engine that cannot limit web pages started without the warning: {words}")
                        case.stop(child)
                        case.engine_gone()
                        require(not case.record.exists(), "an admitted proposal wrote a stop record")
            # Every other source of a set option is refused at every version.
            sources = [
                ("this launch", "--ctx-size 4096", {}, {"ctx_size": 8192}, {}),
                ("Settings", "--ctx-size 4096", {"ctx_size": 12345, "ion_defaults": {}}, {}, {}),
                ("Extra arguments in Settings", "--ctx-size 4096", {"extra_args": "-c 2048"}, {}, {}),
                ("Extra arguments", "--ctx-size 4096", {}, {"extra_args": "-c 2048"}, {}),
                ("environment", "--ctx-size 4096", {}, {}, {"LLAMA_ARG_CTX_SIZE": "2048"}),
                ("Recommended flags", "--log-prefix", {"recommended_flags": True}, {}, {}),
                ("ion", "--port 1", {}, {}, {}),
            ]
            for source, proposal, settings, preset, env in sources:
                for version in (2, 3, 4):
                    with Case(profile) as case:
                        case.update(settings=settings, preset=preset)
                        case.env.update(env, ION_CONFORMANCE_PROPOSAL=proposal)
                        require(case.run("propose", version=version) == 6,
                                f"a version-{version} advisor replaced a value from {source}")
                        require(not case.pidfile.exists(), f"a refused proposal over {source} started an engine")
                        require(case.logged("Launch refused.", stage="admission", transient=False),
                                f"refusal event missing for {source}")
    if not MAC:  # Not yet checked on macOS with recovery off.
        with Case("debug") as case:
            # One serve's exit mapping, not the retry loop: an unset choice means recovery on,
            # which would retry 60 s later, so this case turns recovery off.
            case.update(settings={"autostart_recovery": False})
            case.env["ION_FAKE_ENGINE_EXIT"] = "23"
            require(case.run("none") == 1, "engine exit 23 was not remapped to exit 1")
            require(case.logged("Engine exited.", exit_code=23), "raw numeric engine exit 23 missing")
            require(case.logged("Launcher exited.", exit_code=1), "mapped launcher exit 1 missing")
            require(case.log.read_text().splitlines() == [ENGINE_LINE], "raw engine line was changed")
            case.engine_gone()
    with Case("release") as case:
        require(case.run("panic-admission") == ABORT, "release admission panic did not abort")
        require(not case.pidfile.exists(), "panicking admission started an engine")
        case.retry_and_acknowledge("panic-admission")
    with Case("release") as case:
        child = case.launch("slow-panic")
        until(lambda: case.logged("Launch is temporarily refused.", stage="admission", transient=True), 40,
              "delayed panic did not first time out during admission", child)
        require(child.wait(timeout=20) == ABORT, "timed-out provider did not abort")
        require(not case.pidfile.exists(), "timed-out provider started an engine")
        case.retry_and_acknowledge("slow-panic")
    with Case("release") as case:
        case.env["ION_CONFORMANCE_BLOCK_STOP_PATH"] = str(case.record)
        require(case.run("panic-record-failure") == ABORT, "unwritable stop destination did not abort")
        require(case.record.is_dir(), "fixture did not block the stop-record destination")
        require(not case.pidfile.exists(), "record-write failure allowed an engine to start")
        stderr = case.last_stderr.read_text()
        panics = [event for event in case.events() if event["message"] == "Launch policy extension panicked."]
        require(len(panics) == 1 and panics[0].get("fields", {}).get("stop_record") == "failed",
                "record-write failure did not emit one failed provider panic outcome")
        require("conformance: stop destination" not in stderr, "provider panic payload leaked")
        require(case.run("panic-record-failure") == 6, "unreadable stop destination did not refuse")
        require(not case.pidfile.exists(), "unreadable stop destination allowed an engine to start")
    skipped = "" if GRACEFUL_STOP else "; on Windows without the cases that stop the launcher from outside"
    print(f"launch policy conformance passed (debug and release, surface versions 2, 3 and 4{skipped})")
except (AssertionError, OSError, ValueError, subprocess.TimeoutExpired, KeyboardInterrupt) as error:
    print(f"FAIL: {error}", file=sys.stderr)
    sys.exit(1)
PY
runner_pid=$!
wait "$runner_pid"
runner_pid=
