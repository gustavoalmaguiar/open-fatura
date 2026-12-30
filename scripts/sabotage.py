#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Breaks each protection of the server on purpose, and says which test notices.

Usage: scripts/sabotage.py [--check] [--workers N] [--part TURN/PARTS] [--results FILE] [--exactly]
                           [--discreet] [part of a name ...]
       scripts/sabotage.py --learn FILE ...
       scripts/sabotage.py --part TURN/PARTS --summary FILE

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

--check only says which entries don't apply any more. It takes less than a second. When a test of
sabotages-caught.json is gone it only warns: one pull request can take a test out while another one writes it
there, and that costs nothing but time.

--part runs only some of them: 0/20 is the first of 20 parts, 1/20 the next one, and 20/20 is the first one
again. Whoever adds one to the turn every night goes around the whole list, without having to remember where
it was. An entry stays in its part when others come and go.

--results also writes them to a file, in JSON, after each one. --exactly takes whole names, and not parts.

Next to the list, sabotages-caught.json has the test that noticed each one the last time. It runs before the
tests of the entry, and when it still notices, nothing else has to run. --learn writes there what the files
of --results say. Nobody has to do it for a new entry: without it, it only takes longer. For one that nothing
noticed, it draws a test that notices others like it, and keeps it. Everyone can read that file and what it
was before, and neither says where a protection may be.

--discreet is for a log that everyone can read. One that isn't caught says where a protection may be missing,
so it only counts them. It doesn't name the caught ones either, or the one left out would be the other. And
it only speaks at the end: they run in the order of the list, one that escapes takes longer, and GitHub writes
the time in every line. Of one that hangs, it only says how many tests didn't end.

--summary says how a part went, from its file of --results, and how many never ran. It runs nothing. A part that
was stopped, or that never started, leaves no other sign of that.

