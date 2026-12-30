#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Runs the sabotages of a branch on GitHub, in several jobs at once.

For .github/workflows/sabotage-branch.yml, which runs each of these in a job:

    BRANCH=... NAMES=... WHOLE_FILES=... scripts/sabotage_branch.py plan      which ones, and in which job
    JOB=... scripts/sabotage_branch.py own FILE               the ones of a job, only with their own tests
    COMMIT=... JOBS=... scripts/sabotage_branch.py first FOLDER WAITING      how many are caught, and which ones wait
    COMMIT=... NUMBER=... scripts/sabotage_branch.py rest FOLDER WAITING FILE      those, with all the tests
    COMMIT=... JOBS=... scripts/sabotage_branch.py report FOLDER     one table with all of them

Almost all of them are caught by their own tests, in some minutes. One that isn't takes half an hour, because all the
tests have to run without it and with it. So those run apart, and nobody waits for them to know about the others.

What whoever asks writes only comes in variables, never in a command.
"""

import html
import json
import os
import posixpath
import re
import sys
from pathlib import Path
from subprocess import PIPE, run as execute

SCRIPTS = Path(__file__).resolve().parent
LIST = "servidor/sabotages.py"
CAUGHT = "servidor/sabotages-caught.json"
# GitHub gives the account 20 machines at a time, and a pull request takes more than ten.
JOBS = 8
# With less than this in a job, it takes longer to build than to run them.
LEAST = 5
# More would leave everyone else waiting for hours.
MOST = 200
# How many lines away from a change a sabotage is still about it. Measured on 29 December 2026, on the last ten pull
# requests and on the changes that had left some test without effect. With 20 it missed one of those, and 60 found
# no more. This and `beside`, in `choose`, take 449 sabotages in those ten, and not 318.
NEAR = 40
# The ones up to here come first, when there are too many.
CLOSE = 20
TEST = re.compile(r"\s*#\[(?:\w+::)*test\b")
USE = re.compile(r"^[ \t]*(?:pub )?(?:use|mod) [^;{]*(?:\{[^;]*\})?;", re.MULTILINE)
INSIDE = "\nmod tests {"
# What scripts/sabotage.py says when it may go well another time.
PASSING = (
    "POSTGRES DID NOT START",
    "POSTGRES DID NOT STOP",
    "POSTGRES STOPPED HALF WAY",
    "NO ROOM IN THE COMPUTER",
    "THE TESTS ALREADY FAIL WITHOUT IT",
    "ERROR\n",
)
FUNCTION = re.compile(r"(\s*)(?:pub\S* )?(?:async )?fn (\w+)")


def raw(*arguments):
    """What git says. A file of a branch can have any bytes."""
    command = ["git", *arguments]
    return execute(command, cwd=SCRIPTS.parent, check=True, stdout=PIPE, encoding="utf-8", errors="replace").stdout


def git(*arguments):
    return raw(*arguments).strip()


def entries_of(commit):
    values = {}
    if git("ls-tree", "--name-only", commit, LIST):
        exec(git("show", f"{commit}:{LIST}"), values)
    return values.get("SABOTAGES", [])


def hunks(base, commit, file):
    """What changes in a file: where it starts and how many lines it has, before and after."""
    found = git("diff", "--unified=0", "--no-renames", base, commit, "--", file)
    for parts in re.findall(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@", found, re.MULTILINE):
        before, lines_before, after, lines_after = (int(it or 1) for it in parts)
        yield (before, lines_before), (after, lines_after)


def changes(base, commit, file):
    """The first and the last line of each change, in the new file. Where something was taken out, the one before."""
    return [(first, first + max(count, 1) - 1) for _, (first, count) in hunks(base, commit, file)]


def is_near(entry, text, changed, lines):
    """Whether what the entry breaks is at this many lines, or less, from one of the changes."""
    first = text.partition(entry[2])[0].count("\n") + 1
    last = first + entry[2].count("\n")
    return any(start - lines <= last and first <= end + lines for start, end in changed)


def text_of(commit, file):
    """What a file has in a commit, which is nothing if it isn't there."""
    if not git("ls-tree", "--name-only", commit, "--", file):
        return ""
    # As it is, because the lines are counted from the first one.
    return raw("show", f"{commit}:{file}")


