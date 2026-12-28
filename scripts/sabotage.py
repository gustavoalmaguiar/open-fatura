#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Breaks each protection of the server on purpose, and says which test notices.

Usage: scripts/sabotage.py [--check] [--workers N] [part of a name ...]

The list is in servidor/sabotages.py. With SABOTAGE_ROOT, it's the sabotages.py of another repository, such as
one with a program that signs or prints. Each entry changes one piece of the code, runs the tests and
puts the code back. If they still pass, nothing would warn whoever broke that by mistake: write the
missing test, or drop an entry that doesn't break anything.

An entry that breaks much more than its protection is always noticed, and proves nothing. If many
tests fail with one, look at what it changes.

--check only says which entries don't apply any more. It takes less than a second.

It needs the same programs as the tests, and rsync. It works in copies, in .cache/sabotages, which
take a few GB each. They make the next run faster, and can be deleted.
"""

import argparse
import fcntl
import os
import platform
import queue
import re
import runpy
import shutil
import signal
import subprocess
import sys
import threading
import time
import traceback
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
ROOT = Path(os.environ.get("SABOTAGE_ROOT", HERE)).resolve()
LIST = runpy.run_path(str(ROOT / ("servidor/sabotages.py" if ROOT == HERE else "sabotages.py")))
COPIES = ROOT / ".cache" / "sabotages"
PACKAGES = [part for name in LIST["PACKAGES"] for part in ("-p", name)]
# Each test has its own Postgres. macOS only has room for 32, and the ones that were killed keep their
# place until the computer restarts.
THREADS = 3
# Breaking something can also make a test wait forever. This is how many times longer than everything
# together, when nothing is broken.
PATIENCE = 3
# What the output has when the tests didn't get to say anything about the protection.
PROBLEMS = {
    "could not compile": "DOES NOT COMPILE",
    "ExecuteMigration(": "POSTGRES REFUSES THE MIGRATION",
    "must be in PATH": "THE POSTGRES 18 PROGRAMS ARE NOT IN THE PATH",
    "made.success()": "POSTGRES DID NOT START, try fewer workers",
    "Postgres doesn't answer": "POSTGRES DID NOT START, try fewer workers",
}

running = set()
stopping = False
# The signal can arrive while this same thread has it.
starting = threading.RLock()


def update(copy, source=ROOT):
    """Puts the code of another folder in a copy, whatever the last run left there."""
    # Without the original times. Cargo builds again what is newer than the last build, and an old
    # time on a file that was just put back would keep the broken one.
    command = ["rsync", "--recursive", "--links", "--perms", "--checksum", "--delete"]
    for name in ["/target", ".git", "/.cache/sabotages"]:
        command += ["--exclude", name]
    copy.mkdir(parents=True, exist_ok=True)
    subprocess.run([*command, f"{source}/", f"{copy}/"], check=True)


def clone(source, copy):
    """Copies a folder without using more space, in file systems that can."""
    options = ["-cpR"] if platform.system() == "Darwin" else ["-pR", "--reflink=auto"]
    # Whoever finds it with the right name knows that it's whole.
    partial = copy.with_suffix(".partial")
    shutil.rmtree(partial, ignore_errors=True)
    subprocess.run(["cp", *options, str(source), str(partial)], check=True)
    partial.rename(copy)


def stop(processes):
    """Ends the tests and what they started."""
    members = []
    for process in processes:
        command = ["pgrep", "-g", str(process.pid)]
        members += subprocess.run(command, stdout=subprocess.PIPE, text=True).stdout.split()
    # Postgres only gives its shared memory back if it can end by itself.
    for how, wait in [(signal.SIGTERM, 3), (signal.SIGKILL, 0)]:
        for process in processes:
            try:
                os.killpg(process.pid, how)
            except (ProcessLookupError, PermissionError):
                pass
        time.sleep(wait)
    for member in members:
        for folder in Path("/tmp").glob(f"ofs-{member}-*"):
            shutil.rmtree(folder, ignore_errors=True)


def interrupted(*_):
    # The tests are in groups of their own, so Ctrl-C doesn't get to them. And whoever was waiting for
    # them would go on to the next entry.
    global stopping
    with starting:
        stopping = True
    stop(list(running))
    os._exit(1)


def cargo_test(copy, *arguments, limit=None):
    """The exit code and the output, or nothing if it took too long."""
    environment = {
        **os.environ,
        "RUST_TEST_THREADS": str(THREADS),
        # Whoever has another one would get the broken programs there.
        "CARGO_TARGET_DIR": str(copy / "target"),
    }
    with starting:
        if stopping:
            return 1, "stopped"
        process = subprocess.Popen(
            ["cargo", "test", "--locked", *PACKAGES, *arguments],
            cwd=copy,
            env=environment,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            start_new_session=True,
        )
        running.add(process)
    try:
        output, _ = process.communicate(timeout=limit)
        return process.returncode, output
    except subprocess.TimeoutExpired:
        stop([process])
        process.communicate()
        return None, ""
    finally:
        running.discard(process)


def failures(copy, arguments, limit=None):
    """The tests that failed, and why that says nothing about the protection, if it doesn't."""
    # Building doesn't count for the limit, because in a busy computer it can take longer.
    code, output = cargo_test(copy, "--no-run", *arguments)
    if not code:
        # Without this option, a test that has nothing to do with it could hide the ones after it.
        code, output = cargo_test(copy, "--no-fail-fast", *arguments, limit=limit)
    (copy / "target" / "tests.log").write_text(output)
    if code is None:
        return [], f"HUNG for {limit:.0f} s"
    for sign, problem in PROBLEMS.items():
        if sign in output:
            return [], problem
    failed = sorted(set(re.findall(r"^test (\S+) \.\.\. FAILED", output, re.MULTILINE)))
    if code and not failed:
        return [], "ERROR\n" + output[-600:]
    return failed, None


