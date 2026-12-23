from hashlib import sha256
import json
import math
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
import differential as diff
import paired
import build_report
import bindings
import object_cases
import object_gate
import call_cases
import array_cases
import intrinsic_cases
import control_cases
import selection_cases
import loop_cases
import register_cases
import guard_cases
import forward_cases
import naming_cases
import leaf_cases
import integrity_cases
import array_text_cases
import enumeration_cases
import iteration_cases
import pattern_cases
import assignment_cases
import parameter_cases
import class_cases
import heritage_cases
import field_cases
import private_cases
import identifier_cases
import short_circuit_cases
import generator_cases
import array_creation_cases
import array_search_cases
import array_copy_cases
import array_movement_cases
import reflect_call_cases
import proxy_cases
import joint_iteration_cases
import template_cases
import element_cases
import view_access_cases
import function_text_cases
import property_access_cases
import nested_proxy_cases
import home_cases
import prefix_cases
import visit_cases
import fold_cases
import symbol_cases
import indexed_cases
import movement_cases
import binary_cases
import math_cases
import summation
import bigint_cases
import string_cases
import wrapper_cases
import bound_cases
import descriptor_cases
import json
from hashlib import sha256
from time import perf_counter


class PreciseSummationTests(unittest.TestCase):
    def test_rational_reference(self):
        tiny = math.ulp(0.0)
        self.assertEqual(diff.encode(summation.expected([])), diff.encode(-0.0))
        self.assertEqual(diff.encode(summation.expected([-0.0, 0.0])), diff.encode(0.0))
        self.assertEqual(summation.expected([1e308, 1e308, -1e308, tiny, -1e308]), tiny)
        self.assertTrue(math.isnan(summation.expected([math.inf, -math.inf])))
        self.assertEqual(summation.expected([1e308, 1e308]), math.inf)
        self.assertEqual(summation.expected([1., 2**-53]), 1.)
        self.assertEqual(summation.expected([1., 2**-53, tiny]), math.nextafter(1., 2.))

    def test_operand_inventory(self):
        rows = summation.cases()
        self.assertEqual(len({src for src, _ in rows}), 524)
        self.assertEqual(sha256(json.dumps(rows).encode()).hexdigest(),
                         "5271593a7f1eb291683d2e40f117822241ef8988e59b8efbf7e5ddc7b35ba4a1")


class PortableInventoryTests(unittest.TestCase):
    def test_unique_image_names_before_dict_construction(self):
        import ast
        import portable
        from pathlib import Path
        tree = ast.parse(Path(portable.__file__).read_text(encoding="utf8"))
        definitions = [s.value for s in tree.body if isinstance(s, ast.Assign)
                       and any(isinstance(t, ast.Name) and t.id == "CASES" for t in s.targets)]
        self.assertEqual(len(definitions), 1)
        self.assertIsInstance(definitions[0], ast.Dict)
        names = [ast.literal_eval(k) for k in definitions[0].keys]
        self.assertEqual(names, list(portable.CASES))
        self.assertIn("string-box-spread", names)
        self.assertIn("string-spread", names)


