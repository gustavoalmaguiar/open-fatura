#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Follows docs/servidor-http.md in an almost empty machine, up to the PDF of a training invoice.

It proves that the program can be put together from nothing. The guide is only for development.

Usage: scripts/follow_install_guide.py          follows it. Only in a machine of GitHub, because it installs
                                                programs and changes the home folder
       scripts/follow_install_guide.py --list   says what it does with each block, without running any

There is no copy of the commands here. Each block is read from the guide and typed as it is, line by line, in a
terminal that stays open, so a folder, a variable or `psql` lasts as long as it does for a person. The text
before a block says in which terminal it goes. This file only has what a person brings: the answers.

What can't be followed is a failure and never a silence: a block of a kind that isn't here, a question without
an answer, a command that fails, or a value that nobody showed before. The end has a line for every block of
the guide, also for the ones that aren't in the route.
"""

import collections
import contextlib
import fcntl
import os
import pty
import re
import secrets
import select
import signal
import struct
import subprocess
import sys
import termios
import time
import urllib.parse
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parent.parent
GUIDE = REPOSITORY / "docs" / "servidor-http.md"
ADDRESS = "https://github.com/gustavoalmaguiar/open-fatura"
# The sections that take someone from nothing to an invoice.
ROUTE = ["Experimentar", "Emitir uma fatura de formação"]

# What runs until someone stops it, and what it writes when it's ready.
SERVICES = {
    "open-fatura-assinatura-de-teste": "Assinante de testes: ",
    "open-fatura serve": "ready at ",
}
# What each question gets. A function receives the walk and the question.
QUESTIONS = [
    # Installing programs.
    (r"Do you want to continue\? \[Y/n\] ", "y"),
    (r"Press Enter to continue, or Ctrl-C to abort\.\s*", ""),
    # `\password`, in psql.
    (r'Enter new password for user "(\w+)": ', lambda walk, asked: walk.password(asked[1])),
    (r"Enter it again: ", lambda walk, _: walk.last_password),
    # create-company
    (r"NIF \(não se corrige depois\): ", "599999993"),
    (r"Nome: ", "Empresa de Exemplo"),
    (r"Morada: ", "Rua do Exemplo, 1"),
    (r"Código postal, .*: ", "1000-001"),
    (r"Localidade: ", "Lisboa"),
    (r"Onde fica: .*: ", ""),
    (r"Escreva o número, de 1 a \d+: ", "2"),
    (r"Nome da pessoa: ", "Rita Exemplo"),
    (r"Código de utilizador, .*: ", "rita"),
    # create-series
    (r"NIF ou identificador da empresa: ", "599999993"),
    (r"Tipo: .*: ", "FT"),
    (r"Código da série, .*: ", "FORM2026"),
    (r"IVA de caixa\? .*: ", ""),
    # Both of them.
    (r"Escreva sim para continuar: ", "sim"),
]
# These wait without asking anything.
WAITING = {
    "read -r CODIGO": lambda walk: walk.code(),
    "read -rs PALAVRA": lambda walk: walk.password("rita"),
}
# Where the guide tells people to put a value that they saw before, in an answer in JSON.
PLACES = {
    "<identificador da entrada>": "entry",
    "<identificador da empresa>": "company_id",
    "<identificador da série>": "id",
    "<fingerprint>": "fingerprint",
}
PLACE = re.compile(r"<[^\s<>][^<>\n]*>")
PGPASS = re.compile(r"[^:\s]+:\d+:(?:\w+|\*):(\w+):<palavra-passe>")
TERMINAL = re.compile(r"\b(noutro|no primeiro|no outro|no) terminal\b(?: do `([^`]+)`)?", re.IGNORECASE)

# Seconds without anything new on the screen. Building can be quiet for long, but not in the middle of a line.
QUIET = 600
QUIET_IN_A_LINE = 60
# Seconds until a program that asks for a password stops showing what is typed.
HIDING = 10

Block = collections.namedtuple("Block", "line kind text section before")


class Failed(Exception):
    """The guide can't be followed any further."""


