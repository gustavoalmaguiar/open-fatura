#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Measures how long it takes to check a company and to export its SAF-T, and how much memory.

Usage: scripts/measure-export.py [documents]

It makes up a company with 100,000 signed documents, unless told otherwise, and measures three
rounds, each in a process of its own. The figures in docs/base-de-dados.md come from here. Don't
compile or measure anything else in the meantime.
"""

import json
import os
import platform
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ROUNDS = 3


def build():
    command = ["cargo", "test", "--release", "--locked", "-p", "open-fatura-servidor"]
    command += ["--test", "measuring", "--no-run", "--message-format=json"]
    output = subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True)
    programs = [json.loads(line).get("executable") for line in output.stdout.splitlines()]
    return next(program for program in programs if program)


def main():
    documents = int(sys.argv[1]) if len(sys.argv) > 1 else 100_000
    program = build()
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        environment = {
            **os.environ,
            "MEASURE_FOLDER": str(folder),
            "MEASURE_DOCUMENTS": str(documents),
        }

        def start(test, **options):
            command = [program, "--ignored", "--exact", test]
            return subprocess.Popen(
                command, cwd=ROOT / "servidor", stdout=subprocess.DEVNULL, **options
            )

        began = time.monotonic()
        server = start("prepare", env=environment, stdin=subprocess.PIPE)
        try:
            while not (folder / "facts").exists():
                if server.poll() is not None:
                    sys.exit("the documents couldn't be issued")
                time.sleep(0.2)
            print(f"{documents} documents issued in {time.monotonic() - began:.0f} s")
            for what in ["verify", "month", "year"]:
                times, memory = [], []
                for _ in range(ROUNDS):
                    process = start("measure", env={**environment, "MEASURE": what})
                    _, status, usage = os.wait4(process.pid, 0)
                    process.returncode = os.waitstatus_to_exitcode(status)
                    if process.returncode:
                        sys.exit(f"{what} failed")
                    seconds, exported = (folder / "result").read_text().split()
                    times.append(float(seconds))
                    # In bytes on a Mac, and in KB on Linux.
                    unit = 1 if platform.system() == "Darwin" else 1024
                    memory.append(usage.ru_maxrss * unit / 1e6)
                mean = sum(times) / ROUNDS
                spread = (max(times) - min(times)) / 2 / mean
                line = f"{what}: {mean:.1f} s ± {spread:.0%}, {max(memory):.0f} MB of memory"
                if what != "verify":
                    size = (folder / "saft.xml").stat().st_size / 1e6
                    line += f", {exported} documents, {size:.0f} MB"
                print(line, flush=True)
        finally:
            # The server and its folder go away when its input ends.
            server.stdin.close()
            server.wait()


if __name__ == "__main__":
    main()
