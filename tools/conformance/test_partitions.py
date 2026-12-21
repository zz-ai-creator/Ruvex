import unittest
import run
import merge
import retry
import json
import tempfile
from pathlib import Path
from unittest.mock import patch


class Partitions(unittest.TestCase):
    def test_complete_and_disjoint(self):
        entries = [({"path": str(n)}, mode) for n in range(100) for mode in ("strict", "sloppy")]
        shards = [list(run.partitions(entries, i, 4)) for i in range(4)]
        self.assertCountEqual([e for shard in shards for e in shard], entries)
        for shard in shards:
            self.assertTrue(shard)
            self.assertEqual(len({e[0]["path"] for e in shard})*2, len(shard))
        for i, n in [(-1, 2), (2, 2), (0, 0)]:
            with self.assertRaises(ValueError):
                list(run.partitions(entries, i, n))

    def test_verified_merge(self):
        case = dict(path="x", modes=["strict"], phase="positive", scope="edition-review", error=None)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            index = root / "index"
            index.write_text(json.dumps(case))
            ledger = root / "ledger.jsonl"

            def save(status):
                row = dict(case, mode="strict", status=status, outcome=run.classify(case,status))
                ledger.write_text(json.dumps(row))
                meta = dict(partition=[0,1], pin=run.PIN, index=run.digest(index), driver="host",
                            runner=run.digest(Path(run.__file__)), ledger=run.digest(ledger), split_shards=[])
                (root / "summary.json").write_text(json.dumps(meta))

            with patch.object(run, "INDEX_DIGEST", run.digest(index)):
                save("timeout")
                with self.assertRaises(ValueError):
                    merge.merge(index, [root], root/"out")
                save("normal")
                with self.assertRaises(ValueError):
                    merge.merge(index, [root, root], root/"out")
                ledger.write_text("corrupt")
                with self.assertRaises(ValueError):
                    merge.merge(index, [root], root/"out")
                save("normal")
                self.assertEqual(merge.merge(index, [root], root/"out")["total"], 1)

    def test_retry_preserves_results(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            host = root/"host"
            host.write_bytes(b"host")
            ledger = root/"ledger.jsonl"
            cases = [dict(path=name, scope="edition-review", mode="strict", phase="positive", error=None)
                     for name in ("done", "wrong", "missed")]
            rows = [dict(case,status=status,outcome=run.classify(case,status))
                    for case,status in zip(cases,["normal","runtime-TypeError","unrun"])]
            ledger.write_text("".join(json.dumps(row)+chr(10) for row in rows))
            meta = dict(partition=[0,1], pin=run.PIN, index=run.INDEX_DIGEST, driver=run.digest(host),
                        runner=run.digest(Path(run.__file__)), ledger=run.digest(ledger), split_shards=[], total=3)
            (root/"summary.json").write_text(json.dumps(meta))
            with patch.object(run,"linked_sources",return_value=[(c,"strict",b"") for c in cases]), \
                    patch.object(run,"probe",return_value=[("normal",0)]) as probe:
                retry.retry(None,None,host,root,root/"out")
                self.assertEqual([e[0]["path"] for e in probe.call_args.args[1]],["missed"])
                self.assertEqual(json.loads((root/"out"/"summary.json").read_bytes())["results"]["mismatch"],1)
                host.write_bytes(b"changed")
                with self.assertRaises(ValueError):
                    retry.retry(None,None,host,root,root/"invalid")
