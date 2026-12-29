#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Tests for ci_jobs.py and for the workflow that uses it."""

import contextlib
import io
import json
import os
import re
import subprocess
import sys
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.dont_write_bytecode = True

import ci_jobs  # noqa: E402

# The one that no other waits for. GitHub shows it by itself.
ALONE = ["browser"]
WORKFLOWS = {file.name: file.read_text() for file in (HERE.parent / ".github" / "workflows").glob("*.y*ml")}
WORKFLOW = WORKFLOWS["motor.yml"]
# What the rules of `main` require in GitHub, without what is between brackets.
REQUIRED = ["Browser", "CodeQL", "Rules", "Tests"]


def verdict(needs):
    """As the job `Tests` runs it."""
    return subprocess.run(
        [HERE / "ci_jobs.py", "verdict"],
        env={**os.environ, "NEEDS": json.dumps(needs)},
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )


class Verdict(unittest.TestCase):
    def setUp(self):
        self.needs = {name: {"result": "success", "outputs": {}} for name in ci_jobs.JOBS}

    def test_passes_if_all_passed(self):
        self.assertEqual(verdict(self.needs).returncode, 0)

    def test_fails_if_one_did_not_pass(self):
        for name in ci_jobs.JOBS:
            # The first three are all that GitHub has besides `success`.
            for result in ["failure", "cancelled", "skipped", "", None, "new"]:
                with self.subTest(name=name, result=result):
                    done = verdict({**self.needs, name: {"result": result}})
                    self.assertEqual(done.returncode, 1)
                    self.assertIn(f"{name}: {result}", done.stdout)

    def test_fails_if_one_is_missing_or_unknown(self):
        for name in ci_jobs.JOBS:
            with self.subTest(name=name):
                rest = {other: job for other, job in self.needs.items() if other != name}
                self.assertEqual(verdict(rest).returncode, 1)
        self.assertEqual(verdict({}).returncode, 1)
        self.assertEqual(verdict({**self.needs, "new": {"result": "success"}}).returncode, 1)


class Division(unittest.TestCase):
    """With a made-up workspace: `a` and `b` are in one job, and `b` has a file of tests apart."""

    def setUp(self):
        for name, value in {
            "PACKAGES": {"one": ["a", "b"], "two": ["c"]},
            "APART": {"long": ("b", ["slow"])},
        }.items():
            patch = mock.patch.object(ci_jobs, name, value)
            patch.start()
            self.addCleanup(patch.stop)
        self.workspace = {
            "a": [("lib", "a")],
            "b": [("lib", "b"), ("bin", "x"), ("bin", "y"), ("test", "quick"), ("test", "slow")],
            "c": [("bin", "c")],
        }

    def test_nothing_is_lost(self):
        self.assertEqual(ci_jobs.misplaced(self.workspace), [])
        self.assertEqual(
            ci_jobs.commands("one", self.workspace),
            [
                ["-p", "a", "-p", "b", "--lib", "--bins", "--test", "quick"],
                ["-p", "a", "-p", "b", "--doc"],
            ],
        )
        self.assertEqual(ci_jobs.commands("two", self.workspace), [["-p", "c"]])
        self.assertEqual(ci_jobs.commands("long", self.workspace), [["-p", "b", "--test", "slow"]])

    def test_a_new_file_stays_with_its_package(self):
        self.workspace["b"].append(("test", "new"))
        self.assertIn("new", ci_jobs.commands("one", self.workspace)[0])

    def test_a_new_kind_of_target_stops_it(self):
        self.workspace["b"].append(("bench", "new"))
        with self.assertRaises(SystemExit):
            ci_jobs.commands("one", self.workspace)

    def test_says_what_is_out_of_place(self):
        self.workspace["new"] = [("lib", "new")]
        self.assertEqual(
            ci_jobs.misplaced(self.workspace),
            ["new is in no job. Add it to PACKAGES, in scripts/ci_jobs.py"],
        )
        del self.workspace["new"], self.workspace["c"]
        self.assertEqual(ci_jobs.misplaced(self.workspace), ["c is not in the workspace"])
        self.workspace["c"] = []
        self.workspace["b"].remove(("test", "slow"))
        self.assertEqual(ci_jobs.misplaced(self.workspace), ["b has no tests called slow"])
        self.workspace["b"].append(("test", "slow"))
        ci_jobs.PACKAGES["two"].append("a")
        ci_jobs.APART["other"] = ("b", ["slow"])
        self.assertEqual(
            ci_jobs.misplaced(self.workspace),
            ["a is in more than one job", "slow is in more than one job"],
        )

    def test_a_package_that_nobody_placed_stops_every_job(self):
        self.workspace["new"] = [("lib", "new")]
        with mock.patch.object(ci_jobs, "read_workspace", lambda: self.workspace):
            with mock.patch.object(ci_jobs.subprocess, "run") as run:
                for name in ["one", "two", "long"]:
                    self.assertIn("new is in no job", ci_jobs.main(["test", name]))
                run.assert_not_called()

    def test_runs_the_tests_and_nothing_else(self):
        for arguments in [[], ["--list"]]:
            with mock.patch.object(ci_jobs, "read_workspace", lambda: self.workspace):
                with mock.patch.object(ci_jobs.subprocess, "run") as run:
                    run.return_value.returncode = 0
                    with contextlib.redirect_stdout(io.StringIO()):
                        self.assertEqual(ci_jobs.main(["test", "one", *arguments]), 0)
            expected = [
                ["-p", "a", "-p", "b", "--lib", "--bins", "--test", "quick"],
                ["-p", "a", "-p", "b", "--doc"],
            ]
            self.assertEqual(
                run.call_args_list,
                [
                    mock.call(["cargo", "test", "--locked", *options, "--", *arguments])
                    for options in expected
                ],
            )

    def test_a_failure_stops_the_job(self):
        with mock.patch.object(ci_jobs, "read_workspace", lambda: self.workspace):
            for codes in [[101], [0, 101]]:
                done = [mock.Mock(returncode=code) for code in codes]
                with mock.patch.object(ci_jobs.subprocess, "run", side_effect=done):
                    with contextlib.redirect_stdout(io.StringIO()):
                        self.assertEqual(ci_jobs.main(["test", "one"]), 101)


