#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Tests of how try-screens.py chooses where the server listens, and of how it deletes what it made. Nothing starts."""

import importlib.util
import socket
import subprocess
import sys
import tempfile
import unittest
import unittest.mock
from pathlib import Path

# Python would leave a folder next to the script.
sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("try_screens", Path(__file__).resolve().parent / "try-screens.py")
screens = importlib.util.module_from_spec(spec)
spec.loader.exec_module(screens)


def listening(test, port=0):
    it = socket.socket()
    test.addCleanup(it.close)
    it.bind(("127.0.0.1", port))
    it.listen()
    return it.getsockname()[1]


class Folder(unittest.TestCase):
    @unittest.skipUnless(sys.platform == "darwin", "only a Mac has these rules")
    def test_what_a_browser_makes_for_a_person_is_deleted_with_the_rest(self):
        folder = Path(tempfile.mkdtemp(dir="/tmp"))
        # As the one of the server.
        door = socket.socket(socket.AF_UNIX)
        self.addCleanup(door.close)
        door.bind(str(folder / "door"))
        library = folder / "firefox" / "Library"
        library.mkdir(parents=True)
        subprocess.run(["chmod", "+a", "group:everyone deny delete", library], check=True)
        with self.assertRaises(PermissionError):
            library.rmdir()
        screens.delete(folder)
        self.assertFalse(folder.exists())


class Port(unittest.TestCase):
    def test_no_connection_goes_out_from_it(self):
        """If one did, it could connect to itself, and its own request would be the answer."""
        for _ in range(300):
            port = screens.free_port(0, is_for_a_person=False)
            self.assertGreater(port, 1024)
            self.assertLess(port, 32768)

    def test_the_one_of_someone_else_is_not_taken(self):
        taken = listening(self, screens.free_port(0, is_for_a_person=False))
        # Only after, or once in some thousands it would be the same one.
        free = screens.free_port(0, is_for_a_person=False)
        with unittest.mock.patch.object(screens.random, "sample", return_value=[taken, free]):
            self.assertEqual(screens.free_port(0, is_for_a_person=False), free)
        with unittest.mock.patch.object(screens.random, "sample", return_value=[taken]):
            with self.assertRaisesRegex(SystemExit, "no port is free"):
                screens.free_port(0, is_for_a_person=False)

    def test_only_one_that_was_asked_for_is_opened_again(self):
        """With SO_REUSEADDR, macOS also gives a port that another program has in every address, and nobody would notice.

        This doesn't try it against such a program: the test would have to listen in the whole network of whoever runs it."""
        asked = []

        class Socket(socket.socket):
            def setsockopt(self, *option):
                asked.append(option)
                super().setsockopt(*option)

        with unittest.mock.patch.object(screens.socket, "socket", Socket):
            port = screens.free_port(0, is_for_a_person=False)
            self.assertEqual(asked, [])
            screens.free_port(port, is_for_a_person=True)
            self.assertEqual(asked, [(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)])

    def test_two_runs_at_the_same_time_do_not_go_to_the_same_ones(self):
        some = {screens.free_port(0, is_for_a_person=False) for _ in range(20)}
        self.assertGreater(len(some), 10)

    def test_whoever_asks_for_one_gets_it_or_hears_that_it_is_taken(self):
        port = screens.free_port(0, is_for_a_person=False)
        self.assertEqual(screens.free_port(port, is_for_a_person=True), port)
        listening(self, port)
        with self.assertRaisesRegex(SystemExit, f"port {port} is taken"):
            screens.free_port(port, is_for_a_person=True)

    def test_whoever_asks_for_one_gets_it_again_right_after_stopping(self):
        for port in (screens.free_port(0, is_for_a_person=False), 0):
            with self.subTest(port):
                # The side that closes first keeps the port for a while.
                with socket.socket() as server:
                    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
                    server.bind(("127.0.0.1", port))
                    server.listen()
                    port = server.getsockname()[1]
                    with socket.create_connection(("127.0.0.1", port)) as client:
                        answer, _ = server.accept()
                        answer.close()
                        client.recv(1)
                self.assertEqual(screens.free_port(port, is_for_a_person=True), port)

    def test_people_get_the_same_address_if_it_is_free(self):
        with unittest.mock.patch.object(screens.socket, "socket"):
            self.assertEqual(screens.free_port(0, is_for_a_person=True), 8080)


if __name__ == "__main__":
    unittest.main()
