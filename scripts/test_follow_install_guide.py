#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Tests for follow_install_guide.py, with small guides that change nothing in this machine."""

import contextlib
import io
import os
import re
import signal
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.dont_write_bytecode = True

import follow_install_guide as guide  # noqa: E402

WORKFLOW = HERE.parent / ".github" / "workflows" / "install-guide.yml"
TEXT = guide.GUIDE.read_text()


def small(text):
    """A guide with the text in the first section and nothing of interest in the others."""
    others = "".join(f"\n## {name}\n\nNoutro terminal:\n```sh\ntrue\n```\n" for name in guide.ROUTE[1:])
    return f"# Guide\n\n## {guide.ROUTE[0]}\n\n{textwrap.dedent(text)}\n{others}"


class Reading(unittest.TestCase):
    def test_a_block_has_its_line_section_and_text_before(self):
        text = "# A\n\none\n\n1. two\n\n   ```sh\n   a\n     b\n\n   c\n   ```\n\nthree\n\n```text\nd\n```\n## B\n```sh\ne\n```\n"
        self.assertEqual(
            guide.read_blocks(text),
            [
                guide.Block(7, "sh", "a\n  b\n\nc", "A", "\none\n\n1. two\n"),
                guide.Block(16, "text", "d", "A", "\nthree\n"),
                guide.Block(20, "sh", "e", "B", ""),
            ],
        )

    def test_a_title_inside_a_block_is_not_a_title(self):
        self.assertEqual([each.section for each in guide.read_blocks("# A\n```sh\n# b\n```\n```sh\nc\n```")], ["A", "A"])

    def test_a_block_without_an_end_fails(self):
        with self.assertRaisesRegex(guide.Failed, "line 2"):
            guide.read_blocks("# A\n```sh\ntrue\n")

    def test_no_block_of_the_real_guide_is_left_out(self):
        self.assertEqual(len(guide.read_blocks(TEXT)) * 2, len(re.findall(r"(?m)^ *```", TEXT)))

    def test_a_section_that_changed_its_name_fails(self):
        for name in guide.ROUTE:
            with self.subTest(name=name), self.assertRaisesRegex(guide.Failed, name):
                guide.route(guide.read_blocks(TEXT.replace(f"# {name}\n", "# Other\n")))


class TheRealGuide(unittest.TestCase):
    def setUp(self):
        self.steps = guide.route(guide.read_blocks(TEXT))

    def test_every_block_has_a_way(self):
        self.assertEqual([each.line for each in self.steps if not guide.way(each)], [])

    def test_every_value_to_fill_in_is_known(self):
        found = {place for each in self.steps if guide.way(each) == "type" for place in guide.PLACE.findall(each.text)}
        self.assertEqual(found, set(guide.PLACES))

    def test_the_route_goes_from_the_programs_to_the_invoice(self):
        self.assertIn("sudo apt", self.steps[0].text)
        self.assertIn("> ~/open-fatura-dados/fatura.pdf", self.steps[-1].text)
        text = "\n".join(each.text for each in self.steps)
        for line in [f"git clone {guide.ADDRESS}", *guide.WAITING, *guide.SERVICES]:
            self.assertIn(line, text)

    def test_the_list_shows_every_block(self):
        done = subprocess.run([HERE / "follow_install_guide.py", "--list"], stdout=subprocess.PIPE, text=True)
        self.assertEqual(done.returncode, 0)
        self.assertEqual(len(done.stdout.splitlines()), len(guide.read_blocks(TEXT)))

    def test_the_list_fails_with_a_block_that_nobody_knows(self):
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder) / "guide.md"
            file.write_text(small("```json\n{}\n```"))
            screen = io.StringIO()
            with mock.patch.object(guide, "GUIDE", file), contextlib.redirect_stdout(screen):
                self.assertEqual(guide.main(["--list"]), 1)
            self.assertIn("UNKNOWN", screen.getvalue())

    def test_it_runs_when_what_it_uses_changes(self):
        paths = re.findall(r"(?m)^      - (\S+/\S+|\S+\.\w+)$", WORKFLOW.read_text())
        self.assertIn("docs/servidor-http.md", paths)
        for path in paths:
            with self.subTest(path=path):
                self.assertTrue((HERE.parent / path.replace("/**", "")).exists())
        for needed in self.what_the_guide_uses():
            with self.subTest(needed=needed):
                folders = [path[:-2] for path in paths if path.endswith("/**")]
                self.assertTrue(needed in paths or f"{needed}/".startswith(tuple(folders)))

    def what_the_guide_uses(self):
        """The folders of the programs it builds, with the ones they depend on, and every file it mentions."""
        root = HERE.parent
        members = re.search(r"(?m)^members = \[(.*)\]", (root / "Cargo.toml").read_text())[1]
        folders = {}
        for folder in re.findall(r'"([^"]+)"', members):
            folders[re.search(r'(?m)^name = "([^"]+)"', (root / folder / "Cargo.toml").read_text())[1]] = root / folder
        text = "\n".join(each.text for each in self.steps)
        waiting = [folders[name] for name in re.findall(r" -p (\S+)", text)]
        found = set()
        while waiting:
            folder = waiting.pop().resolve()
            if folder not in found:
                found.add(folder)
                # However it's written. The other paths are of files.
                others = re.findall(r'\bpath *= *"([^"]+)"', (folder / "Cargo.toml").read_text())
                waiting += [folder / other for other in others if (folder / other / "Cargo.toml").is_file()]
        self.assertGreater(len(found), 3)
        # Some machines also have the ones that start with `/`, or the programs that were already built.
        ours = [word for word in text.split() if "/" in word and not word.startswith(("/", "target/"))]
        files = {word for word in ours if (root / word).is_file()}
        self.assertIn("servidor/setup.sql", files)
        always = {"Cargo.lock", "Cargo.toml", "rust-toolchain.toml", "docs/servidor-http.md", str(WORKFLOW.relative_to(root))}
        always |= {f"scripts/{name}" for name in ["follow_install_guide.py", "test_follow_install_guide.py"]}
        return sorted({str(folder.relative_to(root.resolve())) for folder in found} | files | always)


