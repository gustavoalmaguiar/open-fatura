#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Divides the tests between the jobs of .github/workflows/motor.yml, screens.yml and other-browsers.yml, without losing any.

Usage: scripts/ci_jobs.py test JOB [ARGUMENT ...]   runs the tests of that job. The arguments go to
                                                    the test programs, such as --list
       scripts/ci_jobs.py verdict                   fails unless every job passed. For the job
                                                    `Tests`, which is the one that GitHub requires
       scripts/ci_jobs.py journeys                  which files of journeys have to run in a browser, for
                                                    what changed. In the way that GitHub reads it
       scripts/ci_jobs.py journey FILE              runs one of them, with what is already built
       scripts/ci_jobs.py screens                   fails unless all of those passed. For the job `Screens`
       scripts/ci_jobs.py browser TURN              which browser that number of a night is for
       scripts/ci_jobs.py night TURN                runs every file in it, one after the other. Fails at the
                                                    end if one of them did

Every package of the workspace has to be in one job, or all of them fail. For GitHub, a job that is
skipped counts as a success:
https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/troubleshooting-required-status-checks
"""

import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGES = {
    "engine": [
        "open-fatura-motor",
        "open-fatura-motor-wasm",
        "open-fatura-servidor-protocol",
        "open-fatura-testes",
    ],
    "server": [
        "open-fatura-servidor-contract",
        "open-fatura-servidor-http",
        "open-fatura-servidor",
    ],
}
# Files of tests that leave the job of their package for one of their own. Whatever isn't here stays,
# so a new file is never forgotten.
APART = {"server-long": ("open-fatura-servidor", ["checking", "correcting", "failures", "issuing", "receipts"])}
# The ones that run no tests of the workspace.
OTHERS = ["style", "web", "migrations"]
JOBS = [*OTHERS, *PACKAGES, *APART]

# What `cargo test` runs in a package, and how to ask only for that.
OPTIONS = {"lib": "--lib", "bin": "--bins", "example": "--examples"}

# In web/browser, besides the journeys: what they share.
SHARED = ["claims", "place"]
# The one that starts where nobody has been yet.
EMPTY = ["first-invoice"]
# The ones that people have and that a pull request doesn't run in. One a night: each takes a machine for about an hour.
NIGHTS = ["firefox", "webkit"]
# In seconds, for a file that hangs not to take the time of the next ones. The longest takes some fifteen minutes.
LONGEST = "2400"
# Only text, or another workflow. Whatever isn't here can break a screen, so a new folder is never forgotten.
CANNOT_BREAK = re.compile(r"docs/|[^/]+\.md$|LICENSE$|\.claude/|\.github/(?!workflows/screens\.yml$)")


def misplaced(workspace):
    """What is wrong with how the tests are divided. `workspace` has the targets of each package."""
    placed = [name for packages in PACKAGES.values() for name in packages]
    problems = [
        *(f"{name} is in no job. Add it to PACKAGES, in scripts/ci_jobs.py" for name in sorted(set(workspace) - set(placed))),
        *(f"{name} is not in the workspace" for name in sorted(set(placed) - set(workspace))),
        *(f"{name} is in more than one job" for name in sorted(set(placed)) if placed.count(name) > 1),
    ]
    apart = [(package, file) for package, files in APART.values() for file in files]
    for package, file in sorted(set(apart)):
        if ("test", file) not in workspace.get(package, []):
            problems.append(f"{package} has no tests called {file}")
        if apart.count((package, file)) > 1:
            problems.append(f"{file} is in more than one job")
    return problems


def commands(job, workspace):
    """The options of each `cargo test` of a job."""
    if job in APART:
        package, files = APART[job]
        return [["-p", package, *(part for file in files for part in ("--test", file))]]
    packages = [part for name in PACKAGES[job] for part in ("-p", name)]
    apart = {(package, file) for package, files in APART.values() for file in files}
    if not any(package in PACKAGES[job] for package, _ in apart):
        return [packages]
    # In one command, because `cargo` can build a library again for each group of packages.
    options = []
    for package in PACKAGES[job]:
        for kind, name in workspace[package]:
            if kind == "test":
                more = [] if (package, name) in apart else ["--test", name]
            elif kind in OPTIONS:
                more = [] if OPTIONS[kind] in options else [OPTIONS[kind]]
            elif kind == "custom-build":
                more = []
            else:
                sys.exit(f"ERROR: {package} has a target of a kind that isn't here: {kind}")
            options += more
    # With other options, `cargo` leaves out the examples in the documentation.
    return [[*packages, *options], [*packages, "--doc"]]


def not_passed(needs):
    """Every job that didn't pass, that isn't there or that nobody knows. `needs` comes from GitHub."""
    results = {name: job.get("result") for name, job in needs.items()}
    return [
        *(f"{name}: {results.get(name, 'missing')}" for name in JOBS if results.get(name) != "success"),
        *(f"{name}: not in scripts/ci_jobs.py" for name in sorted(set(results) - set(JOBS))),
    ]


def journeys():
    """The files of journeys, the longest first, so that none is left alone at the end."""
    files = [file for file in (ROOT / "web" / "browser").glob("*.ts") if not file.name.endswith(".test.ts")]
    files = [file for file in files if file.stem not in SHARED]
    if not files:
        # An empty list is how the workflow knows that nothing can break a screen.
        sys.exit("ERROR: there are no journeys in web/browser. If the folder has another name, change it here too")
    return [file.stem for file in sorted(files, key=lambda file: (-file.stat().st_size, file.stem))]


def changed():
    """What a pull request changes, which GitHub already merged with `main`, or what the last one brought to `main`."""
    command = ["git", "diff", "--name-only", "--no-renames", "-z", "HEAD^1", "HEAD"]
    done = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, text=True)
    return None if done.returncode else done.stdout.split("\0")[:-1]


def journeys_to_run(event):
    """All of them or none. Whoever asks by hand gets them all, and so does whatever nobody can tell."""
    files = changed() if event in ("pull_request", "push") else None
    if files and all(CANNOT_BREAK.match(file) for file in files):
        return []
    return journeys()


def journey(name, browser=None):
    """The command for one file of journeys, with a server of its own."""
    options = ["--empty"] if name in EMPTY else []
    # It doesn't keep the session without it.
    options += ["--https"] if browser == "webkit" else []
    test = ["node", "--test", "--test-concurrency=1", "--test-reporter=spec", f"web/browser/{name}.ts"]
    return ["scripts/try-screens.py", "--built", *options, "--", *test]


def browser_of(turn):
    """By the number of the run, so that a night that GitHub skips loses none."""
    return NIGHTS[int(turn) % len(NIGHTS)]


def night(turn):
    """All of them, also after one fails: nobody is there to run the others."""
    browser = browser_of(turn)
    failed = os.environ.get("OPEN_FATURA_FAILED")
    lines = [f"In {browser}, as Playwright brings it:", ""]
    code = 0
    for name in journeys():
        print(f"+ {name}, in {browser}", flush=True)
        environment = {**os.environ, "OPEN_FATURA_BROWSER": browser}
        if failed:
            environment["OPEN_FATURA_FAILED"] = str(Path(failed) / name)
        result = subprocess.run(["timeout", LONGEST, *journey(name, browser)], cwd=ROOT, env=environment).returncode
        code = code or int(result != 0)
        lines.append(f"- {name}: {'passed' if result == 0 else 'took too long' if result == 124 else 'FAILED'}")
    print("\n".join(lines), flush=True)
    if "GITHUB_STEP_SUMMARY" in os.environ:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as page:
            page.write("\n".join(lines) + "\n")
    return code


def screens_not_passed(needs):
    """The same as `not_passed`, for the jobs of screens.yml. They only skip when the first one says so."""
    results = {name: job.get("result") for name, job in needs.items()}
    wanted = needs.get("changes", {}).get("outputs", {}).get("files")
    after = "skipped" if wanted == "[]" else "success"
    expected = {"changes": "success", "build": after, "journeys": after}
    return [
        *(f"{name}: {results.get(name, 'missing')}" for name, result in expected.items() if results.get(name) != result),
        *([] if wanted else ["changes: it didn't say which ones have to run"]),
        *(f"{name}: not in scripts/ci_jobs.py" for name in sorted(set(results) - set(expected))),
    ]


def say_which_attempt():
    """Someone can run again what failed, and then it's green. Whoever merges has to see that it wasn't at first."""
    attempt = os.environ.get("GITHUB_RUN_ATTEMPT", "1")
    if attempt == "1":
        return
    text = f"This is attempt {attempt}. A journey that fails once has a cause: see what the one before says."
    print(f"::warning title=Attempt {attempt}::{text}")
    if "GITHUB_STEP_SUMMARY" in os.environ:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as page:
            page.write(f"{text}\n")


def read_workspace():
    command = ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"]
    found = json.loads(subprocess.run(command, check=True, stdout=subprocess.PIPE).stdout)
    # The other kinds of library run their tests in the same way.
    known = {"rlib": "lib", "cdylib": "lib", "dylib": "lib", "staticlib": "lib", "proc-macro": "lib"}
    return {
        package["name"]: [
            (known.get(target["kind"][0], target["kind"][0]), target["name"])
            for target in package["targets"]
        ]
        for package in found["packages"]
    }


def main(arguments):
    if arguments == ["verdict"]:
        problems = not_passed(json.loads(os.environ["NEEDS"]))
        if not problems:
            print("Every job passed")
            return 0
    elif arguments == ["screens"]:
        needs = json.loads(os.environ["NEEDS"])
        say_which_attempt()
        problems = screens_not_passed(needs)
        if not problems:
            skipped = needs["journeys"]["result"] == "skipped"
            print("Nothing that changed can break a screen" if skipped else "Every journey passed")
            return 0
    elif arguments == ["journeys"]:
        print(f"files={json.dumps(journeys_to_run(os.environ['GITHUB_EVENT_NAME']))}")
        return 0
    elif len(arguments) == 2 and arguments[0] == "journey" and arguments[1] in journeys():
        return subprocess.run(journey(arguments[1]), cwd=ROOT).returncode
    elif len(arguments) == 2 and arguments[0] in ("browser", "night") and arguments[1].isdigit():
        if arguments[0] == "night":
            return night(arguments[1])
        print(browser_of(arguments[1]))
        return 0
    elif len(arguments) > 1 and arguments[0] == "test" and arguments[1] in [*PACKAGES, *APART]:
        workspace = read_workspace()
        problems = misplaced(workspace)
        if not problems:
            for options in commands(arguments[1], workspace):
                command = ["cargo", "test", "--locked", *options, "--", *arguments[2:]]
                print("+", *command, flush=True)
                code = subprocess.run(command).returncode
                if code:
                    return code
            return 0
    else:
        return __doc__
    return "\n".join(["ERROR:", *problems])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
