#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Tests for check_repository.py. Each one commits to a throwaway repository."""

import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = os.environ.get("CHECK_SCRIPT", str(Path(__file__).with_name("check_repository.py")))
EXAMPLE, FINAL_CONSUMER, OTHER = "599999993", "999999990", "500000000"

# Split so that this file doesn't trip the check it tests.
KEY = "-----BEGIN RSA PRIVATE" + " KEY-----\nabc\n"
PGP_KEY = "-----BEGIN PGP PRIVATE" + " KEY BLOCK-----\nabc\n"

NOT_CONVENTIONAL = [
    "Add totals",
    "feature: add totals",
    "Feat: add totals",
    "feat add totals",
    "feat:add totals",
    "feat:",
    "feat(): add totals",
    "feat (motor): add totals",
    "fixup! feat: add totals",
    'Revert "feat: add totals"',
]


def saft(company=EXAMPLE, customer=FINAL_CONSUMER, prefix="", extra=""):
    p = prefix
    return (
        f"<{p}AuditFile><{p}TaxRegistrationNumber>{company}</{p}TaxRegistrationNumber>{extra}"
        f"<{p}CustomerTaxID>{customer}</{p}CustomerTaxID></{p}AuditFile>"
    )


class CheckRepository(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.repo = Path(folder.name)
        self.git("init", "-q", "-b", "main")
        self.commit({"README.md": "hello"})

    def git(self, *args):
        config = {"user.name": "T", "user.email": "t@example.com", "commit.gpgsign": "false"}
        flags = [part for key, value in config.items() for part in ("-c", f"{key}={value}")]
        environment = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_SYSTEM": os.devnull}
        subprocess.run(
            ["git", *flags, *args], cwd=self.repo, env=environment, check=True, capture_output=True
        )

    def write(self, files):
        for name, content in files.items():
            path = self.repo / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content if isinstance(content, bytes) else content.encode())
        self.git("add", "-A", "-f")

    def commit(self, files, message="chore: change", sign_off=True):
        self.write(files)
        self.git("commit", "-q", "-m", message, *(["-s"] if sign_off else []))

    def delete(self, name):
        self.git("rm", "-q", name)
        self.git("commit", "-q", "-s", "-m", "chore: delete")

    def check(self, *args, title="", folder="."):
        environment = {**os.environ, "PR_TITLE": title}
        return subprocess.run(
            [SCRIPT, *args], cwd=self.repo / folder, env=environment, capture_output=True, text=True
        )

    def assert_accepted(self, *args, **options):
        result = self.check(*args, **options)
        self.assertEqual(result.returncode, 0, result.stderr)

    def assert_rejected(self, expected, *args, **options):
        result = self.check(*args, **options)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn(expected, result.stderr)
        self.assertNotIn(OTHER, result.stderr, "the log shows the NIF")

    def test_accepts_a_clean_repository(self):
        self.commit({"saft.xml": saft(), "notes.txt": "nothing here"})
        self.assert_accepted()

    def test_accepts_a_template_that_fills_in_the_nif(self):
        self.commit({"generator.py": saft(company="{nif}", customer="{customer}")})
        self.assert_accepted()

    def test_rejects_secret_files_by_name(self):
        names = [".env", ".env.local", "id_ed25519", "A.PEM"]
        names += [f"f.{e}" for e in "key p12 pfx jks cer crt der p8 p7b ppk keystore".split()]
        self.commit({f"folder/{name}": "x" for name in names})
        for name in names:
            with self.subTest(name):
                self.assert_rejected(f"folder/{name}")

    def test_rejects_a_secret_file_with_an_accent_in_its_name(self):
        self.commit({"certificação.pfx": "x"})
        self.assert_rejected("certificação.pfx")

    def test_rejects_a_secret_file_that_was_deleted(self):
        self.commit({"a.pem": "x"})
        self.delete("a.pem")
        self.assert_rejected("a.pem")

    def test_rejects_a_secret_name_given_to_a_file_that_already_existed(self):
        self.commit({"copy.pem": "hello"})
        self.assert_rejected("copy.pem", "HEAD~1..HEAD")

    def test_rejects_private_keys_in_any_file(self):
        contents = {
            "rsa": KEY,
            "pgp": PGP_KEY,
            "after a NUL byte": b"\0" + KEY.encode(),
            "utf-16": KEY.encode("utf-16"),
        }
        for name, content in contents.items():
            with self.subTest(name):
                self.commit({"notes.txt": content})
                self.assert_rejected("notes.txt", "HEAD~1..HEAD")

    def test_rejects_a_private_key_in_a_file_marked_as_binary(self):
        self.commit({".gitattributes": "*.txt binary", "notes.txt": KEY})
        self.assert_rejected("notes.txt")

    def test_rejects_a_private_key_that_was_deleted(self):
        self.commit({"notes.txt": KEY})
        self.delete("notes.txt")
        self.assert_rejected("notes.txt")

    def test_rejects_a_private_key_in_a_commit_message(self):
        self.commit({"a.txt": "a"}, message=f"chore: change\n\n{KEY}")
        self.assert_rejected("private key")

    def merge_adding(self, name, content):
        self.git("switch", "-q", "-c", "topic")
        self.commit({"topic.txt": "t"})
        self.git("switch", "-q", "main")
        self.commit({"main.txt": "m"})
        self.git("switch", "-q", "topic")
        self.git("merge", "-q", "--no-commit", "main")
        self.commit({name: content}, message="Merge main")

    def test_rejects_a_private_key_added_by_a_merge(self):
        self.merge_adding("notes.txt", KEY)
        self.assert_rejected("notes.txt", "main..HEAD")

    def test_rejects_a_secret_file_added_by_a_merge_and_then_deleted(self):
        self.merge_adding("a.pem", "x")
        self.delete("a.pem")
        self.assert_rejected("a.pem", "main..HEAD")

    def test_rejects_saft_files_with_other_nifs(self):
        supplier = f"<SupplierTaxID>{OTHER}</SupplierTaxID>"
        producer = f"<ProductCompanyTaxID>{OTHER}</ProductCompanyTaxID>"
        registry = f"<CompanyID>Lisboa {OTHER}</CompanyID>"
        files = {
            "company.xml": saft(company=OTHER),
            "customer.xml": saft(customer=OTHER),
            "foreign.xml": saft(customer="ESX1234567X"),
            "supplier.xml": saft(extra=supplier),
            "producer.xml": saft(extra=producer),
            "registry.xml": saft(extra=registry),
            "UPPER.XML": saft(company=OTHER),
            "other-extension.txt": saft(company=OTHER),
            "prefix.xml": saft(company=OTHER, prefix="n:"),
            "utf16.xml": saft(company=OTHER).encode("utf-16"),
            "utf16-no-bom.xml": saft(company=OTHER).encode("utf-16-le"),
            "latin1.xml": ("<!-- faturação -->" + saft(company=OTHER)).encode("cp1252"),
            "faturação.xml": saft(company=OTHER),
        }
        for number, (name, content) in enumerate(files.items()):
            with self.subTest(name):
                # Git keeps identical files once, so make each one new to the range.
                content = content if isinstance(content, bytes) else content.encode()
                self.commit({name: content + b" " * number})
                self.assert_rejected(name, "HEAD~1..HEAD")

    def test_rejects_a_saft_file_that_was_deleted(self):
        self.commit({"client.xml": saft(company=OTHER)})
        self.delete("client.xml")
        self.assert_rejected("client.xml")

    def test_rejects_commits_without_sign_off(self):
        self.commit({"a.txt": "a"}, message="chore: unsigned change", sign_off=False)
        self.assert_rejected("chore: unsigned change")

    def test_accepts_conventional_commits(self):
        types = "build chore ci docs feat fix perf refactor revert style test".split()
        messages = [f"{kind}: change" for kind in types]
        messages += ["feat(motor): add totals", "fix!: drop a field", "feat(motor)!: drop a field"]
        messages += ["build(deps): bump sha2 from 0.10.8 to 0.10.9", "fix: a\n\nLonger explanation."]
        for number, message in enumerate(messages):
            self.commit({"a.txt": str(number)}, message=message)
        self.assert_accepted()

    def test_rejects_other_commit_messages(self):
        for number, message in enumerate(NOT_CONVENTIONAL):
            with self.subTest(message):
                self.commit({"a.txt": str(number)}, message=message)
                self.assert_rejected(message, "HEAD~1..HEAD")

    def test_accepts_the_message_that_git_gives_to_merges(self):
        self.merge_adding("notes.txt", "hello")
        self.assert_accepted()

    def test_accepts_a_conventional_pull_request_title(self):
        self.assert_accepted(title="feat(motor): add totals")

    def test_rejects_other_pull_request_titles(self):
        for title in NOT_CONVENTIONAL:
            with self.subTest(title):
                self.assert_rejected("pull request title", title=title)

    def test_does_not_print_the_pull_request_title(self):
        title = "::error::Anyone can write this"
        self.assert_rejected("pull request title", title=title)
        self.assertNotIn(title, self.check(title=title).stderr)

    def test_checks_only_the_given_range(self):
        self.commit({"a.pem": "x"}, sign_off=False)
        self.commit({"b.txt": "b"})
        self.assert_accepted("HEAD~1..HEAD")

    def migration(self, *names):
        self.commit({f"servidor/migrations/{name}.sql": "select 1;" for name in names})

    def test_rejects_a_migration_that_comes_before_the_last_one(self):
        self.migration("0001_tables", "0009_issue")
        for name in ["0008_late", "0009_same", "9_same"]:
            with self.subTest(name):
                self.migration(name)
                self.assert_rejected(f"servidor/migrations/{name}.sql", "HEAD~1..HEAD")

    def test_sees_the_migrations_from_any_folder(self):
        self.migration("0002_tables")
        self.migration("0001_late")
        self.assert_rejected("servidor/migrations/0001_late.sql", "HEAD~1..HEAD", folder="servidor")

    def test_rejects_a_migration_that_changes_its_name(self):
        self.migration("0001_tables")
        self.git("mv", "servidor/migrations/0001_tables.sql", "servidor/migrations/0001_other.sql")
        self.git("commit", "-q", "-s", "-m", "chore: rename")
        self.assert_rejected("servidor/migrations/0001_other.sql", "HEAD~1..HEAD")

    def test_rejects_a_migration_that_main_already_passed(self):
        """The branch is from before the last one of main."""
        self.migration("0001_tables")
        self.git("checkout", "-q", "-b", "late")
        self.migration("0002_late")
        self.assert_accepted("main..late")
        self.git("checkout", "-q", "main")
        self.migration("0003_first")
        self.assert_rejected("servidor/migrations/0002_late.sql", "main..late")

    def test_rejects_two_migrations_with_the_same_number(self):
        self.migration("0001_tables")
        self.migration("0002_one", "0002_two")
        self.assert_rejected("servidor/migrations/0002_two.sql", "HEAD~1..HEAD")

    def test_accepts_the_migrations_that_come_after(self):
        self.assert_accepted("HEAD..HEAD")
        self.migration("0001_tables", "0002_issue")
        self.assert_accepted("HEAD~1..HEAD")
        # A number that isn't the last one yet, and one that changed.
        self.migration("0095_draft")
        self.commit({"servidor/migrations/0001_tables.sql": "select 2;", "other/0001_notes.sql": ""})
        self.assert_accepted("HEAD~2..HEAD")

    def test_fails_when_the_range_does_not_exist(self):
        result = self.check("missing..HEAD")
        self.assertNotIn(result.returncode, (0, 1))


if __name__ == "__main__":
    unittest.main()
