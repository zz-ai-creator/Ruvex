import unittest
from collections_pairs import LOOKUPS, OPERATIONS, decode


class CollectionsTests(unittest.TestCase):
    def test_work_and_digest_match_across_backends(self):
        cases = [f"{k} {n} 4 42 100" for k, sizes in OPERATIONS.items() for n in sizes]
        expected = {}
        self.assertEqual(len(list(decode("\n".join(cases), False, expected))), 21)
        for bad in (cases[:-1], cases * 2, [cases[0].replace("42", "12"), *cases[1:]],
                    [cases[0].replace("4 42", "8 42"), *cases[1:]]):
            with self.assertRaises(ValueError):
                list(decode("\n".join(bad), False, expected))
        extra = [f"{k} {n} 4 42 100" for k in LOOKUPS for n in (16, 256, 4096, 65536)]
        self.assertEqual(len(list(decode("\n".join(cases + extra), True, expected))), 16)
        extra[-1] = extra[-1].replace("42", "77")
        with self.assertRaises(ValueError):
            list(decode("\n".join(cases + extra), True, {}))


if __name__ == "__main__":
    unittest.main()
