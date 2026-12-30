#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Tests for sabotage.py, sabotage_branch.py and the workflows that run them. They build nothing."""

import argparse
import contextlib
import io
import itertools
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time
import unittest
import unittest.mock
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
[COMMAND, SUMMARY] = re.findall(r"^ +run: (scripts/sabotage\.py .*)$", WORKFLOW, re.MULTILINE)

# In seconds. A busy computer can take long to answer, and that isn't a failure: it only takes longer to see a real one.
LONG = 300
# How long the program waits for something that never ends, in the tests about that. Whatever does end has to do it before.
SHORT = 20

# Takes the place of `cargo`. What it does depends on the code, which is only the text of a file.
CARGO = """#!/bin/sh
code=$(cat code.txt)
if [ "$code" = "does not compile" ]; then echo 'error: could not compile `example`'; exit 101; fi
case "$*" in *--no-run*) exit 0;; esac
case "$code" in
    good|"hangs before")
        [ "$code" = good ] || sleep 900
        # As when a filter finds no test with that name.
        case "$*" in *no_such_test*) echo "test result: ok. 0 passed; 0 failed"; exit 0;; esac
        echo "test it_works ... ok"; echo "test result: ok. 1 passed; 0 failed";;
    noticed)
        case "$*" in *no_such_test*|*another_test*) echo "test result: ok. 0 passed; 0 failed"; exit 0;; esac
        printf 'test it_works ... FAILED\\n\\nfailures:\\n\\nthe reason\\n'; exit 101;;
    "not noticed") echo "test it_works ... ok";;
    hangs) echo "test it_works has been running for over 60 seconds"
        echo "test it_waits has been running for over 60 seconds"
        echo "test it_works ... ok"; sleep 900;;
    "hangs half way through a letter") printf 'n\\303'; sleep 900;;
    "bad template") echo "the template is wrong"; echo "test it_works ... FAILED"; exit 101;;
    "bad migration"|"Postgres dies") echo "test it_works ... FAILED"
        echo "thread 'it_works' (42) panicked at servidor/tests/common/mod.rs:92:58:"
        echo "called \\`Result::unwrap()\\` on an \\`Err\\` value: ExecuteMigration(Io(Os { code: 54 }), 7)"
        [ "$code" = "bad migration" ] || echo "the Postgres of this test ended by itself"
        exit 101;;
    "no Postgres") echo "test it_works ... FAILED"
        echo "thread 'it_works' (42) panicked at servidor/http/src/../../tests/common/mod.rs:327:9:"
        echo "Postgres doesn't answer"; exit 101;;
    "no Postgres again") echo "test it_works ... FAILED"
        echo "thread 'it_works' (42) panicked at servidor/tests/common/mod.rs:253:37:"
        echo "Postgres didn't start in 10s. What each attempt said, and how many did: {}"; exit 101;;
    "Postgres stays") echo "test it_works ... FAILED"
        echo "thread 'it_works' (42) panicked at servidor/tests/common/mod.rs:252:17:"
        echo "Postgres didn't stop in 20 s. It said: \\"\\". What is still there: []"; exit 101;;
    "too many clients"|"No space left on device") echo "test it_works ... FAILED"
        echo "4b1d POST /app/sign-in 500: sorry, $code already"; exit 101;;
    "says it in its log") echo "test it_works ... FAILED"
        echo "4b1d POST /app/sign-in 503 TryAgain: Postgres doesn't answer"
        echo "Postgres doesn't answer"
        echo "FATAL:  remaining connection slots are reserved for roles with the SUPERUSER attribute"
        echo "could not compile: Os { code: 111, kind: ConnectionRefused }, ExecuteMigration(12), made.success()"
        echo "thread 'it_works' (42) panicked at servidor/http/src/tests.rs:337:9:"
        echo "Postgres doesn't answer"; exit 101;;
    "says nothing") exit 101;;
esac
"""


def make(folder, entries, code="good"):
    """A folder with a list of sabotages and the only file that they change."""
    (folder / "servidor").mkdir(parents=True)
    text = "PACKAGES = []\nPROBLEMS = {'the template is wrong': 'IT DOES NOT DRAW'}\n"
    (folder / "servidor" / "sabotages.py").write_text(f"{text}SABOTAGES = {entries!r}\n")
    (folder / "code.txt").write_text(code)