It needs the same programs as the tests, and rsync. It works in copies, in .cache/sabotages, which
take a few GB each. They make the next run faster, and can be deleted.
"""

import argparse
import fcntl
import json
import os
import platform
import queue
import random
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
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
ROOT = Path(os.environ.get("SABOTAGE_ROOT", HERE)).resolve()
LIST_FILE = next(ROOT.glob("servidor/sabotages.py"), ROOT / "sabotages.py")
LIST = runpy.run_path(str(LIST_FILE))
CAUGHT_FILE = LIST_FILE.with_name("sabotages-caught.json")
# An older copy of this repository doesn't have it, but the names are the same, and a wrong one only costs time.
KNOWN_FILE = CAUGHT_FILE if CAUGHT_FILE.exists() else HERE / "servidor" / CAUGHT_FILE.name
CAUGHT = json.loads(KNOWN_FILE.read_text()) if KNOWN_FILE.exists() else {}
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
# Where the tests start their Postgres. Rust says it before the reason, so nothing that the program writes in its
# log looks like this, even with the same words.
STARTING = r"^thread '.*' (?:\(\d+\) )?panicked at \S*tests/common/mod\.rs:\d+:\d+:\n"
# What the output has when the tests didn't get to say anything about the protection. A list can have more of
# its own, in PROBLEMS, for what only breaks when the program runs, such as a template.
PROBLEMS = {
    STARTING + r"the Postgres 18 programs must be in PATH\b": "THE POSTGRES 18 PROGRAMS ARE NOT IN THE PATH",
    STARTING + r"assertion failed: made\.success\(\)": "POSTGRES DID NOT START, try fewer workers",
    STARTING + r"Postgres doesn't answer$": "POSTGRES DID NOT START, try fewer workers",
    # When a test starts it again.
    STARTING + r"Postgres didn't start in ": "POSTGRES DID NOT START, try fewer workers",
    # When a test stops it.
    STARTING + r"Postgres didn't stop in ": "POSTGRES DID NOT STOP, try fewer workers",
    # The tests say this one, in servidor/tests/common/mod.rs, when they didn't stop it themselves. Before the next
    # one, because a migration also fails when it ends in the middle.
    r"^the Postgres of this test ended by itself$": "POSTGRES STOPPED HALF WAY, try fewer workers",
    # These come from the computer, whoever writes them. A Mac says the second one when it has no memory for one
    # more Postgres, and not only when its disk is full.
    r"\btoo many clients\b": "NO ROOM IN THE COMPUTER, try fewer workers",
    r"\bNo space left on device\b": "NO ROOM IN THE COMPUTER, try fewer workers",
    # "remaining connection slots are reserved" isn't here on purpose. Each test has its own Postgres, so it doesn't
    # come from the others: it's what some tests get when the program takes more connections than it should.
    STARTING + r".*\bExecuteMigration\(": "POSTGRES REFUSES THE MIGRATION",
    **{re.escape(text): problem for text, problem in LIST.get("PROBLEMS", {}).items()},
}

NOT_CAUGHT = "*** NOT CAUGHT ***"
# With --own. The others can still notice it, so this isn't an answer.
WAITS = "WAITS FOR ALL THE TESTS"
# Also for who only looks at the project, and could take it for a fault of the program.
MISSED = "NOT CAUGHT. A test is missing for this. The program did not change."
MOVED = "Say where that protection is now. Only take the entry out if the protection no longer exists"

running = set()
stopping = False
# The signal can arrive while this same thread has it.
starting = threading.RLock()
# How long each group of tests takes when nothing is broken, by its arguments. Only one copy finds out.
times = {}
timing = defaultdict(threading.Lock)
# The ones that passed in each group.
passed = {}
# The names of the tests in each group of files, and how to find them.
tests = {}
TEST = re.compile(r"#\[(?:tokio::)?test[^\n]*\]\n(?:\s*#\[[^\n]*\n)*\s*(?:async )?fn (\w+)")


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
    """The exit code, or nothing if it took too long, and the output."""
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
            # Whoever is stopped can be half way through a letter.
            errors="replace",
            start_new_session=True,
        )
        running.add(process)
    try:
        output, _ = process.communicate(timeout=limit)
        return process.returncode, output
    except subprocess.TimeoutExpired:
        stop([process])
        return None, process.communicate()[0]
    finally:
        running.discard(process)


def failures(copy, arguments, limit=None):
    """The tests that failed, and why that says nothing about the protection, if it doesn't."""
    # Building doesn't count for the limit, because in a busy computer it can take longer.
    code, output = cargo_test(copy, "--no-run", *arguments)
    compiles = "could not compile" not in output
    if not code:
        # Without this option, a test that has nothing to do with it could hide the ones after it.
        code, output = cargo_test(copy, "--no-fail-fast", *arguments, limit=limit)
    (copy / "target").mkdir(exist_ok=True)
    (copy / "target" / "tests.log").write_text(output)
    if code is None:
        # Rust says which ones take more than a minute, and says it again when they end. Without any, the computer
        # may only be too busy.
        last = dict(re.findall(r"^test (\S+) (\.\.\.|has been running for over) ", output, re.MULTILINE))
        stuck = ", ".join(sorted(test for test, said in last.items() if said != "..."))
        which = f"and these didn't end: {stuck}" if stuck else "but no test was running for more than a minute"
        return [], f"HUNG for {limit:.0f} s, {which}"
    if not compiles:
        return [], "DOES NOT COMPILE"
    for sign, problem in PROBLEMS.items():
        if re.search(sign, output, re.MULTILINE):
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
            said = (copy / "target" / "tests.log").read_text()
            passed[tuple(arguments)] = set(re.findall(r"^test (\S+) \.\.\. ok$", said, re.MULTILINE))
        return max(SHORTEST_WAIT, PATIENCE * times[tuple(arguments)]), None


