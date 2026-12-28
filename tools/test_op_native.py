import unittest
from unittest.mock import Mock, patch

import op_native as probe


def fixture(cases=probe.ORDER):
    lines = [",".join(("kind", "count", *probe.TIMES, *probe.COUNTERS))]
    for kind, n in cases:
        values = (kind, n, 1, 2, 3, 4, n, n*8, n*8, n*8, n*4, n*8, n//2, n, 12, 24, 8)
        lines.append(",".join(map(str, values)))
    return lines


class NativeReceipts(unittest.TestCase):
    def test_scope_suite_separates_layouts_and_holdout(self):
        for validation, count in [(False, 12), (True, 4)]:
            order = probe.matrix(validation, False, True)
            data = "\n".join(fixture(order))
            self.assertEqual(len(probe.parse(data, False, validation, scopes=True)), count)
            with self.assertRaises(ValueError):
                probe.parse(data, False, not validation, scopes=True)
            with self.assertRaises(ValueError):
                probe.parse(data, False, validation)
        with self.assertRaises(ValueError):
            probe.matrix(False, True, True)

    def test_scope_processes_are_isolated_and_ordered(self):
        for reverse in (False, True):
            order = probe.matrix(False, False, True)
            if reverse:
                order.reverse()
            def run(args, **kwargs):
                self.assertEqual(args[:2], ["engine", "scopes"])
                self.assertEqual(args[3:], ["--reverse"] if reverse else [])
                rows = [key for key in order if key[0] == args[2]]
                return Mock(stdout="\n".join(fixture(rows)))
            with patch.object(probe.subprocess, "run", side_effect=run) as proc:
                data = probe.sample("engine", reverse, False, probe.time.monotonic(), scopes=True)
                self.assertEqual(list(data), order)
                self.assertEqual(proc.call_count, 4)

    def test_reverse_and_forward_are_equivalent(self):
        lines = fixture()
        a = probe.parse("\n".join(lines), False)
        b = probe.parse("\n".join(lines[:1]+lines[:0:-1]), True)
        self.assertEqual(len(a), 18)
        self.assertEqual(a, b)

    def test_invalid_matrix_or_accounting(self):
        lines = fixture()
        for rows in (lines[:-1], lines + lines[-1:], lines[:1]+lines[:0:-1],
                     [lines[0].replace("count", "size")]+lines[1:],
                     lines[:1]+[lines[1].replace(",256,", ",255,")]+lines[2:]):
            with self.assertRaises(ValueError):
                probe.parse("\n".join(rows), False)

    def test_native_holdout_cannot_replace_primary(self):
        data = "\n".join(fixture(probe.RESERVE))
        self.assertEqual(len(probe.parse(data, False, True)), 6)
        with self.assertRaises(ValueError):
            probe.parse(data, False)

    def test_paired_native_balances_direction_and_binary_order(self):
        a, b = Mock(), Mock()
        a.read_bytes.return_value, b.read_bytes.return_value = b"a", b"b"
        def run(binary, reverse, validation, start, fields=False, scopes=False):
            rows = probe.parse("\n".join(fixture(probe.RESERVE if validation else probe.ORDER)),
                               False, validation)
            for row in rows.values():
                row["allocation_ns"] = 1 if binary is a else 2
            return rows
        with patch.object(probe, "sample", side_effect=run) as sample:
            report = probe.paired(b, a)
            self.assertEqual(sample.call_count, 36)
            self.assertEqual([(call.args[0], call.args[1]) for call in sample.call_args_list[4:12]],
                             [(a, False), (b, False), (b, True), (a, True),
                              (b, False), (a, False), (a, True), (b, True)])
            self.assertEqual(report["rows"][0]["samples"]["allocation_ns"], [[1]*16, [2]*16])
            holdout = probe.paired(b, a, True)
            self.assertNotIn("rows", holdout)
            self.assertEqual(holdout["totals_ns"]["allocation_ns"], [[6]*16, [12]*16])

    def test_paired_native_rejects_different_heap_work(self):
        binary = Mock()
        binary.read_bytes.return_value = b"a"
        rows = probe.parse("\n".join(fixture()), False)
        changed = probe.parse("\n".join(fixture()), False)
        changed[probe.ORDER[0]]["requested_bytes"] += 1
        with patch.object(probe, "sample", side_effect=[rows, changed]):
            with self.assertRaisesRegex(ValueError, "accounting differs"):
                probe.paired(binary, binary)

    def test_native_pair_thresholds_and_clock_resolution(self):
        def status(samples):
            return probe.score([[100]*16, samples])["status"]
        self.assertEqual(status([99]*12+[100]*4), "win")
        self.assertEqual(status([99]*11+[100]*5), "inconclusive")
        self.assertEqual(status([105]*16), "inconclusive")
        self.assertEqual(status([106]*12+[100]*4), "regression")
        self.assertEqual(status([0]+[99]*15), "timer-resolution")

    def test_descriptor_measurements_are_a_separate_matrix(self):
        for validation in (False, True):
            rows = fixture(probe.matrix(validation, True))
            sample = "\n".join(rows)
            self.assertEqual(len(probe.parse(sample, False, validation, True)), 9)
            with self.assertRaises(ValueError):
                probe.parse(sample, False, validation, False)
            with self.assertRaises(ValueError):
                probe.parse(sample, False, not validation, True)