def read_blocks(guide):
    """Every block of the guide, with the section where it is and the text before it."""
    blocks, section, before, opened = [], "", [], None
    for number, line in enumerate(guide.splitlines(), 1):
        fence = re.match(r"( *)```(\S*)\s*$", line)
        if opened:
            if fence and not fence[2]:
                start, indent, kind = opened
                text = "\n".join(each[indent:] if not each[:indent].strip() else each for each in inside)
                blocks.append(Block(start, kind, text, section, "\n".join(before)))
                before, opened = [], None
            else:
                inside.append(line)
        elif fence:
            opened, inside = (number, len(fence[1]), fence[2]), []
        elif line.startswith("#"):
            section, before = line.lstrip("#").strip(), []
        else:
            before.append(line)
    if opened:
        raise Failed(f"the block of line {opened[0]} never ends")
    return blocks


def way(block):
    """What to do with a block, or nothing if it's of a kind that isn't here."""
    lines = [line for line in block.text.splitlines() if line.strip()]
    if block.kind == "sh" and lines:
        return "type"
    if block.kind == "text" and lines and all(line.startswith("\\") for line in lines):
        return "type in psql"
    if block.kind == "text" and lines and all(PGPASS.fullmatch(line) for line in lines):
        return "write in ~/.pgpass"
    return None


def route(blocks):
    """The blocks to follow. Without one of the sections, there would be less to follow and no error."""
    missing = [name for name in ROUTE if not any(block.section == name for block in blocks)]
    if missing:
        raise Failed(f"the guide has no blocks in {', '.join(missing)}. See ROUTE, in {Path(__file__).name}")
    return [block for name in ROUTE for block in blocks if block.section == name]


class Terminal:
    """A bash that someone could be using, with everything that is on its screen."""

    everyone = []

    def __init__(self, folder, environment):
        self.service = None
        self.in_psql = False
        self.seen = b""
        self.printed = 0
        # Nothing else writes this, so it's certain that a command ended, and how.
        self.mark = secrets.token_hex(8)
        self.process, self.screen = pty.fork()
        if self.process == 0:
            # Whatever happens, this copy of the program can't go on.
            try:
                # A program that starts in the background ignores Ctrl-C, and so would everything here.
                signal.signal(signal.SIGINT, signal.SIG_DFL)
                os.chdir(folder)
                prompts = {"PS1": f"[{self.mark} $?] ", "PS2": f"[{self.mark} more] "}
                # `pipefail` only changes how a line ends: what fails before a `|` is a failure too.
                options = ["--norc", "--noediting", "-o", "pipefail", "-i"]
                os.execvpe("bash", ["bash", *options], {**environment, **prompts})
            finally:
                os._exit(1)
        fcntl.ioctl(self.screen, termios.TIOCSWINSZ, struct.pack("HHHH", 50, 200, 0, 0))
        self.everyone.append(self)
        self.wait_for(lambda text: self.prompt(text))

    @classmethod
    def read_all(cls):
        """Also from the others: a program stops if nobody reads what it writes."""
        screens = {each.screen: each for each in cls.everyone}
        for screen in select.select(list(screens), [], [], 0.05)[0]:
            try:
                new = os.read(screen, 65536)
            except OSError:
                # In Linux, this is how a terminal that closed says so.
                new = b""
            if new:
                screens[screen].seen += new
            else:
                screens[screen].close()

    def everything(self, start=0):
        """Also what was written over."""
        text = self.seen[start:].decode("utf-8", "replace")
        return re.sub(r"\x1b(?:\[[0-9;?]*[A-Za-z]|[78])", "", text)

    def text(self, start=0):
        text = self.everything(start)
        # Whoever goes back to the start of a line writes over it, as `apt` does to count.
        return re.sub(r"[^\n]*\r(?!\n)", "", re.sub(r"\r+\n", "\n", text))

    def prompt(self, text):
        return re.search(rf"\[{self.mark} (\d+|more)\] $", text)

    def send(self, text):
        os.write(self.screen, text.encode())

    def wait_for(self, found, start=0):
        """Waits until something is on the screen. `found` receives what is there since `start`."""
        size, since = len(self.seen), time.monotonic()
        while True:
            text = self.text(start)
            result = found(text)
            if result:
                return result
            if self not in self.everyone:
                raise Failed("the terminal closed")
            if len(self.seen) != size:
                size, since = len(self.seen), time.monotonic()
            quiet = time.monotonic() - since
            last = text.rsplit("\n", 1)[-1]
            if last and quiet > QUIET_IN_A_LINE:
                raise Failed(f"nothing else happened after this. If it's a question, add the answer to QUESTIONS: {last!r}")
            if quiet > QUIET:
                raise Failed(f"nothing happened for {QUIET} seconds")
            self.read_all()

    def hides_what_is_typed(self):
        return not termios.tcgetattr(self.screen)[3] & termios.ECHO

    def close(self):
        if self in self.everyone:
            self.everyone.remove(self)
            with contextlib.suppress(ProcessLookupError, PermissionError):
                os.killpg(self.process, signal.SIGHUP)
            os.close(self.screen)
            with contextlib.suppress(ProcessLookupError):
                os.kill(self.process, signal.SIGKILL)
            os.waitpid(self.process, 0)


