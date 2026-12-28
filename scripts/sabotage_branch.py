#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Runs the sabotages of a branch on GitHub, in several jobs at once.

For .github/workflows/sabotage-branch.yml, which runs each of these in a job:

    BRANCH=... NAMES=... scripts/sabotage_branch.py plan      which ones, and in which job
    JOB=... scripts/sabotage_branch.py run FILE               the ones of a job, with sabotage.py
    JOBS=... scripts/sabotage_branch.py report FOLDER         one table with all of them

What whoever asks writes only comes in variables, never in a command.
"""

import html
import json
import os
import sys
from pathlib import Path
from subprocess import PIPE, run as execute

SCRIPTS = Path(__file__).resolve().parent
LIST = "servidor/sabotages.py"
# GitHub gives the account 20 machines at a time, and a pull request takes more than ten.
JOBS = 8
# With less than this in a job, it takes longer to build than to run them.
LEAST = 5
# More would leave everyone else waiting for hours.
MOST = 200


def git(*arguments):
    return execute(["git", *arguments], cwd=SCRIPTS.parent, check=True, stdout=PIPE, text=True).stdout.strip()


def entries_of(commit):
    values = {}
    if git("ls-tree", "--name-only", commit, LIST):
        exec(git("show", f"{commit}:{LIST}"), values)
    return values.get("SABOTAGES", [])


def choose(commit, names):
    """The entries of a commit with any of these in the name, or the ones that `main` doesn't have like that."""
    entries = entries_of(commit)
    parts = [part.strip() for line in names.splitlines() for part in line.split(";") if part.strip()]
    for part in parts:
        if not any(part in entry[0] for entry in entries):
            sys.exit(f"ERROR: no sabotage of the branch has this in its name: {part}")
    if parts:
        return [entry for entry in entries if any(part in entry[0] for part in parts)]
    before = {entry[0]: entry for entry in entries_of(git("merge-base", "origin/main", commit))}
    return [entry for entry in entries if before.get(entry[0]) != entry]


def divide(entries):
    """The names for each job. The ones that run the same tests stay together, and build and check them once."""
    names = [entry[0] for entry in sorted(entries, key=lambda entry: (entry[4], entry[1]))]
    jobs = min(JOBS, -(-len(names) // LEAST))
    return [
        {"number": number + 1, "names": names[number * len(names) // jobs : (number + 1) * len(names) // jobs]}
        for number in range(jobs)
    ]


def plan(branch, names):
    # Only one of the branches of this repository, with its whole name. A commit could be of anyone's copy.
    if branch not in git("for-each-ref", "--format=%(refname:lstrip=3)", "refs/remotes/origin").splitlines():
        sys.exit(f"ERROR: this repository has no branch called {branch}")
    commit = git("rev-parse", f"refs/remotes/origin/{branch}")
    entries = choose(commit, names)
    if not entries:
        sys.exit("ERROR: this branch adds and changes no sabotage. Say the names of the ones to run")
    if len(entries) > MOST:
        sys.exit(f"ERROR: that is {len(entries)} sabotages, and the most is {MOST}. Say the names of fewer")
    jobs = divide(entries)
    print(f"{len(entries)} sabotages of {commit}, in {len(jobs)} jobs")
    with open(os.environ["GITHUB_OUTPUT"], "a") as output:
        output.write(f"commit={commit}\njobs={json.dumps(jobs)}\n")


def run(file):
    names = json.loads(os.environ["JOB"])["names"]
    options = ["--workers", "1", "--results", file, "--exactly"]
    return execute([SCRIPTS / "sabotage.py", *options, "--", *names]).returncode


def cell(text):
    return html.escape(" ".join(text.split()), quote=False).replace("|", "\\|")


def report(folder):
    results = {}
    for file in Path(folder).glob("**/*.json"):
        results.update(json.loads(file.read_text()))
    names = [name for job in json.loads(os.environ["JOBS"]) for name in job["names"]]
    rows, missed = [], 0
    for name in names:
        found = results.get(name, {"result": "NO RESULT, its job stopped before", "seconds": 0})
        first, *others = found["result"].splitlines()
        caught, _, tests = first.partition("caught by ")
        is_caught = not caught and bool(tests)
        missed += not is_caught
        what, by = ("caught", tests) if is_caught else (f"**{cell(first)}**", "")
        rows.append((is_caught, f"| {cell(name)} | {what} | {cell(by)} | {found['seconds']} |"))
        print("\n    ".join([f"{name}: {first}", *others]))
    total = f"{len(names) - missed} of {len(names)} caught"
    print(total)
    # The ones to look at come first.
    lines = [row for _, row in sorted(rows, key=lambda row: row[0])]
    table = [f"**{total}**", "", "| Sabotage | Result | Test | Seconds |", "|---|---|---|---|", *lines, ""]
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as summary:
        summary.write("\n".join(table))
    return 1 if missed else 0


def main(arguments):
    if arguments == ["plan"]:
        return plan(os.environ["BRANCH"], os.environ["NAMES"])
    if len(arguments) == 2 and arguments[0] in ("run", "report"):
        return {"run": run, "report": report}[arguments[0]](arguments[1])
    return __doc__


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