def suite(file):
    """What comes after --test to run the tests of a file, or nothing if they are inside of the program."""
    found = re.search(r"(?:^|/)tests/([^/]+?)(?:\.rs$|/)", file)
    return found[1] if found and "/src/" not in file else None


def functions(text):
    """The name of each function, its first and last line, and whether it's a test, in code that is formatted."""
    lines = text.split("\n")
    for number, line in enumerate(lines):
        found = FUNCTION.match(line)
        if found:
            first, last = number, number
            while first and re.match(r"\s*(?:#\[|//)", lines[first - 1]):
                first -= 1
            while not line.endswith(("}", ";")) and last + 1 < len(lines) and lines[last] != found[1] + "}":
                last += 1
            yield found[2], first + 1, last + 1, any(map(TEST.match, lines[first:number]))


def touched(base, commit, file):
    """The functions of a file that a branch changes or takes out."""
    before, after = (list(functions(text_of(it, file))) for it in (base, commit))
    changed = changes(base, commit, file)
    names = {it[0] for it in after if any(it[1] <= end and start <= it[2] for start, end in changed)}
    return names | ({it[0] for it in before} - {it[0] for it in after})


def shared(file, text):
    """The lines that the tests of a file share. A comment or a `use` isn't one."""
    lines, first = text.split("\n"), 1
    if not re.search(r"(?:^|/)tests(?:/|\.rs$)", file):
        # Tests in the same file as the code come at its end.
        first = text.partition(INSIDE)[0].count("\n") + 3
    alone = {at for _, start, end, is_test in functions(text) if is_test for at in range(start, end + 1)}
    for used in USE.finditer(text):
        start = text.count("\n", 0, used.start()) + 1
        alone.update(range(start, start + used[0].count("\n") + 1))
    kept = {at for at, line in enumerate(lines, 1) if line.strip() and not line.lstrip().startswith("//")}
    return {at for at in kept - alone if at >= first}


def changes_a_helper(base, commit, file):
    """Whether a branch changes something that the tests of a file share, and not only the tests."""
    for place, side in enumerate((base, commit)):
        # What it takes out is only in the old one, and what it adds only in the new one.
        ranges = [hunk[place] for hunk in hunks(base, commit, file)]
        lines = {at for start, count in ranges for at in range(start, start + count)}
        if lines & shared(file, text_of(side, file)):
            return True
    return False


def suites_with(commit, file):
    """The suites that use a helper of this file. None is for the tests that are inside of the programs."""
    found = {None}
    if suite(file):
        folder = re.match(r"(?:.*/)?tests/", file)[0]
        files = git("ls-tree", "--name-only", commit, "--", folder).splitlines()
        own = f"{folder}{suite(file)}.rs"
        # One that isn't of any, such as common/mod.rs, is of all of them.
        found = {suite(file)} if own in (file, *files) else {Path(it).stem for it in files if it.endswith(".rs")}
    # Another package can also take it, by its path. This ends with 1 when there is none.
    command = ["git", "grep", "-E", '^[[:space:]]*#\\[path = "', commit, "--", "*.rs"]
    said = execute(command, cwd=SCRIPTS.parent, stdout=PIPE, encoding="utf-8", errors="replace").stdout
    for user, path in re.findall(r'^[^:]+:(.+?):\s*#\[path = "([^"]*)', said, re.MULTILINE):
        taken = posixpath.normpath(posixpath.join(posixpath.dirname(user), path))
        if posixpath.dirname(taken) == posixpath.dirname(file):
            found.add(suite(user))
    return found


def suite_of(entry):
    """The suite that an entry runs, or nothing if its tests are inside of the program."""
    return entry[4][entry[4].index("--test") + 1] if "--test" in entry[4] else None


def may_lose_its_test(entry, test, changed):
    """Whether a branch changes the test that noticed this one. Nobody knows which it is for some."""
    names = [names for file, names in changed.items() if suite(file) == suite_of(entry)]
    return bool(test) and any(test.split("::")[-1] in some for some in names)


