#!/usr/bin/env -S python3 -I
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Tests of how try-screens.py chooses where the server listens. Nothing starts."""

import importlib.util
import socket
import sys
import unittest
import unittest.mock
from pathlib import Path

# Python would leave a folder next to the script.
sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("try_screens", Path(__file__).resolve().parent / "try-screens.py")
screens = importlib.util.module_from_spec(spec)
spec.loader.exec_module(screens)


def listening(test, host, port=0):
    it = socket.socket()
    test.addCleanup(it.close)
    it.bind((host, port))
    it.listen()
    return it.getsockname()[1]


class Port(unittest.TestCase):
    def test_no_connection_goes_out_from_it(self):
        """If one did, it could connect to itself, and its own request would be the answer."""
        for _ in range(300):
            port = screens.free_port(0, is_for_a_person=False)
            self.assertGreater(port, 1024)
            self.assertLess(port, 32768)

    def test_the_one_of_someone_else_is_not_taken(self):
        for host in ("127.0.0.1", "0.0.0.0"):
            with self.subTest(host):
                taken = listening(self, host, screens.free_port(0, is_for_a_person=False))
                # Only after, or once in some thousands it would be the same one.
                free = screens.free_port(0, is_for_a_person=False)
                with unittest.mock.patch.object(screens.random, "sample", return_value=[taken, free]):
                    self.assertEqual(screens.free_port(0, is_for_a_person=False), free)
                with unittest.mock.patch.object(screens.random, "sample", return_value=[taken]), self.assertRaises(SystemExit):
                    screens.free_port(0, is_for_a_person=False)

    def test_two_runs_at_the_same_time_do_not_go_to_the_same_ones(self):
        some = {screens.free_port(0, is_for_a_person=False) for _ in range(20)}
        self.assertGreater(len(some), 10)

    def test_whoever_asks_for_one_gets_it_or_hears_that_it_is_taken(self):
        port = screens.free_port(0, is_for_a_person=False)
        self.assertEqual(screens.free_port(port, is_for_a_person=True), port)
        listening(self, "127.0.0.1", port)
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