def install(folder, first=LONG, shortest=LONG):
    """The programs, with a `cargo` that builds nothing. They wait this long for what works, and for what is broken. Gives
    the environment to run them."""
    for name in ["bin", "scripts"]:
        (folder / name).mkdir(parents=True)
    shutil.copy(SCRIPTS / "sabotage_branch.py", folder / "scripts")
    text = (SCRIPTS / "sabotage.py").read_text()
    for name, wait in [("FIRST", first), ("SHORTEST", shortest)]:
        text, count = re.subn(rf"(?m)^{name}_WAIT = \d+$", f"{name}_WAIT = {wait}", text)
        assert count == 1, name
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

    def start(self, turn, *codes, before="good", **waits):
        """Runs it with these codes, each one in the place of the one before. All of them are in the part 0."""
        folder = Path(mkdtemp())
        self.addCleanup(shutil.rmtree, folder)
        names = (name for name in map(str, itertools.count()) if sabotage.is_in(name, 0, PARTS))
        make(folder, [(name, "code.txt", before, code, []) for name, code in zip(names, codes)], before)
        environment = install(folder, **waits)
        runner = {"TURN": str(turn), "PARTS": str(PARTS), "RUNNER_TEMP": str(folder)}
        options = {"cwd": folder, "env": {**environment, **runner, "GITHUB_STEP_SUMMARY": str(folder / "page")}}
        command = ["bash", "-e", "-c", COMMAND]
        process = subprocess.Popen(
            command, **options, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True
        )
        process.options = options
        return process

    def summary(self, process):
        """What the last step says in the log, and in the page of the run."""
        command = ["bash", "-e", "-c", SUMMARY]
        done = subprocess.run(command, **process.options, capture_output=True, text=True, check=True, timeout=2 * LONG)
        return done.stdout, (process.options["cwd"] / "page").read_text()

    def test_fails_unless_a_test_notices_each_one(self):
        expected = {
            "noticed": "2 of 2 caught",
            # The program can write the same words, and that isn't the machine.
            "says it in its log": "2 of 2 caught",
            "not noticed": "1 NOT CAUGHT. A test is missing for this. The program did not change. To know which",
            "does not compile": "DOES NOT COMPILE",
            # Not the one that only took long.
            "hangs": "HUNG, and tests that didn't end: 1\n",
            "hangs half way through a letter": "HUNG, but no test was running for more than a minute\n",
            "no Postgres": "POSTGRES DID NOT START",
            "Postgres dies": "POSTGRES STOPPED HALF WAY",
            "bad migration": "POSTGRES REFUSES THE MIGRATION",
            "no Postgres again": "POSTGRES DID NOT START",
            "Postgres stays": "POSTGRES DID NOT STOP",
            "too many clients": "NO ROOM IN THE COMPUTER",
            "No space left on device": "NO ROOM IN THE COMPUTER",
            "says nothing": "ERROR",
            "bad template": "IT DOES NOT DRAW",
        }
        # The other one is always noticed, and hides nothing.
        started = {
            code: self.start(PARTS, "noticed", code, shortest=SHORT if code.startswith("hangs") else LONG)
            for code in expected
        }
        for code, process in started.items():
            with self.subTest(code):
                said, _ = process.communicate(timeout=2 * LONG)
                self.assertIn(expected[code], said)
                caught = code in ("noticed", "says it in its log")
                self.assertEqual(process.returncode == 0, caught, said)
                # The log is public. It only names the ones that didn't run, and never the ones left out. Before
                # the end it says nothing, or the time of each line would say which one took longer.
                named = re.findall(r"^\d+: .*", said, re.MULTILINE)
                self.assertEqual(len(named), 0 if caught or code == "not noticed" else 1, said)
                self.assertNotIn("caught by", said)
                self.assertRegex(said, r"\Abuilding\n\d of 2 caught, in ")
                log, page = self.summary(process)
                self.assertIn(f"Part 1 of {PARTS} (`--part {PARTS}/{PARTS}`), with 2 sabotages.", page)
                self.assertIn("2 ran, and 0 didn't.", page)
                self.assertIn("2 caught." if caught else "1 caught.", page)
                missing = "1 NOT CAUGHT. A test is missing for this. The program did not change.\n"
                self.assertEqual(missing in page, code == "not noticed", page)
                self.assertEqual("1 had another problem" in page, not caught and code != "not noticed", page)
                self.assertNotIn("again", page)
                # It names the same ones as the other step.
                self.assertEqual(re.findall(r"^\d+: .*", log, re.MULTILINE), named, log)
                # If the test isn't one of the entry's, its name says that those didn't notice it.
                self.assertNotIn("it_waits", said + log + page)
                if code == "hangs":
                    results = (process.options["cwd"] / "night.json").read_text()
                    self.assertRegex(results, r"HUNG for \d+ s, and these didn't end: it_waits")

    def test_says_how_long_they_took_and_never_which_one(self):
        kind = lambda it: "sql" if it < 20 else "rs" if it < 50 else "py"
        entries = [(f"sabotage {it}", f"code.{kind(it)}", "a", "b", []) for it in range(55)]
        results = {name: {"result": "caught by it_works", "seconds": it + 1} for it, (name, *_) in enumerate(entries)}

        def said(ran, *others):
            """With the results that those had, which always took longer than all of the others."""
            found = dict(list(results.items())[:ran])
            for place, (name, result) in enumerate(others):
                found[f"sabotage {name}"] = {"result": result, "seconds": 900 + place}
            with TemporaryDirectory() as folder, contextlib.redirect_stdout(io.StringIO()) as out:
                file = Path(folder) / "night.json"
                file.write_text(json.dumps(found))
                with unittest.mock.patch.dict(os.environ):
                    os.environ.pop("GITHUB_STEP_SUMMARY", None)
                    sabotage.summary(entries, (0, 1), file)
            lines = out.getvalue().splitlines()
            self.assertFalse([it for it in lines if re.search(r"\b90\d\b", it)], lines)
            return [it for it in lines if it.startswith("- ")]

        self.assertEqual(said(55), [
            "- Of the ones that were caught, half took up to 28 s, and nine in ten up to 50 s.",
            "- In `.rs`, half took up to 35 s.",
            "- In `.sql`, half took up to 10 s.",
        ])
        # It stopped after twelve, and two of them took the longest because nothing noticed them.
        missed = sabotage.NOT_CAUGHT
        self.assertEqual(said(12, (3, missed), (7, missed)), [
            "- Of the ones that were caught, half took up to 6 s, and nine in ten up to 11 s.",
        ])
        # So few that it would be the time of each one.
        self.assertEqual(said(9), [])
        self.assertEqual(said(11, (3, missed), (7, missed)), [])
        # Nothing says of which kind it was: the lines of a night are the same ones.
        for wrong in [(3, missed), (30, missed), (30, "HUNG for 903 s")]:
            kinds = [re.match(r"- (Of|In `\.\w+`)", it)[1] for it in said(55, wrong)]
            self.assertEqual(kinds, ["Of", "In `.rs`", "In `.sql`"])

    def test_says_how_many_did_not_run(self):
        process = self.start(PARTS, "noticed", "hangs")
        file = process.options["cwd"] / "night.json"
        self.addCleanup(process.stdout.close)
        while not file.exists():
            self.assertIsNone(process.poll())
            time.sleep(0.05)
        # As when the time of the step ends.
        os.killpg(process.pid, signal.SIGKILL)
        process.wait(timeout=2 * LONG)
        log, page = self.summary(process)
        self.assertIn("with 2 sabotages. 1 ran, and 1 didn't.\n\n1 caught.", page)
        self.assertIn("The ones that didn't run wait for someone to run this night again.", page)
        self.assertIn(page, log)
        # And when a step before it failed, or when one of the list no longer applies.
        file.unlink()
        (process.options["cwd"] / "code.txt").write_text("other")
        self.assertIn("with 2 sabotages. 0 ran, and 2 didn't.", self.summary(process)[0])

    def test_what_it_looks_for_is_what_the_tests_say(self):
        repository = SCRIPTS.parent
        common = (repository / "servidor" / "tests" / "common" / "mod.rs").read_text()
        ended = "the Postgres of this test ended by itself"
        starting = ['panic!("Postgres doesn\'t answer")', "assert!(made.success())", "Postgres didn't start in {limit:?}"]
        for text in [*starting, "programs must be in PATH", ended]:
            self.assertEqual(common.count(text), 1, text)
        # And the program never says these, not even in a comment.
        for file in [*repository.glob("servidor/**/src/**/*.rs"), *repository.glob("motor/src/**/*.rs")]:
            for text in [ended, "too many clients", "No space left on device"]:
                self.assertNotIn(text, file.read_text(), file)

    def test_tests_that_already_fail_prove_nothing(self):
        process = self.start(PARTS, "good", before="noticed")
        said, _ = process.communicate(timeout=2 * LONG)
        self.assertRegex(said, r"THE TESTS ALREADY FAIL WITHOUT IT: it_works\n\nthe reason")
        self.assertNotEqual(process.returncode, 0)
        process = self.start(PARTS, "good", before="hangs before", first=SHORT)
        said, _ = process.communicate(timeout=2 * LONG)
        slow = "THE TESTS ALREADY FAIL WITHOUT IT: HUNG, but no test was running for more than a minute"
        self.assertIn(slow, said)
        self.assertNotEqual(process.returncode, 0)

    def test_a_part_with_nothing_fails(self):
        process = self.start(PARTS + 1, "noticed")
        said, _ = process.communicate(timeout=2 * LONG)
        self.assertIn("no sabotage is in that part", said)
        self.assertNotEqual(process.returncode, 0)

    def test_runs_by_itself_every_night(self):
        self.assertRegex(WORKFLOW, r'(?m)^  schedule:\n(?:    #.*\n)*    - cron: "\d+ \d+ \* \* \*"$')
        # With time for the step to end before the job does.
        [job] = re.findall(r"^    timeout-minutes: (\d+)$", WORKFLOW, re.MULTILINE)
        [step] = re.findall(r"^      - timeout-minutes: (\d+)$", WORKFLOW, re.MULTILINE)
        self.assertLess(int(step), int(job))
        self.assertLessEqual(int(job), 360, "GitHub stops a job after six hours")

    def test_nothing_in_the_workflow_hides_a_failure(self):
        for text in ["continue-on-error", "|| "]:
            self.assertNotIn(text, WORKFLOW)
        self.assertIn("TURN: ${{ github.run_number }}\n", WORKFLOW)
        # Only the last step runs after a failure, and it changes nothing.
        self.assertEqual(re.findall(r" if:.*", WORKFLOW), [" if: always()"])
        self.assertTrue(WORKFLOW.endswith(f"        if: always()\n        run: {SUMMARY}\n"))
        # The names of the ones that escaped stay in that machine.
        self.assertNotIn("upload", WORKFLOW)