def choose(commit, names, whole_files=False):
    """The entries of a commit with any of these in the name.

    Without names, the ones that the branch adds or changes. Then the ones near something that it changes: those
    still apply, but may no longer build, or no longer break anything. And then the ones whose test it changes: it
    may go on passing, and no longer notice them. That can also happen to a test that stays as it was, when the code
    changes, so the others that a test of the first ones notices come too. The rest about the same files, or that use
    a helper that it changes, can be hundreds, and only come if someone asks. It also says how many are there because
    of a test that changed and of one that didn't, how many of the rest there are, and whether it changes a helper.

    When they are too many, the last ones are left out: the ones a little further from a change, and then the ones that
    share a test.
    """
    entries = entries_of(commit)
    parts = [part.strip() for line in names.splitlines() for part in line.split(";") if part.strip()]
    for part in parts:
        if not any(part in entry[0] for entry in entries):
            sys.exit(f"ERROR: no sabotage of the branch has this in its name: {part}")
    if parts:
        return [entry for entry in entries if any(part in entry[0] for part in parts)], 0, 0, 0, False
    base = git("merge-base", "origin/main", commit)
    before = {entry[0]: entry for entry in entries_of(base)}
    files = git("diff", "--name-only", "--no-renames", base, commit).splitlines()
    own = [entry for entry in entries if before.get(entry[0]) != entry]
    others = [entry for entry in entries if before.get(entry[0]) == entry]
    broken = {entry[1] for entry in others}.intersection(files)
    texts = {file: text_of(commit, file) for file in broken}
    changed = {file: changes(base, commit, file) for file in broken}
    about = [it for it in others if it[1] in broken]
    near = [it for it in about if is_near(it, texts[it[1]], changed[it[1]], NEAR)]
    close = [it for it in near if is_near(it, texts[it[1]], changed[it[1]], CLOSE)]
    # An older branch doesn't have the file with the tests.
    known = json.loads(text_of(commit, CAUGHT) or text_of("origin/main", CAUGHT) or "{}")
    tests = {file: touched(base, commit, file) for file in files if file.endswith(".rs")}
    weaker = [it for it in others if it not in close and may_lose_its_test(it, known.get(it[0]), tests)]
    same = {(suite_of(it), known[it[0]]) for it in own + near if it[0] in known}
    beside = [it for it in others if (suite_of(it), known.get(it[0])) in same and it not in near + weaker]
    helpers = {file for file in tests if changes_a_helper(base, commit, file)}
    suites = {suite(file) for file in tests if suite(file)}
    for file in helpers:
        suites |= suites_with(commit, file)
    chosen = own + close + weaker + [it for it in near if it not in close + weaker] + beside
    rest = [entry for entry in others if entry not in chosen]
    far = [entry for entry in rest if entry[1] in broken or suite_of(entry) in suites]
    if whole_files:
        return chosen + far, len(weaker), len(beside), 0, False
    return chosen, len(weaker), len(beside), len(far), bool(helpers and far)


