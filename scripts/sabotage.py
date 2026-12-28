#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Breaks each protection of the server on purpose, and says which test notices.

Usage: scripts/sabotage.py [--check] [--workers N] [--part TURN/PARTS] [--results FILE] [--exactly]
                           [--discreet] [part of a name ...]

The list is in servidor/sabotages.py. With SABOTAGE_ROOT, it works on another folder: another copy of this
repository, or one with a sabotages.py of its own, such as one with a program that signs or prints. Each
entry changes one piece of the code, runs the tests and puts the code back. If they still pass, nothing
would warn whoever broke that by mistake: write the missing test, or drop an entry that doesn't break
anything.

An entry that breaks much more than its protection is always noticed, and proves nothing. If many
tests fail with one, look at what it changes.

The tests that an entry uses have to pass before anything is broken. That happens in one copy, and says
nothing about whether they also pass with all the copies busy at the same time. So whatever fails with an
entry has to fail again by itself, but if many can't be trusted, try fewer workers.

--check only says which entries don't apply any more. It takes less than a second.

--part runs only some of them: 0/20 is the first of 20 parts, 1/20 the next one, and 20/20 is the first one
again. Whoever adds one to the turn every night goes around the whole list, without having to remember where
it was. An entry stays in its part when others come and go.

--results also writes them to a file, in JSON, after each one. --exactly takes whole names, and not parts.

--discreet is for a log that everyone can read. One that isn't caught says where a protection may be missing,
so it only counts them. It doesn't name the caught ones either, or the one left out would be the other.

