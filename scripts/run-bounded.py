#!/usr/bin/env python3
"""Run one command with a wall-clock deadline and terminate its process group."""

import os
import signal
import subprocess
import sys


def main() -> int:
    if len(sys.argv) < 3:
        print("usage: run-bounded.py SECONDS COMMAND [ARG ...]", file=sys.stderr)
        return 64
    timeout = float(sys.argv[1])
    if not 0 < timeout <= 3600:
        print("timeout must be between 0 and 3600 seconds", file=sys.stderr)
        return 64
    process = subprocess.Popen(sys.argv[2:], start_new_session=True)
    try:
        return process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGTERM)
        try:
            process.wait(timeout=2)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.wait()
        print(f"command exceeded {timeout:g}s deadline", file=sys.stderr)
        return 124


if __name__ == "__main__":
    raise SystemExit(main())
