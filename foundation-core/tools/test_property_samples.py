"""In-memory checks for balanced property sampling and raw report integrity."""

import itertools
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from differential import Failure, Output, Runner
import property_samples as sampler


def arguments(**overrides):
    options = dict(bin_dir=None, reference_dir=None, layout="mixed", rounds=6, seed=0,
                   mode="basic", held_write=None)
    return SimpleNamespace(**(options | overrides))


class PropertySamples(unittest.TestCase):
    def collect(self, args, damage=None, deadline=float("inf")):
        flags, schema = sampler.matrix(args.mode)
        self.calls = []

        def run(runner, name, *params):
            expected = flags if name.startswith("ruvex-") else (37, *flags, args.layout)
            self.assertEqual(params, expected)
            policy = args.held_write if name == "dictionary" else None
            self.assertEqual(runner.env.get("FIELD_HELD_WRITE"), policy)
            self.calls.append((name, runner.args.seed))
            cols = 3 if not flags else 6
            lines = ["37"]
            for width, stride, *_ in schema:
                fields = [width, stride, 14, 29, *range(cols), *([2**64 - 1] * cols)]
                lines.append(" ".join(map(str, fields)))
            if name != "ruvex-field-mutation":
                self.assertEqual("FIELD_GLOBAL_LIMITS" in runner.env, getattr(args,"global_limits",False))
                direction = getattr(args,"rust_order","forward")
                if direction == "paired":
                    direction = ("forward", "widths", "strides", "both")[
                        int("FIELD_REVERSE_WIDTHS" in runner.env)
                        + 2 * int("FIELD_REVERSE_STRIDES" in runner.env)]
                self.assertEqual("FIELD_REVERSE_WIDTHS" in runner.env, direction in ("both","widths"))
                self.assertEqual("FIELD_REVERSE_STRIDES" in runner.env, direction in ("both","strides"))
                pairs = [lines[i:i+2] for i in range(1,len(lines),2)]
                if direction in ("widths","both"):
                    pairs.reverse()
                if direction in ("strides","both"):
                    for pair in pairs:
                        pair.reverse()
                lines[1:] = list(itertools.chain.from_iterable(pairs))
            expected_scan = getattr(args, "scan", "direct") if name == "dictionary" else "direct"
            if name == "flexible":
                expected_scan = getattr(args, "flexible_scan", None) or "direct"
            for flag in ("FIELD_LINEAR_SCAN","FIELD_PREPARE_SCAN","FIELD_PROJECT_SCAN","FIELD_INTERLEAVE_SCAN","FIELD_SCAN_REBUILD","FIELD_SCAN_PASSES","FIELD_SCAN_GROUP"):
                self.assertEqual(runner.env.get(flag),sampler.SCANS[expected_scan].get(flag))
            policy = getattr(args, "reserve", "none") if name == "dictionary" else "none"
            for flag in ("FIELD_RESERVE_PROPERTIES", "FIELD_RESERVE_INDICES"):
                self.assertEqual(runner.env.get(flag), sampler.RESERVATIONS[policy].get(flag))
            allowance = getattr(args, "growth_bytes", None) if name == "dictionary" else None
            self.assertEqual(runner.env.get("FIELD_GROWTH_BYTES"),
                             None if allowance is None else str(allowance))
            if name == "dictionary" and damage:
                damage(lines)
            return Output(name, "\n".join(lines).encode("ascii"))

        def hashes(options, binaries):
            middle = "flexible" if getattr(options, "flexible", False) else "field_mutation"
            self.assertEqual(tuple(binaries.values()), ("ruvex-field-mutation", middle, "dictionary"))
            return {arm: ("f" if arm == "flexible" else "e") * 64 for arm in binaries}

        with patch.object(Runner, "run", run), patch.object(sampler, "fingerprints", hashes):
            return list(sampler.samples(args, deadline))

    def test_balanced_orders_and_distinct_warmup(self):
        rows = self.collect(arguments(held_write="existing"))
        self.assertEqual(len(rows), 7 * 3 * 34)
        groups = [rows[i:i + 102] for i in range(0, len(rows), 102)]
        self.assertTrue(all(r["warmup"] for r in groups[0]))
        orders = [tuple(r["arm"] for r in group[::34]) for group in groups[1:]]
        self.assertCountEqual(orders, itertools.permutations(sampler.BINARIES))
        self.assertEqual(len(set(r["seed"] for r in rows)), 7)
        self.assertEqual(groups[1][0]["seed"], 0)
        for group in groups:
            self.assertEqual(len(set(r["seed"] for r in group)), 1)
            self.assertEqual(len(set(r["byte_scope"] for r in group)), 2)
            self.assertEqual([r["position"] for r in group[::34]], [1, 2, 3])
        for row in rows:
            self.assertEqual((row["before_bytes"], row["after_bytes"]), (14, 29))
            self.assertEqual(row["build_ns"], 0)
            self.assertEqual(row["churn_checksum"], 2**64 - 1)

    def test_flexible_replaces_shared_with_independent_scan(self):
        arms = (sampler.REFERENCE, "flexible", "dictionary")
        with patch.dict("os.environ", {"FIELD_LINEAR_SCAN": "1", "FIELD_PREPARE_SCAN": "keys"}):
            for policy in (None, "direct", "linear"):
                rows = self.collect(arguments(flexible=True, flexible_scan=policy,
                                              mode="split-delete", scan="keys-reuse-4",
                                              reserve="both", rust_order="both"))
                orders = [tuple(r["arm"] for r in rows[i:i + 102:34])
                          for i in range(102, len(rows), 102)]
                self.assertCountEqual(orders, itertools.permutations(arms))
                self.assertEqual([name for name, _ in self.calls[:3]],
                                 ["ruvex-field-mutation", "flexible", "dictionary"])
                scans = {sampler.REFERENCE: "direct", "flexible": policy or "direct",
                         "dictionary": "keys-reuse-4"}
                for row in rows:
                    self.assertEqual(row["scan_policy"], scans[row["arm"]])
                    if row["arm"] == "flexible":
                        self.assertEqual(row["sha256"], "f" * 64)
                        self.assertEqual(row["dictionary_reservation"], "none")
        self.collect(arguments(flexible=True, held_write="batch", growth_bytes=512))

    def test_paired_order_matches_inputs_and_balances_positions(self):
        with self.assertRaises(Failure):
            self.collect(arguments(rust_order="paired", rounds=18))
        rows = self.collect(arguments(rust_order="paired", mode="split-delete",
                                      rounds=48, seed=2**32 - 1))
        groups = {}
        for r in rows:
            if r["warmup"] or r["arm"] != "dictionary":
                continue
            groups.setdefault((r["seed"], r["width"], r["stride"]), []).append(r)
        self.assertEqual(len(groups), 12 * 34)
        for group in groups.values():
            self.assertCountEqual([r["case_order"] for r in group], sampler.CASE_ORDERS)
            self.assertEqual(len({r["position"] for r in group}), 1)
            pos = {r["case_order"]: r["case_position"] for r in group}
            self.assertEqual(pos["forward"] + pos["both"], 35)
            self.assertEqual(pos["widths"] + pos["strides"], 35)
            self.assertEqual(abs(pos["forward"] - pos["strides"]), 1)
        for direction in sampler.CASE_ORDERS:
            selected = {r["round"] for r in rows if not r["warmup"]
                        and r["arm"] == "dictionary" and r["case_order"] == direction}
            orders = [sampler.order(i) for i in selected]
            self.assertCountEqual(orders, list(itertools.permutations(sampler.BINARIES)) * 2)

    def test_split_modes_and_policies(self):
        for mode in sampler.MODES[1:]:
            rows = self.collect(arguments(mode=mode))
            self.assertEqual(rows[-1]["reads_ns"], 5)
            self.assertEqual(rows[-1]["stride"], 0 if mode == "scatter-miss" else 7919)
        for policy in (None, "1", "batch"):
            self.assertEqual(len(self.collect(arguments(held_write=policy))), 714)

    def test_order_and_policy_are_explicit_and_reversible(self):
        with patch.dict("os.environ", {"FIELD_SCAN_REBUILD":"fresh","FIELD_PROJECT_SCAN":"1","FIELD_SCAN_PASSES":"3"}):
            for direction in sampler.CASE_ORDERS:
                for scan in sampler.SCANS:
                    rows = self.collect(arguments(mode="split-delete",rust_order=direction,
                                                  scan=scan,global_limits=True))
                    for start in range(0,len(rows),34):
                        group = rows[start:start+34]
                        self.assertEqual(sorted(r["case_position"] for r in group),list(range(1,35)))
                        self.assertEqual(group[0]["case_order"],"forward" if group[0]["arm"]==sampler.REFERENCE else direction)
                        self.assertEqual(group[0]["scan_policy"],scan if group[0]["arm"]=="dictionary" else "direct")
        with self.assertRaises(Failure):
            self.collect(arguments(rust_order="both"),lambda lines: lines.pop())
        with self.assertRaises(Failure):
            self.collect(arguments(scan="prepared"))

    def test_reservations_are_explicit_and_private(self):
        with patch.dict("os.environ", sampler.RESERVATIONS["both"]):
            for policy in sampler.RESERVATIONS:
                rows = self.collect(arguments(reserve=policy))
                for row in rows:
                    self.assertEqual(row["dictionary_reservation"],
                                     policy if row["arm"] == "dictionary" else "none")
        with self.assertRaises(Failure):
            self.collect(arguments(reserve="invalid"))

    def test_allowance_is_scoped_and_excludes_known_lengths(self):
        for size in (0, 524288):
            rows = self.collect(arguments(growth_bytes=size))
            for r in rows:
                self.assertEqual(r["growth_bytes"], size if r["arm"] == "dictionary" else "")
        with self.assertRaises(Failure):
            self.collect(arguments(growth_bytes=-1))
        with self.assertRaises(Failure):
            self.collect(arguments(growth_bytes=1, reserve="both"))

    def test_malformed_or_unmatched_data_are_rejected(self):
        for damage in (lambda rows: rows.pop(),
                       lambda rows: rows.__setitem__(0, "38"),
                       lambda rows: rows.__setitem__(1, rows[2]),
                       lambda rows: rows.__setitem__(1, rows[1].replace(" 0 ", " -1 ")),
                       lambda rows: rows.__setitem__(1, rows[1][:-1] + "4")):
            with self.assertRaises(Failure):
                self.collect(arguments(), damage)

    def test_reject_invalid_plan_before_first_child(self):
        for options in (dict(rounds=0), dict(rounds=5), dict(seed=2**32),
                        dict(mode="split-delete", flexible_scan="linear"),
                        dict(mode="split-delete", flexible=True, flexible_scan="prepared"),
                        dict(flexible=True, flexible_scan="linear"),
                        dict(held_write="1", mode="split-delete")):
            with self.assertRaises(Failure):
                self.collect(arguments(**options))
            self.assertFalse(self.calls)
        with self.assertRaises(Failure):
            self.collect(arguments(), deadline=0)
        self.assertFalse(self.calls)


if __name__ == "__main__":
    unittest.main()
