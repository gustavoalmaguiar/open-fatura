#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Tests for sabotage.py, sabotage_branch.py and the workflows that run them. They build nothing."""

import argparse
import itertools
import json
import os
import re
import shutil
import subprocess
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory, mkdtemp

SCRIPTS = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS))
sys.dont_write_bytecode = True

import sabotage  # noqa: E402
import sabotage_branch  # noqa: E402

NAMES = [entry[0] for entry in sabotage.LIST["SABOTAGES"]]
WORKFLOWS = SCRIPTS.parent / ".github" / "workflows"
WORKFLOW = (WORKFLOWS / "sabotages.yml").read_text()
ON_REQUEST = (WORKFLOWS / "sabotage-branch.yml").read_text()
[PARTS] = map(int, re.findall(r"\bPARTS: ([0-9]+)", WORKFLOW))
COMMAND = re.search(r"^ +run: (scripts/sabotage\.py .*)$", WORKFLOW, re.MULTILINE)[1]

# Takes the place of `cargo`. What it does depends on the code, which is only the text of a file.
CARGO = """#!/bin/sh
code=$(cat code.txt)
if [ "$code" = "does not compile" ]; then echo 'error: could not compile `example`'; exit 101; fi
case "$*" in *--no-run*) exit 0;; esac
case "$code" in
    good|"hangs before")
        [ "$code" = good ] || sleep 60
        # As when a filter finds no test with that name.
        case "$*" in *no_such_test*) echo "test result: ok. 0 passed; 0 failed"; exit 0;; esac
        echo "test it_works ... ok"; echo "test result: ok. 1 passed; 0 failed";;
    noticed)
        case "$*" in *no_such_test*|*another_test*) echo "test result: ok. 0 passed; 0 failed"; exit 0;; esac
        printf 'test it_works ... FAILED\\n\\nfailures:\\n\\nthe reason\\n'; exit 101;;
    "not noticed") echo "test it_works ... ok";;
    hangs) sleep 60;;
    "bad template") echo "the template is wrong"; echo "test it_works ... FAILED"; exit 101;;
    "Postgres dies") echo "Io(Os { code: 111, kind: ConnectionRefused })"; echo "test it_works ... FAILED"; exit 101;;
    "no Postgres") echo "Postgres doesn't answer"; echo "test it_works ... FAILED"; exit 101;;
    "says nothing") exit 101;;
esac
"""


def make(folder, entries, code="good"):
    """A folder with a list of sabotages and the only file that they change."""
    (folder / "servidor").mkdir(parents=True)
    text = "PACKAGES = []\nPROBLEMS = {'the template is wrong': 'IT DOES NOT DRAW'}\n"
    (folder / "servidor" / "sabotages.py").write_text(f"{text}SABOTAGES = {entries!r}\n")
    (folder / "code.txt").write_text(code)


def install(folder):
    """The programs, with a `cargo` that builds nothing and less patience. Gives the environment to run them."""
    for name in ["bin", "scripts"]:
        (folder / name).mkdir(parents=True)
    shutil.copy(SCRIPTS / "sabotage_branch.py", folder / "scripts")
    text = (SCRIPTS / "sabotage.py").read_text()
    text = re.sub(r"(?m)^(SHORTEST|FIRST)_WAIT = \d+$", r"\1_WAIT = 3", text)
    (folder / "scripts" / "sabotage.py").write_text(text)
    (folder / "bin" / "cargo").write_text(CARGO)
    for file in [folder / "bin" / "cargo", folder / "scripts" / "sabotage.py"]:
        file.chmod(0o755)
    environment = {name: value for name, value in os.environ.items() if name != "SABOTAGE_ROOT"}
    return {**environment, "PATH": f"{folder / 'bin'}:{os.environ['PATH']}"}


def commands(workflow):
    """The text of each `run` of a workflow."""
    found = re.finditer(r"^( *)(?:- )?run: (?:\|\n((?:\1  +.*\n|\n)+)|(.*)\n)", workflow, re.MULTILINE)
    return [match[2] or match[3] for match in found]


class Parts(unittest.TestCase):
    def test_a_round_runs_every_entry_once(self):
        for parts in [1, PARTS, 20]:
            for first in [0, 1, 123]:
                turns = range(first, first + parts)
                ran = [name for turn in turns for name in NAMES if sabotage.is_in(name, turn, parts)]
                self.assertEqual(sorted(ran), sorted(NAMES), f"{parts} parts from the turn {first}")

    def test_only_two_numbers_say_which_part(self):
        self.assertEqual(sabotage.turn_and_parts("41/20"), (41, 20))
        for text in ["", "3", "/20", "3/", "3/0", "-1/20", "3/20/1", "a/b"]:
            with self.assertRaises(argparse.ArgumentTypeError, msg=text):
                sabotage.turn_and_parts(text)