def sabotage(entry, copies, own=False):
    name, file, old, new, arguments = entry
    if own and not arguments:
        return WAITS
    copy = copies.get()
    path = copy / file
    original = None
    try:
        original = path.read_text()
        if original.count(old) != 1:
            return "DOES NOT APPLY, the code changed after the run started"
        note = ""
        # First the test that noticed the last time, then the ones in the list, and then all of them.
        attempts = [([*arguments, "--", "--exact", CAUGHT[name]], arguments)] if name in CAUGHT else []
        everything = [] if own else [([], [])]
        for attempt, group in [*attempts, *([(arguments, arguments)] if arguments else []), *everything]:
            path.write_text(original)
            limit, problem = patience(copy, group)
            if problem:
                return problem
            if attempt != group and CAUGHT[name] not in passed[tuple(group)]:
                # It isn't one of those, so nobody knows yet if it passes without anything broken.
                limit, problem = patience(copy, attempt)
                if problem:
                    note = f". But the one in {CAUGHT_FILE.name} already fails without it: {CAUGHT[name]}"
                    continue
            path.write_text(original.replace(old, new))
            failed, problem = failures(copy, attempt, limit)
            if failed:
                # Again, because a test can also fail when the computer is too busy.
                failed, problem = failures(copy, [*group, "--", "--exact", *failed], limit)
            if problem:
                return problem
            if failed:
                return "caught by " + ", ".join(failed) + note
            if attempt != group:
                note = f". But not by the one in {CAUGHT_FILE.name}: {CAUGHT[name]}"
            else:
                missing = "it isn't noticed by" if passed[tuple(attempt)] else "there is no such test as"
                note = f". But {missing} what the entry says: {' '.join(attempt)}"
        return WAITS if own else NOT_CAUGHT
    finally:
        if original is not None:
            path.write_text(original)
        copies.put(copy)


def timed(*arguments):
    """What happened with an entry, and how many seconds it took."""
    start = time.monotonic()
    return sabotage(*arguments), time.monotonic() - start


def tests_of(arguments):
    """The names of the tests in the files that the entry runs, as far as their text says."""
    if "--test" in arguments:
        file = arguments[arguments.index("--test") + 1]
        places = (f"**/tests/{file}.rs", f"**/tests/{file}/**/*.rs")
    else:
        places = ("**/src/**/*.rs",) if "--lib" in arguments else ("**/src/**/*.rs", "**/tests/**/*.rs")
    if places not in tests:
        found = tests[places] = set()
        for top in {Path(entry[1]).parts[0] for entry in LIST["SABOTAGES"]}:
            for file in {file for place in places for file in (ROOT / top).glob(place)}:
                parts = file.relative_to(ROOT).with_suffix("").parts
                # The names of the modules come after src/, or after the file in tests/.
                skip = parts.index("src") + 1 if "src" in parts else parts.index("tests") + 2
                modules = [part for part in parts[skip:] if part not in ("lib", "main", "mod")]
                before, inside, after = file.read_text().partition("\nmod tests {")
                for text, more in ((before, []), (after, ["tests"])):
                    found.update("::".join([*modules, *more, name]) for name in TEST.findall(text))
    return tests[places]


def has_test(arguments, test):
    """Whether one of those has this name. Not with its modules, which the text doesn't always say."""
    return test.split("::")[-1] in {name.split("::")[-1] for name in tests_of(arguments)}


def guess(entry, known, entries):
    """A test that may notice this one, because it notices others like it, or because it's one of its own.

    By chance, because anyone could work out a rule again and see who has what it gives.
    """
    _, file, _, _, arguments = entry
    same = [other for other in known if entries[other][4] == arguments]
    like = [known[other] for other in same if entries[other][1] == file] or [known[other] for other in same]
    if like:
        # The ones that notice more of them come out more often.
        return random.choice(like)
    # What comes after the options is a part of the names.
    options = {place + 1 for place, option in enumerate(arguments) if option in ("-p", "--test")}
    parts = [it for place, it in enumerate(arguments) if place not in options and not it.startswith("-")]
    fit = sorted(test for test in tests_of(arguments) if all(part in test for part in parts))
    return random.choice(fit) if fit else None