class Walk:
    """Someone who follows the guide."""

    def __init__(self, home, environment):
        self.home = Path(home)
        self.environment = {**environment, "HOME": str(home)}
        self.passwords = {}
        self.last_password = None
        self.terminals = []
        self.current = self.previous = None

    def password(self, whose):
        # Made here, and gone with the machine.
        self.last_password = self.passwords.setdefault(whose, secrets.token_urlsafe(24))
        return self.last_password

    def screens(self):
        return "\n".join(terminal.text() for terminal in self.terminals)

    def shown(self, name):
        """The last value with this name, in the answers in JSON."""
        values = re.findall(rf'"{name}": ?"([^"]+)"', self.screens())
        if not values and name == "company_id":
            # Before anyone signed in, the command that created it is the only one that said it.
            values = re.findall(r"Identificador da empresa: (\S+)", self.screens())
        if not values:
            raise Failed(f"nothing showed `{name}` before")
        return values[-1]

    def code(self):
        codes = re.findall(r"Código de convite: (\S+)", self.screens())
        if not codes:
            raise Failed("nothing showed an invitation code before")
        return codes[-1]

    def never_shown(self):
        """What can't be on a screen: the passwords, the private key and the session."""
        found = list(self.passwords.values())
        for key in self.home.glob("open-fatura-dados/**/*.pem"):
            found += [line for line in key.read_text().splitlines() if not line.startswith("-----")]
        for session in self.home.glob("open-fatura-dados/sessao"):
            values = [line.split("\t")[6] for line in session.read_text().splitlines() if line.count("\t") == 6]
            # The time comes first, and the session by itself is already too much.
            found += [value.split(".", 1)[-1] for value in values]
        return [each for each in found if each]

    def hide(self, text):
        # The program shows the code on purpose, to whoever installs it.
        codes = re.findall(r"Código de convite: (\S+)", self.screens())
        for each in [*self.never_shown(), *codes]:
            text = text.replace(each, "(hidden)")
        return text

    def say(self, terminal):
        self.show(terminal)
        self.look_for_secrets([terminal])

    def look_for_secrets(self, terminals):
        hidden = self.never_shown()
        if any(each in terminal.everything() for terminal in terminals for each in hidden):
            raise Failed("a password, the private key or the session was on the screen")

    def show(self, terminal):
        """Shows what is new in a terminal, without what nobody else can know."""
        text = terminal.text(terminal.printed)
        terminal.printed = len(terminal.seen)
        prompt = terminal.prompt(text)
        if prompt:
            # It goes with the next command.
            text = text[: prompt.start()]
            terminal.printed -= len(prompt[0])
        text = re.sub(rf"\[{terminal.mark} \d+\] ", "$ ", text)
        text = re.sub(rf"\[{terminal.mark} more\] ", "> ", text)
        if text:
            print(self.hide(text), end="" if text.endswith("\n") else "\n", flush=True)

    def say_all(self):
        for number, terminal in enumerate(self.terminals, 1):
            new = terminal.text(terminal.printed)
            prompt = terminal.prompt(new)
            if new and not (prompt and prompt.start() == 0):
                print(f"--- what is new in terminal {number}")
                self.show(terminal)
        self.look_for_secrets(self.terminals)

    def check_services(self):
        """What runs until someone stops it has to be there at the end."""
        for terminal in self.terminals:
            if terminal.service:
                ended = terminal.prompt(terminal.text())
                if ended or terminal not in Terminal.everyone:
                    raise Failed(f"{terminal.service} ended by itself{f', with {ended[1]}' if ended else ''}")

    def go_to_terminal(self, before):
        """Follows what the text says about terminals. Without anything, it goes on in the same one."""
        said = list(TERMINAL.finditer(before))
        if len(said) > 1:
            raise Failed(f"the text sends to more than one terminal: {', '.join(each[0] for each in said)}")
        if not said:
            target = self.current or self.open(before)
        else:
            which, service = said[0][1].lower(), said[0][2]
            if which == "noutro":
                target = self.open(before)
            elif which == "no primeiro" and self.terminals:
                target = self.terminals[0]
            elif which == "no outro" and self.previous:
                target = self.previous
            elif service:
                target = next((each for each in self.terminals if each.service == service), None)
            else:
                target = None
            if not target:
                raise Failed(f"there is no such terminal: {said[0][0]}")
            if service and "Ctrl-C" in before:
                self.stop(target)
        if target is not self.current:
            self.previous, self.current = self.current, target
        return target

    def open(self, before):
        code = self.home / "open-fatura"
        terminal = Terminal(code if self.terminals and "na pasta do código" in before else self.home, self.environment)
        self.terminals.append(terminal)
        return terminal

    def stop(self, terminal):
        start = len(terminal.seen)
        terminal.send("\x03")
        ended = terminal.wait_for(terminal.prompt, start)
        self.say(terminal)
        if ended[1] != "0":
            raise Failed(f"{terminal.service} ended with {ended[1]}")
        terminal.service = None

    def fill(self, text):
        for place in PLACE.findall(text):
            if place not in PLACES:
                raise Failed(f"nobody knows what to put in {place}. See PLACES, in {Path(__file__).name}")
            text = text.replace(place, self.shown(PLACES[place]))
        return text

    def type(self, terminal, line):
        """Types a line, answers what it asks and waits for the end."""
        start = len(terminal.seen)
        terminal.send(line + "\n")
        if line in WAITING:
            self.answer(terminal, WAITING[line](self))
        service = next((name for name in SERVICES if f"{name} " in f"{line} "), None)
        answered = set()

        def next_event(text):
            prompt = terminal.prompt(text)
            if prompt:
                return "end", prompt[1]
            if re.search(r"(?:^|\n)\w+=[#>] $", text):
                return "psql", None
            if service and SERVICES[service] in text and text.endswith("\n"):
                return "ready", None
            for pattern, answer in QUESTIONS:
                asked = re.search(rf"(?:^|\n)[^\S\n]*{pattern}$", text)
                if asked:
                    return "question", (pattern, answer, asked)
            return None

        since = start
        while True:
            event, detail = terminal.wait_for(next_event, since)
            if event != "question":
                break
            pattern, answer, asked = detail
            if pattern in answered:
                raise Failed(f"the answer to this isn't accepted: {asked[0].strip()}")
            answered.add(pattern)
            since = len(terminal.seen)
            self.answer(terminal, answer(self, asked) if callable(answer) else answer)
        self.say(terminal)
        terminal.in_psql = event == "psql"
        terminal.service = service if event == "ready" else None
        if event == "end" and service:
            raise Failed(f"{service} ended with {detail} instead of staying")
        if event == "end" and detail not in ("0", "more"):
            raise Failed(f"this ended with {detail}: {line}")
        # `curl` succeeds even when the answer is a refusal, and so does `psql` when the database gives an error or
        # it doesn't know a command.
        refusals = r'(?m)^(?:\{"status":[45]\d\d|(?:psql:\S+ )?(?:ERROR:  |invalid command \\)).*'
        refused = re.search(refusals, terminal.text(start))
        if refused:
            raise Failed(f"this was refused: {refused[0]}")
        return detail == "more"

    def answer(self, terminal, answer):
        until = time.monotonic() + HIDING
        while answer in self.passwords.values() and not terminal.hides_what_is_typed():
            if time.monotonic() > until:
                raise Failed("this asks for a password, and the screen shows what is typed")
            terminal.read_all()
        terminal.send(answer + "\n")

    def follow(self, block):
        how = way(block)
        if not how:
            raise Failed(f"nobody knows what to do with a block of `{block.kind}` like this. See `way`, in {Path(__file__).name}")
        terminal = self.go_to_terminal(block.before)
        if how == "write in ~/.pgpass":
            if "`~/.pgpass`" not in block.before:
                raise Failed("the text doesn't say to write this in ~/.pgpass")
            lines = [line.replace("<palavra-passe>", self.password(PGPASS.fullmatch(line)[1])) for line in block.text.split()]
            (self.home / ".pgpass").write_text("\n".join(lines) + "\n")
            print(block.text)
            return
        if terminal.service:
            raise Failed(f"{terminal.service} is running in this terminal")
        if terminal.in_psql != (how == "type in psql"):
            raise Failed("this terminal is in psql" if terminal.in_psql else "this terminal isn't in psql")
        more = False
        for line in self.fill(block.text).splitlines():
            if line.strip():
                more = self.type(terminal, line)
        if more:
            raise Failed("the block ends in the middle of a command")