class Night(unittest.TestCase):
    """The command of the workflow, as GitHub runs it, in a repository with two sabotages."""

    def start(self, turn, *codes, before="good"):
        """Runs it with these codes, each one in the place of the one before. All of them are in the part 0."""
        folder = Path(mkdtemp())
        self.addCleanup(shutil.rmtree, folder)
        names = (name for name in map(str, itertools.count()) if sabotage.is_in(name, 0, PARTS))
        make(folder, [(name, "code.txt", before, code, []) for name, code in zip(names, codes)], before)
        environment = install(folder)
        return subprocess.Popen(
            ["bash", "-e", "-c", COMMAND],
            cwd=folder,
            env={**environment, "TURN": str(turn), "PARTS": str(PARTS)},
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )

    def test_fails_unless_a_test_notices_each_one(self):
        expected = {
            "noticed": "2 of 2 caught",
            "not noticed": "1 NOT CAUGHT. To know which",
            "does not compile": "DOES NOT COMPILE",
            "hangs": "HUNG",
            "no Postgres": "POSTGRES DID NOT START",
            "Postgres dies": "POSTGRES STOPPED HALF WAY",
            "says nothing": "ERROR",
            "bad template": "IT DOES NOT DRAW",
        }
        # The other one is always noticed, and hides nothing.
        started = {code: self.start(PARTS, "noticed", code) for code in expected}
        for code, process in started.items():
            with self.subTest(code):
                said, _ = process.communicate(timeout=60)
                self.assertIn(expected[code], said)
                self.assertEqual(process.returncode == 0, code == "noticed", said)
                # The log is public. It only names the ones that didn't run, and never the ones left out.
                named = re.findall(r"^\d+ of 2: (.*?): ", said, re.MULTILINE)
                self.assertEqual(len(named), 0 if code in ("noticed", "not noticed") else 1, said)
                self.assertNotIn("caught by", said)

    def test_tests_that_already_fail_prove_nothing(self):
        process = self.start(PARTS, "good", before="noticed")
        said, _ = process.communicate(timeout=60)
        self.assertRegex(said, r"THE TESTS ALREADY FAIL WITHOUT IT: it_works\n\nthe reason")
        self.assertNotEqual(process.returncode, 0)
        process = self.start(PARTS, "good", before="hangs before")
        said, _ = process.communicate(timeout=60)
        self.assertIn("THE TESTS ALREADY FAIL WITHOUT IT: HUNG for 3 s", said)
        self.assertNotEqual(process.returncode, 0)

    def test_a_part_with_nothing_fails(self):
        process = self.start(PARTS + 1, "noticed")
        said, _ = process.communicate(timeout=60)
        self.assertIn("no sabotage is in that part", said)
        self.assertNotEqual(process.returncode, 0)

    def test_nothing_in_the_workflow_hides_a_failure(self):
        for text in ["continue-on-error", " if:", "|| "]:
            self.assertNotIn(text, WORKFLOW)
        self.assertIn("TURN: ${{ github.run_number }}\n", WORKFLOW)


