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
# GitHub gives the account 20 machines at a time, and a pull request takes more than ten.
JOBS = 8
# With less than this in a job, it takes longer to build than to run them.
LEAST = 5
# More would leave everyone else waiting for hours.
MOST = 200
# How many lines away from a change a sabotage is still about it.
NEAR = 20


def git(*arguments):
    return execute(["git", *arguments], cwd=SCRIPTS.parent, check=True, stdout=PIPE, text=True).stdout.strip()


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


def choose(commit, names, whole_files=False):
    """The entries of a commit with any of these in the name, and how many others are about the same files.

    Without names, the ones that the branch adds or changes, and then the ones near something that it changes:
    those still apply, but may no longer build, or no longer break anything. The others about the same files can
    be hundreds, and only come if someone asks.
    """
    entries = entries_of(commit)
    parts = [part.strip() for line in names.splitlines() for part in line.split(";") if part.strip()]
    for part in parts:
        if not any(part in entry[0] for entry in entries):
            sys.exit(f"ERROR: no sabotage of the branch has this in its name: {part}")
    if parts:
        return [entry for entry in entries if any(part in entry[0] for part in parts)], 0
    base = git("merge-base", "origin/main", commit)
    before = {entry[0]: entry for entry in entries_of(base)}
    files = git("diff", "--name-only", "--no-renames", base, commit).splitlines()
    own = [entry for entry in entries if before.get(entry[0]) != entry]
    others = [entry for entry in entries if before.get(entry[0]) == entry and entry[1] in files]
    texts = {file: git("show", f"{commit}:{file}") for file in {entry[1] for entry in others}}
    changed = {file: changes(base, commit, file) for file in texts}
    near = [entry for entry in others if is_near(entry, texts[entry[1]], changed[entry[1]])]
    far = [entry for entry in others if entry not in near]
    return (own + near + far, 0) if whole_files else (own + near, len(far))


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
    entries, far = choose(commit, names, whole_files)
    if not entries:
        more = f" There are {far} about the files that it changes: ask for whole_files" if far else ""
        sys.exit(f"ERROR: this branch changes no sabotage, and nothing near one. Say which ones to run.{more}")
    jobs = divide(entries[:MOST])
    says = f"{min(len(entries), MOST)} sabotages of {commit}, in {len(jobs)} jobs"
    if len(entries) > MOST:
        says += f". {len(entries) - MOST} were left out, because the most is {MOST}. Ask for them by their names"
    if far:
        says += f". Another {far} are about the same files, but not near what changed: ask for whole_files"
    print(says)
    write("GITHUB_STEP_SUMMARY", f"{says}\n\n")
    write("GITHUB_OUTPUT", f"commit={commit}\njobs={json.dumps(jobs)}\n")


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
    total = f"{len(names) - missed} of {len(names)} caught, in {os.environ['COMMIT']}"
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
