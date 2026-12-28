#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Divides the tests between the jobs of .github/workflows/motor.yml, without losing any.

Usage: scripts/ci_jobs.py test JOB [ARGUMENT ...]   runs the tests of that job. The arguments go to
                                                    the test programs, such as --list
       scripts/ci_jobs.py verdict                   fails unless every job passed. For the job
                                                    `Tests`, which is the one that GitHub requires

Every package of the workspace has to be in one job, or all of them fail. For GitHub, a job that is
skipped counts as a success:
https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/troubleshooting-required-status-checks
"""

import json
import os
import subprocess
import sys

PACKAGES = {
    "engine": [
        "open-fatura-motor",
        "open-fatura-motor-wasm",
        "open-fatura-servidor-protocol",
        "open-fatura-assinatura",
        "open-fatura-impressao",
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
OTHERS = ["style"]
JOBS = [*OTHERS, *PACKAGES, *APART]

# What `cargo test` runs in a package, and how to ask only for that.
OPTIONS = {"lib": "--lib", "bin": "--bins", "example": "--examples"}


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
