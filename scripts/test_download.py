#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Tests scripts/download.sh with a real curl and a server in this computer. Nobody waits: `sleep` only
writes down for how long it would."""

import os
import re
import socket
import subprocess
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent


class Download(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        sleep = self.folder / "sleep"
        sleep.write_text(f'#!/bin/sh\necho "$1" >> "{self.folder}/waits"\n')
        sleep.chmod(0o755)
        self.asked = 0

    def serve(self, *answers):
        """Each request gets the next answer, and then always the last one: a status, with what it says in
        `Retry-After` if it does. Without a status, the connection ends."""
        self.asked = 0
        test = self
        answers = [(it,) if isinstance(it, int) else it for it in answers]

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                status, *after = answers[min(test.asked, len(answers) - 1)] or [None]
                test.asked += 1
                if status is None:
                    self.close_connection = True
                    return
                self.send_response(status)
                if status in range(300, 400):
                    self.send_header("Location", "/closed")
                for value in after:
                    self.send_header("Retry-After", value)
                self.end_headers()
                self.wfile.write(b"the file")

            def log_message(self, *_):
                pass

        server = HTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        self.addCleanup(server.server_close)
        self.addCleanup(thread.join)
        self.addCleanup(server.shutdown)
        return f"http://127.0.0.1:{server.server_port}/file"

    def download(self, url, patience="300", **more):
        environment = {
            **os.environ,
            "PATH": f"{self.folder}:{os.environ['PATH']}",
            "DOWNLOAD_PATIENCE": patience,
            "GITHUB_ACTIONS": "",
            "no_proxy": "*",
            **more,
        }
        script = f'set -euo pipefail; source "{SCRIPTS}/download.sh"; download "the AT" "$1" "$2" 5; echo went on'
        arguments = ["bash", "-c", script, "fetch.sh", url, str(self.folder / "got")]
        return subprocess.run(arguments, env=environment, capture_output=True, text=True, timeout=60)

    def waits(self):
        file = self.folder / "waits"
        return [int(it) for it in file.read_text().split()] if file.exists() else []

    def test_a_site_that_answers_is_asked_once(self):
        done = self.download(self.serve(200))
        self.assertEqual((done.returncode, done.stdout, done.stderr), (0, "went on\n", ""))
        self.assertEqual((self.folder / "got").read_text(), "the file")
        self.assertEqual((self.asked, self.waits()), (1, []))

    def test_waits_longer_each_time_until_the_site_is_back(self):
        done = self.download(self.serve(None, 503, 500, 429, 408, 502, None, 200))
        self.assertEqual((done.returncode, done.stdout), (0, "went on\n"))
        self.assertEqual((self.folder / "got").read_text(), "the file")
        self.assertEqual(self.waits(), [5, 10, 20, 40, 60, 60, 60])

    def test_a_page_somewhere_else_is_not_the_file(self):
        """Such as the one that says that the site is closed for a while."""
        done = self.download(self.serve(302, 307, 200))
        self.assertEqual((done.returncode, self.waits()), (0, [5, 10]))
        done = self.download(self.serve(302), patience="1")
        self.assertEqual((done.returncode, done.stdout), (1, ""))
        self.assertIn("The site of the AT answered with 302", done.stderr.splitlines()[-1])
        self.assertFalse((self.folder / "got").exists())

    def test_waits_for_as_long_as_the_site_asks(self):
        date = "Mon, 28 Dec 2026 12:00:00 GMT"
        done = self.download(self.serve((429, "90"), (503, "2"), (429, date), 200))
        self.assertEqual((done.returncode, done.stdout), (0, "went on\n"))
        self.assertEqual(self.waits(), [90, 60, 60])

    def test_does_not_ask_before_the_time_that_the_site_said(self):
        done = self.download(self.serve((429, "3600")), patience="2")
        self.assertEqual((done.returncode, self.asked, self.waits()), (1, 1, []))
        self.assertIn("asks to wait for 3600 seconds. This isn't a problem of the code", done.stderr)

    def test_says_that_it_was_the_site_and_not_the_code(self):
        with socket.socket() as free:
            free.bind(("127.0.0.1", 0))
            closed = f"http://127.0.0.1:{free.getsockname()[1]}/file"
        for url, problem in [(closed, "didn't answer"), (self.serve(503), "answered with 503")]:
            done = self.download(url, patience="1")
            self.assertEqual((done.returncode, done.stdout), (1, ""))
            last = done.stderr.splitlines()[-1]
            self.assertIn(f"The site of the AT {problem}", last)
            self.assertIn("This isn't a problem of the code", last)
            self.assertIn(url, last)
            self.assertFalse((self.folder / "got").exists())
        # Never beyond the patience.
        self.assertEqual(set(self.waits()), {1})

    def test_github_shows_it_at_the_top(self):
        done = self.download(self.serve(503), patience="0", GITHUB_ACTIONS="true")
        self.assertEqual(done.returncode, 1)
        self.assertRegex(done.stdout, r"^::error title=Download failed::The site of the AT answered with 503")

    def test_an_address_that_is_wrong_is_ours_to_correct(self):
        done = self.download(self.serve(404), patience="2")
        self.assertEqual((done.returncode, self.asked, self.waits()), (1, 1, []))
        self.assertIn("Check the address in fetch.sh", done.stderr)
        self.assertNotIn("isn't a problem of the code", done.stderr)


class WhoDownloads(unittest.TestCase):
    def test_every_script_waits_for_the_site(self):
        """`curl` by itself gives up in less than a minute."""
        fetching = sorted(SCRIPTS.glob("fetch-*.sh"))
        self.assertGreater(len(fetching), 1)
        for script in fetching:
            text = script.read_text()
            self.assertIn("download.sh", text, script.name)
            self.assertIsNone(re.search(r"^\s*(curl|wget)\b", text, re.M), script.name)


if __name__ == "__main__":
    unittest.main()
