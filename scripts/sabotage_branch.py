#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Runs the sabotages of a branch on GitHub, in several jobs at once.

For .github/workflows/sabotage-branch.yml, which runs each of these in a job:

    BRANCH=... NAMES=... WHOLE_FILES=... scripts/sabotage_branch.py plan      which ones, and in which job
    JOB=... scripts/sabotage_branch.py run FILE               the ones of a job, with sabotage.py
    COMMIT=... JOBS=... scripts/sabotage_branch.py report FOLDER     one table with all of them

What whoever asks writes only comes in variables, never in a command.
"""

import html
import json
import os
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
# How many lines away from a change a sabotage is still about it.
NEAR = 20
TEST = re.compile(r"\s*#\[(?:\w+::)*test\b")
USE = re.compile(r"^[ \t]*(?:pub )?(?:use|mod) [^;{]*(?:\{[^;]*\})?;", re.MULTILINE)
INSIDE = "\nmod tests {"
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


def changes(base, commit, file):
    """The lines of a file that are new or changed in a commit, as pairs of the first and the last one."""
    found = git("diff", "--unified=0", "--no-renames", base, commit, "--", file)
    hunks = re.findall(r"^@@ -\S+ \+(\d+)(?:,(\d+))? @@", found, re.MULTILINE)
    return [(int(first), int(first) + max(int(count or 1), 1) - 1) for first, count in hunks]


def is_near(entry, text, changed):
    """Whether what the entry breaks is at a few lines from one of the changes."""
    first = text.partition(entry[2])[0].count("\n") + 1
    last = first + entry[2].count("\n")
    return any(start - NEAR <= last and first <= end + NEAR for start, end in changed)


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


def shared(text):
    """The lines that the tests of a file share, and the names of the functions there. A `use` isn't one."""
    lines, tests = text.split("\n"), list(functions(text))
    alone = {line for _, first, last, is_test in tests if is_test for line in range(first, last + 1)}
    for used in USE.finditer(text):
        first = text.count("\n", 0, used.start()) + 1
        alone.update(range(first, first + used[0].count("\n") + 1))
    kept = {at for at, line in enumerate(lines, 1) if line.strip() and not line.lstrip().startswith("//")}
    return kept - alone, {name for name, *_, is_test in tests if not is_test}


def changes_a_helper(base, commit, file):
    """Whether a branch changes something that the tests of a file share, and not only the tests."""
    before, after = text_of(base, file), text_of(commit, file)
    first = 1
    if not re.search(r"(?:^|/)tests(?:/|\.rs$)", file):
        # Tests in the same file as the code come at its end.
        inside = after if INSIDE in after else before
        if INSIDE not in inside:
            return False
        first = after.partition(INSIDE)[0].count("\n") + 3
        before = before.partition(INSIDE)[2]
    lines, names = shared(after)
    changed = {it for start, end in changes(base, commit, file) for it in range(max(start, first), end + 1)}
    return bool(changed & lines or shared(before)[1] - names)


