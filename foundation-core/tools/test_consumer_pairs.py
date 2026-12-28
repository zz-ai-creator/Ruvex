import unittest
from consumer_pairs import decode


class ConsumerTests(unittest.TestCase):
    def test_complete_and_unique(self):
        cases = [f"map {n} {n} 0 {262144 // n} 100" for n in (16, 256, 4096)]
        self.assertEqual(len(list(decode("map", "\n".join(cases)))), 3)
        for invalid in (cases[:-1], cases * 2, [cases[0].replace("16 16", "16 15"), *cases[1:]]):
            with self.assertRaises(ValueError):
                list(decode("map", "\n".join(invalid)))


if __name__ == "__main__":
    unittest.main()