def follow_all(walk, blocks):
    """Follows the route, and says what happened to every block of the guide."""
    results = {}
    steps = route(blocks)
    try:
        for number, block in enumerate(steps, 1):
            where = f"line {block.line} of the guide"
            print(f"\n=== {number} of {len(steps)}: line {block.line}, {block.section}", flush=True)
            start = time.monotonic()
            results[block] = ("**failed**", None)
            walk.follow(block)
            results[block] = ("followed", time.monotonic() - start)
        where = "the end of the guide"
        Terminal.read_all()
        walk.check_services()
        walk.say_all()
    except Failed as failure:
        reasons = [str(failure)]
        # What the others wrote can explain it, and can also have a secret.
        try:
            Terminal.read_all()
            walk.say_all()
        except Failed as other:
            reasons += [str(other)] if str(other) not in reasons else []
        return results, walk.hide(f"{where}: {'. Also: '.join(reasons)}")
    return results, None


def report(blocks, results):
    steps = route(blocks)
    followed = sum(1 for result, _ in results.values() if result == "followed")
    lines = [
        f"{followed} of {len(steps)} blocks followed. "
        f"The other {len(blocks) - len(steps)} of the guide aren't in the route to the first invoice.",
        "",
        "| Line | Section | Block | Result | Time |",
        "|---|---|---|---|---|",
    ]
    for block in blocks:
        result, took = results.get(block, ("**not reached**" if block in steps else "not in the route", None))
        first = next((line for line in block.text.splitlines() if line.strip()), "").replace("|", "\\|")
        time_taken = "" if took is None else f"{took:.0f} s"
        lines.append(f"| {block.line} | {block.section} | `{first[:70]}` | {result} | {time_taken} |")
    return "\n".join(lines)


