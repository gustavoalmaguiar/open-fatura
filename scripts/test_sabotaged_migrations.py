#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Tests for sabotaged_migrations.py, with a real Postgres and two small migrations."""

import os
import re
import signal
import subprocess
import time
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

PROGRAM = Path(__file__).resolve().parent / "sabotaged_migrations.py"
ONE, TWO = "servidor/migrations/0001_one.sql", "servidor/migrations/0002_two.sql"
MIGRATIONS = {
    ONE: """
create table notes (id integer primary key, kind text, constraint known_kinds check (kind in ('a', 'b')));
create table drawn (id uuid default gen_random_uuid());
insert into drawn default values;
insert into notes values (1, 'a');
alter table notes enable row level security;
create function price(p_number integer) returns integer language sql as $$ select 1 $$;
create function price(p_name text) returns integer language sql as $$ select 2 $$;
create function rule_of_before() returns integer language sql as $$ select 3 $$;
revoke execute on function rule_of_before from public;
create function kept() returns integer language sql as $$ select 4 $$;
create policy readers on notes using (kind = 'a');
create policy writers on notes for insert with check (kind = 'a');
create policy editors on notes for update using (kind = 'a') with check (kind = 'a');
create view totals as select count(*) as total from notes where kind = 'a';
create function stop() returns trigger language plpgsql as $$ begin raise exception 'no'; end $$;
create trigger never before update on notes for each row execute function stop();
do $$ begin
    if current_user <> 'open_fatura_owner' then raise exception 'not with this account'; end if;
end $$;
update notes set kind = 'b' where kind = 'c';
grant select on notes to reader;
grant select on notes to writer;
""",
    TWO: """
create or replace function price(p_number integer) returns integer language sql as $$ select 10 $$;
drop function rule_of_before;
create function rule_of_before(p_number integer) returns integer language sql as $$ select 30 $$;
revoke execute on function rule_of_before from public;
alter function kept() security definer;
alter policy readers on notes using (kind = 'b');
drop policy writers on notes;
alter policy editors on notes using (kind = 'b');
create or replace view totals as select count(*) as total from notes where kind = 'b';
alter table notes drop constraint known_kinds;
alter table notes add constraint known_kinds check (kind in ('a', 'b', 'c'));
create or replace trigger never before delete on notes for each row execute function stop();
grant select on notes to reader;
""",
}
REVOKE = "revoke execute on function rule_of_before from public;\n"
KEPT = "function kept() returns integer language sql"
USING = "on notes using (kind = 'a')"
HALF = "with check (kind = 'a');\ncreate view"
# What each one changes, and what has to be said about it. Nothing, if it breaks something.
CASES = {
    "a function that is made again": (ONE, "select 1 ", "select 0 ", f"Break the price of today, in {TWO}:2"),
    "the same name with other arguments": (ONE, "select 2 ", "select 0 ", None),
    "the function of today": (TWO, "select 10 ", "select 0 ", None),
    "a function that is dropped": (ONE, "select 3 ", "select 0 ", f"the rule_of_before of today, in {TWO}:4"),
    "who can use a function that is dropped": (ONE, REVOKE, "", f"the rule_of_before of today, in {TWO}:4"),
    "who can use the function of today": (TWO, REVOKE, "", None),
    "a function that is only altered": (ONE, "select 4 ", "select 0 ", None),
    "what is altered in a function": (ONE, KEPT, f"{KEPT} security definer", f"the kept of today, in {TWO}:6"),
    "a policy that is altered": (ONE, f"readers {USING}", "readers on notes using (true)", f"the readers of today, in {TWO}:7"),
    "a policy that is dropped": (
        ONE,
        "for insert with check (kind = 'a')",
        "for insert with check (true)",
        f"{TWO}:8 drops writers, and nothing has its place",
    ),
    "half of a policy that is altered": (ONE, HALF, HALF.replace("kind = 'a'", "true"), None),
    "a view that is made again": (ONE, "notes where kind = 'a'", "notes", f"the totals of today, in {TWO}:10"),
    "a constraint that is made again": (ONE, "check (kind in ('a', 'b'))", "check (true)", f"of today, in {TWO}:12"),
    "a trigger that is made again": (ONE, "before update on", "before insert on", f"the never of today, in {TWO}:13"),
    "who can use something, said again": (ONE, "grant select on notes to reader;\n", "", "breaks nothing"),
    "who can use something, said once": (ONE, "grant select on notes to writer;\n", "", None),
    "a row": (ONE, "values (1, 'a')", "values (2, 'a')", None),
    "what it asks for": (ONE, "if current_user <> 'open_fatura_owner'", "if false", "ONLY_WHILE_MIGRATING"),
    "what older versions left": (ONE, "update notes set kind = 'b' where kind = 'c';\n", "", "ONLY_WHILE_MIGRATING"),
    "a comment": (TWO, "drop policy writers", "drop /* x */ policy writers", "breaks nothing"),
    "refused": (TWO, "drop policy writers on", "drop policy nobody on", "Postgres refuses the migrations"),
}