def stale():
    """What the file with the tests says that can't be true any more."""
    entries = {entry[0]: entry for entry in LIST["SABOTAGES"]}
    for name, test in CAUGHT.items() if KNOWN_FILE == CAUGHT_FILE else []:
        if name not in entries:
            yield f"{name}: it's in {CAUGHT_FILE.name}, but not in the list"
        elif not has_test(entries[name][4], test):
            yield f"{name}: its tests don't have the one in {CAUGHT_FILE.name}, {test}"


def warn(problems):
    """Says it without failing. On GitHub also in the page of the run: nobody reads the log of one that passed."""
    text = "\n".join([*problems, "This only makes them slower. Take the lines out, or use --learn"])
    if os.environ.get("GITHUB_ACTIONS") == "true":
        # One for all of them, because GitHub only shows the first ten.
        text = text.replace("%", "%25").replace("\n", "%0A")
        text = f"::warning file={CAUGHT_FILE.relative_to(ROOT)},title=Tests that are gone::{text}"
    print(text)


def learn(files):
    """Keeps the test that noticed each entry, from files of --results."""
    entries = {entry[0]: entry for entry in LIST["SABOTAGES"]}
    noticed, tried = {}, set()
    for file in files:
        for name, found in json.loads(file.read_text()).items():
            is_caught, _, tests = found["result"].partition("caught by ")
            if name not in entries:
                continue
            tried.add(name)
            if tests and not is_caught:
                tests = tests.partition(". But ")[0].split(", ")
                noticed[name] = [test for test in tests if has_test(entries[name][4], test)]
    others = Counter(test for tests in noticed.values() for test in tests)
    known = {name: test for name, test in CAUGHT.items() if name in entries and has_test(entries[name][4], test)}
    for name, tests in noticed.items():
        if tests and known.get(name) not in tests:
            # The one that notices the fewest others says more about this one.
            known[name] = min(tests, key=lambda test: (others[test], test))
    # If one is wrong, the tests of the entry follow. One that has a test keeps it, even when nothing noticed it:
    # to draw again each time would show which ones are guesses.
    guesses = {name: guess(entries[name], known, entries) for name in sorted(tried - known.keys())}
    known.update({name: test for name, test in guesses.items() if test})
    CAUGHT_FILE.write_text(json.dumps(dict(sorted(known.items())), indent=0, ensure_ascii=False) + "\n")
    print(f"{len(known)} of {len(entries)} have the test that notices them")


def for_everyone(result):
    """The same, without what says where it was. If those tests aren't the ones of the entry, or if it waited as long
    as all of them take, the ones of the entry didn't notice it."""
    result = re.sub(r"\bHUNG for \d+ s\b", "HUNG", result)
    return re.sub(r"\bthese didn't end: (.*)", lambda it: f"tests that didn't end: {it[1].count(', ') + 1}", result)


# With fewer, a group could say how long one of them took.
SMALLEST_GROUP = 10


