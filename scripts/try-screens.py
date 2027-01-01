#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Starts everything that the screens need, with made up data, to try them in a browser.

Usage: scripts/try-screens.py [--built] [--empty] [--keep] [--https] [--port N] [-- command ...]
       scripts/try-screens.py --only-build

It makes a new Postgres, a key, three companies, their series and some invoices, all in a new folder that only you
can read, and says the address to open. Ctrl-C stops it, and deletes that folder.

  --built   don't compile anything, and use what is already there
  --only-build  compile everything, for --built, and stop
  --empty   only one company, with no series and a code for its administrator, as in a real installation
  --keep    leave the folder there at the end, with the data and the logs
  --https   with a certificate that nobody trusts, for a browser that only keeps the session over HTTPS, as WebKit
  --port N  where to listen. Without it, 8080 if nobody is there, or any other. With a command, any

With a command after `--`, it runs that instead of waiting, with the address and the accounts in
OPEN_FATURA_TRY, as JSON, and then stops. If it fails and there is a folder in OPEN_FATURA_FAILED, what each program
said stays there.

It needs Rust, Node, pnpm and the programs of Postgres 18 in PATH. The program is compiled with a made up
producer, so nothing that it issues is a real invoice (docs/servidor-http.md).
"""

import argparse
import datetime
import json
import os
import random
import re
import shutil
import signal
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROGRAMS = ROOT / "target/debug"
PASSWORD = "quatro palavras ao acaso"
# One for each company, because two can't have the same. The first is the example of the AT, and the others are made up,
# from the same range. To use others, this is the only place to change.
NIFS = ["599999993", "599999985", "599999977"]
COMPANY = {
    "nif": NIFS[0],
    "name": "Atelier Modelo, Lda.",
    "address": "Rua do Exemplo, 1",
    "city": "Lisboa",
    "postal_code": "1000-001",
    "time_zone": "Europe/Lisbon",
    "kind": "limited_by_quotas",
    "administrator": {"user_code": "rita", "name": "Rita Exemplo"},
}
# Whoever does the accounts of many companies signs in to each one.
OTHERS = [
    {**COMPANY, "nif": NIFS[1], "name": "Livraria Modelo, Lda.", "address": "Rua do Exemplo, 2"},
    {**COMPANY, "nif": NIFS[2], "name": "Padaria Modelo, Lda.", "address": "Rua do Exemplo, 3"},
]


def build():
    cargo = ["cargo", "build", "--locked"]
    subprocess.run(
        [*cargo, "-p", "open-fatura-servidor-http", "--features", "example-producer"],
        cwd=ROOT,
        check=True,
    )
    # What signs and what draws here are only for tests, and nothing that comes out of them is worth anything.
    subprocess.run([*cargo, "-p", "open-fatura-testes"], cwd=ROOT, check=True)
    # Through a shell, because npm can install pnpm without the line that says what runs it, and only a shell guesses.
    for command in ["pnpm install --frozen-lockfile", "pnpm build"]:
        subprocess.run(["sh", "-c", command], cwd=ROOT / "web", check=True)


# None of these goes to a connection on its way out: those get theirs from 32768 up in Linux, and from 49152 in macOS. The
# server only listens in 127.0.0.1, and whoever asks for localhost tries [::1] first. When the port was one of theirs, once in
# some thousands that connection went out from the same port, connected to itself, and got its own request as the answer.
PORTS = range(20000, 32768)


def free_port(wanted, is_for_a_person):
    # An address that is always the same is only good for people. Two runs at the same time would both take it.
    always = [wanted] if wanted else [8080] if is_for_a_person else []
    for port in [*always, *([] if wanted else random.sample(PORTS, 100))]:
        with socket.socket() as attempt:
            # To have it again right after stopping, as the server does. In macOS it also takes one that another program has in
            # every address, so it's not for the ones that nobody asked for.
            if port in always:
                attempt.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            try:
                attempt.bind(("127.0.0.1", port))
            except OSError:
                continue
            return port
    sys.exit(f"port {wanted} is taken" if wanted else "no port is free")


def wait_until(is_ready, process, log):
    limit = time.monotonic() + 30
    while not is_ready():
        if process.poll() is not None or time.monotonic() > limit:
            sys.exit(f"it didn't start:\n{log.read_text(errors='replace')}")
        time.sleep(0.05)


class Place:
    """Everything that has to stop at the end, in the order in which it started."""

    def __init__(self, port, secure_port=None):
        # Socket paths have to be short, about 100 characters.
        self.folder = Path(tempfile.mkdtemp(prefix="open-fatura-", dir="/tmp"))
        # What asks from here goes straight to the server, and a browser goes by the address.
        self.server = f"http://localhost:{port}"
        self.address = f"https://localhost:{secure_port}" if secure_port else self.server
        self.secure_port = secure_port
        self.processes = []
        self.environment = {
            "PATH": os.environ["PATH"],
            # Without a locale, Postgres doesn't start in macOS.
            "LC_ALL": "C",
            # The commands say the address where a code is used.
            "OPEN_FATURA_ORIGIN": self.address,
            "OPEN_FATURA_DATABASE": f"postgres://{str(self.folder).replace('/', '%2F')}/open_fatura",
        }
        self.port = port

    def start(self, name, command, is_ready, environment=None):
        log = self.folder / f"{name}.log"
        with log.open("wb") as output:
            # In a group of its own, or Ctrl-C would end them all at once, and not in order.
            process = subprocess.Popen(
                command,
                cwd=self.folder,
                env=environment or self.environment,
                stdin=subprocess.DEVNULL,
                stdout=output,
                stderr=output,
                start_new_session=True,
            )
        self.processes.append(process)
        wait_until(is_ready, process, log)

    def run(self, *command, **options):
        done = subprocess.run(
            [str(part) for part in command],
            cwd=self.folder,
            env=self.environment,
            stdin=subprocess.DEVNULL if "input" not in options else None,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            check=False,
            **options,
        )
        if done.returncode:
            sys.exit(f"{command[0]} failed:\n{done.stdout}")
        return done.stdout

    def command(self, name, content, *options):
        """One of the commands of docs/servidor-http.md, with the answers in a file."""
        answers = self.folder / f"{name}.json"
        answers.write_text(json.dumps(content))
        return self.run(PROGRAMS / "open-fatura", name, "--from", answers, "--yes", *options)

    def open_https(self):
        """Takes HTTPS and gives the server the same without it, as what stands in front of it in a real installation."""
        key, certificate = self.folder / "https.key", self.folder / "https.crt"
        self.run(
            "openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-keyout", key, "-out", certificate,
            "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost",
        )
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(certificate, key)
        door = socket.create_server(("127.0.0.1", self.secure_port), backlog=128)

        def pass_on(source, target):
            try:
                while content := source.recv(65536):
                    target.sendall(content)
            except OSError:
                pass
            finally:
                # Whoever still waits for the other half has to know that nothing else comes.
                for end in [source, target]:
                    try:
                        end.shutdown(socket.SHUT_RDWR)
                    except OSError:
                        pass

        def serve(connection):
            try:
                with context.wrap_socket(connection, server_side=True) as person:
                    with socket.create_connection(("127.0.0.1", self.port)) as server:
                        back = threading.Thread(target=pass_on, args=(server, person), daemon=True)
                        back.start()
                        pass_on(person, server)
                        back.join()
            except OSError:
                connection.close()

        def listen():
            while True:
                threading.Thread(target=serve, args=(door.accept()[0],), daemon=True).start()

        threading.Thread(target=listen, daemon=True).start()

    def create_company(self, company, has_series=True):
        """The address where its first administrator uses the code, its identifier, and the code."""
        code = self.folder / f"code-{company['nif']}"
        said = self.command("create-company", company, "--code-file", code)
        # Only one gets paid at the counter. With a series of invoice-receipts, every sale asks how it was paid.
        kinds = ["FT", "NC", "ND", "RG", *(["FR"] if company["nif"] == NIFS[2] else [])]
        for kind in kinds if has_series else []:
            series = {"company": company["nif"], "kind": kind, "code": "FORM2026"}
            self.command("create-series", series)
        where = re.search(r"http\S+/empresas/(\S+)/codigo", said)
        return {
            "id": where[1],
            "name": company["name"],
            "nif": company["nif"],
            "code_address": where[0],
            "code": code.read_text().strip(),
        }

    def open(self, companies, have_series=True):
        data = self.folder / "data"
        initdb = ["initdb", "--no-sync", "--auth=trust", "--encoding=UTF8", "--no-locale"]
        self.run(*initdb, "--username=postgres", "--pgdata", data)
        postgres = ["postgres", "-D", str(data), "-k", str(self.folder)]
        postgres += ["-c", "listen_addresses=", "-c", "shared_buffers=16MB"]
        psql = ["psql", "-X", "-q", "-v", "ON_ERROR_STOP=1", "-h", str(self.folder), "-U", "postgres"]
        answers = [*psql, "-c", "select 1"]
        self.start(
            "postgres",
            postgres,
            lambda: subprocess.run(answers, capture_output=True, check=False).returncode == 0,
        )
        self.run(*psql, input=(ROOT / "servidor/setup.sql").read_text())

        keys, door = self.folder / "keys", self.folder / "door"
        keys.mkdir(mode=0o700)
        # It makes a key that only lives while it runs, and leaves the public part there.
        sign = [str(PROGRAMS / "open-fatura-assinatura-de-teste"), str(keys), str(door)]
        self.start("signing", sign, door.exists)

        created = [self.create_company(company, have_series) for company in companies]

        serving = {
            **self.environment,
            "OPEN_FATURA_LISTEN": f"127.0.0.1:{self.port}",
            "OPEN_FATURA_SIGNING": str(door),
            "OPEN_FATURA_PRINTING": str(PROGRAMS / "open-fatura-impressao-de-teste"),
            "OPEN_FATURA_KEYS": str(keys),
            "OPEN_FATURA_SCREENS": str(ROOT / "web/dist"),
            # Whom the screens send people to talk to. All of it is made up.
            "OPEN_FATURA_CONTACT_NAME": "Apoio da Empresa de Exemplo",
            "OPEN_FATURA_CONTACT_EMAIL": "apoio+programa@exemplo.pt",
            "OPEN_FATURA_CONTACT_PHONE": "+351 200 000 000",
        }
        log = self.folder / "serve.log"
        self.start(
            "serve",
            [str(PROGRAMS / "open-fatura"), "serve"],
            lambda: "ready at" in log.read_text(errors="replace"),
            serving,
        )
        return created

    def last_words(self):
        """The end of each log, for when something goes wrong and the folder goes away."""
        logs = [(log.name, log.read_text(errors="replace")[-2000:]) for log in self.folder.glob("*.log")]
        return "\n".join(f"--- {name}\n{text}" for name, text in sorted(logs))

    def leave_logs(self, folder):
        folder.mkdir(parents=True, exist_ok=True)
        for log in self.folder.glob("*.log"):
            shutil.copyfile(log, folder / log.name)

    def close(self, keep):
        # Whoever is in a hurry presses Ctrl-C again, and that would leave half of it behind.
        for way_to_stop in [signal.SIGINT, signal.SIGTERM, signal.SIGHUP]:
            signal.signal(way_to_stop, signal.SIG_IGN)
        for process in reversed(self.processes):
            if process.poll() is None:
                # Postgres takes this one as "now", and the others end what they were doing.
                process.send_signal(signal.SIGINT)
                try:
                    process.wait(30)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
        # Only what this made, and only after everything that used it ended.
        if not keep:
            delete(self.folder)


def delete(folder):
    if sys.platform == "darwin":
        # A browser in a Mac makes the folders that every person has, such as `Library`, and they say that nobody can delete them.
        # Only these, because a socket has no such rules, and asking is an error.
        subprocess.run(["find", folder, "-type", "d", "-exec", "chmod", "-N", "{}", "+"], check=True)
    shutil.rmtree(folder)


class Person:
    """Asks what the screens ask, as in docs/contrato.md."""

    def __init__(self, place, company):
        self.company = f"/app/companies/{company['id']}"
        self.server, self.address = place.server, place.address
        # By hand, because Python only sends a `Secure` cookie by HTTPS. Browsers also do it to localhost.
        self.cookie = None
        # Each request says from which session it is, and the server refuses it if the cookie is of another one.
        self.entry = None

    def ask(self, method, path, body=None, **headers):
        request = urllib.request.Request(
            self.server + path,
            method=method,
            data=None if body is None else json.dumps(body).encode(),
            headers={
                "Origin": self.address,
                "Content-Type": "application/json",
                **({"Cookie": self.cookie} if self.cookie else {}),
                **({"Open-Fatura-Entry": self.entry} if self.entry else {}),
                **{name.replace("_", "-"): value for name, value in headers.items()},
            },
        )
        try:
            with urllib.request.urlopen(request, timeout=60) as answer:
                cookie = answer.headers.get("Set-Cookie")
                if cookie:
                    self.cookie = cookie.partition(";")[0]
                content = answer.read()
        except urllib.error.HTTPError as refusal:
            sys.exit(f"{method} {path}: {refusal.read().decode()}")
        return json.loads(content) if content else None

    def join(self, code, login):
        body = {"action": "join", "code": code, "login": login, "password": PASSWORD}
        self.ask("POST", f"{self.company}/codes/redeem", body)
        self.sign_in(login)

    def sign_in(self, login):
        body = {"login": login, "password": PASSWORD}
        self.entry = self.ask("POST", f"{self.company}/session", body)["entry"]

    def create(self, kind, content):
        new = str(uuid.uuid4())
        self.ask("PUT", f"{self.company}/{kind}/{new}", content, If_None_Match="*")
        return new


def months_ago(count, day):
    """A day that every month has."""
    today = datetime.date.today()
    months = today.year * 12 + today.month - 1 - count
    return datetime.date(months // 12, months % 12 + 1, day)


MONTHS = "janeiro fevereiro março abril maio junho julho agosto setembro outubro novembro dezembro".split()


def add_examples(person):
    """The customers, the services and the last invoices of a small company. All made up."""

    def customer(name, nif=None, address=None, postal_code=None, city=None, is_taxable_person=None):
        content = {"code": None, "nif": nif, "name": name, "address": address, "city": city}
        content |= {"postal_code": postal_code, "country": "PT", "is_taxable_person": is_taxable_person}
        return person.create("customers", content)

    def service(description, unit):
        content = {"code": None, "kind": "S", "description": description, "unit": unit, "usual": None}
        return person.create("products", content)

    every = person.ask("GET", f"{person.company}/series")["items"]
    series = next(it["id"] for it in every if it["kind"] == "FT")
    garage = customer("Oficina Exemplo, Lda.", "599999993", "Rua Exemplo, 1", "1000-001", "Lisboa", True)
    other_garage = customer("Oficina Exemplar, Lda.")
    bakery = customer("Padaria Exemplo")
    consulting = service("Consultoria", "h")
    training = service("Formação", "h")
    repair = service("Reparação", "un")
    service("Consulta", "un")

    last = months_ago(1, 28)
    before = months_ago(2, 28)
    month = MONTHS[last.month - 1]
    for day, who, product, description, quantity, price in [
        (before, other_garage, repair, None, "1", "80.00"),
        (last - datetime.timedelta(days=3), bakery, training, f"Formação, {month}", "2", "50.00"),
        (last, garage, consulting, f"Consultoria, {month}", "10", "40.00"),
    ]:
        line = {"product_id": product, "description": description, "quantity": quantity}
        line |= {"unit_price": price, "discount_percent": "0", "tax_region": "PT", "vat_category": "NOR"}
        line |= {"vat_percent": "23", "exemption_code": None, "tax_point_date": None}
        content = {"series_id": series, "date": day.isoformat(), "customer": {"record": who}}
        content |= {"payments": [], "withholdings": [], "waives_withholding": False}
        draft = person.create("drafts", {**content, "lines": [line]})
        check = person.ask("POST", f"{person.company}/drafts/{draft}/check")
        body = {"fingerprint": check["fingerprint"], "confirmed": check["to_confirm"]}
        person.ask("POST", f"{person.company}/drafts/{draft}/issue", body)


def main():
    options, command = sys.argv[1:], None
    if "--" in options:
        place = options.index("--")
        options, command = options[:place], options[place + 1 :]
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("--built", action="store_true")
    parser.add_argument("--only-build", action="store_true")
    parser.add_argument("--empty", action="store_true")
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--https", action="store_true")
    parser.add_argument("--port", type=int, default=0)
    options = parser.parse_args(options)
    if not options.built:
        build()
    if options.only_build:
        return 0

    # Whatever stops this script, it still stops the rest.
    for way_to_stop in [signal.SIGTERM, signal.SIGHUP]:
        signal.signal(way_to_stop, lambda *_: sys.exit(1))
    # With HTTPS, the port that someone asked for is the one of the address.
    asked = free_port(options.port, command is None)
    place = Place(free_port(0, False), asked) if options.https else Place(asked)
    # Until something says that all went well, also when it doesn't even start.
    code = 1
    try:
        # Whoever starts creates the first series in the screen.
        companies = place.open([COMPANY], False) if options.empty else place.open([COMPANY, *OTHERS])
        if options.https:
            place.open_https()
        known = {"address": place.address, "folder": str(place.folder), "password": PASSWORD}
        known |= {"companies": companies, "login": None if options.empty else "rita"}
        if not options.empty:
            for company in companies:
                person = Person(place, company)
                person.join(company.pop("code"), "rita")
                if company is companies[0]:
                    add_examples(person)
        if command:
            environment = {**os.environ, "OPEN_FATURA_TRY": json.dumps(known)}
            code = subprocess.run(command, env=environment, check=False).returncode
            return code
        [first, *_] = companies
        where = first["code_address"] if options.empty else f"{place.address}/empresas/{first['id']}"
        print(f"\nAbra {where} no Chrome, no Edge ou no Firefox.")
        print("(O Safari não guarda a sessão num endereço sem HTTPS.)\n")
        if options.empty:
            print(f"Escreva o código: {first['code']}\n")
        else:
            print(f"Nome: rita\nPalavra-passe: {PASSWORD}\n")
            print(f"Em {place.address} entra-se com o NIF. A Rita trabalha em três empresas, e entra em cada uma:")
            for company in companies:
                print(f"  {company['nif']}  {company['name']}")
            print("Só a Padaria Modelo tem faturas-recibo, e só lá se pergunta como recebeu.")
            print()
        after = "ficam lá" if options.keep else "apagam-se ao parar"
        print(f"Os dados são inventados, estão em {place.folder} e {after}.")
        print("Ctrl-C para parar.", flush=True)
        while all(process.poll() is None for process in place.processes):
            time.sleep(0.5)
        sys.exit(f"one of the programs ended:\n{place.last_words()}")
    except KeyboardInterrupt:
        print("\nA parar…", flush=True)
        return 0
    finally:
        try:
            if command and code and os.environ.get("OPEN_FATURA_FAILED"):
                place.leave_logs(Path(os.environ["OPEN_FATURA_FAILED"]))
        finally:
            place.close(options.keep)


if __name__ == "__main__":
    sys.exit(main())
