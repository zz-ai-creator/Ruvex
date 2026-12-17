import unittest

import barriers
import run


class Barriers(unittest.TestCase):
    def test_offsets_are_bytes_in_delivered_script(self):
        source = "/* 🙂 */const c = 1n;".encode()
        case = dict(flags=[], harness=[], locale=[], scope="edition-review")
        for mode, prefix in [("strict", run.STRICT), ("sloppy", b"")]:
            packet = run.packet(case, mode, source, [b"ignored"])
            start = len(prefix) + source.index(b"const")
            self.assertEqual(barriers.token(packet, start), ("binding", "const"))
            self.assertEqual(barriers.token(packet, start + 6), ("identifier", "c"))
            self.assertEqual(barriers.token(packet, len(prefix) + len(source)), ("end", ""))
            with self.assertRaises(ValueError):
                barriers.token(packet, len(prefix) + len(source) + 1)

    def test_do_not_read_a_name_across_the_boundary(self):
        case = dict(flags=[], harness=[], locale=[], scope="edition-review")
        packet = run.packet(case, "sloppy", b"assertion", [b"assert"])
        self.assertEqual(barriers.token(packet, 0), ("identifier", "assertion"))
        with self.assertRaises(ValueError):
            barriers.token(packet, -1)

    def test_compile_offset_and_harness_ordinal_are_distinct(self):
        case = dict(flags=[], harness=["a.js", "b.js"], locale=[], scope="edition-review")
        packet = run.packet(case, "strict", b"Object.keys(a)", [b"foo", b"bar"])
        self.assertEqual(barriers.token(packet, len(run.STRICT)), ("identifier", "Object"))
        self.assertEqual(barriers.harness_name(case, packet, 1), "b.js")
        for i in (-1, 2):
            with self.assertRaises(ValueError):
                barriers.harness_name(case, packet, i)
        with self.assertRaises(ValueError):
            barriers.harness_name(dict(case, harness=["b.js"]), packet, 0)