def up_to(share, seconds):
    """How long this share of them took at most, in percent."""
    return sorted(seconds)[max(0, -(-len(seconds) * share // 100) - 1)]


def pace(entries, results):
    """What the page says about how long they took, to compare one night with another.

    Only with the ones that were caught: one that nothing notices waits for all of its tests, so its time would help to
    say which one it was. It doesn't say that only those count for each kind of file, nor how many they are, because the
    difference to how many of that kind are in the part would also help."""
    kinds = defaultdict(list)
    for name, file, *_ in entries:
        if name in results:
            kinds[Path(file).suffix].append(results[name])
    caught = {kind: [it["seconds"] for it in found if it["result"].startswith("caught by")] for kind, found in kinds.items()}
    everything = [it for seconds in caught.values() for it in seconds]
    if len(everything) < SMALLEST_GROUP:
        return []
    said = [f"- Of the ones that were caught, half took up to {up_to(50, everything)} s, and nine in ten up to {up_to(90, everything)} s."]
    for kind, seconds in sorted(caught.items()):
        # By how many ran, so that a kind that isn't here says nothing about how many of it were caught.
        if len(kinds[kind]) >= 2 * SMALLEST_GROUP and seconds:
            said.append(f"- In `{kind}`, half took up to {up_to(50, seconds)} s.")
    return ["\n".join(said)]


def summary(entries, part, file):
    """How a part went, without the names of the ones that aren't caught, also in the page of the run on GitHub."""
    turn, parts = part
    results = json.loads(file.read_text()) if file.exists() else {}
    found = {entry[0]: results[entry[0]]["result"] for entry in entries if entry[0] in results}
    others = {name: it for name, it in found.items() if it != NOT_CAUGHT and not it.startswith("caught by")}
    missed = sum(it == NOT_CAUGHT for it in found.values())
    said = [
        f"Part {turn % parts + 1} of {parts} (`--part {turn}/{parts}`), with {len(entries)} sabotages. "
        f"{len(found)} ran, and {len(entries) - len(found)} didn't.",
        f"{len(found) - len(others) - missed} caught.",
    ]
    if missed:
        said.append(f"{missed} {MISSED}")
    if others:
        said.append(f"{len(others)} had another problem. The log says which.")
    if len(found) < len(entries):
        said.append("The ones that didn't run wait for someone to run this night again.")
    said += pace(entries, results)
    text = "\n\n".join(said) + "\n"
    print("\n".join([text, *(f"{name}: {for_everyone(it.splitlines()[0])}" for name, it in others.items())]))
    if "GITHUB_STEP_SUMMARY" in os.environ:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as page:
            page.write(text)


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
    parser.add_argument("--own", action="store_true", help="when its own tests don't notice one, don't run all the others")
    parser.add_argument("--learn", nargs="+", type=Path, metavar="FILE", help="keep which test caught each one")
    parser.add_argument("--discreet", action="store_true", help="don't say which ones aren't caught")
    parser.add_argument("--summary", type=Path, help="only say how a part went, from its results")
    parser.add_argument("names", nargs="*", help="run only the ones with this in the name")
    options = parser.parse_args()

    entries = LIST["SABOTAGES"]
    if options.summary:
        # Before the checks below, because one of them may be why nothing ran.
        if not options.part:
            parser.error("--summary is for a --part")
        return summary([entry for entry in entries if is_in(entry[0], *options.part)], options.part, options.summary)
    names = [entry[0] for entry in entries]
    wrong = [f"{name}: repeated" for name in sorted(set(names)) if names.count(name) > 1]
    for name, file, old, _, _ in entries:
        # In two places, breaking both could hide that nothing tests one of them.
        times = (ROOT / file).read_text().count(old) if (ROOT / file).exists() else None
        if times is None:
            wrong.append(f"{name}: {file} doesn't exist. {MOVED}")
        elif times != 1:
            wrong.append(f"{name}: its text is {times} times in {file}. {MOVED}")
    gone = list(stale()) if options.check else []
    if gone:
        warn(gone)
    if wrong:
        sys.exit("\n".join(wrong))
    if options.learn:
        return learn(options.learn)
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
        jobs = {pool.submit(timed, entry, copies, options.own): entry[0] for entry in entries}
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
            if options.results:
                # In one go, because whoever stops this can do it half way through a file.
                partial = options.results.with_suffix(".partial")
                partial.write_text(json.dumps(results))
                partial.replace(options.results)
    print(f"{caught} of {len(entries)} caught, in {time.monotonic() - start:.0f} s")
    if options.discreet:
        for name, found in sorted(results.items()):
            if found["result"] not in (NOT_CAUGHT, WAITS) and not found["result"].startswith("caught by"):
                print(f"{name}: {for_everyone(found['result'])}")
        waiting = sum(found["result"] == WAITS for found in results.values())
        if waiting:
            print(f"{waiting} wait for all the tests, because their own didn't notice them. That isn't an answer yet")
        missed = sum(found["result"] == NOT_CAUGHT for found in results.values())
        if missed:
            print(f"{missed} {MISSED} To know which, run the same on your computer without --discreet")
    sys.exit(caught != len(entries))


if __name__ == "__main__":
    main()