class OnRequest(unittest.TestCase):
    """What the other workflow does, in a repository with a `main` and two branches."""

    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name).resolve()
        self.repository = self.folder / "repository"
        self.environment = install(self.repository)
        self.git("init", "-q", "-b", "main")
        old = [(f"old {number}", "code.txt", "good", "noticed", ["--lib"]) for number in range(12)]
        self.commit("main", old)
        changed = [("old 1", "code.txt", "good", "not noticed", ["--lib"]), *old[2:]]
        self.new = ("new; touch hacked | <b>", "code.txt", "good", "noticed", ["--test", "a"])
        self.wanted = self.commit("one", [*changed, self.new])
        self.git("checkout", "-q", "main")
        self.commit("main", [*old, ("only in main", "code.txt", "good", "noticed", [])])

    def git(self, *arguments):
        settings = {"commit.gpgsign": "false", "core.hooksPath": "/dev/null"}
        settings.update({"user.email": "a@b.c", "user.name": "A"})
        options = [part for name, value in settings.items() for part in ("-c", f"{name}={value}")]
        command = ["git", *options, *arguments]
        done = subprocess.run(command, cwd=self.repository, check=True, stdout=subprocess.PIPE, text=True)
        return done.stdout.strip()

    def commit(self, branch, entries, files=None):
        if branch != "main":
            self.git("checkout", "-q", "-b", branch)
        shutil.rmtree(self.repository / "servidor", ignore_errors=True)
        make(self.repository, entries)
        for name, text in (files or {}).items():
            (self.repository / name).write_text(text)
        self.git("add", "servidor", "code.txt", *(files or {}))
        self.git("commit", "-q", "-m", "test: change")
        self.git("update-ref", f"refs/remotes/origin/{branch}", "HEAD")
        return self.git("rev-parse", "HEAD")

    def step(self, containing, folder, **variables):
        """Runs the step of the workflow with this in its command, as GitHub does."""
        [command] = [it for it in commands(ON_REQUEST) if containing in it]
        for name in ["GITHUB_OUTPUT", "GITHUB_STEP_SUMMARY"]:
            (self.folder / name).write_text("")
        done = subprocess.run(
            ["bash", "-e", "-c", command],
            cwd=folder,
            env={
                **self.environment,
                "GITHUB_OUTPUT": str(self.folder / "GITHUB_OUTPUT"),
                "GITHUB_STEP_SUMMARY": str(self.folder / "GITHUB_STEP_SUMMARY"),
                **variables,
            },
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            timeout=60,
        )
        return done.returncode, done.stdout

    def plan(self, branch, names=""):
        code, said = self.step("sabotage_branch.py plan", self.repository, BRANCH=branch, NAMES=names)
        written = dict(line.split("=", 1) for line in (self.folder / "GITHUB_OUTPUT").read_text().splitlines())
        return code, said, written.get("commit"), json.loads(written.get("jobs", "[]"))

    def test_chooses_what_the_branch_adds_or_changes(self):
        code, said, commit, jobs = self.plan("one")
        self.assertEqual((code, commit), (0, self.wanted), said)
        self.assertEqual(sorted(name for job in jobs for name in job["names"]), sorted([self.new[0], "old 1"]))

    def test_chooses_what_is_about_the_files_that_the_branch_changes(self):
        files = ["code.txt", "more.txt"]
        entries = [(f"{file} {number}", file, "good", "noticed", []) for file in files for number in range(150)]
        self.commit("main", entries, {"more.txt": "good"})
        wanted = self.commit("many", [*entries, self.new], {"code.txt": "other"})
        code, said, commit, jobs = self.plan("many")
        chosen = [name for job in jobs for name in job["names"]]
        self.assertEqual((code, commit), (0, wanted), said)
        # First its own, and then as many as fit of the ones about what it changes.
        self.assertIn(self.new[0], chosen)
        self.assertEqual(len(chosen), 151)
        self.assertTrue(all(name.startswith("code.txt") for name in chosen if name != self.new[0]))

    def test_chooses_by_parts_of_the_names(self):
        code, said, _, jobs = self.plan("one", " old 1 ;\nnew ")
        chosen = [name for job in jobs for name in job["names"]]
        self.assertEqual(sorted(chosen), sorted([self.new[0], "old 1", "old 10", "old 11"]), said)
        code, said, _, jobs = self.plan("one", "old 1; nothing like this")
        self.assertIn("nothing like this", said)
        self.assertEqual((code != 0, jobs), (True, []))

    def test_every_one_goes_to_one_job(self):
        for total in [1, 5, 6, 39, 40, 41, 200]:
            entries = [(str(number), "code.txt", "good", "noticed", []) for number in range(total)]
            jobs = sabotage_branch.divide(entries)
            self.assertEqual(sorted(name for job in jobs for name in job["names"]), sorted(it[0] for it in entries))
            self.assertLessEqual(len(jobs), sabotage_branch.JOBS)
            self.assertTrue(all(job["names"] for job in jobs), total)

    def test_only_takes_a_branch_of_this_repository(self):
        commit = self.git("rev-parse", "main")
        others = ["", "*", "on*", "one two", "../main", "refs/pull/3/head", "pull/3/head", commit, "--all", "$(id)"]
        for branch in others:
            with self.subTest(branch):
                code, said, _, jobs = self.plan(branch)
                self.assertIn("no branch called", said)
                self.assertEqual((code != 0, jobs), (True, []))

    def test_says_when_there_are_too_many_or_none(self):
        code, said, _, _ = self.plan("main")
        self.assertIn("changes no sabotage", said)
        self.assertNotEqual(code, 0)
        self.commit("many", [(f"it {number}", "code.txt", "good", "noticed", []) for number in range(203)])
        code, said, _, jobs = self.plan("many")
        self.assertEqual((code, sum(len(job["names"]) for job in jobs)), (0, 200), said)
        for text in [said, (self.folder / "GITHUB_STEP_SUMMARY").read_text()]:
            self.assertIn("3 were left out", text)

    def test_runs_a_job_and_says_what_happened_in_one_table(self):
        _, _, _, jobs = self.plan("one")
        work = self.folder / "work"
        shutil.copytree(self.repository, work / "tools")
        # The code of the branch, which doesn't have the programs.
        entries = [(name, "code.txt", "good", "not noticed", ["--lib"]) for name in ["old 1", "old 10"]]
        make(work / "code", [*entries, self.new])
        code, said = self.step("sabotage_branch.py run", work, JOB=json.dumps(jobs[0]), NUMBER="1")
        self.assertNotEqual(code, 0, said)
        self.assertFalse(list(self.folder.glob("**/hacked")))
        # Not the other one, whose name starts in the same way.
        self.assertEqual(set(json.loads((work / "results" / "1.json").read_text())), set(jobs[0]["names"]))
        # Where the other action puts it, in the job that says what happened.
        shutil.copytree(work / "results", self.repository / "results" / "results-1")
        # A job that stopped before its first result.
        jobs.append({"number": 2, "names": ["the last"]})
        code, said = self.report(jobs)
        self.assertNotEqual(code, 0)
        self.assertIn(f"1 of 3 caught, in {self.wanted}", said)
        table = (self.folder / "GITHUB_STEP_SUMMARY").read_text()
        self.assertRegex(table, r"\| old 1 \| \*\*\*\*\* NOT CAUGHT")
        self.assertRegex(table, r"\| the last \| \*\*NO RESULT")
        self.assertRegex(table, r"\| new; touch hacked \\\| &lt;b&gt; \| caught \| it_works \| \d+ \|")
        only_one = [{"names": [self.new[0]]}]
        code, said = self.report(only_one)
        self.assertEqual(code, 0, said)
        # Twice, in any order, and in a file that ends too soon.
        for name in ["0.json", "2.json"]:
            other = self.repository / "results" / name
            other.write_text(json.dumps({self.new[0]: {"result": "*** NOT CAUGHT ***", "seconds": 1}}))
            self.assertIn("0 of 1 caught", self.report(only_one)[1])
            other.write_text('{"new')
            code, said = self.report(only_one)
            self.assertNotEqual(code, 0)
            self.assertIn(f"1 of 1 caught, in {self.wanted}. Could not read {name}", said)
            other.unlink()

    def report(self, jobs):
        return self.step("sabotage_branch.py report", self.repository, JOBS=json.dumps(jobs), COMMIT=self.wanted)

    def test_says_when_the_tests_of_an_entry_are_not_the_ones_that_notice(self):
        entries = [(name, "code.txt", "good", "noticed", [name]) for name in ["no_such_test", "another_test"]]
        make(self.folder / "work" / "code", entries)
        # A list without packages, as in an old branch.
        file = self.folder / "work" / "code" / "servidor" / "sabotages.py"
        file.write_text(file.read_text().replace("PACKAGES = []\n", ""))
        shutil.copytree(self.repository, self.folder / "work" / "tools")
        job = json.dumps({"names": [entry[0] for entry in entries]})
        code, said = self.step("sabotage_branch.py run", self.folder / "work", JOB=job, NUMBER="1")
        self.assertEqual(code, 0, said)
        self.assertIn("no_such_test: caught by it_works. But there is no such test as what the entry says", said)
        self.assertIn("another_test: caught by it_works. But it isn't noticed by what the entry says", said)

    def test_what_is_asked_never_goes_in_a_command(self):
        for workflow in WORKFLOWS.glob("sabotage*.yml"):
            text = workflow.read_text()
            count = len(re.findall(r"^ *(?:- )?run: ", text, re.MULTILINE))
            self.assertEqual(len(commands(text)), count)
            for command in commands(text):
                self.assertNotIn("${{", command)
            allowed = re.findall(r"^( *)permissions:\n(.*)", text, re.MULTILINE)
            self.assertEqual(allowed, [("", "  contents: read")])


if __name__ == "__main__":
    unittest.main()