class ReferenceTests(unittest.TestCase):
    def test_independent_integer_completions_retain_both_engines(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from contextlib import redirect_stdout
        from io import StringIO

        for expected, actual, reference, status in [
            ("12", "12", "12", "match"),
            ("12", "12", "11", "bad-reference"),
            ("12", "11", "12", "mismatch"),
        ]:
            with self.subTest(status=status), TemporaryDirectory() as temp:
                directory = Path(temp) / "reference"
                binary = Path(__file__)
                with (patch("bindings.corpus", return_value=[("12", expected)]),
                      patch("bindings.reference_identity", return_value={"version": "sample"}),
                      patch("bindings.invoke", side_effect=["13", actual]),
                      patch("bindings.numeric_result", return_value=reference),
                      redirect_stdout(StringIO())):
                    code = bindings.run(binary, binary, directory, numeric_reference=binary)
                self.assertEqual(code, int(status != "match"))
                report = json.loads((directory / "summary.json").read_text(encoding="utf8"))
                row = json.loads((directory / "cases.jsonl").read_text(encoding="utf8"))
                self.assertEqual(report["node_disagreements"], 1)
                self.assertEqual((row["node_result"], row["reference"], row["status"]),
                                 ("13", reference, status))

    def test_numeric_reference_preserves_exact_number_results(self):
        from types import SimpleNamespace
        from contextlib import redirect_stdout
        from io import StringIO
        import sys

        def invoke(command, **options):
            wrapper = command[command.index("-c") + 1]
            output = StringIO()
            with patch.dict(sys.modules, {"_quickjs": SimpleNamespace(Context=lambda: engine)}), \
                    patch.object(sys, "argv", ["-c", "input"]), redirect_stdout(output):
                exec(wrapper, {})
            return SimpleNamespace(stdout=output.getvalue().encode("ascii"), stderr=b"")

        with patch("bindings.subprocess.run", side_effect=invoke):
            for value in [0, 0.0, 42.0, -5.0, 2147483647.0]:
                engine = SimpleNamespace(eval=lambda src: value)
                self.assertEqual(bindings.numeric_result("python", "input", perf_counter()+1), str(int(value)))
            for value in [False, True, None, "42", 1.5, -0.0, math.nan, math.inf, 2.**31, -(2.**31)]:
                engine = SimpleNamespace(eval=lambda src: value)
                with self.assertRaises(ValueError):
                    bindings.numeric_result("python", "input", perf_counter()+1)

    def test_expired_reference_budget_does_not_start_a_process(self):
        with patch("bindings.subprocess.run") as run:
            with self.assertRaises(TimeoutError):
                bindings.numeric_result("python", "42", perf_counter() - 1)
            run.assert_not_called()


class ObjectGateTests(unittest.TestCase):
    def test_control_cannot_drop_or_skip_cases(self):
        rows = [dict(source=s, expected=v, reference=v, candidate=v, status="match")
                for s, v in control_cases.corpus()]
        self.assertEqual(len({row["source"] for row in rows}), 128)
        self.assertEqual(object_gate.check(rows, "control"), {"match": 128})
        with self.assertRaises(ValueError):
            object_gate.check(rows[:-1], "control")
        for i in range(len(rows)):
            changed = rows.copy()
            changed[i] = dict(rows[i], status="unsupported", candidate="unsupported-runtime")
            with self.assertRaises(ValueError):
                object_gate.check(changed, "control")

    def test_intrinsic_inputs_are_frozen(self):
        rows = intrinsic_cases.corpus()
        self.assertEqual(len(rows), 128)
        self.assertEqual(len({src for src, _ in rows}), len(rows))
        self.assertEqual(sha256(json.dumps(rows).encode()).hexdigest(),
                         "c1c6f95f240824c7be84d2cb99577bb0c1c2b5a37e51a689408537aa5d65434f")

    def test_each_observation_is_checked(self):
        rows = [dict(source=s, expected=v, reference=v, candidate=v, status="match")
                for s, v in object_cases.corpus()]
        self.assertEqual(object_gate.check(rows)["match"], 128)
        for index, changes in ((0, dict(status="unsupported", candidate="unsupported-compile")),
                               (46, dict(candidate="process-error")), (10, dict(reference="bad")),
                               (1, dict(candidate="wrong answer"))):
            altered = rows.copy()
            altered[index] = {**rows[index], **changes}
            with self.assertRaises(ValueError):
                object_gate.check(altered)
        with self.assertRaises(ValueError):
            object_gate.check(rows[:-1])


    def test_call_gate_never_allows_a_new_gap(self):
        rows = [dict(source=s, expected=v, reference=v, candidate=v, status="match")
                for s, v in call_cases.corpus()]
        self.assertEqual(object_gate.check(rows, "call"), {"match": 128})
        for i in (25, 26, 22):
            changed = rows.copy()
            changed[i] = dict(rows[i], status="unsupported", candidate="unsupported-syntax")
            with self.assertRaises(ValueError):
                object_gate.check(changed, "call")
        with self.assertRaises(ValueError):
            object_gate.check(rows, "object")

    def test_no_exemptions_after_library_integration(self):
        for suite, module in (("array", array_cases), ("intrinsic", intrinsic_cases),
                              ("selection", selection_cases), ("loop", loop_cases),
                              ("register", register_cases), ("guard", guard_cases),
                              ("forward", forward_cases), ("naming", naming_cases),
                              ("leaf", leaf_cases), ("integrity", integrity_cases),
                              ("array-text", array_text_cases), ("enumeration", enumeration_cases),
                              ("iteration", iteration_cases),
                              ("patterns", pattern_cases),
                              ("assignments", assignment_cases),
                              ("parameters", parameter_cases),
                              ("classes", class_cases),
                              ("heritage", heritage_cases),
                              ("fields", field_cases),
                              ("private", private_cases),
                              ("identifiers", identifier_cases),
                              ("short-circuit", short_circuit_cases),
                              ("generators", generator_cases),
                              ("array-creation", array_creation_cases),
                              ("array-search", array_search_cases),
                              ("array-copy", array_copy_cases),
                              ("proxy", proxy_cases),
                              ("templates", template_cases),
                              ("elements", element_cases),
                              ("view-access", view_access_cases),
                              ("function-text", function_text_cases),
                              ("property-access", property_access_cases),
                              ("joint-iteration", joint_iteration_cases),
                              ("nested-proxy", nested_proxy_cases),
                              ("reflect-calls", reflect_call_cases),
                              ("array-movement", array_movement_cases),
                              ("home", home_cases),
                              ("prefix", prefix_cases),
                              ("symbols", symbol_cases), ("fold", fold_cases),
                              ("movement", movement_cases), ("indexed", indexed_cases), ("binary", binary_cases), ("visits", visit_cases), ("math", math_cases),
                              ("bigints", bigint_cases), ("strings", string_cases),
                              ("wrappers", wrapper_cases), ("bound", bound_cases), ("descriptor", descriptor_cases)):
            rows = [dict(source=s, expected=v, reference=v, candidate=v, status="match")
                    for s, v in module.corpus()]
            self.assertEqual(object_gate.check(rows, suite), {"match": 128})
            for i in (0, 10, 47, 62, 68, 83, 127):
                changed = rows.copy()
                changed[i] = dict(rows[i], status="unsupported", candidate="unsupported-runtime")
                with self.assertRaises(ValueError):
                    object_gate.check(changed, suite)


class PortableTests(unittest.TestCase):
    def test_source_encoding_roundtrip(self):
        import portable

        for name, (source, _) in portable.CASES.items():
            with self.subTest(case=name):
                if isinstance(source, bytes):
                    self.assertIn(name, ("function-units-le", "function-units-be"))
                    self.assertEqual(source.decode("utf-16", "surrogatepass"), portable.UNIT_SCRIPT)
                else:
                    self.assertEqual(source.encode("utf8").decode("utf8"), source)


class MatrixTests(unittest.TestCase):
    def test_one_executable_and_driver_for_every_suite(self):
        selected = {name: object_gate.SUITES[name] for name in ("object", "fold")}
        with TemporaryDirectory() as tmp, patch.object(object_gate, "SUITES", selected):
            root = Path(tmp)
            cli = root / "cli"
            cli.write_bytes(b"candidate")
            for name, (source, digest) in selected.items():
                folder = root / name
                folder.mkdir()
                rows = [dict(source=s, expected=v, reference=v, candidate=v, status="match")
                        for s, v in source.corpus()]
                (folder / "cases.jsonl").write_text("\n".join(map(json.dumps, rows)), encoding="utf8")
                receipt = dict(suite=name, corpus=digest, counts=dict(match=len(rows)),
                               driver=sha256(Path(bindings.__file__).read_bytes()).hexdigest(),
                               ruvex=sha256(cli.read_bytes()).hexdigest())
                summary = folder / "summary.json"
                summary.write_text(json.dumps(receipt), encoding="utf8")
            self.assertEqual(object_gate.matrix(root, cli)["matches"], 256)
            for key in ("ruvex", "driver", "corpus", "suite", "counts"):
                summary.write_text(json.dumps({**receipt, key: "changed"}), encoding="utf8")
                with self.assertRaisesRegex(ValueError, f"inconsistent {key}"):
                    object_gate.matrix(root, cli)
            summary.unlink()
            with self.assertRaises(FileNotFoundError):
                object_gate.matrix(root, cli)


class PowerTests(unittest.TestCase):
    def test_known_boundaries_and_reproducibility(self):
        cases = diff.power_cases(512)
        self.assertEqual(cases, diff.power_cases(512))
        self.assertEqual(len(cases), 512)
        self.assertEqual(cases[2]["expected"], "8000000000000000")
        self.assertEqual(cases[8]["expected"], "Thrown(RangeError)")
        self.assertEqual(cases[12]["expected"], "0000000000000001")
        with self.assertRaises(ValueError):
            diff.power_cases(12)


class PairTests(unittest.TestCase):
    def test_join_serial_batches(self):
        def sample(start, digest="A"):
            info = dict(source_sha256=digest, cargo="c", rustc="r")
            return info, {("vm", "default"): dict.fromkeys(range(start, start + 8), 100)}
        with patch("build_report.snapshot") as read:
            read.side_effect = [sample(0), sample(8)]
            _, groups = build_report.series(["first", "second"])
            self.assertEqual(len(groups["vm", "default"]), 16)
            for bad in [sample(0), sample(9), sample(8, "B")]:
                read.side_effect = [sample(0), bad]
                with self.assertRaises(ValueError):
                    build_report.series(["first", "second"])

    def test_different_actions_do_not_count_as_build_speedups(self):
        a = ({"action": "check"}, {})
        b = ({"action": "build"}, {})
        with patch("build_report.series", side_effect=[a, b]):
            with self.assertRaisesRegex(ValueError, "different build actions"):
                build_report.report(["first"], ["second"])
        with patch("build_report.snapshot", side_effect=[a, b]):
            with self.assertRaisesRegex(ValueError, "cannot pool"):
                build_report.series(["first", "second"])

    def test_percentiles(self):
        self.assertEqual(paired.quantile(list(range(1, 101)), 0.99), 99)
        self.assertEqual(paired.quantile([3, 1, 2], 0.5), 2)

    def test_gates(self):
        base = dict.fromkeys(range(16), 100)
        self.assertEqual(paired.compare(base, base)["observed"], "tie")
        self.assertTrue(paired.compare(dict.fromkeys(base, 60), base)["supported"])
        def threshold(n, cost):
            return paired.compare({i: cost if i < n else 100 for i in base}, base)["regression"]
        self.assertFalse(threshold(11, 106))
        self.assertFalse(threshold(12, 105))
        self.assertTrue(threshold(12, 106))

    def test_reject_incomplete_or_invalid_costs(self):
        base = dict.fromkeys(range(16), 100)
        for bad in [0, -1, math.nan, math.inf, None, True]:
            with self.assertRaises(ValueError):
                paired.compare(base | {1: bad}, base)
        with self.assertRaises(ValueError):
            paired.compare(dict.fromkeys(range(1, 17), 100), base)
        with self.assertRaises(ValueError):
            paired.compare({}, {})


class DifferentialTests(unittest.TestCase):
    def test_property_code_units(self):
        cases = diff.property_cases(256)
        self.assertEqual(len({c["source"] for c in cases}), 256)
        self.assertEqual(cases, diff.property_cases(256))
        self.assertEqual([cases[i]["expected"] for i in (3, 4, 5, 6)],
                         ["text:d834", "text:dd1e", "text:d800", "text:0000"])

    def test_integer_oracle(self):
        for a, b, expected in [(7, 3, (2, 1)), (7, -3, (-2, 1)), (-7, 3, (-2, -1)), (-7, -3, (2, -1))]:
            self.assertEqual(diff.quotient_remainder(a, b), expected)
        self.assertEqual(diff.quotient_remainder(7*(-3)+7, -3), (4, -2))
        cases = diff.integer_cases(256)
        self.assertEqual(cases, diff.integer_cases(256))
        self.assertEqual(len({c["source"] for c in cases}), 256)
        self.assertNotEqual(diff.canonical("1n"), diff.canonical("1"))
        self.assertEqual(diff.canonical("-123n"), "integer:-123")
        with self.assertRaises(ValueError):
            diff.canonical("-0n")

    def test_bitwise_oracle(self):
        cases = diff.bit_cases(256)
        self.assertEqual(len({c["source"] for c in cases}), 256)
        self.assertEqual(cases, diff.bit_cases(256))

    def test_binary64(self):
        self.assertNotEqual(diff.canonical("-0"), diff.canonical("0"))
        self.assertEqual(diff.canonical("0.125"), diff.canonical("125e-3"))
        self.assertEqual(diff.canonical("NaN"), diff.encode(math.nan))
        for bad in ["", "1 1", "OK", "nan", "1e999", "-inf"]:
            with self.assertRaises(ValueError):
                diff.canonical(bad)

    def test_text_output(self):
        self.assertEqual(diff.canonical('"🙂"'),diff.canonical(r'"\ud83d\ude42"'))
        self.assertEqual(diff.canonical(r'"\ud800"'),"text:d800")
        self.assertNotEqual(diff.canonical('"false"'),diff.canonical("false"))
        d=diff.Driver("fixture","dummy","console")
        with patch("differential.subprocess.run") as proc:
            proc.return_value.returncode=0
            proc.return_value.stdout='"🙂"\n'.encode()
            self.assertEqual(d.run("'x'",1),{"value":"text:d83dde42"})
        self.assertEqual(len(diff.string_cases(256)),256)

    def test_seeded_case_uniqueness(self):
        first = diff.corpus(256)
        self.assertEqual(first, diff.corpus(256))
        self.assertEqual(len({r["source"] for r in first}), len(first))

    def test_array_inputs(self):
        samples = array_cases.corpus()
        self.assertEqual(len(samples), 128)
        self.assertEqual(len(set(src for src, _ in samples)), 128)
        self.assertEqual(samples, array_cases.corpus())
        self.assertIn(("let a=[];a[4294967294]=1;a.length", "4294967295"), samples)
        self.assertIn(("0 in [,]", "false"), samples)

    def test_call_inputs(self):
        samples = call_cases.corpus()
        self.assertEqual(len(samples), 128)
        self.assertEqual(len(set(src for src, _ in samples)), 128)
        self.assertEqual(samples, call_cases.corpus())
        self.assertIn(("let f=1; f(missing)", "runtime-ReferenceError"), samples)

    def test_script_corpus(self):
        self.assertEqual(len(set(src for src, _ in bindings.corpus())), 128)
        with patch("bindings.subprocess.run") as run:
            run.return_value.returncode = 1
            run.return_value.stdout = b""
            for kind, expected in (("Expected", "unsupported-syntax"),
                                   ("InvalidToken", "parse-SyntaxError"),
                                   ("Limit", "process-error")):
                run.return_value.stderr = f"Compile(Syntax(Error {{ at: 5, kind: {kind} }}))".encode()
                self.assertEqual(bindings.invoke("test", "x", False, perf_counter()+3), expected)

    def test_object_inputs_and_unsupported_outcomes(self):
        cases = object_cases.corpus()
        self.assertEqual(len(cases), 128)
        self.assertEqual(cases, object_cases.corpus())
        self.assertEqual(len(set(s for s, _ in cases)), len(cases))
        with patch("bindings.subprocess.run") as run:
            run.return_value.returncode = 1
            run.return_value.stdout = b""
            for message, expected in [
                ("Compile(Unsupported(Span { start: 0, end: 4 }))", "unsupported-compile"),
                ("Unsupported(PrimitivePrototype)", "unsupported-runtime"),
                ("Unsupported(ObjectTransfer)", "unsupported-runtime"),
                ("Unsupported(ObjectPrototype)", "unsupported-runtime"),
                ("Unsupported(ObjectCoercion)", "unsupported-runtime"),
                ("Unsupported(Unlisted)", "process-error"),
                ("Thrown(TypeError)", "runtime-TypeError"),
                ("UnhandledError", "process-error")
            ]:
                run.return_value.stderr = message.encode()
                self.assertEqual(bindings.invoke("test", "x", False, perf_counter()+3), expected)

    def test_no_silent_pass(self):
        d = diff.Driver("fixture", "dummy", "expression")
        with patch("differential.subprocess.run") as proc:
            proc.return_value.returncode = 1
            self.assertEqual(d.run("0", 1)["error"], "exit")
            proc.return_value.returncode = 0
            proc.return_value.stdout = b"oops\n"
            self.assertEqual(d.run("0", 1)["error"], "invalid-output")
            proc.side_effect = diff.subprocess.TimeoutExpired("dummy", 1)
            self.assertEqual(d.run("0", 1)["error"], "timeout")