class Migrations(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        (self.folder / "servidor" / "migrations").mkdir(parents=True)
        self.write("servidor/setup.sql", "create role open_fatura_owner login; create role reader; create role writer;")
        for file, text in MIGRATIONS.items():
            self.write(file, text)

    def write(self, file, text):
        (self.folder / file).write_text(text)

    def test_says_so_when_postgres_does_not_start(self):
        fake = self.folder / "initdb"
        fake.write_text("#!/bin/sh\necho 'could not create shared memory segment'\nexit 1\n")
        fake.chmod(0o755)
        code, said = self.look("a row", PATH=f"{self.folder}:{os.environ['PATH']}")
        self.assertEqual(code, 1)
        self.assertRegex(said, r"\AERROR: Postgres did not start\..* could not create shared memory segment\n\Z")

    def start(self, *names, only=(), entries=None, **more):
        entries = entries or [(name, file, old, new, []) for name, (file, old, new, _) in CASES.items()]
        self.write("servidor/sabotages.py", f"ONLY_WHILE_MIGRATING = {set(only)!r}\nSABOTAGES = {entries!r}\n")
        # With the settings of someone who uses another server.
        environment = {**os.environ, "SABOTAGE_ROOT": str(self.folder), "PGHOST": "/nowhere", "PGDATABASE": "theirs", **more}
        options = {"stdout": subprocess.PIPE, "stderr": subprocess.STDOUT, "text": True}
        return subprocess.Popen([PROGRAM, *names], env=environment, start_new_session=True, **options)

    def stop(self, program, way):
        # A terminal sends Ctrl+C to all that is in the same group.
        os.killpg(program.pid, way) if way == signal.SIGINT else program.send_signal(way)
        program.communicate(timeout=600)
        self.assertNotEqual(program.returncode, 0)

    def look(self, *names, **more):
        with self.start(*names, **more) as program:
            said, _ = program.communicate(timeout=300)
        return program.returncode, said

    def wait(self, is_so):
        # Only so that it never waits for ever: a busy machine takes long.
        until = time.monotonic() + 600
        while not is_so():
            self.assertLess(time.monotonic(), until)
            time.sleep(0.01)

    def test_lets_initdb_end(self):
        """It uses a server of its own, and half of it would leave the memory of that one."""
        fake, ended = self.folder / "initdb", self.folder / "ended"
        fake.write_text(f"#!/bin/sh\nmkdir \"$2\"\nsleep 1\ntouch '{ended}'\nexit 1\n")
        fake.chmod(0o755)
        for way in [signal.SIGTERM, signal.SIGINT, signal.SIGHUP, signal.SIGKILL]:
            with self.subTest(way), self.start(PATH=f"{self.folder}:{os.environ['PATH']}") as program:
                folder = Path(f"/tmp/ofs-{program.pid}-0")
                self.wait((folder / "data").exists)
                self.stop(program, way)
                self.wait(lambda: not folder.exists())
                self.assertTrue(ended.exists())
                ended.unlink()

    def test_leaves_no_server_behind_however_it_ends(self):
        def is_there(state):
            return state.exists() and "ready" in state.read_text()

        for way in [signal.SIGTERM, signal.SIGINT, signal.SIGHUP, signal.SIGKILL]:
            for is_ready in [True, False]:
                with self.subTest(way=way, is_ready=is_ready), self.start("--workers=1") as program:
                    folder = Path(f"/tmp/ofs-{program.pid}-0")
                    state = folder / "data" / "postmaster.pid"
                    # The other one is while `initdb` still makes the database.
                    self.wait(lambda: is_there(state) if is_ready else (folder / "data").exists())
                    self.stop(program, way)
                    self.wait(lambda: not folder.exists())
                    left = subprocess.run(["pgrep", "-f", f"{folder}/data"], stdout=subprocess.PIPE, text=True)
                    self.assertEqual(left.stdout, "")

    def test_says_which_ones_break_nothing_and_where_to_break_it_today(self):
        code, said = self.look()
        self.assertEqual(code, 1, said)
        for name, (_, _, _, expected) in CASES.items():
            with self.subTest(name):
                [*lines] = re.findall(rf"^{re.escape(name)}: .*$", said, re.MULTILINE)
                self.assertEqual(len(lines), int(expected is not None), said)
                if expected == "ONLY_WHILE_MIGRATING":
                    self.assertIn("it breaks nothing", lines[0])
                elif expected:
                    self.assertIn(expected, lines[0])
        self.assertIn("it goes in ONLY_WHILE_MIGRATING, with a test that migrates", said)
        # Whoever only sees this in the CI also has to know where the list is, and what to run.
        self.assertIn("The list is in servidor/sabotages.py", said)
        self.assertIn("scripts/sabotaged_migrations.py 'its name' && scripts/sabotage.py 'its name'", said)

    def test_accepts_the_ones_that_only_count_while_migrating(self):
        names = [name for name, case in CASES.items() if case[3] == "ONLY_WHILE_MIGRATING"]
        code, said = self.look(*names, only=names)
        self.assertEqual((code, said), (0, "2 of the 2 sabotages of the migrations break something\n"))
        # Nobody can use that to hide one, or leave it there when it's no longer true.
        code, said = self.look("a row", only=["a row"])
        self.assertEqual(code, 1)
        self.assertIn("a row: it also changes the database, so take it out of ONLY_WHILE_MIGRATING", said)
        code, said = self.look(only=["gone"])
        self.assertEqual(code, 1)
        self.assertIn("gone: it's in ONLY_WHILE_MIGRATING, but is no sabotage of a migration", said)

    def test_says_so_when_there_is_nothing_to_compare(self):
        code, said = self.look("nothing like this")
        self.assertEqual((code, said), (1, "no sabotage of a migration has that in its name\n"))
        self.write(ONE, MIGRATIONS[ONE] + "insert into notes values ((random() * 1000000)::integer + 10, 'b');\n")
        code, said = self.look("a row")
        self.assertEqual(code, 1)
        self.assertIn("the migrations don't end twice in the same way", said)
        self.write(TWO, "nonsense")
        code, said = self.look("a row")
        self.assertEqual(code, 1)
        self.assertRegex(said, r"\AERROR: Postgres refuses the migrations as they are: .*nonsense")


if __name__ == "__main__":
    unittest.main()