class Caught(unittest.TestCase):
    """The file with the test that noticed each one the last time."""

    # Says which tests it was asked for. Only `slow` notices, and `tests::always` fails even when all is well.
    CARGO = """#!/bin/sh
case "$*" in *--no-run*) exit 0;; esac
echo "$*" >> asked.txt
case "$*" in *"--exact tests::always"*) echo "test tests::always ... FAILED"; exit 101;; esac
[ "$(cat servidor/src/code.rs)" = good ] || case "$*" in
    *"--exact slow"*|*--lib) echo "test slow ... FAILED"; exit 101;;
esac
echo "test slow ... ok"
echo "test other ... ok"
echo "test result: ok. 2 passed; 0 failed"
"""

    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name).resolve()
        make(self.folder, [("one", "servidor/src/code.rs", "good", "bad", ["--lib"])])
        self.environment = install(self.folder)
        (self.folder / "bin" / "cargo").write_text(self.CARGO)
        (self.folder / "servidor" / "src").mkdir()
        (self.folder / "servidor" / "src" / "code.rs").write_text("good")
        code = "#[test]\nfn slow() {}\n#[tokio::test]\n#[ignore]\nasync fn other() {}\nfn helper() {}\n"
        (self.folder / "servidor" / "src" / "tests.rs").write_text(code)
        self.file = self.folder / "servidor" / "sabotages-caught.json"

    def run_it(self, *arguments):
        command = [self.folder / "scripts" / "sabotage.py", *arguments]
        done = subprocess.run(
            command, env=self.environment, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=2 * LONG
        )
        asked = self.folder / ".cache" / "sabotages" / "0" / "asked.txt"
        said = asked.read_text().splitlines() if asked.exists() else []
        shutil.rmtree(self.folder / ".cache", ignore_errors=True)
        return done.returncode, done.stdout, [line.partition("--no-fail-fast ")[2] for line in said]

    def test_only_runs_the_one_that_noticed_the_last_time(self):
        self.file.write_text('{"one": "slow"}')
        code, said, asked = self.run_it()
        self.assertEqual(code, 0, said)
        self.assertRegex(said, r"one: caught by slow \(")
        # Without anything broken, all the ones of the entry. Then only that one, twice.
        self.assertEqual(asked, ["--lib", "--lib -- --exact slow", "--lib -- --exact slow"])

    def test_an_older_copy_uses_the_file_of_this_one(self):
        code = self.folder / "code"
        shutil.copytree(self.folder / "servidor", code / "servidor")
        self.file.write_text('{"one": "slow", "gone": "slow"}')
        self.environment["SABOTAGE_ROOT"] = str(code)
        # What this one has and the other doesn't isn't a mistake of the other.
        self.assertEqual(self.run_it("--check")[0], 0)
        done = self.run_it()
        self.assertRegex(done[1], r"one: caught by slow \(")
        said = (code / ".cache" / "sabotages" / "0" / "asked.txt").read_text()
        self.assertIn("--lib -- --exact slow", said.splitlines()[1])

    def test_goes_on_and_says_so_when_that_one_no_longer_notices(self):
        self.file.write_text('{"one": "other"}')
        code, said, asked = self.run_it()
        self.assertEqual(code, 0, said)
        self.assertIn("one: caught by slow. But not by the one in sabotages-caught.json: other", said)
        self.assertEqual(asked[1:], ["--lib -- --exact other", "--lib", "--lib -- --exact slow"])

    def test_learns_from_results(self):
        results = self.folder / "results.json"
        code, said, _ = self.run_it("--results", str(results))
        self.assertEqual(code, 0, said)
        found = json.loads(results.read_text())
        # One that isn't in the list, and what says nothing about who notices.
        found["gone"] = {"result": "caught by slow", "seconds": 1}
        results.write_text(json.dumps(found))
        self.assertEqual(self.run_it("--learn", str(results))[0], 0)
        self.assertEqual(json.loads(self.file.read_text()), {"one": "slow"})
        other = "caught by elsewhere. But it isn't noticed by what the entry says: --lib"
        for result in ["*** NOT CAUGHT ***", other]:
            results.write_text(json.dumps({"one": {"result": result, "seconds": 1}}))
            self.assertEqual(self.run_it("--learn", str(results))[0], 0)
            self.assertEqual(json.loads(self.file.read_text()), {"one": "slow"})
        # Of two that notice, the one that notices fewer of the others.
        self.file.unlink()
        results.write_text(json.dumps({"one": {"result": "caught by other, slow", "seconds": 1}}))
        more = self.folder / "more.json"
        make_more = [("one", "servidor/src/code.rs", "good", "bad", ["--lib"]), ("two", "x", "", "", ["--lib"])]
        list_file = self.folder / "servidor" / "sabotages.py"
        before = list_file.read_text()
        list_file.write_text(before.replace(before[before.index("SABOTAGES") :], f"SABOTAGES = {make_more!r}\n"))
        (self.folder / "x").write_text("")
        more.write_text(json.dumps({"two": {"result": "caught by other", "seconds": 1}}))
        self.run_it("--learn", str(results), str(more))
        self.assertEqual(json.loads(self.file.read_text()), {"one": "slow", "two": "other"})

    def test_what_the_file_has_does_not_say_which_ones_escape(self):
        entries = [(str(number), "servidor/src/code.rs", "good", "bad", ["--lib"]) for number in range(6)]
        file = self.folder / "servidor" / "sabotages.py"
        file.write_text(f"PACKAGES = []\nSABOTAGES = {entries!r}\n")
        noticed = {"0": "slow", "1": "slow", "2": "other"}
        results = {name: {"result": f"caught by {test}", "seconds": 1} for name, test in noticed.items()}
        results["3"] = {"result": "*** NOT CAUGHT ***", "seconds": 1}
        results["4"] = {"result": "HUNG for 300 s", "seconds": 1}
        (self.folder / "results.json").write_text(json.dumps(results))
        self.assertEqual(self.run_it("--learn", str(self.folder / "results.json"))[0], 0)
        # Every one that ran is there. The last one never did.
        found = json.loads(self.file.read_text())
        self.assertEqual({name: found[name] for name in noticed}, noticed)
        self.assertEqual(found.keys(), {"0", "1", "2", "3", "4"})
        self.assertLessEqual({found["3"], found["4"]}, {"slow", "other"})

    def test_a_guess_is_drawn_only_once(self):
        # Half are like others that are known, and the other half are like nobody.
        ways = [["--lib"]] * 42 + [["-p", str(number), "--lib"] for number in range(40)]
        entries = [(str(number), "servidor/src/code.rs", "good", "bad", way) for number, way in enumerate(ways)]
        file = self.folder / "servidor" / "sabotages.py"
        file.write_text(f"PACKAGES = []\nSABOTAGES = {entries!r}\n")
        results = {name: {"result": "*** NOT CAUGHT ***", "seconds": 1} for name, *_ in entries}
        results["0"]["result"], results["1"]["result"] = "caught by slow", "caught by other"
        (self.folder / "results.json").write_text(json.dumps(results))
        drawn = []
        for _ in range(2):
            self.file.unlink(missing_ok=True)
            self.assertEqual(self.run_it("--learn", str(self.folder / "results.json"))[0], 0)
            drawn.append(json.loads(self.file.read_text()))
        # Nobody can work them out again, in either half. By chance they'd be the same once in 2 ** 40.
        for half in (range(2, 42), range(42, 82)):
            first, second = ([draw[str(number)] for number in half] for draw in drawn)
            self.assertNotEqual(first, second)
        # And what is already there stays, or its history would say which ones they are.
        for _ in range(3):
            self.assertEqual(self.run_it("--learn", str(self.folder / "results.json"))[0], 0)
            self.assertEqual(json.loads(self.file.read_text()), drawn[1])

    def test_one_unlike_any_other_also_has_a_guess(self):
        tests = self.folder / "servidor" / "tests"
        (tests / "receipts").mkdir(parents=True)
        (tests / "receipts.rs").write_text("mod asking;\n#[test]\nfn first() {}\n")
        (tests / "receipts" / "asking.rs").write_text("#[test]\nfn second() {}\nfn helper() {}\n")
        ways = {
            "lib": (["--lib"], {"tests::slow", "tests::other"}),
            "file": (["--test", "receipts", "first"], {"first"}),
            "module": (["-p", "x", "--test", "receipts", "asking::"], {"asking::second"}),
        }
        entries = [(name, "servidor/src/code.rs", "good", "bad", way) for name, (way, _) in ways.items()]
        file = self.folder / "servidor" / "sabotages.py"
        file.write_text(f"PACKAGES = []\nSABOTAGES = {entries!r}\n")
        results = {name: {"result": "*** NOT CAUGHT ***", "seconds": 1} for name in ways}
        (self.folder / "results.json").write_text(json.dumps(results))
        self.assertEqual(self.run_it("--learn", str(self.folder / "results.json"))[0], 0)
        found = json.loads(self.file.read_text())
        self.assertEqual(found.keys(), ways.keys())
        for name, (_, expected) in ways.items():
            self.assertIn(found[name], expected)

    def test_one_that_already_fails_proves_nothing(self):
        # It isn't among the tests of the entry, so those don't say it.
        self.file.write_text('{"one": "tests::always"}')
        code, said, _ = self.run_it()
        self.assertEqual(code, 0, said)
        self.assertIn("one: caught by slow. But the one in sabotages-caught.json already fails without it", said)

    def test_the_check_only_warns_about_a_test_that_is_gone(self):
        for text, reason in (
            ('{"one": "slow"}', None),
            ('{"gone": "slow"}', "gone: it's in sabotages-caught.json, but not in the list"),
            ('{"one": "a::renamed"}', "one: its tests don't have the one in sabotages-caught.json, a::renamed"),
        ):
            for github in ("", "true"):
                with self.subTest(text, github=github):
                    self.file.write_text(text)
                    self.environment["GITHUB_ACTIONS"] = github
                    code, said, _ = self.run_it("--check")
                    self.assertEqual(code, 0, said)
                    self.assertIn("all of them apply", said)
                    self.assertEqual("This only makes them slower" in said, reason is not None)
                    self.assertIn(reason or "", said)
                    # In one line, or GitHub only shows the first.
                    shown = [line for line in said.splitlines() if line.startswith("::warning file=servidor/")]
                    self.assertEqual(len(shown), int(bool(reason and github)))
                    self.assertTrue(all(reason in line and "--learn" in line for line in shown))

    def test_the_check_fails_when_one_does_not_apply_even_with_a_warning(self):
        self.file.write_text('{"one": "a::renamed"}')
        (self.folder / "servidor" / "src" / "code.rs").write_text("changed")
        code, said, _ = self.run_it("--check")
        self.assertEqual(code, 1)
        self.assertIn("one: its text is 0 times in servidor/src/code.rs", said)
        self.assertIn("a::renamed", said)

    def test_one_whose_test_is_gone_is_still_caught(self):
        self.file.write_text('{"one": "a::renamed"}')
        code, said, _ = self.run_it()
        self.assertEqual(code, 0, said)
        self.assertRegex(said, r"one: caught by slow\b")

    def test_learning_forgets_the_tests_that_are_gone(self):
        self.file.write_text('{"one": "a::renamed", "gone": "slow"}')
        (self.folder / "results.json").write_text("{}")
        self.assertEqual(self.run_it("--learn", str(self.folder / "results.json"))[0], 0)
        self.assertEqual(json.loads(self.file.read_text()), {})


    def test_the_check_says_what_to_do(self):
        code = self.folder / "servidor" / "src" / "code.rs"
        code.write_text("good good")
        _, said, _ = self.run_it("--check")
        self.assertIn("one: its text is 2 times in servidor/src/code.rs. Say where that protection is now", said)
        code.unlink()
        _, said, _ = self.run_it("--check")
        self.assertIn("one: servidor/src/code.rs doesn't exist. Say where that protection is now", said)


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
            timeout=2 * LONG,
        )
        return done.returncode, done.stdout

    def plan(self, branch, names="", whole_files="false"):
        asked = {"BRANCH": branch, "NAMES": names, "WHOLE_FILES": whole_files}
        code, said = self.step("sabotage_branch.py plan", self.repository, **asked)
        written = dict(line.split("=", 1) for line in (self.folder / "GITHUB_OUTPUT").read_text().splitlines())
        return code, said, written.get("commit"), json.loads(written.get("jobs", "[]"))

    def test_chooses_what_the_branch_adds_or_changes(self):
        code, said, commit, jobs = self.plan("one")
        self.assertEqual((code, commit), (0, self.wanted), said)
        self.assertEqual(sorted(name for job in jobs for name in job["names"]), sorted([self.new[0], "old 1"]))

    def test_chooses_what_is_near_the_changes_of_the_branch(self):
        def text(change="", start=""):
            lines = [f"line {number}." + (change if number == 100 else "") for number in range(1, 201)]
            return start + "\n".join(lines)

        files = ["code.txt", "more.txt"]
        entries = [(f"{file} {at}", file, f"line {at}.", "x", []) for file in files for at in range(1, 201)]
        self.commit("main", entries, {file: text() for file in files})
        # Two lines more at the start move the others, and nothing changes in the other file.
        wanted = self.commit("many", [*entries, self.new], {"code.txt": text(" changed", "new\nnew\n")})
        code, said, commit, jobs = self.plan("many")
        chosen = [name for job in jobs for name in job["names"]]
        self.assertEqual((code, commit), (0, wanted), said)
        near = [*range(1, 41), *range(60, 141)]
        self.assertEqual(sorted(chosen), sorted([self.new[0], *(f"code.txt {at}" for at in near)]))
        self.assertIn(f"Another {200 - len(near)} are about the same files", said)
        # All of them, first the ones that matter most, and as many as fit.
        code, said, _, jobs = self.plan("many", whole_files="true")
        everyone = [name for job in jobs for name in job["names"]]
        self.assertEqual((code, len(everyone)), (0, 200), said)
        self.assertLess(set(chosen), set(everyone))
        self.assertIn("1 were left out", said)

    def test_chooses_the_ones_whose_test_the_branch_changes(self):
        def tests(*names, change=""):
            return "".join(f"#[tokio::test]\nasync fn {name}() {{\n    1;{change}\n}}\n\n" for name in names)

        def chosen(branch, files, gone=()):
            self.git("checkout", "-q", "main")
            self.git("checkout", "-q", "-b", branch)
            for name, text in files.items():
                (self.repository / name).write_text(text)
            for name in gone:
                (self.repository / name).unlink()
            self.git("add", "--all", "servidor", "code.txt")
            self.git("commit", "-q", "-m", "test: change")
            self.git("update-ref", f"refs/remotes/origin/{branch}", "HEAD")
            code, said, _, jobs = self.plan(branch)
            return code, said, sorted(name for job in jobs for name in job["names"])

        ways = {
            "one": ["--test", "a"],
            "two": ["--test", "a"],
            "nobody knows": ["--test", "a", "part"],
            "in another file": ["--test", "b"],
            "inside": ["--lib"],
        }
        entries = [(name, "code.txt", "good", "noticed", way) for name, way in ways.items()]
        caught = {"one": "first", "two": "module::second", "in another file": "first", "inside": "tests::inner"}
        a, b, inside = "servidor/tests/a.rs", "servidor/tests/b.rs", "servidor/src/tests.rs"
        self.commit("main", entries)
        for file in (a, inside):
            (self.repository / file).parent.mkdir(parents=True, exist_ok=True)
        (self.repository / a).write_text(tests("first", "second"))
        (self.repository / b).write_text(tests("first"))
        (self.repository / inside).write_text(tests("inner"))
        (self.repository / "servidor" / "sabotages-caught.json").write_text(json.dumps(caught))
        self.git("add", "servidor")
        self.git("commit", "-q", "-m", "test: change")
        self.git("update-ref", "refs/remotes/origin/main", "HEAD")

        second = tests("first") + tests("second", change=" // Weaker.")
        code, said, names = chosen("changed", {a: second})
        self.assertEqual((code, names), (0, ["two"]), said)
        self.assertIn("1 are there because the branch changes their tests", said)
        # The other one of that file, and the one that nobody knows which test notices.
        self.assertIn("Another 2 are about the same files or tests", said)
        # Taken out, or with the whole file.
        self.assertEqual(chosen("without", {a: tests("second")})[2], ["one"])
        self.assertEqual(chosen("both", {a: tests("second", change=" // Weaker.")})[2], ["one", "two"])
        self.assertEqual(chosen("gone", {}, [a])[2], ["one", "two"])
        self.assertEqual(chosen("inner", {inside: tests("inner", change="2;")})[2], ["inside"])
        # And when it's none of them, it says so where people read.
        code, said, names = chosen("other", {inside: tests("inner", "new")})
        self.assertEqual((code != 0, names), (True, []))
        for text in [said, (self.folder / "GITHUB_STEP_SUMMARY").read_text()]:
            self.assertIn("no test that noticed one", text)

    def test_chooses_the_others_that_the_same_test_notices(self):
        def text(change=""):
            return "\n".join(f"line {number}." + (change if number == 100 else "") for number in range(1, 201))

        ways = {
            "near": ("code.txt", "line 100.", ["--test", "a"]),
            "far, the same test": ("code.txt", "line 1.", ["--test", "a", "part"]),
            "another file, the same test": ("more.txt", "line 1.", ["--test", "a"]),
            "the same name in another suite": ("more.txt", "line 2.", ["--test", "b"]),
            "another test": ("more.txt", "line 3.", ["--test", "a"]),
            "nobody knows": ("more.txt", "line 4.", ["--test", "a"]),
            "the test of the new one": ("more.txt", "line 5.", ["--test", "c"]),
        }
        entries = [(name, file, line, "x", way) for name, (file, line, way) in ways.items()]
        caught = {name: "it_notices" for name in ways if name not in ("another test", "nobody knows")}
        caught.update({"another test": "another", "new": "it_notices"})

        def write(branch, entries, change=""):
            self.commit(branch, entries, {"code.txt": text(change), "more.txt": text()})
            # The one above takes this file out.
            (self.repository / "servidor" / "sabotages-caught.json").write_text(json.dumps(caught))
            self.git("add", "servidor")
            self.git("commit", "-q", "-m", "test: change")
            self.git("update-ref", f"refs/remotes/origin/{branch}", "HEAD")

        write("main", entries)

        def chosen(branch, more, change):
            write(branch, [*entries, *more], change)
            code, said, _, jobs = self.plan(branch)
            self.git("checkout", "-q", "main")
            self.assertEqual(code, 0, said)
            return said, sorted(name for job in jobs for name in job["names"])

        said, names = chosen("code", [], " changed")
        self.assertEqual(names, sorted(["near", "far, the same test", "another file, the same test"]))
        self.assertIn("2 are there because their test also notices one about the code that changes", said)
        # Also from one that the branch adds, and that is already in the file.
        said, names = chosen("entry", [("new", "more.txt", "line 6.", "x", ["--test", "c"])], "")
        self.assertEqual(names, ["new", "the test of the new one"])

    def test_leaves_out_the_ones_that_matter_least(self):
        def text(change=""):
            return "\n".join(f"line {number}." + (change if number == 100 else "") for number in range(1, 201))

        def notices(change=""):
            return f"#[test]\nfn weaker() {{\n    1;{change}\n}}\n"

        code = [(f"at {at}", "code.txt", f"line {at}.", "x", ["--lib"]) for at in range(1, 201)]
        others = [(f"beside {at}", "more.txt", f"line {at}.", "x", ["--lib"]) for at in range(1, 6)]
        # This one is also further than the others, and is there because of its test.
        weaker = [("weaker", "more.txt", "line 9.", "x", ["--test", "a"]), ("at 70, weaker", *code[69][1:4], ["--test", "a"])]
        caught = {"at 100": "same", **{entry[0]: "same" for entry in others}, **{entry[0]: "weaker" for entry in weaker}}
        new = [(f"new {at}", "more.txt", "line 8.", "x", []) for at in range(140)]
        for branch, more, change in [("main", [], ""), ("many", new, " changed")]:
            (self.repository / "servidor" / "tests").mkdir(parents=True, exist_ok=True)
            self.commit(branch, [*code, *others, *weaker, *more], {"code.txt": text(change), "more.txt": text()})
            (self.repository / "servidor" / "tests").mkdir(parents=True, exist_ok=True)
            (self.repository / "servidor" / "tests" / "a.rs").write_text(notices(change and " // Weaker."))
            (self.repository / "servidor" / "sabotages-caught.json").write_text(json.dumps(caught))
            self.git("add", "servidor")
            self.git("commit", "-q", "-m", "test: change")
            self.git("update-ref", f"refs/remotes/origin/{branch}", "HEAD")
        code, said, _, jobs = self.plan("many")
        ran = {name for job in jobs for name in job["names"]}
        self.assertEqual((code, len(ran)), (0, 200), said)
        first = {*(entry[0] for entry in [*new, *weaker]), *(f"at {at}" for at in range(80, 121))}
        self.assertLess(first, ran)
        further = {f"at {at}" for at in [*range(60, 80), *range(121, 141)]}
        self.assertLess(ran - first, further)
        [out] = re.findall(r"(?m)^Left out: (.*)$", said)
        self.assertEqual(set(out.split("; ")), (further | {entry[0] for entry in others}) - ran)
        # What it says is what someone can ask for.
        _, said, _, jobs = self.plan("many", out)
        self.assertLessEqual(set(out.split("; ")), {name for job in jobs for name in job["names"]}, said)

    def test_counts_the_ones_that_use_a_helper_that_the_branch_changes(self):
        test = "#[test]\nfn {}() {{\n    1;\n}}\n"
        inside = "struct One;\n\nstruct Two;\n\nfn code() {}\n\n#[cfg(test)]\nmod tests {\n    fn helper() {}\n\n    #[test]\n    fn it() {}\n}\n"
        files = {
            "servidor/tests/a.rs": "mod common;\nuse common::{one};\n\n"
            + "fn helper() {\n    1;\n}\n\n"
            + test.format("first"),
            "servidor/tests/b.rs": "mod common;\n\n" + test.format("second"),
            "servidor/tests/common/mod.rs": "pub fn one() {\n    // Why.\n    1;\n    3;\n}\n",
            # Another package takes them by their path, in both kinds of tests.
            "servidor/http/src/tests.rs": '#[path = "../../tests/common/mod.rs"]\nmod common;\n',
            "servidor/http/tests/program.rs": '#[path = "../../tests/common/mod.rs"]\nmod common;\n',
            "servidor/src/more.rs": inside,
            "servidor/src/tests/some.rs": "fn helper() {\n    1;\n}\n",
        }
        ways = {"a": ["--test", "a"], "b": ["--test", "b"], "lib": ["--lib"], "lib too": ["-p", "x", "--lib"]}
        ways["another package"] = ["--test", "program"]
        entries = [(name, "code.txt", "good", "noticed", way) for name, way in ways.items()]

        def write(branch, changed):
            self.git("checkout", "-q", "main")
            if branch != "main":
                self.git("checkout", "-q", "-b", branch)
            for name, text in changed.items():
                file = self.repository / name
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_bytes(text if isinstance(text, bytes) else text.encode())
            self.git("add", "servidor")
            self.git("commit", "-q", "-m", "test: change")
            self.git("update-ref", f"refs/remotes/origin/{branch}", "HEAD")
            return self.plan(branch) if branch != "main" else None

        self.commit("main", entries)
        write("main", files)
        a, common = files["servidor/tests/a.rs"], files["servidor/tests/common/mod.rs"]
        cases = [
            ("of every suite", {"servidor/tests/common/mod.rs": common.replace("1", "2")}, 5, True),
            ("taken out", {"servidor/tests/common/mod.rs": "\n"}, 5, True),
            ("one line more", {"servidor/tests/common/mod.rs": common.replace("1;", "1;\n    2;")}, 5, True),
            ("a line after a comment", {"servidor/tests/common/mod.rs": common.replace("    1;\n", "")}, 5, True),
            ("a comment", {"servidor/tests/common/mod.rs": common.replace("    // Why.\n", "")}, 0, False),
            ("of one suite", {"servidor/tests/a.rs": a.replace("1;", "2;", 1)}, 1, True),
            ("inside of a file", {"servidor/src/more.rs": inside.replace("helper() {}", "helper() { 1; }")}, 2, True),
            ("in their own file", {"servidor/src/tests/some.rs": "fn helper() {\n    2;\n}\n"}, 2, True),
            # Only what it brings, or a test, or the code.
            ("a use", {"servidor/tests/a.rs": a.replace("{one}", "{\n    one,\n    two,\n}")}, 1, False),
            ("a test", {"servidor/tests/a.rs": a + test.format("third")}, 1, False),
            ("the code", {"servidor/src/more.rs": inside.replace("code() {}", "code() { 1; }")}, 0, False),
            # Any bytes, which git still shows as text.
            ("not UTF-8", {"servidor/tests/common/mod.rs": b"// \xe9\n" + common[:-2].encode() + b"2;}\n"}, 5, True),
        ]
        for number, (title, changed, count, helper) in enumerate(cases):
            with self.subTest(title):
                code, said, _, jobs = write(f"helper-{number}", changed)
                self.assertNotIn("Traceback", said)
                self.assertEqual((code != 0, jobs), (True, []), said)
                for text in [said, (self.folder / "GITHUB_STEP_SUMMARY").read_text()]:
                    self.assertEqual(f"There are {count} about the same files or tests" in text, count > 0, text)
                    self.assertEqual("a helper that many tests use: ask for whole_files" in text, helper, text)
        # The same when there is something to run, up to the last job.
        entries.append(self.new)
        file = self.repository / "servidor" / "sabotages.py"
        list_of = f"PACKAGES = []\nSABOTAGES = {entries!r}\n"
        name = str(file.relative_to(self.repository))
        changed = {"servidor/tests/common/mod.rs": common.replace("1", "2"), name: list_of}
        code, said, _, jobs = write("both", changed)
        self.assertEqual((code, jobs), (0, [{"number": 1, "names": [self.new[0]]}]), said)
        self.assertIn("Another 5 are about the same files or tests", said)
        written = dict(line.split("=", 1) for line in (self.folder / "GITHUB_OUTPUT").read_text().splitlines())
        self.assertIn("changes a helper that many tests use", self.report(jobs, written["left"])[1].splitlines()[-1])
        _, said, _, jobs = self.plan("both", whole_files="true")
        everyone = [name for job in jobs for name in job["names"]]
        self.assertEqual(sorted(everyone), sorted([*ways, self.new[0]]), said)

    def test_a_branch_can_take_a_file_out(self):
        self.commit("main", [("old 1", "gone.txt", "good", "noticed", ["--lib"])], {"gone.txt": "good"})
        self.git("checkout", "-q", "-b", "without")
        self.git("rm", "-q", "gone.txt")
        self.git("commit", "-q", "-m", "test: change")
        self.git("update-ref", "refs/remotes/origin/without", "HEAD")
        code, said, _, jobs = self.plan("without")
        self.assertEqual((code, jobs), (0, [{"number": 1, "names": ["old 1"]}]), said)
        self.assertNotIn("Traceback", said)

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
            self.assertRegex(text, r"(?m)^Left out.*: it 200; it 201; it 202$")
        # The last job says it too, next to how many were caught.
        written = dict(line.split("=", 1) for line in (self.folder / "GITHUB_OUTPUT").read_text().splitlines())
        said = self.report(jobs[:1], written["left"])[1]
        for text in [said.splitlines()[-1], (self.folder / "GITHUB_STEP_SUMMARY").read_text().splitlines()[0]]:
            self.assertRegex(text, r"0 of 25 caught, in \w+\. 3 were left out")
        self.assertIn("LEFT: ${{ needs.plan.outputs.left }}", ON_REQUEST)
        self.assertIn("left: ${{ steps.plan.outputs.left }}", ON_REQUEST)

    def test_runs_a_job_and_says_what_happened_in_one_table(self):
        _, _, _, jobs = self.plan("one")
        work = self.folder / "work"
        shutil.copytree(self.repository, work / "tools")
        # The code of the branch, which doesn't have the programs.
        entries = [(name, "code.txt", "good", "not noticed", ["--lib"]) for name in ["old 1", "old 10"]]
        make(work / "code", [*entries, self.new])
        code, said = self.own(jobs[0], work)
        # One waits for the other tests, and that isn't a reason to repeat this job.
        self.assertEqual(code, 0, said)
        # Nor for anyone to think that it escaped.
        self.assertNotIn("old 1", said)
        self.assertIn("1 wait for all the tests", said)
        self.assertFalse(list(self.folder.glob("**/hacked")))
        # Not the other one, whose name starts in the same way.
        [file] = (work / "results").iterdir()
        self.assertEqual(set(json.loads(file.read_text())), set(jobs[0]["names"]))
        # Where the other action puts it, for the jobs after this one.
        self.artifact(work, "results-1-1")
        # A job that stopped before its first result.
        jobs.append({"number": 2, "names": ["the last"]})
        numbers, said, page = self.first(jobs)
        self.assertEqual(numbers, [1])
        self.assertEqual(said, page)
        self.assertIn(f"**1 of 3 caught so far, in {self.wanted}**", page)
        self.assertIn("\n1 not yet: their own tests didn't notice them", page)
        # A machine that failed says nothing, neither that it's caught nor that it isn't.
        self.assertIn("\n1 have to run again: the machine failed", page)
        for name in ["old 1", "touch hacked", "the last"]:
            self.assertNotIn(name, page)
        # Whoever looks before the end still has no answer about that one.
        code, said = self.report(jobs)
        self.assertNotEqual(code, 0)
        self.assertIn("old 1: NO ANSWER YET", said)
        self.assertIn("1 of 3 caught", said)
        self.assertIn("2 have to run again", said)
        code, said = self.rest(1, work)
        self.assertEqual(code, 0, said)
        self.assertIn("old 1: *** NOT CAUGHT ***", said)
        self.artifact(work, "results-all-1-1")
        code, said = self.report(jobs)
        self.assertNotEqual(code, 0)
        self.assertIn(f"1 of 3 caught, in {self.wanted}. 1 have to run again. To repeat only", said)
        self.assertIn("gh run rerun 123 --failed", said.splitlines()[-1])
        table = (self.folder / "GITHUB_STEP_SUMMARY").read_text()
        self.assertRegex(table, r"\| old 1 \| \*\*\*\*\* NOT CAUGHT")
        self.assertRegex(table, r"\| the last \| \*\*NO RESULT")
        self.assertRegex(table, r"\| new; touch hacked \\\| &lt;b&gt; \| caught \| it_works \| \d+ \|")
        only_one = [{"names": [self.new[0]]}]
        code, said = self.report(only_one)
        self.assertEqual(code, 0, said)
        self.assertNotIn("run again", said)
        # In a file that ends too soon, before or after the other.
        for name in [f"{self.wanted}-0.json", f"{self.wanted}-2.json"]:
            other = self.repository / "results" / name
            other.write_text('{"new')
            code, said = self.report(only_one)
            self.assertNotEqual(code, 0)
            self.assertIn(f"1 of 1 caught, in {self.wanted}. Could not read {name}", said)
            other.unlink()

    def own(self, job, work):
        """The first job of each one, where the other actions put the programs and the code of the branch."""
        return self.step("sabotage_branch.py own", work, JOB=json.dumps(job), NUMBER="1", COMMIT=self.wanted)

    def artifact(self, work, name):
        """Moves the results of a job to where the ones after it find them."""
        shutil.move(work / "results", self.repository / "results" / name)

    def first(self, jobs):
        """Which jobs come next, and what this one says in the log and in the page of the run."""
        code, said = self.step("sabotage_branch.py first", self.repository, JOBS=json.dumps(jobs), COMMIT=self.wanted)
        self.assertEqual(code, 0, said)
        [line] = (self.folder / "GITHUB_OUTPUT").read_text().splitlines()
        return json.loads(line.partition("rest=")[2]), said, (self.folder / "GITHUB_STEP_SUMMARY").read_text()

    def rest(self, number, work):
        """One of the jobs that run all the tests, with what it takes from the others."""
        for folder in ["before", "waiting"]:
            shutil.rmtree(work / folder, ignore_errors=True)
        shutil.copytree(self.repository / "results", work / "before")
        (work / "waiting").mkdir()
        shutil.copy(self.repository / "waiting.json", work / "waiting")
        return self.step("sabotage_branch.py rest", work, NUMBER=str(number), COMMIT=self.wanted)

    def test_only_the_ones_that_wait_run_all_the_tests(self):
        work = self.folder / "work"
        shutil.copytree(self.repository, work / "tools")
        # The tests of the first two aren't the ones that notice them, and nothing notices the third.
        entries = [(name, "code.txt", "good", "noticed", ["another_test"]) for name in ["one", "two"]]
        entries += [("three", "code.txt", "good", "not noticed", ["--lib"]), ("four", "code.txt", "good", "noticed", ["--lib"])]
        make(work / "code", [*entries, ("five", "code.txt", "good", "no Postgres", ["--lib"])])
        jobs = [{"number": 1, "names": ["one", "two", "three", "four", "five"]}]
        code, said = self.own(jobs[0], work)
        self.assertNotEqual(code, 0)
        self.assertIn("1 of 5 have to run again", said)
        self.artifact(work, "results-1-1")
        # One machine for each, so that none waits for another.
        numbers, _, page = self.first(jobs)
        self.assertEqual(numbers, [1, 2, 3])
        self.assertIn("**1 of 5 caught so far", page)
        self.assertIn("\n3 not yet", page)
        self.assertIn("\n1 have to run again", page)
        code, said = self.rest(2, work)
        self.assertEqual(code, 0, said)
        self.assertIn("two: caught by it_works. But it isn't noticed by what the entry says", said)
        self.assertNotIn("one:", said)
        self.artifact(work, "results-all-2-1")
        # The first one still has its own, whatever ended in the meantime.
        code, said = self.rest(1, work)
        self.assertIn("one: caught by", said)
        self.artifact(work, "results-all-1-1")
        # Someone repeats it, and there is nothing to do.
        code, said = self.rest(1, work)
        self.assertEqual((code, said), (0, ""))
        # The machine of the third one stopped.
        code, said = self.report(jobs)
        self.assertIn("3 of 5 caught", said)
        self.assertIn("three: NO ANSWER YET, with all the tests: their job stopped before", said)
        self.assertIn("2 have to run again", said)
        # Or something was already wrong before breaking anything, and repeating it doesn't help.
        fails = "THE TESTS ALREADY FAIL WITHOUT IT: it_waits\nthe reason"
        self.keep("results-all-3-1", self.wanted, {"three": {"result": fails, "seconds": 1}}, "all-3")
        code, said = self.report(jobs)
        self.assertIn("three: NO ANSWER YET, with all the tests: THE TESTS ALREADY FAIL WITHOUT IT: it_waits\n", said)
        self.assertIn("3 of 5 caught", said)
        self.assertIn("2 have to run again", said)
        # In the next attempt, only what has no answer comes back.
        self.keep("results-1-2", self.wanted, {"five": {"result": "caught by it_works", "seconds": 1}})
        numbers, _, page = self.first(jobs)
        self.assertEqual(numbers, [1])
        self.assertIn("**4 of 5 caught so far", page)
        shutil.rmtree(work / "results", ignore_errors=True)
        code, said = self.rest(1, work)
        self.assertIn("three: *** NOT CAUGHT ***", said)
        self.artifact(work, "results-all-1-2")
        code, said = self.report(jobs)
        self.assertNotEqual(code, 0)
        self.assertIn("4 of 5 caught", said)
        self.assertNotIn("run again", said)

    def test_one_without_tests_of_its_own_waits(self):
        """Its own tests are all of them, and those are for the other jobs."""
        work = self.folder / "work"
        shutil.copytree(self.repository, work / "tools")
        make(work / "code", [("it", "code.txt", "good", "noticed", [])])
        code, said = self.own({"names": ["it"]}, work)
        self.assertEqual(code, 0, said)
        self.assertIn("1 wait for all the tests", said)

    def test_when_nothing_waits_there_is_only_the_table(self):
        caught = {"result": "caught by it", "seconds": 1}
        self.keep("results-1-1", self.wanted, {"it": caught})
        numbers, said, page = self.first([{"number": 1, "names": ["it"]}])
        self.assertEqual((numbers, page), ([], ""))
        self.assertIn("1 of 1 caught", said)
        # And then no machine starts.
        conditions = re.findall(r"^    if: (.*)$", ON_REQUEST, re.MULTILINE)
        rest = "needs.first.result == 'success' && needs.first.outputs.rest != '[]'"
        # One that failed in the first jobs doesn't leave these without running, and the last one always says something.
        # GitHub lets a job with `always()` go on after someone cancels the run, so only that one has it.
        self.assertEqual(conditions, [
            "${{ !cancelled() && needs.plan.result == 'success' }}",
            f"${{{{ !cancelled() && {rest} }}}}",
            "always() && needs.plan.result == 'success'",
        ])
        self.assertIn("    needs: [plan, run, first, rest]\n", ON_REQUEST)

    def report(self, jobs, left=""):
        asked = {"JOBS": json.dumps(jobs), "COMMIT": self.wanted, "LEFT": left, "GITHUB_RUN_ID": "123"}
        return self.step("sabotage_branch.py report", self.repository, **asked)

    def test_joins_the_attempts_without_forgetting_one_that_escaped(self):
        missed, busy, waits = sabotage.NOT_CAUGHT, "POSTGRES DID NOT START, try fewer workers", sabotage.WAITS
        cases = [
            (["caught by it"], "1 of 1 caught", True),
            ([missed, "caught by it"], "0 of 1 caught", False),
            (["caught by it", missed], "0 of 1 caught", False),
            ([missed, "DOES NOT COMPILE"], "NOT CAUGHT", False),
            (["DOES NOT COMPILE", missed], "NOT CAUGHT", False),
            ([missed, busy], "NOT CAUGHT", False),
            (["HUNG for 300 s", "caught by it"], "HUNG", False),
            # What was only the machine is gone once it runs well.
            ([busy, "caught by it"], "1 of 1 caught", True),
            (["caught by it", busy], "1 of 1 caught", True),
            ([busy], "1 have to run again", False),
            # What its own tests didn't notice isn't an answer, until all of them run.
            ([waits], "NO ANSWER YET", False),
            ([waits, busy], "1 have to run again", False),
            ([waits, "caught by it"], "1 of 1 caught", True),
            ([waits, missed], "NOT CAUGHT", False),
            ([waits, "HUNG for 300 s"], "HUNG", False),
        ]
        jobs = [{"number": 1, "names": ["it"]}]
        for attempts, expected, passes in cases:
            with self.subTest(attempts):
                folder = self.repository / "results"
                shutil.rmtree(folder, ignore_errors=True)
                for attempt, result in enumerate(attempts, 1):
                    self.keep(f"results-1-{attempt}", self.wanted, {"it": {"result": result, "seconds": 1}})
                code, said = self.report(jobs)
                self.assertIn(expected, said)
                self.assertEqual(code == 0, passes, said)

    def keep(self, artifact, commit, results, number=1):
        """Writes the results of a job where the other action puts them."""
        folder = self.repository / "results" / artifact
        folder.mkdir(parents=True)
        (folder / f"{commit}-{number}.json").write_text(json.dumps(results))

    def test_what_was_found_in_another_commit_does_not_count(self):
        """Someone repeats everything, and the branch isn't where it was."""
        jobs = [{"number": 1, "names": ["it", "other"]}]
        caught = {"result": "caught by it", "seconds": 1}
        self.keep("results-1-1", self.git("rev-parse", "main"), {"it": caught, "other": caught})
        self.keep("results-1-2", self.wanted, {"it": caught})
        code, said = self.report(jobs)
        self.assertNotEqual(code, 0)
        self.assertIn("other: NO RESULT", said)
        self.assertIn(f"1 of 2 caught, in {self.wanted}. 1 have to run again", said)
        # The names come from the workflow.
        self.assertIn('own "results/$COMMIT-$NUMBER.json"', ON_REQUEST)
        self.assertIn('"results/$COMMIT-all-$NUMBER.json"', ON_REQUEST)
        self.assertEqual(ON_REQUEST.count("COMMIT: ${{ needs.plan.outputs.commit }}"), 4)
        self.assertIn("name: results-${{ matrix.job.number }}-${{ github.run_attempt }}\n", ON_REQUEST)
        self.assertIn("name: results-all-${{ matrix.number }}-${{ github.run_attempt }}\n", ON_REQUEST)

    def test_a_job_fails_when_it_has_to_be_repeated(self):
        work = self.folder / "work"
        shutil.copytree(self.repository, work / "tools")
        # The second one doesn't apply, and then none of them runs.
        entries = [("old 1", "code.txt", "good", "noticed", []), ("old 2", "code.txt", "nowhere", "noticed", [])]
        make(work / "code", entries)
        job = json.dumps({"names": ["old 1", "old 2"]})
        code, said = self.step("sabotage_branch.py own", work, JOB=job, NUMBER="1", COMMIT=self.wanted)
        self.assertNotEqual(code, 0)
        self.assertIn("2 of 2 have to run again", said)
        # What the other program says when the machine was the problem, or when it was the protection.
        program = (SCRIPTS / "sabotage.py").read_text()
        for start in sabotage_branch.PASSING:
            self.assertIn(json.dumps(start)[1:-1], program)
            self.assertFalse(sabotage_branch.says_something({"result": f"{start} and more"}))
        for result in ["caught by it", "*** NOT CAUGHT ***", "DOES NOT COMPILE", "HUNG for 300 s"]:
            self.assertTrue(sabotage_branch.says_something({"result": result}))

    def test_says_when_the_tests_of_an_entry_are_not_the_ones_that_notice(self):
        entries = [(name, "code.txt", "good", "noticed", [name]) for name in ["no_such_test", "another_test"]]
        make(self.folder / "work" / "code", entries)
        # A list without packages, as in an old branch.
        file = self.folder / "work" / "code" / "servidor" / "sabotages.py"
        file.write_text(file.read_text().replace("PACKAGES = []\n", ""))
        shutil.copytree(self.repository, self.folder / "work" / "tools")
        names = [entry[0] for entry in entries]
        command = ["tools/scripts/sabotage.py", "--workers", "1", "--exactly", *names]
        root = {**self.environment, "SABOTAGE_ROOT": str(self.folder / "work" / "code")}
        done = subprocess.run(command, cwd=self.folder / "work", env=root, stdout=subprocess.PIPE, text=True, timeout=2 * LONG)
        code, said = done.returncode, done.stdout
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