def sabotage(entry, copies, limit):
    _, file, old, new, arguments = entry
    copy = copies.get()
    path = copy / file
    original = None
    try:
        original = path.read_text()
        if original.count(old) != 1:
            return "DOES NOT APPLY, the code changed after the run started"
        path.write_text(original.replace(old, new))
        # First the tests in the list, which are faster, and then all of them.
        for attempt in [arguments, []] if arguments else [[]]:
            failed, problem = failures(copy, attempt, limit)
            if failed:
                # Again, because a test can also fail when the computer is too busy.
                failed, problem = failures(copy, [*attempt, "--", "--exact", *failed], limit)
            if problem:
                return problem
            if failed:
                return "caught by " + ", ".join(failed)
        return "*** NOT CAUGHT ***"
    finally:
        if original is not None:
            path.write_text(original)
        copies.put(copy)


def build(copy, source=ROOT):
    """Brings a copy up to date. Building everything can take longer than any test."""
    update(copy, source)
    code, output = cargo_test(copy, "--no-run")
    if code:
        sys.exit(output[-3000:])


def packages(entries):
    """The other packages whose tests the entries run, as arguments."""
    named = set()
    for *_, arguments in entries:
        named.update(name for option, name in zip(arguments, arguments[1:]) if option == "-p")
    return [argument for name in sorted(named) for argument in ("-p", name)]


def prepare(workers, others_tested):
    """The copies, up to date and with the tests passing in all of them, and how long to wait."""
    first, *others = [COPIES / str(number) for number in range(workers)]
    print("building", flush=True)
    build(first)
    for copy in others:
        if not copy.exists():
            clone(first, copy)
    with ThreadPoolExecutor(workers) as pool:
        # All with the same code, even if someone changes it in the meantime.
        list(pool.map(build, others, [first] * len(others)))
    print("checking that everything passes, or any failure would look like a catch", flush=True)
    start = time.monotonic()
    # In all of them at once, which is as busy as it gets.
    with ThreadPoolExecutor(workers) as pool:
        results = pool.map(failures, [first, *others], [others_tested] * workers)
        for copy, (failed, problem) in zip([first, *others], results):
            if failed or problem:
                print(f"the tests already fail: {problem or ', '.join(failed)}")
                sys.exit(f"what they said is in {copy / 'target' / 'tests.log'}")
    copies = queue.Queue()
    for copy in [first, *others]:
        copies.put(copy)
    return copies, PATIENCE * (time.monotonic() - start)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--check", action="store_true", help="only see if every entry applies")
    parser.add_argument("--workers", type=int, default=min(6, max(1, (os.cpu_count() or 2) // 2)))
    parser.add_argument("names", nargs="*", help="run only the ones with this in the name")
    options = parser.parse_args()

    entries = LIST["SABOTAGES"]
    names = [entry[0] for entry in entries]
    wrong = [f"{name}: repeated" for name in sorted(set(names)) if names.count(name) > 1]
    for name, file, old, _, _ in entries:
        # In two places, breaking both could hide that nothing tests one of them.
        times = (ROOT / file).read_text().count(old)
        if times != 1:
            wrong.append(f"{name}: its text is {times} times in {file}")
    if wrong:
        sys.exit("\n".join(wrong))
    if options.check:
        print(f"{len(entries)} sabotages, and all of them apply")
        return
    if options.names:
        entries = [entry for entry in entries if any(name in entry[0] for name in options.names)]
    if not entries:
        sys.exit("no sabotage has that in its name")

    COPIES.mkdir(parents=True, exist_ok=True)
    lock = (COPIES / "lock").open("w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        sys.exit("it's already running in this folder")

    for way_to_stop in [signal.SIGINT, signal.SIGTERM, signal.SIGHUP]:
        signal.signal(way_to_stop, interrupted)

    workers = max(1, min(options.workers, len(entries)))
    copies, limit = prepare(workers, packages(entries))
    start, caught = time.monotonic(), 0
    with ThreadPoolExecutor(workers) as pool:
        jobs = {pool.submit(sabotage, entry, copies, limit): entry[0] for entry in entries}
        for job in as_completed(jobs):
            try:
                result = job.result()
            except Exception:
                # Its copy may still be broken, so nothing after this could be trusted.
                traceback.print_exc()
                interrupted()
            caught += result.startswith("caught by")
            print(f"{jobs[job]}: {result}", flush=True)
    print(f"{caught} of {len(entries)} caught, in {time.monotonic() - start:.0f} s")
    sys.exit(caught != len(entries))


if __name__ == "__main__":
    main()
