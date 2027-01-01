#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Checks the rules in AGENTS.md that a machine can check.

Usage: [PR_TITLE=title] scripts/check_repository.py [commit-range]

Without a range, it checks the whole history of HEAD. It reads every version of every file
instead of diffs: a file that was committed and later deleted is still public, and diffs leave
out merges and binary files.

It never prints the values it finds, because CI logs are public.
"""

import os
import re
import subprocess
import sys

SECRET_NAME = re.compile(
    r"(^|/)(\.env(\..*)?|id_(rsa|dsa|ecdsa|ed25519)(_sk)?)$"
    r"|\.(pem|key|p12|pfx|jks|keystore|ppk|p8|p7b|cer|crt|der)$",
    re.IGNORECASE,
)
PRIVATE_KEY = re.compile(r"-{4,5} ?BEGIN [A-Z0-9 ]*PRIVATE KEY")
SAFT = re.compile(r"<(?:[\w.-]+:)?AuditFile\b")
NIF_FIELD = re.compile(
    r"<(?:[\w.-]+:)?(\w*TaxID|TaxRegistrationNumber|CompanyID)\b[^<>]*>([^<]*)"
)
# The example NIF used by the AT and the generic one for final consumers.
ALLOWED_NIFS = {"599999993", "999999990"}
MIGRATION = re.compile(r"servidor/migrations/(\d+)_[^/]*\.sql")
# https://www.conventionalcommits.org/en/v1.0.0/ only names feat and fix. The rest are the usual ones.
CONVENTIONAL = re.compile(
    r"(build|chore|ci|docs|feat|fix|perf|refactor|revert|style|test)(\([\w./-]+\))?!?: \S.*"
)
# Already in main, which can't be rewritten, when the rule was added. Never add to this list.
BEFORE_CONVENTIONAL = {
    "c1378c31ba10ce7d86868d00512564258fd98164",
    "d7884f1c6fe04049568ed9311e53436f4d052f6c",
    "d80b62eb3f1b4300a3d1b848044cf175067cd35e",
    "3951a3c682547327e9748bc094dc5fe324627af6",
    "1765b86cec9ffdf72e7a7c0f52bbd91d0c0125fb",
    "20015453b63163895d9608ef7eb3efd1bf9226db",
    "28c7a445a8e19a6586a1f29c3f8b48a6a0231708",
    "0e29ca142f29b113576e3b89acb6dbbb541df7e5",
    "2610bc0a64ba00a9e88b920c91887ec532a84c0d",
}


def git(*args):
    return subprocess.run(["git", *args], check=True, stdout=subprocess.PIPE).stdout.decode(
        errors="surrogateescape"
    )


def file_names(commits):
    """Every path that a commit in the range added or changed, including in merges."""
    log = git("log", "-m", "--no-renames", "--name-only", "-z", "--format=", commits, "--")
    return {name.lstrip("\n") for name in log.split("\0")} - {"", "\n"}


def objects(commits):
    """Yields (type, id, path, text) for every commit and file version new in the range."""
    listed = git("rev-list", "--objects", commits, "--").splitlines()
    with subprocess.Popen(
        ["git", "cat-file", "--batch"], stdin=subprocess.PIPE, stdout=subprocess.PIPE
    ) as reader:
        for entry in listed:
            object_id, _, path = entry.partition(" ")
            reader.stdin.write(f"{object_id}\n".encode())
            reader.stdin.flush()
            _, kind, size = reader.stdout.readline().split()
            content = reader.stdout.read(int(size))
            reader.stdout.read(1)
            if kind != b"tree":
                # Without the NUL bytes, ASCII text in UTF-16 reads like plain ASCII.
                yield kind.decode(), object_id, path, content.replace(b"\0", b"").decode("latin-1")


def has_other_nif(field, value):
    nifs = re.findall(r"\d{9}", value) if field == "CompanyID" else [value.strip()]
    return any(re.search(r"\d", nif) and nif not in ALLOWED_NIFS for nif in nifs)


def migrations(commit):
    """The number of each migration that is there, by its path."""
    names = git("ls-tree", "-z", "--name-only", "--full-tree", commit, "servidor/migrations/").split("\0")
    return {name: int(found[1]) for name in names if (found := MIGRATION.fullmatch(name))}


def low_migrations(commits):
    """The new ones that don't come after all of the ones that the base has, or that have the number of another one."""
    base, dots, head = commits.partition("..")
    if not dots:
        return set()
    before, after = migrations(base), migrations(head.lstrip(".") or "HEAD")
    new = {name: number for name, number in after.items() if name not in before}
    last, numbers = max(before.values(), default=0), list(after.values())
    return {name for name, number in new.items() if number <= last or numbers.count(number) > 1}


def check(commits, title):
    problems = {
        "files that must never be committed": {n for n in file_names(commits) if SECRET_NAME.search(n)},
        "private key in": set(),
        "SAF-T file with a NIF that isn't an example": set(),
        "commits without Signed-off-by (use: git commit -s)": set(),
        "not a conventional commit (use: type(scope): description)": set(),
        # Whoever already ran the last one looks up to date, and nobody would hear that this one is missing.
        "migrations that need a number after the last one of main": low_migrations(commits),
    }
    _, keys, nifs, unsigned, unconventional, _ = problems.values()

    for kind, object_id, path, text in objects(commits):
        if PRIVATE_KEY.search(text):
            keys.add(path or f"{kind} {object_id[:9]}")
        if kind == "blob" and SAFT.search(text):
            fields = {field for field, value in NIF_FIELD.findall(text) if has_other_nif(field, value)}
            if fields:
                nifs.add(f"{path}: {', '.join(sorted(fields))}")

    sign_off = "%(trailers:key=Signed-off-by,valueonly,separator=%x2C)"
    for line in git("log", "--no-merges", f"--format=%h %s%x00{sign_off}", commits, "--").splitlines():
        commit, _, signer = line.partition("\0")
        if not signer.strip():
            unsigned.add(commit)

    for line in git("log", "--no-merges", "--format=%H %s", commits, "--").split("\n")[:-1]:
        commit, _, subject = line.partition(" ")
        if commit not in BEFORE_CONVENTIONAL and not CONVENTIONAL.fullmatch(subject):
            unconventional.add(f"{commit[:9]} {subject}")
    if title and not CONVENTIONAL.fullmatch(title):
        # Anyone can write the title, and GitHub obeys commands that it finds in the log.
        unconventional.add("pull request title")
    return problems


def main():
    sys.stderr.reconfigure(errors="backslashreplace")
    try:
        problems = check(sys.argv[1] if len(sys.argv) > 1 else "HEAD", os.environ.get("PR_TITLE"))
    except subprocess.CalledProcessError:
        return 2  # Git has already explained why.
    for problem, places in problems.items():
        if places:
            print(f"ERROR: {problem}", *sorted(places), sep="\n  ", file=sys.stderr)
    if any(problems.values()):
        return 1
    print("Repository rules: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