def divide(entries):
    """The names for each job. The ones that run the same tests stay together, and build and check them once."""
    names = [entry[0] for entry in sorted(entries, key=lambda entry: (entry[4], entry[1]))]
    return share(names, -(-len(names) // LEAST))


def share(names, jobs):
    """The same names, in this many jobs or as many as there can be."""
    jobs = min(JOBS, jobs)
    return [
        {"number": number + 1, "names": names[number * len(names) // jobs : (number + 1) * len(names) // jobs]}
        for number in range(jobs)
    ]


def write(variable, text):
    """Adds to one of the files that GitHub reads."""
    with open(os.environ[variable], "a") as file:
        file.write(text)


def plan(branch, names, whole_files):
    # Only one of the branches of this repository, with its whole name. A commit could be of anyone's copy.
    if branch not in git("for-each-ref", "--format=%(refname:lstrip=3)", "refs/remotes/origin").splitlines():
        sys.exit(f"ERROR: this repository has no branch called {branch}")
    commit = git("rev-parse", f"refs/remotes/origin/{branch}")
    entries, weaker, beside, far, helper = choose(commit, names, whole_files)
    also = ", and the branch changes a helper that many tests use" if helper else ""
    if not entries:
        more = f" There are {far} about the same files or tests{also}: ask for whole_files" if far else ""
        nothing = "this branch changes no sabotage, nothing near one, and no test that noticed one"
        write("GITHUB_STEP_SUMMARY", f"**Nothing was run:** {nothing}. Say which ones to run.{more}\n")
        sys.exit(f"ERROR: {nothing}. Say which ones to run.{more}")
    jobs = divide(entries[:MOST])
    says, left = f"{min(len(entries), MOST)} sabotages of {commit}, in {len(jobs)} jobs", ""
    out = "; ".join(" ".join(entry[0].split()) for entry in entries[MOST:])
    if weaker:
        says += f". {weaker} are there because the branch changes their tests"
    if beside:
        says += f". {beside} are there because their test also notices one about the code that changes"
    if len(entries) > MOST:
        left += f". {len(entries) - MOST} were left out, because the most is {MOST}. The first job says which"
    if far:
        left += f". Another {far} are about the same files or tests, but nothing says that they changed"
        left += f"{also}: ask for whole_files"
    print(says + left)
    write("GITHUB_STEP_SUMMARY", f"{says}{left}\n\n")
    if out:
        # As they are written in `names`, to ask for them.
        print(f"Left out: {out}")
        write("GITHUB_STEP_SUMMARY", f"Left out, to ask for in `names`: {cell(out)}\n\n")
    # The last job says it again, because it's the one that people read.
    write("GITHUB_OUTPUT", f"commit={commit}\njobs={json.dumps(jobs)}\nleft={left}\n")


def says_something(found):
    """Whether a result is about the protection, and not about a machine that was too busy or stopped half way."""
    return found is not None and not found["result"].startswith(PASSING)


def run(names, file, *more):
    """Runs these, and only fails when some have to be repeated.

    The last job is the one that fails when something isn't caught. So whoever asks GitHub for the failed jobs again
    repeats what is missing, and nothing else.
    """
    options = ["--workers", "1", "--results", file, *more, "--exactly"]
    execute([SCRIPTS / "sabotage.py", *options, "--", *names])
    found = json.loads(Path(file).read_text()) if Path(file).exists() else {}
    missing = [name for name in names if not says_something(found.get(name))]
    return f"ERROR: {len(missing)} of {len(names)} have to run again" if missing else 0


def own(file):
    """The ones of a job, with the tests of each one. Its log is public, and doesn't say which ones wait: whoever saw them
    there would take them for ones that escaped."""
    return run(json.loads(os.environ["JOB"])["names"], file, "--own", "--discreet")


def first(folder, file):
    """How many are already known, for whoever is waiting, and which ones need all the tests, for the next jobs."""
    results, _ = read(folder)
    names = [name for job in json.loads(os.environ["JOBS"]) for name in job["names"]]
    found = {name: results.get(name) for name in names}
    waiting = [name for name in names if waits(found[name])]
    again = sum(not says_something(it) for it in found.values())
    caught = sum(says_something(it) and is_caught(it) for it in found.values())
    others = len(names) - len(waiting) - again - caught
    jobs = share(waiting, len(waiting))
    Path(file).write_text(json.dumps(jobs))
    write("GITHUB_OUTPUT", f"rest={json.dumps([job['number'] for job in jobs])}\n")
    said = [f"**{caught} of {len(names)} caught so far, in {os.environ['COMMIT']}**"]
    if waiting:
        said.append(
            f"{len(waiting)} not yet: their own tests didn't notice them, and now all the others run. It takes some 40 "
            "minutes, and only then does anyone know if they escaped."
        )
    if others:
        said.append(f"{others} with something to look at. The table at the end says which.")
    if again:
        said.append(
            f"{again} have to run again: the machine failed, or their tests already fail with nothing broken. Nobody knows "
            "anything about those."
        )
    text = "\n\n".join(said)
    print(text)
    if waiting:
        # Without any, the table comes right after this.
        write("GITHUB_STEP_SUMMARY", f"{text}\n")
    return 0


def rest(folder, waiting, file):
    """The ones that wait and are of this job, with all the tests. If the job is repeated, only what is still missing."""
    results, _ = read(folder)
    [names] = [it["names"] for it in json.loads(Path(waiting).read_text()) if str(it["number"]) == os.environ["NUMBER"]]
    names = [name for name in names if not is_known(results.get(name))]
    return run(names, file) if names else 0


def cell(text):
    return html.escape(" ".join(text.split()), quote=False).replace("|", "\\|")


def is_caught(found):
    return found["result"].startswith("caught by ")


def waits(found):
    """Whether its own tests didn't notice it, and nobody ran the others yet."""
    return says_something(found) and found["result"].startswith("WAITS FOR ALL THE TESTS")


def is_known(found):
    return says_something(found) and not waits(found)


def weight(found):
    """Which result counts when there are many. One that escaped once is never forgotten, whatever comes later."""
    if not is_known(found):
        return 1 if waits(found) else 0
    return 2 if is_caught(found) else 4 if found["result"].startswith("*** NOT CAUGHT") else 3


def read(folder):
    """What every job found, and the files that nobody can read."""
    results, unread, stopped = {}, [], {}
    # Someone can repeat everything after the branch goes on, and what was found in the old code isn't about this.
    for file in sorted(Path(folder).glob(f"**/{os.environ['COMMIT']}-*.json")):
        try:
            for name, found in json.loads(file.read_text()).items():
                if name not in results or weight(found) > weight(results[name]):
                    results[name] = found
                if "-all-" in file.name and not says_something(found):
                    stopped[name] = found["result"]
        except (ValueError, AttributeError, KeyError, TypeError) as error:
            unread.append(f"{file.name}: {type(error).__name__}")
    for name, why in stopped.items():
        # It still waits, and this is why. Only the person can do something about a test that already fails.
        if waits(results[name]):
            results[name] = {**results[name], "stopped": why}
    return results, unread


def report(folder):
    results, unread = read(folder)
    names = [name for job in json.loads(os.environ["JOBS"]) for name in job["names"]]
    rows, missed = [], 0
    for name in names:
        found = results.get(name, {"result": "NO RESULT, its job stopped before", "seconds": 0})
        if waits(found):
            why = found.get("stopped", "their job stopped before")
            found = {**found, "result": f"NO ANSWER YET, with all the tests: {why}"}
        first, *others = found["result"].splitlines()
        caught = is_caught(found)
        missed += not caught
        what, by = ("caught", first[len("caught by ") :]) if caught else (f"**{cell(first)}**", "")
        rows.append((caught, f"| {cell(name)} | {what} | {cell(by)} | {found['seconds']} |"))
        print("\n    ".join([f"{name}: {first}", *others]))
    total = f"{len(names) - missed} of {len(names)} caught, in {os.environ['COMMIT']}{os.environ['LEFT']}"
    for file in unread:
        total += f". Could not read {file}"
    missing = sum(not is_known(results.get(name)) for name in names)
    if missing:
        again = f"gh run rerun {os.environ['GITHUB_RUN_ID']} --failed"
        total += f". {missing} have to run again. To repeat only their jobs, and keep the others: {again}"
    print(total)
    # The ones to look at come first.
    lines = [row for _, row in sorted(rows, key=lambda row: row[0])]
    table = [f"**{cell(total)}**", "", "| Sabotage | Result | Test | Seconds |", "|---|---|---|---|", *lines, ""]
    write("GITHUB_STEP_SUMMARY", "\n".join(table))
    return 1 if missed or unread else 0


def main(arguments):
    if arguments == ["plan"]:
        return plan(os.environ["BRANCH"], os.environ["NAMES"], os.environ["WHOLE_FILES"] == "true")
    # How many files or folders each one takes.
    steps = {"own": (own, 1), "first": (first, 2), "rest": (rest, 3), "report": (report, 1)}
    step, count = steps.get(arguments[0], (None, 0)) if arguments else (None, 0)
    return step(*arguments[1:]) if step and len(arguments) == count + 1 else __doc__


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
