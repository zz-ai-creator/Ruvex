"""In-memory checks for ordered collection digests, probe output and CLI coverage."""

from contextlib import redirect_stdout
from io import StringIO
import subprocess
import unittest
from unittest.mock import patch

import ordered_check as checker


def direct(seed, terms, receivers):
    for _ in range(receivers):
        for term in terms:
            seed = (seed * 31 + term) % (1 << 64)
    return seed


def line(row):
    return " ".join(map(str, (*row[:4], *range(9), 1 << 24, *row[4:])))


class OrderModel(unittest.TestCase):
    def test_shuffle_and_special_keys(self):
        self.assertEqual(checker.order(3, 0), [1, 2, 0])
        self.assertEqual([checker.key_code(i, 0, True) for i in range(8)], [
            1, 2, 3, 4, 0, 0x7FF800007FF80000, 0x7FF000007FF00000, 0xFFF00000FFF00000,
        ])
        self.assertEqual(checker.key_code(1, 0xFFFFFFFF, True), 1)
        self.assertEqual(checker.key_code(0, 0, False), 0x3FD800003FD80000)
        self.assertEqual(checker.key_code(8, 1, True), checker.key_code(8, 1, False))

    def test_affine_digest_matches_direct_replay(self):
        terms = [1, (1 << 64) - 1, 0, 0xFFFF0000FFF0]
        for count in (1, 2, 3, 64, 257, 16384):
            self.assertEqual(checker.digest(42, iter(terms), count), direct(42, terms, count))

    def test_overwrites_preserve_order_and_reinsertions_move_to_tail(self):
        # Use a fixed schedule independent of the shuffle. Map values have
        # exact binary64 representations, listed here as their folded words.
        orders = [[1, 2, 0], [2, 0, 1], [0, 1, 2], [2, 1, 0]]
        count = 16_384 // 3
        hits = [0x4004000040040000, 0x3FE000003FE00000, 0x3FF800003FF80000]
        before = [2, 0x4002000040020000, 3, 0x400A0000400A0000, 1, 0x3FF400003FF40000]
        after = [1, 0x3FF400003FF40000, 3, 0x4013000040130000, 2, 0x400E0000400E0000]
        for mode, limit, terms in [
            (2, 131072, (hits, [3, 1, 2], before, after)),
            (7, 3, ([3, 1, 2], [3, 1, 2], [2, 3, 1], [1, 3, 2])),
        ]:
            with patch.object(checker, "order", side_effect=orders):
                row = checker.expected_row(0, mode, 3)
            self.assertEqual(row[:4], (3, count, limit, 2))
            self.assertEqual(row[4:], tuple(direct(0, seq, count) for seq in terms))


class ProbeOutput(unittest.TestCase):
    def test_reject_corruption_in_every_field(self):
        expected = [checker.expected_row(0, 2, n) for n in (1, 3)]
        first, second = map(line, expected)

        def check(raw):
            return checker.check_output(raw, expected, 2, "wide", "probe")

        self.assertEqual(check(f"{first}\r\n{second}\r\n".encode()), 2)
        for raw in [b"", b"\xff", f"{first}\n".encode(), f"{first}\n{second}".encode(),
                    f"{first}\n{first}\n".encode(), f"{second}\n{first}\n".encode(),
                    f"{first} 0\n{second}\n".encode(), f"{first}\n{second}\n\n".encode()]:
            with self.assertRaises(checker.Failure):
                check(raw)
        for index in range(18):
            tokens = first.split()
            if 4 <= index <= 12:
                tokens[index] = "-1"
            elif index == 13:
                tokens[index] = "0"
            else:
                tokens[index] = str(int(tokens[index]) ^ 1)
            with self.subTest(index=index), self.assertRaises(checker.Failure):
                check((" ".join(tokens) + "\n" + second + "\n").encode())
        for token in ("+1", "01", "1.0", str(1 << 64)):
            with self.assertRaises(checker.Failure):
                check(f"{token}{first[1:]}\n{second}\n".encode())

    def test_exit_status_and_diagnostics(self):
        for reject, code, out, err in [
            (True, 0, b"", b""), (True, 1, b"", b"unexpected error"),
            (True, 1, b"content", b"ordered_storage SEED MODE usage"),
            (True, -1, b"", b"ordered_storage SEED MODE usage"),
            (False, 1, b"", b""), (False, 0, b"data", b"warning"),
        ]:
            result = subprocess.CompletedProcess([], code, out, err)
            with patch.object(subprocess, "run", return_value=result), self.assertRaises(checker.Failure):
                checker.invoke("probe", (), float("inf"), reject)
        with patch.object(subprocess, "run", side_effect=subprocess.TimeoutExpired([], 1)):
            with self.assertRaises(checker.Failure):
                checker.invoke("probe", (), float("inf"))
        with patch.object(subprocess, "run") as child, self.assertRaises(checker.Failure):
            checker.invoke("probe", (), 0)
        child.assert_not_called()

    def test_default_and_repeated_seeds(self):
        widths = (1, 3, 4, 7, 8, 9, 17, 31, 64, 127, 257, 1024, 4093)
        self.assertEqual(checker.WIDTHS, widths)
        invalid = [(), ("1",), ("-1", "0"), ("0", "-1"), ("0", "8"),
                   ("0", "2", "bogus"), ("0", "1", "wide", "extra")]
        for flags, seeds in [
            ([], [0, 1, 4091952262, 4294967295]),
            (["--seed", "8", "--seed", "5"], [8, 5]),
        ]:
            calls = []

            def fixture(seed, mode, width):
                return width, 16384 // width, 131072, 1, seed, mode, 3, 4

            def run(command, **kwargs):
                args = tuple(command[1:])
                calls.append(args)
                if args in invalid:
                    return subprocess.CompletedProcess(command, 1, b"", b"ordered_storage SEED MODE usage")
                seed, mode, _ = args
                raw = "".join(line(fixture(int(seed), int(mode), n)) + "\n" for n in widths)
                return subprocess.CompletedProcess(command, 0, raw.encode(), b"")

            output = StringIO()
            with patch.object(checker, "binary", return_value="probe"), \
                    patch.object(checker, "expected_row", fixture), \
                    patch.object(subprocess, "run", run), redirect_stdout(output):
                checker.main(["--bin-dir", ".", *flags])
            expected = [(str(seed), str(mode), arm) for seed in seeds for mode in range(8)
                        for arm in ("wide", "packed", "mixed")]
            self.assertEqual(calls, invalid + expected)
            counts = dict(field.split("=") for field in output.getvalue().split())
            self.assertEqual(int(counts["validated"]), len(expected) * 13)
            self.assertEqual(int(counts["digests"]), len(expected) * 52)
            self.assertEqual(int(counts["rejected"]), 7)
            self.assertEqual(int(counts["processes"]), len(expected) + 7)

    def test_invalid_seed_stops_before_any_child(self):
        with patch.object(subprocess, "run") as child:
            for token in ("-1", "1_000", "0x1", "4294967296"):
                with self.assertRaises(checker.Failure):
                    checker.main(["--bin-dir", ".", "--seed", "1", "--seed", token])
            child.assert_not_called()


if __name__ == "__main__":
    unittest.main()
