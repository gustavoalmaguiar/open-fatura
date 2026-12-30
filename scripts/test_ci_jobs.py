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
from tempfile import TemporaryDirectory
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.dont_write_bytecode = True

import ci_jobs  # noqa: E402

# The one that no other waits for. GitHub shows it by itself.
ALONE = ["browser"]
WORKFLOWS = {file.name: file.read_text() for file in (HERE.parent / ".github" / "workflows").glob("*.y*ml")}
WORKFLOW = WORKFLOWS["motor.yml"]
# What can start each one. For what `main` requires, GitHub counts `push`, `pull_request`, `pull_request_review`,
# `pull_request_target`, `deployment` and `deployment_status`, and leaves out what someone starts by hand:
# https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/troubleshooting-required-status-checks
# Only `pull_request` tests the branch merged with `main`. Another event here has to keep that true.
EVENTS = {
    "by-hand.yml": ["workflow_dispatch"],
    "codeql.yml": ["pull_request", "push", "schedule"],
    "install-guide.yml": ["pull_request", "push"],
    "motor.yml": ["pull_request", "push", "workflow_call"],
    "other-browsers.yml": ["schedule", "workflow_dispatch"],
    "repository.yml": ["pull_request", "push"],
    "sabotage-branch.yml": ["workflow_dispatch"],
    "sabotages.yml": ["schedule", "workflow_dispatch"],
    "screens.yml": ["pull_request", "push", "workflow_call"],
}
# The only `push` that there can be.
MAIN = "    branches: [main]"
# The names of their jobs, which can't be the ones of a job of a pull request.
WITHOUT_A_PULL_REQUEST = {
    "by-hand.yml": ["By hand", "By hand, the screens"],
    "other-browsers.yml": ["The journeys in another browser"],
    "sabotage-branch.yml": [
        "Choose them",
        "Break them (${{ matrix.job.number }})",
        "Say how many are caught",
        "Run all the tests (${{ matrix.number }})",
        "Say what happened",
    ],
    "sabotages.yml": ["One part of the sabotages"],
}