class Workflow(unittest.TestCase):
    """What the verdict can't see."""

    def job(self, name):
        found = re.search(rf"^  {name}:\n((?:    .*\n|\n)+)", WORKFLOW, re.MULTILINE)
        self.assertIsNotNone(found, name)
        return found[1]

    def test_everything_in_this_workspace_has_a_place(self):
        self.assertEqual(ci_jobs.misplaced(ci_jobs.read_workspace()), [])

    def test_each_job_runs_its_tests(self):
        for name in [*ci_jobs.PACKAGES, *ci_jobs.APART]:
            self.assertIn(f"\n      - run: scripts/ci_jobs.py test {name}\n", self.job(name))
        for command in [
            "cargo clippy --locked --workspace --all-targets -- -D warnings",
            "cargo fmt --all --check",
        ]:
            self.assertIn(f"\n      - run: {command}\n", self.job("style"))

    def test_nobody_forgets_a_new_job(self):
        jobs = re.findall(r"(?m)^  ([\w-]+):$", WORKFLOW.split("\njobs:\n")[1])
        self.assertEqual(sorted(jobs), sorted([*ci_jobs.JOBS, "tests", *ALONE]))

    def test_nothing_hides_a_failure(self):
        for name in [*ci_jobs.JOBS, "tests"]:
            self.assertNotIn("continue-on-error", self.job(name))
        for name in ci_jobs.JOBS:
            self.assertNotRegex(self.job(name), r"(?m)^ +(- )?if:")

    def test_the_required_job_always_runs_and_asks_for_the_verdict(self):
        job = self.job("tests")
        self.assertIn("    name: Tests\n", job)
        # Another one, in a step, could skip the verdict.
        self.assertEqual(re.findall(r"(?m)^ +(?:- )?if:.*", job), ["    if: always()"])
        self.assertIn(f"    needs: [{', '.join(ci_jobs.JOBS)}]\n", job)
        self.assertIn("NEEDS: ${{ toJSON(needs) }}\n        run: scripts/ci_jobs.py verdict\n", job)


class ByHand(unittest.TestCase):
    """A pull request is tested already merged with `main`, and a request by hand isn't."""

    def events(self, text):
        found = re.search(r"(?m)^on:\n((?: .*\n|\n)+)", text)
        self.assertIsNotNone(found)
        return dict(re.findall(r"(?m)^  (\w+):.*\n((?:    .*\n|\n)*)", found[1]))

    def names(self, text):
        names = re.findall(r"(?m)^    name: (.+)$", text.split("\njobs:\n")[1])
        return {name.split(" (")[0] for name in names}

    def test_what_main_requires_never_comes_from_a_branch_alone(self):
        found = []
        for file, text in WORKFLOWS.items():
            required = self.names(text).intersection(REQUIRED)
            found += required
            with self.subTest(file):
                events = self.events(text)
                # GitHub counts it for a pull request with the same commit.
                if "push" in events:
                    self.assertRegex(events["push"], r"(?m)^    branches: \[main\]$")
                if required:
                    self.assertIn("pull_request", events)
                    self.assertNotIn("workflow_dispatch", events)
        self.assertEqual(sorted(found), REQUIRED)

    def test_by_hand_runs_the_same_with_other_names(self):
        text = WORKFLOWS["by-hand.yml"]
        self.assertEqual(list(self.events(text)), ["workflow_dispatch"])
        jobs = text.split("\njobs:\n")[1]
        self.assertEqual(jobs, "  motor:\n    name: By hand\n    uses: ./.github/workflows/motor.yml\n")
        self.assertIn("workflow_call", self.events(WORKFLOW))


if __name__ == "__main__":
    unittest.main()
