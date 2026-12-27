"""Check field probe selection and validation without starting subprocesses."""

from types import SimpleNamespace
import unittest
from unittest.mock import Mock

from differential import CHECK, LAYOUTS, Failure, Output, Runner, field_mutation


class FieldComparison(unittest.TestCase):
    def test_optional_store_reuses_each_reference_and_all_inputs(self):
        for enabled, flexible in ((False, False), (True, False), (False, True), (True, True)):
            with self.subTest(dictionary=enabled, flexible=flexible):
                args = SimpleNamespace(layout=None, dictionary=enabled, flexible=flexible)
                runner = Runner(args, float("inf"))
                runner.run = Mock()
                runner.run.return_value.atom_base.return_value = 29
                runner.run.return_value.read.side_effect = lambda schema: [(5,)] * len(schema)
                field_mutation(runner)

                def commands(name):
                    return [call.args[1:] for call in runner.run.call_args_list
                            if call.args[0] == name]

                references = commands("ruvex-field-mutation")
                self.assertEqual(len(references), 10)
                self.assertEqual(len(set(references)), 10)
                expected = [(29, *mode, layout) for mode in references for layout in LAYOUTS]
                self.assertEqual(commands("field_mutation"), expected)
                self.assertEqual(commands("dictionary"), expected if enabled else [])
                self.assertEqual(commands("flexible"), expected if flexible else [])
                stores = {"dictionary": enabled, "flexible": flexible}
                counts = {name: 1446 for name, used in stores.items() if used}
                self.assertEqual(runner.additional, counts)
                self.assertEqual(runner.validated, 1446 + sum(counts.values()))

    def test_bad_second_store_output_fails_even_after_primary_matches(self):
        for bad in (b"18\n42\n", b"17\n41\n", b"17\n", b"17\n42\n42\n"):
            with self.subTest(output=bad):
                runner = Runner(SimpleNamespace(layout=["mixed"]), float("inf"))
                runner.run = Mock(side_effect=[
                    Output("ruvex-field-mutation", b"17\n42\n"),
                    Output("field_mutation", b"17\n42\n"),
                    Output("dictionary", bad),
                ])
                with self.assertRaisesRegex(Failure, "dictionary"):
                    runner.pair("field-mutation", (), [(CHECK,)], [("mixed",)],
                                atom=True, also=("dictionary",))
                self.assertEqual(runner.validated, 1)
                self.assertFalse(runner.additional)


if __name__ == "__main__":
    unittest.main()