def verdict(needs, of="verdict", attempt="1", page=os.devnull):
    """As the job `Tests` runs it, or the job `Screens`."""
    # These tests also run in GitHub, and not always at the first attempt.
    run = {"GITHUB_RUN_ATTEMPT": attempt, "GITHUB_STEP_SUMMARY": str(page)}
    return subprocess.run(
        [HERE / "ci_jobs.py", of],
        env={**os.environ, **run, "NEEDS": json.dumps(needs)},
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


class Screens(unittest.TestCase):
    """The journeys in a browser, in screens.yml."""

    def needs(self, files='["a"]', changes="success", build="success", journeys="success"):
        results = {"build": {"result": build, "outputs": {}}, "journeys": {"result": journeys, "outputs": {}}}
        return {"changes": {"result": changes, "outputs": {"files": files} if files else {}}, **results}

    def test_passes_if_all_passed_or_if_nothing_had_to_run(self):
        done = verdict(self.needs(), "screens")
        self.assertEqual((done.returncode, done.stdout), (0, "Every journey passed\n"))
        done = verdict(self.needs("[]", build="skipped", journeys="skipped"), "screens")
        self.assertEqual((done.returncode, done.stdout), (0, "Nothing that changed can break a screen\n"))

    def test_fails_if_one_did_not_pass_or_was_skipped_for_another_reason(self):
        for name in ["changes", "build", "journeys"]:
            for result in ["failure", "cancelled", "skipped", "", None, "new"]:
                with self.subTest(name=name, result=result):
                    done = verdict(self.needs(**{name: result}), "screens")
                    self.assertEqual(done.returncode, 1)
                    self.assertIn(f"{name}: {result}", done.stdout)
        # When the first one fails, GitHub skips the others.
        for needs in [
            self.needs(None, changes="failure", build="skipped", journeys="skipped"),
            self.needs(None, build="skipped", journeys="skipped"),
            self.needs("[]", changes="failure", build="skipped", journeys="skipped"),
            self.needs("[]"),
            {**self.needs(), "new": {"result": "success"}},
            {name: job for name, job in self.needs().items() if name != "journeys"},
            {},
        ]:
            with self.subTest(needs):
                self.assertEqual(verdict(needs, "screens").returncode, 1)

    def test_every_file_of_journeys_runs_here_and_in_a_computer(self):
        browser = HERE.parent / "web" / "browser"
        # Whatever is there, or one with another ending, or in a folder, would be left out without anyone knowing.
        everything = {str(file.relative_to(browser)) for file in browser.rglob("*") if file.is_file()}
        known = [f"{name}.ts" for name in [*ci_jobs.journeys(), *ci_jobs.SHARED]]
        self.assertEqual({name for name in everything if not name.endswith(".test.ts")}, set(known))
        self.assertEqual(len(known), len(set(known)))
        commands = json.loads((HERE.parent / "web" / "package.json").read_text())["scripts"]
        asked = {name: re.findall(r"browser/([\w-]+)\.ts", commands[name]) for name in ["journey", "first-invoice"]}
        self.assertEqual(asked["first-invoice"], ci_jobs.EMPTY)
        self.assertEqual(sorted(asked["journey"] + ci_jobs.EMPTY), sorted(ci_jobs.journeys()))

    def test_runs_all_of_them_unless_nothing_can_break_a_screen(self):
        every = ci_jobs.journeys()
        for event in ["pull_request", "push"]:
            for files, expected in [
                (["docs/contrato.md", "README.md", "LICENSE", ".github/workflows/motor.yml"], []),
                (["docs/contrato.md", "web/src/list.tsx"], every),
                (["servidor/src/issue.rs"], every),
                (["Cargo.lock"], every),
                ([".github/workflows/screens.yml"], every),
                # Nobody knows yet what this is, or a text there may be for the program.
                (["a-new-folder/file"], every),
                (["servidor/http/README.md"], every),
                # Nobody knows what changed.
                ([], every),
                (None, every),
            ]:
                with self.subTest(event, files=files), mock.patch.object(ci_jobs, "changed", return_value=files):
                    self.assertEqual(ci_jobs.journeys_to_run(event), expected)
        # By hand, the commit before is only the last one of the branch.
        with mock.patch.object(ci_jobs, "changed", return_value=["README.md"]):
            self.assertEqual(ci_jobs.journeys_to_run("workflow_dispatch"), every)

    def test_having_no_journeys_is_never_having_nothing_to_run(self):
        """As when someone gives another name to their folder."""
        with TemporaryDirectory() as folder, mock.patch.object(ci_jobs, "ROOT", Path(folder)):
            for files in [["web/journeys/companies.ts"], None]:
                with mock.patch.object(ci_jobs, "changed", return_value=files):
                    with self.assertRaisesRegex(SystemExit, "no journeys in web/browser"):
                        ci_jobs.journeys_to_run("pull_request")
        # Without the `pipefail` of this shell, what comes after the `|` would hide it.
        look = "      - id: look\n        shell: bash\n        run: scripts/ci_jobs.py journeys | tee \"$GITHUB_OUTPUT\"\n"
        self.assertIn(look, WORKFLOWS["screens.yml"])

    def test_says_when_it_is_not_the_first_time(self):
        for attempt, expected in [("1", False), ("2", True), ("3", True)]:
            with self.subTest(attempt), TemporaryDirectory() as folder:
                page = Path(folder, "page")
                done = verdict(self.needs(), "screens", attempt, page)
                self.assertEqual(done.returncode, 0)
                self.assertEqual(f"::warning title=Attempt {attempt}::" in done.stdout, expected, done.stdout)
                self.assertEqual(page.exists() and f"attempt {attempt}" in page.read_text(), expected)

    def test_a_new_commit_only_stops_the_same_pull_request(self):
        """In `main` each commit keeps its result, because no other run has the same number."""
        lines = [
            "concurrency:",
            "  group: screens-${{ github.event_name == 'pull_request' && github.event.number || github.run_id }}",
            "  cancel-in-progress: true",
        ]
        self.assertIn("\n".join(["", *lines, ""]), WORKFLOWS["screens.yml"])

    def test_what_changed_is_what_the_merge_brought(self):
        with TemporaryDirectory() as folder:
            config = {"user.name": "T", "user.email": "t@example.com", "commit.gpgsign": "false"}
            options = [part for name, value in config.items() for part in ("-c", f"{name}={value}")]

            def git(*arguments):
                subprocess.run(["git", "-C", folder, *options, *arguments], check=True, stdout=subprocess.DEVNULL)

            def commit(name):
                Path(folder, name).write_text(name)
                git("add", "-A")
                git("commit", "-q", "-m", name)

            git("init", "-q", "-b", "main")
            commit("first")
            with mock.patch.object(ci_jobs, "ROOT", Path(folder)):
                # There is nothing before it.
                with contextlib.redirect_stderr(io.StringIO()):
                    self.assertIsNone(ci_jobs.changed())
                git("switch", "-q", "-c", "topic")
                commit("one")
                commit("é dois")
                git("switch", "-q", "main")
                commit("of someone else")
                git("merge", "-q", "--no-ff", "--no-edit", "topic")
                self.assertEqual(ci_jobs.changed(), ["one", "é dois"])

    def test_the_program_runs_one_file_with_a_server_of_its_own(self):
        with mock.patch.object(ci_jobs.subprocess, "run") as run:
            run.return_value.returncode = 7
            self.assertEqual(ci_jobs.main(["journey", "companies"]), 7)
            self.assertEqual(ci_jobs.main(["journey", "first-invoice"]), 7)
            # One that isn't there would pass without running anything.
            self.assertEqual(ci_jobs.main(["journey", "nothing"]), ci_jobs.__doc__)
        node = ["node", "--test", "--test-concurrency=1", "--test-reporter=spec"]
        self.assertEqual(
            [call.args[0] for call in run.call_args_list],
            [
                ["scripts/try-screens.py", "--built", "--", *node, "web/browser/companies.ts"],
                ["scripts/try-screens.py", "--built", "--empty", "--", *node, "web/browser/first-invoice.ts"],
            ],
        )

    def test_a_night_runs_every_file_in_one_browser_and_the_next_one_in_the_other(self):
        self.assertEqual([ci_jobs.browser_of(turn) for turn in ("1", "2", "3")], ["webkit", "firefox", "webkit"])
        for turn, browser, https in [("4", "firefox", []), ("5", "webkit", ["--https"])]:
            with TemporaryDirectory() as folder, mock.patch.object(ci_jobs.subprocess, "run") as run:
                page = Path(folder) / "page"
                # The second one fails and the third one hangs. The others still run, and the night fails.
                run.side_effect = [mock.Mock(returncode=code) for code in [0, 1, 124, *[0] * (len(ci_jobs.journeys()) - 3)]]
                asked = {"GITHUB_STEP_SUMMARY": str(page), "OPEN_FATURA_FAILED": "/failed"}
                with mock.patch.dict(os.environ, asked), contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(ci_jobs.main(["night", turn]), 1)
                names = ci_jobs.journeys()
                self.assertEqual([call.args[0][-1] for call in run.call_args_list], [f"web/browser/{name}.ts" for name in names])
                for call, name in zip(run.call_args_list, names):
                    empty = ["--empty"] if name in ci_jobs.EMPTY else []
                    self.assertEqual(call.args[0][:2], ["timeout", ci_jobs.LONGEST])
                    self.assertEqual(call.args[0][2 : call.args[0].index("--")], ["scripts/try-screens.py", "--built", *empty, *https])
                    self.assertEqual(call.kwargs["env"]["OPEN_FATURA_BROWSER"], browser)
                    self.assertEqual(call.kwargs["env"]["OPEN_FATURA_FAILED"], f"/failed/{name}")
                said = page.read_text()
                for line in [browser, f"- {names[0]}: passed", f"- {names[1]}: FAILED", f"- {names[2]}: took too long"]:
                    self.assertIn(line, said)
        with mock.patch.object(ci_jobs.subprocess, "run", return_value=mock.Mock(returncode=0)):
            with mock.patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": os.devnull}), contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(ci_jobs.main(["night", "6"]), 0)
        # Without a number nobody knows whose night it is.
        self.assertEqual(ci_jobs.main(["night", ""]), ci_jobs.__doc__)

    def test_the_night_takes_the_browser_that_it_runs_in_and_has_time_for_all(self):
        text = WORKFLOWS["other-browsers.yml"]
        self.assertNotIn("continue-on-error", text)
        self.assertIn('install --with-deps "$(scripts/ci_jobs.py browser "$TURN")"', text)
        self.assertIn('run: scripts/ci_jobs.py night "$TURN"', text)
        job, step = [int(it) for it in re.findall(r"timeout-minutes: (\d+)", text)]
        # A job without time left ends as cancelled, and not as a failure.
        self.assertGreater(job, step)

    def test_nothing_hides_a_failure(self):
        text = WORKFLOWS["screens.yml"]
        self.assertNotIn("continue-on-error", text)
        # The first one says if there is anything to run, and the others wait for it. The last one always looks.
        conditions = re.findall(r"(?m)^ +(?:- )?if:.*", text)
        self.assertEqual(conditions, ["    if: needs.changes.outputs.files != '[]'", "      - if: failure()", "    if: always()"])
        last = text.split("\n  screens:\n")[1]
        self.assertIn("    name: Screens\n    if: always()\n    needs: [changes, build, journeys]\n", last)
        self.assertIn("NEEDS: ${{ toJSON(needs) }}\n        run: scripts/ci_jobs.py screens\n", last)
        self.assertIn("          # With the commit before, to see what changed.\n          fetch-depth: 2\n", text)


class Events(unittest.TestCase):
    """What can start each workflow. A pull request is tested already merged with `main`, and a branch isn't, but the
    checks of both are on the same commit."""

    def parts(self, text, indent):
        """What is at this level, with what is inside each one. Fails with anything written in another way."""
        found, last = {}, None
        for line in text.splitlines():
            if not line.strip() or line.lstrip().startswith("#"):
                continue
            if line.startswith(" " * (indent + 1)):
                found[last].append(line)
                continue
            name = re.fullmatch(rf" {{{indent}}}([\w-]+):", line)
            self.assertIsNotNone(name, f"write it as the others: {line!r}")
            last = name[1]
            self.assertNotIn(last, found)
            found[last] = []
        return {name: "\n".join(lines) for name, lines in found.items()}

    def section(self, text, name):
        found = re.findall(rf"(?m)^{name}:\n((?: .*\n|\n|#.*\n)+)", text)
        self.assertEqual(len(found), 1, name)
        return self.parts(found[0], 2)

    def test_each_workflow_only_has_the_events_that_someone_thought_about(self):
        events = {file: self.section(text, "on") for file, text in WORKFLOWS.items()}
        self.assertEqual({file: sorted(found) for file, found in events.items()}, EVENTS)
        for file, found in events.items():
            with self.subTest(file):
                # In another branch, or with a tag, GitHub counts it for a pull request with the same commit.
                self.assertEqual(found.get("push", MAIN), MAIN)

    def test_what_starts_without_a_pull_request_has_names_of_its_own(self):
        others = [file for file, events in EVENTS.items() if "pull_request" not in events]
        self.assertEqual(sorted(WITHOUT_A_PULL_REQUEST), others)
        taken = set()
        for file in set(EVENTS).difference(others):
            for job, text in self.section(WORKFLOWS[file], "jobs").items():
                # Without a name, GitHub shows the one of the job in the file.
                names = re.findall(r"(?m)^    name: (.+)$", text) or [job]
                taken.update(name.strip("'\"") for name in names)
        self.assertIn("Tests", taken)
        for file, names in WITHOUT_A_PULL_REQUEST.items():
            with self.subTest(file):
                self.assertEqual(taken.intersection(names), set())
                jobs = self.section(WORKFLOWS[file], "jobs")
                found = [re.findall(r"(?m)^    name: (.+)$", job) for job in jobs.values()]
                self.assertEqual(found, [[name] for name in names])

    def test_by_hand_runs_the_same_with_other_names(self):
        jobs = self.section(WORKFLOWS["by-hand.yml"], "jobs")
        expected = {
            "motor": "    name: By hand\n    uses: ./.github/workflows/motor.yml",
            "screens": "    name: By hand, the screens\n    uses: ./.github/workflows/screens.yml",
        }
        self.assertEqual(jobs, expected)


if __name__ == "__main__":
    unittest.main()
