"""Execute MLX in the retained child PID with a parent-death watcher.

ion creates this child's dedicated process group before exec. The watcher
kills its own group, never a PID looked up later or an unrelated process name.
Its scheduling bound must be qualified on macOS with a real model; this is not
an assertion that Python threads can preempt arbitrary native code holding GIL.
"""
import os
import runpy
import signal
import sys
import threading
import time

parent_pid = int(sys.argv[1])
engine_pid = os.getpid()
if parent_pid <= 1 or os.getppid() != parent_pid or os.getpgrp() != engine_pid:
    raise SystemExit("ion parent/group identity changed before engine startup")


def watch_parent():
    while True:
        if os.getppid() != parent_pid:
            # This process is still a member/leader of its dedicated group,
            # so that group cannot have been recycled for an unrelated process.
            if os.getpgrp() == engine_pid:
                os.killpg(engine_pid, signal.SIGKILL)
            os._exit(1)
        time.sleep(0.05)


threading.Thread(target=watch_parent, name="ion-llm-parent-watch", daemon=True).start()
# `python -m mlx_lm server` (mlx-lm 0.22.4 and later); `python -m mlx_lm.server`
# is deprecated.
sys.argv = ["mlx_lm", "server", *sys.argv[2:]]
runpy.run_module("mlx_lm", run_name="__main__", alter_sys=True)
