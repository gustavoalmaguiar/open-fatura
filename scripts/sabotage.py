#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Breaks each protection of the server on purpose, and says which test notices.

Usage: scripts/sabotage.py [--check] [--workers N] [part of a name ...]

The list is in servidor/sabotages.py. Each entry changes one piece of the code, runs the tests and
puts the code back. Before that, everything has to pass, or any failure would look like a catch. If
the tests still pass with the change, nothing would warn whoever broke that by mistake: write the
missing test, or drop an entry that doesn't break anything.

--check only says which entries don't apply any more. It takes less than a second.

It works in copies, never in this folder. They stay in the temporary folder of the system, so that
the next run is faster, and take a few GB each. It needs the same programs as the tests.
"""

import argparse
import json
import os
import platform
import queue
import re
import runpy
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COPIES = Path(tempfile.gettempdir()) / "open-fatura-sabotages"
# Each test has its own Postgres, and macOS only has room for 32 at the same time.
THREADS = 4
# Breaking something can also make a test wait forever.
SECONDS = 240


def make_copy(number):
    copy = COPIES / str(number)
    if not copy.exists():
        copy.parent.mkdir(parents=True, exist_ok=True)
        # Without using more space, in file systems that can.
        clone = "-cR" if platform.system() == "Darwin" else "-R --reflink=auto"
        subprocess.run(["cp", *clone.split(), str(ROOT), str(copy)], check=True)
        git = copy / ".git"
        shutil.rmtree(git) if git.is_dir() else git.unlink()
    keep = ["--exclude", "/target", "--exclude", ".git"]
    command = ["rsync", "-a", "--checksum", "--delete", *keep, f"{ROOT}/", f"{copy}/"]
    subprocess.run(command, check=True)
    return copy


def run_tests(copy, arguments, threads=THREADS):
    """The tests that failed, or a problem that says nothing about the protection."""
    command = ["cargo", "test", "--locked", "-p", "open-fatura-servidor", *arguments]
    environment = {**os.environ, "RUST_TEST_THREADS": str(threads)}
    process = subprocess.Popen(
        command,
        cwd=copy,
        env=environment,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        start_new_session=True,
    )
    try:
        output, _ = process.communicate(timeout=SECONDS)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        process.communicate()
        return [], f"HUNG for {SECONDS} s", None
    if "could not compile" in output:
        return [], "DOES NOT COMPILE\n" + output[-600:], None
    if "made.success()" in output or "Postgres doesn't answer" in output:
        return [], "POSTGRES DID NOT START, try fewer workers", None
    failed = sorted(set(re.findall(r"^test (\S+) \.\.\. FAILED", output, re.MULTILINE)))
    if process.returncode and not failed:
        return [], "ERROR\n" + output[-600:], None
    files = re.findall(r"tests/(\w+)\.rs", output)
    return failed, None, files[-1] if files else None


def sabotage(entry, copies, hints):
    name, file, old, new, arguments = entry
    copy = copies.get()
    path = copy / file
    original = path.read_text()
    try:
        path.write_text(original.replace(old, new))
        # First the test that noticed the last time, then the ones in the list, and then all.
        for attempt in [*([hints[name]] if name in hints else []), arguments, []]:
            failed, problem, test_file = run_tests(copy, attempt)
            if problem:
                return problem
            if failed:
                if test_file and attempt != ["--lib"]:
                    hints[name] = ["--test", test_file, failed[0].split("::")[-1]]
                return "caught by " + ", ".join(failed)
        return "*** NOT CAUGHT ***"
    finally:
        path.write_text(original)
        copies.put(copy)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--check", action="store_true", help="only see if every entry applies")
    parser.add_argument("--workers", type=int, default=min(6, max(1, (os.cpu_count() or 2) // 2)))
    parser.add_argument("names", nargs="*", help="run only the ones with this in the name")
    options = parser.parse_args()

    entries = runpy.run_path(str(ROOT / "servidor/sabotages.py"))["SABOTAGES"]
    names = [entry[0] for entry in entries]
    repeated = sorted({name for name in names if names.count(name) > 1})
    # A text that shows up twice would break two things, and one could hide the other.
    outdated = [
        f"{name}: its text is {count} times in {file}"
        for name, file, old, _, _ in entries
        if (count := (ROOT / file).read_text().count(old)) != 1
    ]
    if repeated or outdated:
        sys.exit("\n".join([*(f"{name}: repeated" for name in repeated), *outdated]))
    if options.check:
        print(f"{len(entries)} sabotages, and all of them apply")
        return
    if options.names:
        entries = [entry for entry in entries if any(name in entry[0] for name in options.names)]

    copies = queue.Queue()
    workers = max(1, min(options.workers, len(entries)))
    for number in range(workers):
        copies.put(make_copy(number))
    # Alone, so it can use more at once.
    failed, problem, _ = run_tests(copies.queue[0], ["--no-fail-fast"], threads=16)
    if failed or problem:
        sys.exit(f"the tests fail before breaking anything: {problem or ', '.join(failed)}")
    hints_file = COPIES / "hints.json"
    hints = json.loads(hints_file.read_text()) if hints_file.exists() else {}
    start, caught = time.monotonic(), 0
    with ThreadPoolExecutor(workers) as pool:
        running = {pool.submit(sabotage, entry, copies, hints): entry[0] for entry in entries}
        for done in as_completed(running):
            result = done.result()
            caught += result.startswith("caught by")
            print(f"{running[done]}: {result}", flush=True)
            hints_file.write_text(json.dumps(dict(hints)))
    print(f"{caught} of {len(entries)} caught, in {time.monotonic() - start:.0f} s")
    sys.exit(caught != len(entries))


if __name__ == "__main__":
    main()