class Following(unittest.TestCase):
    """Each test follows a small guide in real terminals, in a home folder that is deleted at the end."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.home = Path(folder.name).resolve()
        for name in ["open-fatura", "programs"]:
            (self.home / name).mkdir()
        self.addCleanup(lambda: [each.close() for each in list(guide.Terminal.everyone)])
        self.start()
        for name in ["QUIET", "QUIET_IN_A_LINE"]:
            change = mock.patch.object(guide, name, 5 if name == "QUIET" else 1)
            change.start()
            self.addCleanup(change.stop)

    def start(self):
        """Someone who has done nothing yet."""
        self.walk = guide.Walk(self.home, {"PATH": f"{self.home}/programs:{os.environ['PATH']}", "TERM": "dumb", "LC_ALL": "C.UTF-8"})

    def follow(self, text):
        self.blocks = guide.read_blocks(small(text))
        screen = io.StringIO()
        with contextlib.redirect_stdout(screen):
            self.results, failure = guide.follow_all(self.walk, self.blocks)
        self.screen = screen.getvalue()
        return failure

    def program(self, name, text):
        file = self.home / "programs" / name
        file.write_text(f"#!/bin/bash\n{textwrap.dedent(text)}")
        file.chmod(0o700)

    def test_a_terminal_keeps_the_folder_and_the_variables(self):
        self.assertIsNone(self.follow("""
            ```sh
            cd open-fatura
            A=one
            ```
            ```sh
            printf '%s ' "$A" "${PWD##*/}" |
              cat > ../out
            ```
            """))
        self.assertEqual((self.home / "out").read_text(), "one open-fatura ")

    def test_the_screen_shows_each_command_and_what_it_said(self):
        self.follow("```sh\necho one\nprintf two\n```\n```sh\nprintf '%s\\n' \\\n  three\n```")
        self.assertIn("\n$ echo one\none\n$ printf two\ntwo\n\n===", self.screen)
        self.assertIn("\n$ printf '%s\\n' \\\n>   three\nthree\n", self.screen)

    def test_the_text_says_which_terminal(self):
        self.assertIsNone(self.follow("""
            ```sh
            A=first
            ```
            Noutro terminal, na pasta do código:
            ```sh
            echo "${A:-nothing} ${PWD##*/}" >> ~/out
            A=second
            ```
            No primeiro terminal:
            ```sh
            echo "$A" >> ~/out
            ```
            No outro terminal:
            ```sh
            echo "$A" >> ~/out
            ```
            """))
        self.assertEqual((self.home / "out").read_text(), "nothing open-fatura\nfirst\nsecond\n")

    def test_a_terminal_that_is_not_there_fails(self):
        for text in ["No outro terminal", "No terminal", "No terminal do `open-fatura serve`", "Noutro terminal e no primeiro terminal"]:
            with self.subTest(text=text):
                self.assertIn("terminal", self.follow(f"```sh\ntrue\n```\n{text}:\n```sh\ntrue\n```"))

    def test_a_command_that_fails_stops_everything(self):
        failure = self.follow("""
            ```sh
            true
            (exit 3)
            touch ~/after
            ```
            """)
        self.assertIn("ended with 3", failure)
        self.assertIn("line 6 ", failure)
        self.assertFalse((self.home / "after").exists())

    def test_what_happened_to_each_block_is_in_the_report(self):
        self.follow("```sh\ntrue\n```\n```sh\nfalse\n```\n```sh\necho 'a|b'\n```\n## Other\n```sh\ntouch ~/other\n```")
        lines = guide.report(self.blocks, self.results).splitlines()
        self.assertTrue(lines[0].startswith("1 of 4 blocks followed. The other 1 "))
        results = [re.split(r"(?<!\\)\|", line)[4].strip() for line in lines[4:]]
        self.assertEqual(results, ["followed", "**failed**", "**not reached**", "not in the route", "**not reached**"])
        self.assertFalse((self.home / "other").exists())

    def test_a_block_of_another_kind_fails(self):
        for kind, text in [("text", "sudo true"), ("json", "{}"), ("", "true"), ("sh", ""), ("text", "a:1:b:c:<other>")]:
            with self.subTest(kind=kind, text=text):
                self.assertIn("nobody knows what to do", self.follow(f"```{kind}\n{text}\n```"))

    def test_a_block_that_ends_too_soon_fails(self):
        self.assertIn("middle of a command", self.follow("```sh\necho 'a\n```"))

    def test_a_refusal_of_the_program_fails(self):
        self.assertIn("refused", self.follow("""
            ```sh
            echo '{"status":422,"code":"invalid_request"}'
            ```
            """))

    def test_an_error_of_the_database_fails(self):
        for line in ["ERROR:  role is missing", "psql:setup.sql:3: ERROR:  role is missing", "invalid command \\pasword"]:
            with self.subTest(line=line):
                self.assertIn(f"refused: {line}", self.follow(f"```sh\nprintf '%s\\n' '{line}'\n```"))

    def test_what_fails_before_a_pipe_fails(self):
        self.assertIn("ended with 3", self.follow("```sh\n(exit 3) | cat\n```"))

    def test_values_come_from_the_answers(self):
        self.assertIsNone(self.follow("""
            ```sh
            echo '{"id":"old","fingerprint":"x"}{"id":"new"}'
            ```
            ```sh
            echo "<identificador da série> <fingerprint>" > ~/out
            ```
            """))
        self.assertEqual((self.home / "out").read_text(), "new x\n")

    def test_a_value_that_nobody_showed_fails(self):
        self.assertIn("`fingerprint`", self.follow("```sh\necho '<fingerprint>'\n```"))

    def test_a_value_that_nobody_knows_fails(self):
        self.assertIn("<outra coisa>", self.follow("```sh\necho '<outra coisa>'\n```"))

    def test_questions_are_answered(self):
        self.program("open-fatura", """
            read -r -p 'NIF (não se corrige depois): ' nif
            read -r -p 'Onde fica: 1 continente [1]: ' zone
            read -r -p 'Escreva sim para continuar: ' sure
            echo "$nif,$zone,$sure" > ~/out
            """)
        self.assertIsNone(self.follow("```sh\nopen-fatura create-company\n```"))
        self.assertEqual((self.home / "out").read_text(), "599999993,,sim\n")

    def test_a_new_question_fails(self):
        self.program("open-fatura", "read -r -p 'Cor preferida: ' color")
        self.assertIn("Cor preferida", self.follow("```sh\nopen-fatura create-company\n```"))

    def test_a_command_that_never_ends_fails(self):
        with mock.patch.object(guide, "QUIET", 1):
            self.assertIn("nothing happened for 1 seconds", self.follow("```sh\nsleep 60\n```"))

    def test_an_answer_that_is_refused_fails(self):
        self.program("open-fatura", "while :; do read -r -p 'Localidade: ' city; done")
        self.assertIn("isn't accepted", self.follow("```sh\nopen-fatura create-company\n```"))

    def test_passwords_go_from_psql_to_the_file(self):
        self.program("psql", r"""
            while read -r -p 'postgres=# ' line && [ "$line" != '\q' ]; do
              read -rs -p "Enter new password for user \"${line#* }\": " one; echo
              read -rs -p 'Enter it again: ' two; echo
              [ "$one" = "$two" ] && echo "localhost:5432:db:${line#* }:$one" >> ~/typed
            done
            """)
        self.assertIsNone(self.follow(r"""
            ```sh
            psql -d postgres
            ```
            ```text
            \password open_fatura_owner
            \password open_fatura_app
            \q
            ```
            Escreve em `~/.pgpass`:
            ```text
            localhost:5432:db:open_fatura_owner:<palavra-passe>
            localhost:5432:db:open_fatura_app:<palavra-passe>
            ```
            """))
        written = (self.home / ".pgpass").read_text()
        self.assertEqual(written, (self.home / "typed").read_text())
        self.assertEqual(len({line.split(":")[4] for line in written.split()}), 2)
        for password in self.walk.passwords.values():
            self.assertNotIn(password, self.screen)

    def test_the_text_has_to_say_where_the_passwords_go(self):
        self.assertIn("~/.pgpass", self.follow("```text\nlocalhost:5432:db:open_fatura_app:<palavra-passe>\n```"))
        self.assertFalse((self.home / ".pgpass").exists())

    def test_a_password_is_not_typed_while_the_screen_shows_it(self):
        self.program("psql", """read -r -p 'Enter new password for user "open_fatura_app": ' one""")
        with mock.patch.object(guide, "HIDING", 0.5):
            self.assertIn("shows what is typed", self.follow("```sh\npsql\n```"))

    def test_psql_and_the_shell_are_not_the_same(self):
        self.program("psql", "read -r -p 'postgres=# ' line")
        self.assertIn("isn't in psql", self.follow("```text\n\\q\n```"))
        self.assertIn("is in psql", self.follow("```sh\npsql\n```\n```sh\ntrue\n```"))

    def test_the_code_and_the_password_of_a_person(self):
        self.assertIsNone(self.follow("""
            ```sh
            echo 'Código de convite: ABCD-EFGH'
            ```
            ```sh
            read -r CODIGO
            read -rs PALAVRA
            ```
            ```sh
            echo "$CODIGO $PALAVRA" > ~/out
            ```
            """))
        self.assertEqual((self.home / "out").read_text(), f"ABCD-EFGH {self.walk.passwords['rita']}\n")
        self.assertNotIn("ABCD-EFGH", self.screen)
        self.assertNotIn(self.walk.passwords["rita"], self.screen)

    def test_a_secret_on_the_screen_fails_and_is_not_shown(self):
        data = self.home / "open-fatura-dados"
        (data / "assinatura").mkdir(parents=True)
        # Not a key: only the shape of the file.
        (data / "assinatura" / "private-key.pem").write_text("-----BEGIN-----\nkey-key-key\n-----END-----\n")
        (data / "sessao").write_text("# Netscape\n#HttpOnly_localhost\tFALSE\t/\tFALSE\t0\tname\t1767000000.session-session\n")
        for file, secret in [("assinatura/private-key.pem", "key-key-key"), ("sessao", "session-session")]:
            with self.subTest(file=file):
                self.start()
                self.assertIn("was on the screen", self.follow(f"```sh\ncat ~/open-fatura-dados/{file}\n```"))
                self.assertNotIn(secret, self.screen)
        # Also without the time that comes with it.
        self.start()
        self.assertIn("was on the screen", self.follow("```sh\necho session-session\n```"))
        self.start()
        self.walk.passwords["rita"] = "password-password"
        self.assertIn("was on the screen", self.follow("```sh\nread -rs PALAVRA\necho $PALAVRA\n```"))
        self.assertNotIn("password-password", self.screen)

    def test_a_line_that_is_written_over_counts_once(self):
        self.assertIsNone(self.follow("```sh\nprintf 'at 1%%\\rat 2%%\\rdone\\n'\n```"))
        self.assertIn("\ndone\n", self.screen)

    def test_a_failure_does_not_show_secrets(self):
        self.program("open-fatura", "read -r -p \"$CODIGO, sim? \" answer")
        failure = self.follow("""
            ```sh
            echo 'Código de convite: ABCD-EFGH'
            export CODIGO=ABCD-EFGH
            open-fatura create-company
            ```
            """)
        self.assertIn("(hidden), sim?", failure)

    def test_a_secret_on_the_screen_of_a_service_fails(self):
        self.walk.passwords["rita"] = "password-password"
        self.program("open-fatura", "echo ready at 127.0.0.1:8080; while ! [ -e ~/out ]; do sleep 0.1; done; echo password-password; touch ~/said; sleep 60")
        failure = self.follow("""
            ```sh
            open-fatura serve
            ```
            Noutro terminal:
            ```sh
            touch ~/out
            until [ -e ~/said ]; do sleep 0.1; done
            ```
            """)
        self.assertIn("was on the screen", failure)
        self.assertNotIn("password-password", self.screen)
        self.assertIn("3 of 3 blocks followed", guide.report(self.blocks, self.results))

    def test_a_secret_is_noticed_when_a_command_fails(self):
        self.walk.passwords["rita"] = "password-password"
        self.program("open-fatura", "echo ready at 127.0.0.1:8080; while ! [ -e ~/out ]; do sleep 0.1; done; echo password-password; touch ~/said; sleep 60")
        failure = self.follow("""
            ```sh
            open-fatura serve
            ```
            Noutro terminal:
            ```sh
            touch ~/out
            until [ -e ~/said ]; do sleep 0.1; done
            (exit 3)
            ```
            """)
        self.assertIn("ended with 3", failure)
        self.assertIn("was on the screen", failure)
        self.assertNotIn("password-password", self.screen)

    def test_a_secret_that_is_written_over_is_noticed(self):
        self.walk.passwords["rita"] = "password-password"
        (self.home / "secret").write_text("password-password\rdone\n")
        self.assertIn("was on the screen", self.follow("```sh\ncat ~/secret\n```"))
        self.assertNotIn("password-password", self.screen)

    def test_a_service_that_dies_later_fails(self):
        for ending in ["exit 5", "exit 0"]:
            with self.subTest(ending=ending):
                self.start()
                (self.home / "out").unlink(missing_ok=True)
                self.program("open-fatura", f"echo ready at 127.0.0.1:8080; while ! [ -e ~/out ]; do sleep 0.1; done; {ending}")
                failure = self.follow("""
                    ```sh
                    open-fatura serve
                    ```
                    Noutro terminal:
                    ```sh
                    touch ~/out
                    sleep 0.5
                    ```
                    """)
                self.assertIn(f"the end of the guide: open-fatura serve ended by itself, with {ending[-1]}", failure)

    def test_a_service_stays_until_ctrl_c(self):
        self.program("open-fatura", "trap 'echo stopped; exit 0' INT; echo ready at 127.0.0.1:8080; while :; do sleep 0.1; done")
        self.assertIsNone(self.follow("""
            ```sh
            A=kept
            open-fatura serve
            ```
            Noutro terminal:
            ```sh
            true
            ```
            No terminal do `open-fatura serve`, pára-o com Ctrl-C:
            ```sh
            echo "$A" > ~/out
            open-fatura serve
            ```
            """))
        self.assertEqual((self.home / "out").read_text(), "kept\n")
        self.assertIn("stopped", self.screen)

    def test_ctrl_c_works_even_if_this_program_ignores_it(self):
        before = signal.signal(signal.SIGINT, signal.SIG_IGN)
        self.addCleanup(signal.signal, signal.SIGINT, before)
        self.test_a_service_stays_until_ctrl_c()

    def test_a_service_that_ends_badly_fails(self):
        self.program("open-fatura", "trap 'exit 4' INT; echo ready at 127.0.0.1:8080; while :; do sleep 0.1; done")
        failure = self.follow("```sh\nopen-fatura serve\n```\nNo terminal do `open-fatura serve`, Ctrl-C:\n```sh\ntrue\n```")
        self.assertIn("ended with 4", failure)

    def test_a_service_that_does_not_stay_fails(self):
        self.program("open-fatura", "echo ready soon")
        self.assertIn("instead of staying", self.follow("```sh\nopen-fatura serve\n```"))

    def test_nothing_is_typed_over_a_service(self):
        self.program("open-fatura", "echo ready at 127.0.0.1:8080; sleep 60")
        self.assertIn("is running", self.follow("```sh\nopen-fatura serve\n```\n```sh\ntrue\n```"))


class TheInvoice(unittest.TestCase):
    # As `pdftotext -raw` gave it.
    TEXT = """FORM\nAÇÃO\nImpressor de testes: este documento não tem valor\nProdutor Fictício\nDocumento emitido para fins de Formação\nFatura FT FORM2026/1
        Cliente de Exemplo\nHora de trabalho 2 h 10,00 € 23% 20,00\u00a0€\nTaxa Base IVA\n23% 20,00 € 4,60 €
        Total sem IVA 20,00\u00a0€\nIVA 4,60 €\nTotal        24,60\u00a0€ (sem valor)\n"""

    def wrong(self, text):
        return guide.wrong_in_pdf(text, "FT FORM2026/1")

    def test_the_right_one_passes(self):
        self.assertEqual(self.wrong(self.TEXT), [])

    def test_each_thing_has_to_be_there(self):
        for each in [
            "Impressor de testes: este documento não tem valor",
            "FT FORM2026/1",
            "24,60",
            "€ (sem valor)",
            "Documento emitido para fins de Formação",
            "Produtor Fictício",
            "Cliente de Exemplo",
            "Hora de trabalho",
            "Total sem IVA",
            "IVA 4,60",
            "AÇÃO",
        ]:
            with self.subTest(each=each):
                self.assertEqual(len(self.wrong(self.TEXT.replace(each, ""))), 1)

    def test_some_things_can_not_be_there(self):
        for each in ["Empresa de Exemplo", "Processado por programa certificado"]:
            with self.subTest(each=each):
                self.assertEqual(self.wrong(self.TEXT + each), [f"the PDF can't have: {each}"])

    def test_there_has_to_be_a_file(self):
        with self.assertRaisesRegex(guide.Failed, "there is no"):
            guide.read_pdf(Path("/nowhere/fatura.pdf"))


class Running(unittest.TestCase):
    """Nothing here can follow the real guide, even if what refuses it breaks: `follow_all` isn't there."""

    def run_in(self, home, environment, follow):
        with mock.patch.object(guide, "follow_all", follow), mock.patch.object(Path, "home", lambda: Path(home)):
            with mock.patch.dict(os.environ, environment, clear=True), contextlib.redirect_stdout(io.StringIO()):
                return guide.main([])

    def test_only_in_an_empty_machine_of_github(self):
        hosted = {"RUNNER_ENVIRONMENT": "github-hosted"}
        cases = [({}, []), ({"RUNNER_ENVIRONMENT": "self-hosted"}, [])]
        cases += [(hosted, [name]) for name in ["open-fatura", "open-fatura-dados", ".pgpass"]]
        for environment, already in cases:
            with self.subTest(environment=environment, already=already), tempfile.TemporaryDirectory() as home:
                for name in already:
                    (Path(home) / name).touch()
                follow = mock.Mock()
                self.assertIn("only runs in an empty machine", self.run_in(home, environment, follow))
                follow.assert_not_called()

    def test_a_failure_is_in_the_result(self):
        with tempfile.TemporaryDirectory() as home:
            summary = Path(home) / "summary"
            environment = {"RUNNER_ENVIRONMENT": "github-hosted", "GITHUB_STEP_SUMMARY": str(summary)}
            result = self.run_in(home, environment, lambda walk, blocks: ({}, "line 1: no"))
            self.assertEqual(result, "ERROR: line 1: no")
            self.assertIn("**not reached**", summary.read_text())
            self.assertIn("**ERROR:** line 1: no", summary.read_text())

    def test_another_commit_is_not_accepted(self):
        with tempfile.TemporaryDirectory() as home, mock.patch.object(guide, "commit", str):
            result = self.run_in(home, {"RUNNER_ENVIRONMENT": "github-hosted"}, lambda walk, blocks: ({}, None))
            self.assertIn("didn't clone the commit being tested", result)


if __name__ == "__main__":
    unittest.main()
