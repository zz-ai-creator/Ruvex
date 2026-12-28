"""Invariants for the standalone signed integer workload."""
import collections
import unittest

from signed_compare import smaller_numerators, word_boundaries
from integer_pairs import expected


class WorkloadTests(unittest.TestCase):
    def test_word_boundaries_include_reversed_counts_and_cancellation(self):
        cases = list(word_boundaries(517331))
        self.assertEqual(len(cases), 540)
        self.assertEqual(len({c.name for c in cases}), len(cases))
        self.assertEqual(cases, list(word_boundaries(517331)))
        counts = collections.Counter(c.op for c in cases)
        self.assertEqual(counts, {"shl": 160, "shr": 160, "and": 60, "or": 60,
                                  "xor": 60, "neg": 20, "not": 20})
        for c in cases:
            c.line(64)
            if c.op in ("shl", "shr"):
                reverse = "shl" if c.op == "shr" else "shr"
                self.assertEqual(expected(c.op, c.x, c.y), expected(reverse, c.x, -c.y))
            if c.name.endswith("-opposite"):
                self.assertEqual(expected(c.op, c.x, c.y), 0 if c.op == "and" else -1)
            if c.op == "xor" and c.name.endswith("-near"):
                self.assertEqual(c.x ^ c.y, 1)

    def test_smaller_numerators_include_close_and_distant_pairs(self):
        cases = list(smaller_numerators(528199))
        self.assertEqual(len({c.name for c in cases}), 96)
        self.assertEqual(len(cases), 96)
        groups = collections.Counter()
        for c in cases:
            self.assertLess(abs(c.x), c.y)
            self.assertEqual((abs(c.x).bit_length() + 31) // 32, (c.y.bit_length() + 31) // 32)
            self.assertEqual(expected(c.op, c.x, c.y), c.x if c.op == "rem" else 0)
            groups[c.op, c.x < 0, c.y - abs(c.x) == 1] += 1
        self.assertEqual(len(groups), 8)
        self.assertEqual(set(groups.values()), {12})


if __name__ == "__main__":
    unittest.main()