def wrong_in_pdf(text, number):
    """What the invoice should have and doesn't. The number is the one that the program answered. The rest is
    what the guide asks for, worked out here: 2 hours at 10 €, with VAT at 23%."""
    words = text.split()
    text = " ".join(words)
    expected = [
        "Impressor de testes: este documento não tem valor",
        number,
        "Produtor Fictício",
        "Documento emitido para fins de Formação",
        "Cliente de Exemplo",
        "Hora de trabalho 2 h 10,00 € 23% 20,00 €",
        "Total sem IVA 20,00 €",
        "IVA 4,60 €",
        "Total 24,60 € (sem valor)",
    ]
    # The company isn't there, and no document can say that the program is certified.
    refused = ["Empresa de Exemplo", "Processado por programa certificado"]
    return [
        *(f"the PDF doesn't have: {each}" for each in expected if each not in text),
        # In the middle of the page, one or more letters at a time.
        *(["the PDF doesn't have the watermark"] if "FORMAÇÃO" not in "".join(words) else []),
        *(f"the PDF can't have: {each}" for each in refused if each in text),
    ]


def read_pdf(file):
    if not file.is_file():
        raise Failed(f"there is no {file}")
    # Only now, so that the guide never depends on it.
    subprocess.run(["sudo", "apt-get", "install", "--yes", "--quiet", "--no-install-recommends", "poppler-utils"], check=True)
    # In the order it was written. By position, the watermark falls between a name and its amount.
    done = subprocess.run(["pdftotext", "-raw", str(file), "-"], stdout=subprocess.PIPE, text=True)
    if done.returncode:
        raise Failed(f"the PDF doesn't open: pdftotext ended with {done.returncode}")
    return done.stdout