It needs the same programs as the tests, and rsync. It works in copies, in .cache/sabotages, which
take a few GB each. They make the next run faster, and can be deleted.
"""

import argparse
import fcntl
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
import threading
import time
import traceback
import zlib
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
ROOT = Path(os.environ.get("SABOTAGE_ROOT", HERE)).resolve()
LIST = runpy.run_path(str(next(ROOT.glob("servidor/sabotages.py"), ROOT / "sabotages.py")))
COPIES = ROOT / ".cache" / "sabotages"
# An old branch can have a list without them, and then every package counts.
PACKAGES = [part for name in LIST.get("PACKAGES", []) for part in ("-p", name)]
# Each test has its own Postgres. macOS only has room for 32, and the ones that were killed keep their
# place until the computer restarts.
THREADS = 3
# Breaking something can also make a test wait forever. This is how many times longer than the same tests
# take when nothing is broken, and the least in seconds, because some protections are about how long to wait.
PATIENCE = 3
SHORTEST_WAIT = 300
# The same for the tests that hang without anything broken, when nobody knows yet how long they take.
FIRST_WAIT = 1800
# What the output has when the tests didn't get to say anything about the protection. A list can have more of
# its own, in PROBLEMS, for what only breaks when the program runs, such as a template.
PROBLEMS = {
    "could not compile": "DOES NOT COMPILE",
    "ExecuteMigration(": "POSTGRES REFUSES THE MIGRATION",
    "must be in PATH": "THE POSTGRES 18 PROGRAMS ARE NOT IN THE PATH",
    "made.success()": "POSTGRES DID NOT START, try fewer workers",
    "Postgres doesn't answer": "POSTGRES DID NOT START, try fewer workers",
    "kind: ConnectionRefused": "POSTGRES STOPPED HALF WAY, try fewer workers",
    **LIST.get("PROBLEMS", {}),
}

NOT_CAUGHT = "*** NOT CAUGHT ***"

running = set()
stopping = False
# The signal can arrive while this same thread has it.
starting = threading.RLock()
# How long each group of tests takes when nothing is broken, by its arguments. Only one copy finds out.
times = {}
timing = defaultdict(threading.Lock)
# The ones that have no tests, such as when someone gives another name to one.
empty = set()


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
    (copy / "target").mkdir(exist_ok=True)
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


def patience(copy, arguments):
    """How long to wait for these tests, or why they can't prove anything. The code can't be broken yet."""
    with timing[tuple(arguments)]:
        if tuple(arguments) not in times:
            start = time.monotonic()
            failed, problem = failures(copy, arguments, FIRST_WAIT)
            if failed or problem:
                # Any failure would look like a catch.
                said = (copy / "target" / "tests.log").read_text().partition("\nfailures:\n")[2][:1500]
                return None, f"THE TESTS ALREADY FAIL WITHOUT IT: {problem or ', '.join(failed)}\n{said}"
            times[tuple(arguments)] = time.monotonic() - start
            ran = re.findall(r"^test result: ok\. (\d+) passed", (copy / "target" / "tests.log").read_text(), re.M)
            if not any(map(int, ran)):
                empty.add(tuple(arguments))
        return max(SHORTEST_WAIT, PATIENCE * times[tuple(arguments)]), None


def sabotage(entry, copies):
    _, file, old, new, arguments = entry
    copy = copies.get()
    path = copy / file
    original = None
    try:
        original = path.read_text()
        if original.count(old) != 1:
            return "DOES NOT APPLY, the code changed after the run started"
        note = ""
        # First the tests in the list, which are faster, and then all of them.
        for attempt in [arguments, []] if arguments else [[]]:
            path.write_text(original)
            limit, problem = patience(copy, attempt)
            if problem:
                return problem
            path.write_text(original.replace(old, new))
            failed, problem = failures(copy, attempt, limit)
            if failed:
                # Again, because a test can also fail when the computer is too busy.
                failed, problem = failures(copy, [*attempt, "--", "--exact", *failed], limit)
            if problem:
                return problem
            if failed:
                return "caught by " + ", ".join(failed) + note
            missing = "there is no such test as" if tuple(attempt) in empty else "it isn't noticed by"
            note = f". But {missing} what the entry says: {' '.join(attempt)}"
        return NOT_CAUGHT
    finally:
        if original is not None:
            path.write_text(original)
        copies.put(copy)


def timed(*arguments):
    """What happened with an entry, and how many seconds it took."""
    start = time.monotonic()
    return sabotage(*arguments), time.monotonic() - start


def turn_and_parts(text):
    """What --part says, as two numbers."""
    found = re.fullmatch(r"(\d+)/([1-9]\d*)", text)
    if not found:
        raise argparse.ArgumentTypeError(f"{text} isn't a turn and a number of parts, such as 3/20")
    return int(found[1]), int(found[2])


def is_in(name, turn, parts):
    # By the name and not by the place in the list, or a new entry would send the ones after it to other
    # parts, and some would wait for another whole round.
    return zlib.crc32(name.encode()) % parts == turn % parts


def build(copy, source=ROOT):
    """Brings a copy up to date. Building everything can take longer than any test."""
    update(copy, source)
    code, output = cargo_test(copy, "--no-run")
    if code:
        sys.exit(output[-3000:])


def prepare(workers):
    """The copies, up to date."""
    first, *others = [COPIES / str(number) for number in range(workers)]
    print("building", flush=True)
    if others:
        # Everything, so that the others start with it.
        build(first)
    else:
        update(first)
    for copy in others:
        if not copy.exists():
            clone(first, copy)
    with ThreadPoolExecutor(workers) as pool:
        # All with the same code, even if someone changes it in the meantime.
        list(pool.map(build, others, [first] * len(others)))
    copies = queue.Queue()
    for copy in [first, *others]:
        copies.put(copy)
    return copies


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--check", action="store_true", help="only see if every entry applies")
    parser.add_argument("--workers", type=int, default=min(6, max(1, (os.cpu_count() or 2) // 2)))
    parser.add_argument("--part", type=turn_and_parts, metavar="TURN/PARTS", help="run only this part of them")
    parser.add_argument("--results", type=Path, metavar="FILE", help="write them here too")
    parser.add_argument("--exactly", action="store_true", help="the names are whole")
    parser.add_argument("--discreet", action="store_true", help="don't say which ones aren't caught")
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
    if options.exactly:
        entries = [entry for entry in entries if entry[0] in options.names]
    elif options.names:
        entries = [entry for entry in entries if any(name in entry[0] for name in options.names)]
    if options.part:
        entries = [entry for entry in entries if is_in(entry[0], *options.part)]
    if not entries:
        sys.exit("no sabotage is in that part, or has that in its name")

    COPIES.mkdir(parents=True, exist_ok=True)
    lock = (COPIES / "lock").open("w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        sys.exit("it's already running in this folder")

    for way_to_stop in [signal.SIGINT, signal.SIGTERM, signal.SIGHUP]:
        signal.signal(way_to_stop, interrupted)

    workers = max(1, min(options.workers, len(entries)))
    copies = prepare(workers)
    start, caught, results = time.monotonic(), 0, {}
    with ThreadPoolExecutor(workers) as pool:
        jobs = {pool.submit(timed, entry, copies): entry[0] for entry in entries}
        for job in as_completed(jobs):
            try:
                result, seconds = job.result()
            except Exception:
                # Its copy may still be broken, so nothing after this could be trusted.
                traceback.print_exc()
                interrupted()
            caught += result.startswith("caught by")
            results[jobs[job]] = {"result": result, "seconds": round(seconds)}
            if not options.discreet:
                print(f"{jobs[job]}: {result} ({seconds:.0f} s)", flush=True)
            elif result == NOT_CAUGHT or result.startswith("caught by"):
                print(f"{len(results)} of {len(entries)}", flush=True)
            else:
                print(f"{len(results)} of {len(entries)}: {jobs[job]}: {result}", flush=True)
            if options.results:
                # In one go, because whoever stops this can do it half way through a file.
                partial = options.results.with_suffix(".partial")
                partial.write_text(json.dumps(results))
                partial.replace(options.results)
    print(f"{caught} of {len(entries)} caught, in {time.monotonic() - start:.0f} s")
    missed = sum(found["result"] == NOT_CAUGHT for found in results.values())
    if options.discreet and missed:
        print(f"{missed} NOT CAUGHT. To know which, run the same on your computer without --discreet")
    sys.exit(caught != len(entries))


if __name__ == "__main__":
    main()
