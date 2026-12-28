import hashlib
import json
from pathlib import Path
import tempfile

import dispatch_pool
import dynamic_workloads
import key_growth_workloads
import symbol_suffix_workloads
import flow_workloads
import realm_workloads
import activation_workloads
import isolated_calls
import subprocess
import unittest
from unittest.mock import patch

import dispatch_probe as probe


class Dispatch(unittest.TestCase):
    def test_access_costs_pair_within_round_before_aggregation(self):
        samples = []
        for offset, local, own in [(100, 1, 4), (200, 20, 21), (300, 30, 32)]:
            samples.append({f"{name}-{n}": offset + n * (local if name == "local" else own)
                            for name in probe.ACCESS_CONTROLS for n in (16, 64, 256)})
        for interval in probe.access_costs(samples).values():
            self.assertEqual(interval["own"]["delta_ns"], {"median": 2, "mad": 1})
            self.assertEqual(interval["own"]["ns_per_iteration"]["median"], 21)
            self.assertEqual(interval["computed"]["delta_ns"]["median"], 0)
            self.assertNotIn("delta_ns", interval["local"])
        del samples[1]["own-64"]
        with self.assertRaises(KeyError):
            probe.access_costs(samples)

    def test_rotation_reverses_pairs_and_covers_each_position(self):
        names = list(probe.CASES)
        normal = list(probe.rotation(names, 2, 16, False))
        repeat = list(probe.rotation(names, 2, 32, True))
        self.assertEqual([p[0][0] for p in normal], names)
        self.assertEqual(repeat[:16], repeat[16:])
        for i, (order, engines) in enumerate(normal):
            self.assertEqual(repeat[i], (order, engines[::-1]))
            self.assertEqual(engines[0], i % 2)
        with self.assertRaises(ValueError):
            list(probe.rotation(names, 2, 15, False))

    def test_pool_rejects_changed_identity_and_lost_samples(self):
        sample = dict(hot=[1] * 9, compile_ns=1, first_ns=1, used=2)
        evidence = dict(sha256=["ref", "new"], corpus="test", comparison="fixed",
                        driver="driver", oracle="v8", profiles=[{"t": {"Return": 2}}] * 2,
                        suite="test", trials=[[{"t": sample}] * 2] * 16)
        with tempfile.TemporaryDirectory() as folder:
            a, b = Path(folder) / "a", Path(folder) / "b"
            a.write_text(json.dumps(evidence))
            with self.assertRaises(ValueError):
                dispatch_pool.pool([a, a])
            for changes in ({"trials": []}, {"oracle": "different"}, {"sha256": ["old", "new"]}):
                b.write_text(json.dumps(dict(evidence, **changes)))
                with self.assertRaises(ValueError):
                    dispatch_pool.pool([a, b])
            b.write_text(json.dumps(dict(evidence, reverse=True)))
            pooled = dispatch_pool.pool([a, b])
            self.assertEqual(pooled["summary"]["t"]["hot"]["pairs"], 32)
            for label, _ in isolated_calls.SUITES.values():
                a.write_text(json.dumps(evidence))
                isolated = dict(evidence, suite=label, protocol="stable")
                b.write_text(json.dumps(isolated))
                with self.assertRaises(ValueError):
                    dispatch_pool.pool([a, b])
                a.write_text(json.dumps(dict(isolated, protocol="changed")))
                with self.assertRaises(ValueError):
                    dispatch_pool.pool([a, b])

    def test_positions_preserve_pairing_and_last_partial_group(self):
        names = list("abc")
        trials = []
        for order, _ in probe.rotation(names, 2, 16, False):
            trials.append([{k: {"first_ns": 100} for k in order},
                           {k: {"first_ns": (i+1)*100} for i,k in enumerate(order)}])
        results = dispatch_pool.positions(trials, names, 2)
        for groups in results.values():
            self.assertEqual(sum(group["pairs"] for group in groups.values()), 16)
            self.assertEqual(groups["3-3"]["ratio"], 3)
            self.assertEqual(groups["3-3"]["slower"], groups["3-3"]["pairs"])
        with self.assertRaises(ValueError):
            dispatch_pool.positions(trials, names, 0)
        trials[0][1] = dict(reversed(list(trials[0][1].items())))
        with self.assertRaises(ValueError):
            dispatch_pool.positions(trials, names, 2)

    def test_identical_work_checks_counters_within_and_across_runs(self):
        sample = dict(hot=[1] * 9, compile_ns=2, first_ns=3,
                      used=2, words=2, slots=1, peak=0, alloc=0)
        original = dict(sha256=["ref","new"], corpus="test", comparison="fixed",
                        driver="driver", oracle="v8", profiles=[{"t": {"Return": 2}}] * 2,
                        suite="test", trials=[[{"t": sample}] * 2] * 16)
        with tempfile.TemporaryDirectory() as folder:
            a, b = Path(folder) / "a", Path(folder) / "b"
            a.write_text(json.dumps(original))
            again = dict(original, reverse=True)
            b.write_text(json.dumps(again))
            with patch("dispatch_probe.summarize", return_value={}):
                result = dispatch_pool.pool([a, b], require_identical_work=True)
            self.assertEqual(result["identical_work"]["t"]["alloc"], 0)
            with patch("dispatch_probe.summarize", return_value={}):
                stats = dispatch_pool.pool([a, b], position_width=1)
            self.assertEqual(stats["first_ns_positions"]["t"]["1-1"]["pairs"], 32)
            isolated = dict(original, suite="isolated-test", protocol="fixed")
            ordered = dict(original, profiles=[{"t": {"Return": 2}, "x": {"Return": 2}}] * 2,
                           trials=[[{"t": sample, "x": sample}] * 2] * 16)
            a.write_text(json.dumps(ordered))
            with self.assertRaisesRegex(ValueError, "unexpected rotation"):
                dispatch_pool.pool([a, b], position_width=1)
            a.write_text(json.dumps(isolated))
            with self.assertRaisesRegex(ValueError, "isolated calls"):
                dispatch_pool.pool([a, b], position_width=1)
            a.write_text(json.dumps(original))
            for field in dispatch_pool.WORK:
                for bad in (None, False, sample[field] + 1):
                    changed = json.loads(json.dumps(again))
                    changed["trials"][-1][1]["t"][field] = bad
                    b.write_text(json.dumps(changed))
                    with self.assertRaises(ValueError):
                        dispatch_pool.pool([a, b], require_identical_work=True)
            changed = json.loads(json.dumps(again))
            changed["profiles"][1]["t"] = {"Guard": 1, "Return": 1}
            b.write_text(json.dumps(changed))
            with self.assertRaisesRegex(ValueError, "instruction profiles"):
                dispatch_pool.pool([b, a], require_identical_work=True)
            b.write_text(json.dumps(dict(again, driver="changed")))
            with self.assertRaisesRegex(ValueError, "incomparable campaigns"):
                dispatch_pool.pool([a, b], require_identical_work=True)
            b.write_text(json.dumps(dict(again, profiles=[{"t": {"Return": False}}] * 2)))
            with self.assertRaisesRegex(ValueError, "invalid instruction profile"):
                dispatch_pool.pool([b, a], require_identical_work=True)
            changed = dict(again)
            changed["trials"] = [[{"t": dict(sample, slots=2)}] * 2] * 16
            b.write_text(json.dumps(changed))
            with self.assertRaisesRegex(ValueError, "work changed"):
                dispatch_pool.pool([a, b], require_identical_work=True)

    def test_peak_comparison_keeps_all_other_counters_fixed(self):
        sample = dict(hot=[1] * 9, compile_ns=2, first_ns=3, used=2, words=2,
                      slots=1, peak=192, alloc=1)
        row = [{"t": sample}, {"t": dict(sample, peak=128)}]
        base = dict(sha256=["ref", "new"], corpus="test", comparison="fixed",
                    driver="driver", oracle="v8", profiles=[{"t": {"Return": 2}}] * 2,
                    suite="test", trials=[row] * 16)
        with tempfile.TemporaryDirectory() as folder:
            a, b = Path(folder) / "a", Path(folder) / "b"
            a.write_text(json.dumps(base))
            b.write_text(json.dumps(dict(base, reverse=True)))
            result = dispatch_pool.pool([a, b], compare_peak=True)
            self.assertEqual(result["peak_bytes"]["t"], dict(reference=192, candidate=128, delta=-64))
            self.assertNotIn("peak", result["matched_counters"]["t"])
            self.assertNotIn("identical_work", result)
            with self.assertRaisesRegex(ValueError, "work changed"):
                dispatch_pool.pool([a, b], require_identical_work=True)
            with self.assertRaisesRegex(ValueError, "storage policy"):
                dispatch_pool.pool([a, b], compare_peak=True, require_identical_work=True)
            for side in (0, 1):
                for counter in dispatch_pool.WORK:
                    changed = json.loads(b.read_text())
                    changed["trials"][-1][side]["t"][counter] += 1
                    b.write_text(json.dumps(changed))
                    with self.assertRaises(ValueError):
                        dispatch_pool.pool([a, b], compare_peak=True)
                    b.write_text(json.dumps(dict(base, reverse=True)))

    def test_isolated_processes_preserve_inputs_and_pair_order(self):
        sample = dict(hot=[1] * 9, used=1, first_ns=1, compile_ns=1)
        for suite, (label, inputs) in isolated_calls.SUITES.items():
            for reverse in (False, True):
                requests = []

                def execute(binary, names, profile, remaining=None, cases=None):
                    self.assertIs(cases, inputs)
                    if profile:
                        return {k: {"Return": 1} for k in names}
                    self.assertEqual(len(names), 1)
                    requests.append((binary, names[0]))
                    return {names[0]: sample}

                with patch("dispatch_probe.digest", return_value="fixed"), \
                     patch("dispatch_probe.oracle", return_value="v8"), \
                     patch("dispatch_probe.run", side_effect=execute), \
                     patch("dispatch_probe.summarize", return_value={}):
                    result = isolated_calls.campaign(["r", "c"], "node", reverse, suite)
                self.assertEqual(result["suite"], label)
                order = probe.rotation(list(inputs), 2, 16, reverse)
                self.assertEqual(requests, [("rc"[j], k) for names, pair in order
                                            for k in names for j in pair])

    def test_isolated_affinity_restores_on_failure(self):
        from unittest.mock import Mock
        factory = Mock()
        with patch.dict("sys.modules", {"psutil": Mock(Process=factory)}):
            process = factory.return_value
            process.cpu_affinity.side_effect = [[1, 3], None, [3], None]
            with self.assertRaisesRegex(RuntimeError, "runner failed"):
                with isolated_calls.affinity(3):
                    raise RuntimeError("runner failed")
            process.cpu_affinity.assert_called_with([1, 3])
            process.cpu_affinity.side_effect = [[1, 3]]
            with self.assertRaises(ValueError):
                with isolated_calls.affinity(2):
                    self.fail("ineligible CPU")

    def test_symbol_read_workloads(self):
        cases = symbol_suffix_workloads.READS
        self.assertIs(isolated_calls.SUITES["symbol-read"][1], cases)
        self.assertEqual(len(cases), 15)
        data = json.dumps(cases, separators=(",", ":")).encode()
        self.assertEqual(hashlib.sha256(data).hexdigest(),
                         "c411ef23bf9f132aeec7fee503bfac2bd7574cb29c224ef46e8ced056964d726")

    def test_symbol_write_workloads(self):
        cases = symbol_suffix_workloads.MUTATIONS
        self.assertIs(isolated_calls.SUITES["symbol-write"][1], cases)
        self.assertEqual(len(cases), 12)
        data = json.dumps(cases, separators=(",", ":")).encode()
        self.assertEqual(hashlib.sha256(data).hexdigest(),
                         "ed4c21197eed4c9ee7682b78af73828ba7f153c11da83391657369b84e66d451")

    def test_symbol_suffix_workloads(self):
        cases = symbol_suffix_workloads.CASES
        self.assertIs(isolated_calls.SUITES["symbol-suffix"][1], cases)
        self.assertEqual(len(cases), 27)
        for name, (source, expected) in cases.items():
            scope, key, count = name.split("-")
            self.assertIn(f"i<{count};", source)
            self.assertIn("p[Symbol()]" if scope == "parent" else "o[Symbol()]", source)
            self.assertEqual("Object.create" in source, scope != "own")
            self.assertEqual(expected, {"first": 512, "last": 1024, "missing": 1536}[key])
        data = json.dumps(cases, separators=(",", ":")).encode()
        self.assertEqual(hashlib.sha256(data).hexdigest(),
                         "4217658350bf49d800be21478999b99c0f361cc9059029d72428054662ac8d84")

    def test_table_mutations(self):
        cases = key_growth_workloads.MUTATIONS
        self.assertIs(isolated_calls.SUITES["table-mutation"][1], cases)
        self.assertEqual(len(cases), 12)
        data = json.dumps(cases, separators=(",", ":")).encode()
        self.assertEqual(hashlib.sha256(data).hexdigest(),
                         "9f85839ea5acaa7f3a9f9c55d97a994af855568b596100a3709605152c1d711b")

    def test_table_width_workloads(self):
        cases = key_growth_workloads.WIDTHS
        self.assertIs(isolated_calls.SUITES["table-width"][1], cases)
        self.assertEqual(len(cases), 20)
        data = json.dumps(cases, separators=(",", ":")).encode()
        self.assertEqual(hashlib.sha256(data).hexdigest(),
                         "fc2db5fa207e5bdfe28570ed73a21cca8bb6f194154f7a9da27c3066b8b10218")

    def test_key_kinds(self):
        cases = key_growth_workloads.KINDS
        self.assertIs(isolated_calls.SUITES["key-kind"][1], cases)
        self.assertEqual(len(cases), 26)
        data = json.dumps(cases, separators=(",", ":")).encode()
        self.assertEqual(hashlib.sha256(data).hexdigest(),
                         "465f1c835f3d424993745becf62a166c788545d046448f8cc3f5b8be686a9fb8")

    def test_key_growth_workloads(self):
        cases = key_growth_workloads.CASES
        self.assertIs(isolated_calls.SUITES["key-growth"][1], cases)
        self.assertEqual(len(cases), 12)
        for source, expected in cases.values():
            self.assertNotRegex(source, r"[\r\n\t]")
            self.assertIn(expected, (32, 128, 512))
        data = json.dumps(cases, separators=(",", ":")).encode()
        self.assertEqual(hashlib.sha256(data).hexdigest(),
                         "7374b22feb80bff5ddcb23eb0f0a8c4c6388d4fe712e08181d2c7c5787609503")

    def test_dynamic_unit_workloads(self):
        cases = dynamic_workloads.CASES
        self.assertEqual(len(cases), 13)
        self.assertIs(isolated_calls.SUITES["dynamic"][1], cases)
        for source, expected in cases.values():
            self.assertNotRegex(source, r"[\r\n\t]")
            self.assertIsInstance(expected, int)
        data = json.dumps(cases, separators=(",", ":")).encode()
        self.assertEqual(hashlib.sha256(data).hexdigest(),
                         "68752d02c2b2ccba4aa5e13a10dce4dea53ad42ed9e7a674a258e89579abeabc")

    def test_frozen_workloads(self):
        for cases, digest in [
            (probe.CASES, "68d95195728180d7088f2026054a75aa577599c1b30001f1ee8f4fe34de9598c"),
            (activation_workloads.CASES, "440c874fe283cf3e5352f7540705e10bee2d12344dcba3074c910e8cd0293625"),
            (realm_workloads.CASES, "d908e2d20b9d71b0aefbf4df1b989c837302267d708227059f63b91e882d457b"),
            (flow_workloads.CASES, "7338fe26b0ff0ac7712c5aa7f9e4ea53e012f1111611383a482afaede8197bf6"),
        ]:
            self.assertEqual(len(cases), 16)
            data = json.dumps(cases, separators=(",", ":")).encode()
            self.assertEqual(hashlib.sha256(data).hexdigest(), digest)

    def test_reports_match_fixed_trusted_protocol(self):
        self.assertEqual(len(probe.CASES), 16)
        for source, expected in probe.CASES.values():
            self.assertNotRegex(source, r"[\r\n\t]")
            self.assertIs(type(expected), int)
        with patch("dispatch_probe.subprocess.run") as runner:
            runner.return_value = subprocess.CompletedProcess([], 0, "Copy=4 Return=1\n")
            self.assertEqual(probe.run("runner", ["ordinary"], True),
                             {"ordinary": {"Copy": 4, "Return": 1}})
            self.assertEqual(runner.call_args.args[0], ["runner", "--profile"])
            runner.return_value.stdout = "10 3 5 600 8 1000 300 " + " ".join(["101"] * 9)
            row = probe.run("runner", ["ordinary"], False)["ordinary"]
            self.assertEqual(row["used"], 5)
            self.assertEqual(row["hot"], [101] * 9)
            self.assertEqual(runner.call_args.args[0], ["runner", "--time"])

    def test_reject_missing_case_or_invalid_hot_sample(self):
        with patch("dispatch_probe.subprocess.run") as runner:
            for output in ["", "3 4 5 6 7 8 9 10", "1 " * 15 + "0", "1 " * 17]:
                runner.return_value = subprocess.CompletedProcess([], 0, output)
                with self.assertRaises(ValueError):
                    probe.run("runner", ["tail"], False)

    def test_profile_cannot_disagree_with_uninterrupted_run(self):
        with patch("dispatch_probe.digest", return_value="frozen"), \
             patch("dispatch_probe.oracle", return_value="reference"), \
             patch("dispatch_probe.run") as runner:
            runner.side_effect = [{k: {"Return": 1} for k in probe.CASES},
                                  {k: {"used": 2} for k in probe.CASES}]
            with self.assertRaisesRegex(ValueError, "inconsistent instruction budget"):
                probe.campaign(["runner"], "node")