def commit(folder):
    return subprocess.run(["git", "-C", str(folder), "rev-parse", "HEAD"], check=True, stdout=subprocess.PIPE, text=True).stdout


def follow_in_this_machine(blocks):
    home = Path.home()
    already = [name for name in ("open-fatura", "open-fatura-dados", ".pgpass") if (home / name).exists()]
    if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted" or already:
        return (
            "ERROR: this installs programs and writes in the home folder, so it only runs in an empty machine of "
            "GitHub. --list says what it would do"
        )
    keep = ["PATH", "LANG", "USER", "LOGNAME", "SHELL", "RUSTUP_HOME", "CARGO_HOME"]
    environment = {name: os.environ[name] for name in keep if name in os.environ}
    # The guide clones what is in GitHub. This gives the commit being tested to the same command.
    source = "file://" + urllib.parse.quote(str(REPOSITORY))
    environment.update(TERM="dumb", GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0=f"url.{source}.insteadOf", GIT_CONFIG_VALUE_0=ADDRESS)
    walk = Walk(home, environment)
    results, failure = follow_all(walk, blocks)
    summary = report(blocks, results)
    print(f"\n{summary}\n")
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as file:
            file.write(f"{summary}\n" + (f"\n**ERROR:** {failure}\n" if failure else ""))
    if failure:
        return f"ERROR: {failure}"
    if commit(home / "open-fatura") != commit(REPOSITORY):
        return "ERROR: the guide didn't clone the commit being tested. See ADDRESS"
    text = read_pdf(home / "open-fatura-dados" / "fatura.pdf")
    print(text)
    wrong = wrong_in_pdf(text, walk.shown("document_number"))
    if wrong:
        return "\n".join(["ERROR:", *wrong])
    print("The guide was followed up to the invoice, and the invoice is right")
    return 0


def main(arguments):
    blocks = read_blocks(GUIDE.read_text())
    steps = route(blocks)
    if arguments == ["--list"]:
        for block in blocks:
            how = (way(block) or "UNKNOWN") if block in steps else "not in the route"
            print(f"line {block.line}: {how}: {block.text.splitlines()[0]}")
        return int(any(not way(block) for block in steps))
    if arguments:
        return __doc__
    try:
        return follow_in_this_machine(blocks)
    except Failed as failure:
        return f"ERROR: {failure}"
    finally:
        for terminal in list(Terminal.everyone):
            terminal.close()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
