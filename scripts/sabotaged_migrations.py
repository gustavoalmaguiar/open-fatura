#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Says which sabotages of the migrations break nothing, because of a newer migration.

Usage: scripts/sabotaged_migrations.py [part of a name ...]

The migrations run one after the other. Whoever breaks a function in one of them breaks nothing when a newer one
creates it again or drops it: the tests pass, and it looks as if none was about that protection. The same goes for a
policy, a trigger, a constraint, or who can use something.

It asks Postgres instead of reading the SQL. It runs every migration with each sabotage, and compares the database
with the one without it, with its functions, its rules, its permissions and its rows. If they are the same, the
sabotage has to go to the migration that has that protection today.

Some only count while a migration runs, such as one about the accounts that it asks for, or about rows that older
versions left. In an empty database they change nothing either. Those are in ONLY_WHILE_MIGRATING, in
servidor/sabotages.py, and need a test that migrates. This only sees that they change nothing, so if one of them
stops breaking anything, only running it says so. And it doesn't compare what is outside of the tables: the settings
of the accounts, and who can use the database.

It needs the programs of Postgres 18 in the PATH, and 6 GB in /tmp for a while. It starts one server, in a folder of
its own, and takes a minute or two for all of them.
"""

import argparse
import concurrent.futures
import itertools
import os
import re
import runpy
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

# Of this copy, or of the one that someone says, as in scripts/sabotage.py.
ROOT = Path(os.environ.get("SABOTAGE_ROOT", Path(__file__).parents[1])).resolve()
FOLDER = "servidor/migrations"
OWNER = "open_fatura_owner"
# sqlx makes it before the first one, which says who can read it. What it has doesn't matter here.
HISTORY = "create table _sqlx_migrations (version bigint not null unique)"
# These are drawn each time, as the identifier of an installation.
DRAWN = re.compile(r"[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}")
KINDS = r"(?:function|procedure|view|trigger|rule|policy|constraint)"
MAKES = rf"\b(create|add|alter|drop)\s+(?:or\s+replace\s+)?{KINDS}"


def left_in(folder, program):
    """The processes of this program that use the database in this folder."""
    found = subprocess.run(["pgrep", "-f", f"{program} -D {folder}/data"], stdout=subprocess.PIPE, text=True)
    return [int(process) for process in found.stdout.split()]


def guard(folder):
    """Waits for the end of whoever made this folder, however it ends, and then stops what is still there. A server that
    nobody stops takes one of the few places that a Mac has, as in servidor/tests/common/mod.rs."""
    # Only that process has the other end, and the system closes it.
    sys.stdin.read()

    def gone(program):
        # Only so that it never waits for ever: a busy machine takes long.
        until = time.monotonic() + 600
        while left_in(folder, program) and time.monotonic() < until:
            time.sleep(0.05)

    # These end by themselves. Without its folder, the first one would leave the memory of the server that it uses.
    gone("initdb")
    gone("pg_ctl")
    for server in left_in(folder, "postgres"):
        os.kill(server, signal.SIGQUIT)
    gone("postgres")
    shutil.rmtree(folder)


class Server:
    """A Postgres that only this program can use, and that keeps nothing."""

    def __init__(self):
        # Named as the ones of the tests, with the number of who made it.
        self.folder, self.numbers = Path(f"/tmp/ofs-{os.getpid()}-0"), itertools.count()

    def __enter__(self):
        self.folder.mkdir(mode=0o700)
        # In a group of its own, because Ctrl+C stops everything that is in the one of this program.
        guardian = [sys.executable, "-I", __file__, "--guard", self.folder]
        self.guardian = subprocess.Popen(guardian, stdin=subprocess.PIPE, start_new_session=True)
        try:
            self.start()
        except BaseException:
            self.__exit__()
            raise
        return self

    def __exit__(self, *_):
        self.guardian.stdin.close()
        self.guardian.wait()

    def start(self):
        data = ["-D", self.folder / "data"]
        # Nothing has to survive a failure, and to write it all again to the log takes most of the time.
        fast = ["fsync=off", "full_page_writes=off", "wal_level=minimal", "max_wal_senders=0", "max_wal_size=8GB"]
        settings = ["listen_addresses=''", "autovacuum=off", "shared_buffers=128MB", *fast]
        options = " ".join([f"-k {self.folder}", *(f"-c {it}" for it in settings)])
        try:
            self.run("initdb", *data, "-U", "postgres", "-A", "trust", "-E", "UTF8", "--no-locale", "--no-sync")
            self.run("pg_ctl", *data, "-l", self.folder / "log", "-o", options, "-w", "start")
        except RuntimeError as error:
            raise SystemExit(f"ERROR: Postgres did not start. A Mac only has room for 32 at a time. {error}") from None

    def run(self, program, *arguments, text=None):
        # Not the settings of whoever runs this, which could be of a server with something in it.
        environment = {name: value for name, value in os.environ.items() if not name.startswith("PG")}
        environment.update(PGHOST=str(self.folder), PGOPTIONS="-c client_min_messages=error")
        # A file and not a pipe, because the server keeps it open.
        with open(self.folder / f"said-{next(self.numbers)}", "w+") as said:
            command, both = [program, *map(str, arguments)], {"stdout": said, "stderr": subprocess.STDOUT}
            # In a group of its own, and nobody stops it if this program ends meanwhile: half of an `initdb` would leave
            # the memory of its server. The guardian waits for it.
            process = subprocess.Popen(command, stdin=subprocess.PIPE, env=environment, text=True, start_new_session=True, **both)
            process.communicate(text)
            said.seek(0)
            output = said.read()
        os.unlink(said.name)
        if process.returncode:
            raise RuntimeError(output.strip())
        return output

    def write(self, database, texts, user=OWNER):
        """Runs each text in a transaction of its own, as sqlx does with a migration."""
        sql = "".join(f"begin;\n{text}\n;commit;\n" for text in texts)
        self.run("psql", "-X", "-q", "-v", "ON_ERROR_STOP=1", "-U", user, "-d", database, "-f", "-", text=sql)

    def create(self, name, template="template0"):
        """Nobody drops them, because that takes as long as all the rest. They need about 10 MB each, until the end."""
        self.run("createdb", "-U", "postgres", "-O", OWNER, "-S", "file_copy", "-T", template, name)

    def contents(self, database):
        """Everything that is in a database, as the text that would make it again."""
        text = self.run("pg_dump", "-U", "postgres", "-d", database)
        # These two have a password that is new each time.
        text = re.sub(r"^\\(?:un)?restrict .*$", "", text, flags=re.MULTILINE)
        # Postgres keeps who can use something in the order in which it was said. When a newer migration says it
        # again, only the order changes, and that isn't a difference.
        rights = re.compile(r"^(?:GRANT|REVOKE) .*\n", re.MULTILINE)
        text = rights.sub("", text) + "".join(sorted(rights.findall(text)))
        return DRAWN.sub("DRAWN", text)


def today(files, file, old, new):
    """Where what a sabotage changes is made today, as far as the names say."""
    text = files[file]
    start = text.index(old)
    # What its lines name, such as in a permission, or what it's inside of.
    lines = text[text.rfind("\n", 0, start) + 1 : text.find("\n", start + len(old) - 1)]
    found = re.findall(rf"\b{KINDS}\s+(\w+)", f"{lines}\n{new}", re.IGNORECASE)
    for made in list(re.finditer(rf"{MAKES}\s+(\w+)", text[:start], re.IGNORECASE))[-1:]:
        rest = re.sub(r"\$\$.*?\$\$", "", text[made.end() : start], flags=re.DOTALL)
        if "$$" in rest or ";" not in rest:
            found.append(made[2])
    order = list(files)
    for name in found:
        places = {}
        for other in order[order.index(file) :]:
            for made in re.finditer(rf"{MAKES}\s+(?:if\s+exists\s+)?{name}\b", files[other], re.IGNORECASE):
                if other != file or made.start() > start:
                    at = files[other].count("\n", 0, made.start()) + 1
                    places[made[1].lower().replace("add", "create")] = f"{other}:{at}"
        if "create" in places or "alter" in places:
            return f"Break the {name} of today, in {places.get('create') or places['alter']}"
        if places:
            return f"{places['drop']} drops {name}, and nothing has its place"
    return "Look for what replaces it in the newer ones"


def check(entries, files, workers):
    """What is wrong with each entry, by its name. The ones that are well have nothing."""
    order, texts = list(files), list(files.values())
    with Server() as server:
        server.write("postgres", [(ROOT / "servidor" / "setup.sql").read_text()], "postgres")
        # One with the migrations before each file, so that each sabotage only runs the rest.
        server.create("before_0")
        server.write("before_0", [HISTORY])
        for at, text in enumerate(texts):
            server.create(f"before_{at + 1}", f"before_{at}")
            try:
                server.write(f"before_{at + 1}", [text])
            except RuntimeError as error:
                raise SystemExit(f"ERROR: Postgres refuses the migrations as they are: {order[at]}: {error}")
        expected = server.contents(f"before_{len(texts)}")

        def ends_as(at, sabotaged):
            name = f"sabotaged_{next(server.numbers)}"
            server.create(name, f"before_{at}")
            server.write(name, [sabotaged, *texts[at + 1 :]])
            return server.contents(name)

        if ends_as(0, texts[0]) != expected:
            raise SystemExit("ERROR: the migrations don't end twice in the same way, so nothing can be compared")

        def look(entry):
            name, file, old, new, _ = entry
            if files[file].count(old) != 1:
                return f"its text is {files[file].count(old)} times in {file}"
            try:
                same = ends_as(order.index(file), files[file].replace(old, new)) == expected
            except RuntimeError as error:
                return f"Postgres refuses the migrations with it, and that proves nothing: {error}"
            if same and name not in ONLY_WHILE_MIGRATING:
                return f"it breaks nothing, because of a newer migration. {today(files, file, old, new)}"
            if not same and name in ONLY_WHILE_MIGRATING:
                return "it also changes the database, so take it out of ONLY_WHILE_MIGRATING"
            return None

        with concurrent.futures.ThreadPoolExecutor(workers) as pool:
            return {entry[0]: problem for entry, problem in zip(entries, pool.map(look, entries)) if problem}


LIST = runpy.run_path(str(ROOT / "servidor" / "sabotages.py"))
ONLY_WHILE_MIGRATING = LIST.get("ONLY_WHILE_MIGRATING", set())


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--workers", type=int, default=min(8, os.cpu_count() or 2))
    parser.add_argument("names", nargs="*", help="only the ones with this in the name")
    options = parser.parse_args()
    if not shutil.which("initdb"):
        raise SystemExit("ERROR: the programs of Postgres 18 must be in PATH")
    files = {f"{FOLDER}/{file.name}": file.read_text() for file in sorted((ROOT / FOLDER).glob("*.sql"))}
    entries = [entry for entry in LIST["SABOTAGES"] if entry[1] in files]
    gone = sorted(ONLY_WHILE_MIGRATING - {entry[0] for entry in entries})
    if gone:
        said = "it's in ONLY_WHILE_MIGRATING, but is no sabotage of a migration"
        raise SystemExit("\n".join(f"{name}: {said}" for name in gone))
    if options.names:
        entries = [entry for entry in entries if any(name in entry[0] for name in options.names)]
    if not entries:
        raise SystemExit("no sabotage of a migration has that in its name")
    problems = check(entries, files, options.workers)
    for name, problem in problems.items():
        print(f"{name}: {problem}")
    if problems:
        print("The list is in servidor/sabotages.py. After changing one, see that a test notices it, on your computer:")
        print("    scripts/sabotaged_migrations.py 'its name' && scripts/sabotage.py 'its name'")
        print("If one only counts while a migration runs, it goes in ONLY_WHILE_MIGRATING, with a test that migrates")
    print(f"{len(entries) - len(problems)} of the {len(entries)} sabotages of the migrations break something")
    raise SystemExit(bool(problems))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--guard"]:
        guard(sys.argv[2])
    else:
        main()