def suites_with(commit, file):
    """The suites that use a file of tests. One that isn't of any, such as common/mod.rs, is of all of them."""
    folder = re.match(r"(?:.*/)?tests/", file)[0]
    files = git("ls-tree", "--name-only", commit, "--", folder).splitlines()
    own = f"{folder}{suite(file)}.rs"
    return {suite(file)} if own in (file, *files) else {Path(it).stem for it in files if it.endswith(".rs")}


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
    may go on passing, and no longer notice them. The others about the same files, or that use a helper that it
    changes, can be hundreds, and only come if someone asks. It also says how many are there because of a test, how
    many of the others there are, and whether it changes a helper.
    """
    entries = entries_of(commit)
    parts = [part.strip() for line in names.splitlines() for part in line.split(";") if part.strip()]
    for part in parts:
        if not any(part in entry[0] for entry in entries):
            sys.exit(f"ERROR: no sabotage of the branch has this in its name: {part}")
    if parts:
        return [entry for entry in entries if any(part in entry[0] for part in parts)], 0, 0, False
    base = git("merge-base", "origin/main", commit)
    before = {entry[0]: entry for entry in entries_of(base)}
    files = git("diff", "--name-only", "--no-renames", base, commit).splitlines()
    own = [entry for entry in entries if before.get(entry[0]) != entry]
    others = [entry for entry in entries if before.get(entry[0]) == entry]
    broken = {entry[1] for entry in others}.intersection(files)
    texts = {file: text_of(commit, file) for file in broken}
    changed = {file: changes(base, commit, file) for file in broken}
    near = [it for it in others if it[1] in broken and is_near(it, texts[it[1]], changed[it[1]])]
    # An older branch doesn't have the file with the tests.
    known = json.loads(text_of(commit, CAUGHT) or text_of("origin/main", CAUGHT) or "{}")
    tests = {file: touched(base, commit, file) for file in files if file.endswith(".rs")}
    weaker = [it for it in others if it not in near and may_lose_its_test(it, known.get(it[0]), tests)]
    helpers = {file for file in tests if changes_a_helper(base, commit, file)}
    suites = {suite(file) for file in tests if suite(file)}
    for file in helpers:
        # The tests inside of the program are all in one.
        suites |= suites_with(commit, file) if suite(file) else {None}
    rest = [entry for entry in others if entry not in near + weaker]
    far = [entry for entry in rest if entry[1] in broken or suite_of(entry) in suites]
    if whole_files:
        return own + near + weaker + far, len(weaker), 0, False
    return own + near + weaker, len(weaker), len(far), bool(helpers and far)


def divide(entries):
    """The names for each job. The ones that run the same tests stay together, and build and check them once."""
    names = [entry[0] for entry in sorted(entries, key=lambda entry: (entry[4], entry[1]))]
    jobs = min(JOBS, -(-len(names) // LEAST))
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
    entries, weaker, far, helper = choose(commit, names, whole_files)
    also = ", and the branch changes a helper that many tests use" if helper else ""
    if not entries:
        more = f" There are {far} about the same files or tests{also}: ask for whole_files" if far else ""
        nothing = "this branch changes no sabotage, nothing near one, and no test that noticed one"
        write("GITHUB_STEP_SUMMARY", f"**Nothing was run:** {nothing}. Say which ones to run.{more}\n")
        sys.exit(f"ERROR: {nothing}. Say which ones to run.{more}")
    jobs = divide(entries[:MOST])
    says, left = f"{min(len(entries), MOST)} sabotages of {commit}, in {len(jobs)} jobs", ""
    if weaker:
        says += f". {weaker} are there because the branch changes their tests"
    if len(entries) > MOST:
        left += f". {len(entries) - MOST} were left out, because the most is {MOST}. Ask for them by their names"
    if far:
        left += f". Another {far} are about the same files or tests, but nothing says that they changed"
        left += f"{also}: ask for whole_files"
    print(says + left)
    write("GITHUB_STEP_SUMMARY", f"{says}{left}\n\n")
    # The last job says it again, because it's the one that people read.
    write("GITHUB_OUTPUT", f"commit={commit}\njobs={json.dumps(jobs)}\nleft={left}\n")


def run(file):
    names = json.loads(os.environ["JOB"])["names"]
    options = ["--workers", "1", "--results", file, "--exactly"]
    return execute([SCRIPTS / "sabotage.py", *options, "--", *names]).returncode


def cell(text):
    return html.escape(" ".join(text.split()), quote=False).replace("|", "\\|")


def is_caught(found):
    return found["result"].startswith("caught by ")


def report(folder):
    results, unread = {}, []
    for file in sorted(Path(folder).glob("**/*.json")):
        try:
            for name, found in json.loads(file.read_text()).items():
                # If there are two, the one that says that something is wrong counts.
                if name not in results or not is_caught(found):
                    results[name] = found
        except (ValueError, AttributeError, KeyError, TypeError) as error:
            unread.append(f"{file.name}: {type(error).__name__}")
    names = [name for job in json.loads(os.environ["JOBS"]) for name in job["names"]]
    rows, missed = [], 0
    for name in names:
        found = results.get(name, {"result": "NO RESULT, its job stopped before", "seconds": 0})
        first, *others = found["result"].splitlines()
        caught = is_caught(found)
        missed += not caught
        what, by = ("caught", first[len("caught by ") :]) if caught else (f"**{cell(first)}**", "")
        rows.append((caught, f"| {cell(name)} | {what} | {cell(by)} | {found['seconds']} |"))
        print("\n    ".join([f"{name}: {first}", *others]))
    total = f"{len(names) - missed} of {len(names)} caught, in {os.environ['COMMIT']}{os.environ['LEFT']}"
    for file in unread:
        total += f". Could not read {file}"
    print(total)
    # The ones to look at come first.
    lines = [row for _, row in sorted(rows, key=lambda row: row[0])]
    table = [f"**{cell(total)}**", "", "| Sabotage | Result | Test | Seconds |", "|---|---|---|---|", *lines, ""]
    write("GITHUB_STEP_SUMMARY", "\n".join(table))
    return 1 if missed or unread else 0


def main(arguments):
    if arguments == ["plan"]:
        return plan(os.environ["BRANCH"], os.environ["NAMES"], os.environ["WHOLE_FILES"] == "true")
    if len(arguments) == 2 and arguments[0] in ("run", "report"):
        return {"run": run, "report": report}[arguments[0]](arguments[1])
    return __doc__


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
