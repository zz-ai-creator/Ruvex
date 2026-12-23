import json
import shutil
import struct
import subprocess
from time import perf_counter
import unittest
from unittest.mock import patch

import compare
import run
import parse_reference
import execution_reference
import resume


class WireTests(unittest.TestCase):
    def test_resource_packets_keep_arbitrary_octets_and_empty_files(self):
        case = dict(flags=[], locale=[], scope="proposal")
        raw = run.packet(case, "module", b"42", [])
        files = {"a.bin": b"", "b.png": bytes(range(256)), "c.txt": b"\xef\xbb\xbftext\r\n"}
        packet = run.module_packet(raw, "test/sample/main.js", files)
        expected = [b"./main.js"]
        for key, data in files.items():
            expected.extend([("./" + key).encode(), data])
        self.assertEqual(packet[len(raw):], struct.pack("<I", len(files)) +
                         b"".join(struct.pack("<I", len(v)) + v for v in expected))

    def test_locale_requirements_are_separate_from_host_grants(self):
        case = dict(flags=[], locale=["de", "ar-SA"], scope="intl")
        args = (case, "strict", b"42", [])
        self.assertEqual(run.packet(*args)[0], run.HOST)
        self.assertEqual(run.packet(*args, locales={"de", "ar"})[0], run.HOST)
        self.assertEqual(run.packet(*args, locales={"de", "ar-SA"})[0], 0)
        case["scope"] = "host"
        self.assertEqual(run.packet(*args, locales={"de", "ar-SA"})[0], run.HOST)

    def test_agent_grants_and_blocking_policy(self):
        case = dict(flags=[], locale=[], scope="edition-review")
        self.assertEqual(run.packet(case, "sloppy", b"42", [])[0], 0)
        self.assertEqual(run.packet(case, "strict", b"42", [b"$262.agent.sleep(1)"])[0], run.AGENT)
        case["flags"] = ["CanBlockIsFalse"]
        self.assertEqual(run.packet(case, "sloppy", b"42", [])[0], run.AGENT | run.NO_BLOCK)
        case["flags"] = ["CanBlockIsTrue"]
        self.assertEqual(run.packet(case, "sloppy", b"42", [])[0], run.AGENT)
        case["scope"] = "host"
        self.assertEqual(run.packet(case, "sloppy", b"42", [])[0], run.AGENT | run.HOST)

    def test_fixture_can_link_a_sibling_without_granting_the_directory(self):
        fixtures = {"dep_FIXTURE.js": b"export {x} from './cycle.js'"}
        siblings = {"cycle.js": b"import './dep_FIXTURE.js'", "unused.js": b"throw 1"}
        def packet(body):
            return struct.pack("<BII", run.MODULE, 0, len(body)) + body
        files = run.module_siblings(packet(b"import './dep_FIXTURE.js'"), fixtures, siblings)
        self.assertEqual(files, {**fixtures, "cycle.js": siblings["cycle.js"]})
        self.assertEqual(run.module_siblings(packet(b"import '../cycle.js'"), fixtures, siblings), fixtures)

    def test_graph_and_phase(self):
        payload = run.module_packet(bytes([run.MODULE]), "test/a.js", {"a.js": b"x", "b.js": b"y"})
        self.assertEqual(payload, bytes([run.GRAPH | run.MODULE]) + struct.pack("<II", 1, 6)
                         + b"./a.js" + struct.pack("<I", 6) + b"./b.js" + struct.pack("<I", 1) + b"y")
        script = run.module_packet(bytes([run.ASYNC]), "test/a.js", {"a.js": b"x", "b.js": b"y"})
        self.assertEqual(script, bytes([run.GRAPH | run.ASYNC]) + payload[1:])
        case = dict(phase="resolution", error="SyntaxError")
        self.assertEqual(run.classify(case, "resolution-SyntaxError"), "resolution-match")
        self.assertEqual(run.classify(case, "parse-SyntaxError"), "mismatch")
        self.assertEqual(run.classify(case, "runtime-SyntaxError"), "mismatch")

    @unittest.skipUnless(shutil.which("node"), "optional reference engine")
    def test_reference_grants_are_realm_local(self):
        node = shutil.which("node")
        if int(subprocess.check_output([node, "-p", "process.versions.node.split('.')[0]"])) < 22:
            self.skipTest("reference needs ArrayBuffer transfer")
        def invoke(options, mode, rows):
            output = subprocess.check_output([node, *options, "-e", execution_reference.DRIVER, mode],
                                             input=json.dumps(rows), text=True, timeout=10)
            return json.loads(output)
        self.assertEqual(invoke([], "plain", [["if(typeof $262!=='undefined')throw 0"]]), ["normal"])
        rows = [
            ["if(typeof gc!=='undefined'||typeof process!=='undefined')throw 0;$262.gc()"],
            ["$262.gc=0"],
            ["$262.gc()"],
            ["let b=new ArrayBuffer(9);$262.detachArrayBuffer(b);$262.detachArrayBuffer(b);"
             "if(!b.detached)throw 0"],
            ["$262.detachArrayBuffer({})"],
            ["$262.detachArrayBuffer(new ArrayBuffer(0),1)"],
        ]
        self.assertEqual(invoke(["--expose-gc"], "memory", rows),
                         ["normal"] * 4 + ["runtime-TypeError"] * 2)

    def test_input_mode(self):
        case = dict(flags=[], harness=[], locale=[], scope="edition-review")
        text = b"// line\rnot-a-comment"
        prelude = [b"assert", b"sta"]
        data = run.packet(case, "strict", text, prelude)
        self.assertEqual(data[:5], struct.pack("<BI", 0, 2))
        self.assertEqual(data[9:9+len(text)+len(run.STRICT)], run.STRICT + text)
        self.assertTrue(data.endswith(b"\x06\0\0\0assert\x03\0\0\0sta"))
        case.update(flags=["module", "raw"])
        self.assertEqual(run.packet(case, "module", text, [])[0], run.MODULE | run.RAW)
        with self.assertRaises(ValueError):
            run.packet(case, "module", text, prelude)

    def test_supplementary_replay_needs_the_original_pause(self):
        reply = b"normal 72 15 2 1 2100456\n"
        self.assertEqual(resume.unpack(reply, 15)["used"], 2100456)
        with self.assertRaises(ValueError):
            resume.unpack(reply, 16)
        for suffix in [b"0 1 1", b"2 1 1900000", b"8 1 8000000", b"1 1 4000000"]:
            with self.assertRaises(ValueError):
                resume.unpack(b"normal 72 15 " + suffix, 15)

    def test_long_replay_keeps_the_original_pc_and_work_accounting(self):
        reply = b"normal 193 753 12 1 12243145 5715952 4"
        result = resume.unpack(reply, 753, fuel_only=True)
        self.assertEqual((result["used"], result["peak"], result["collections"]),
                         (12243145, 5715952, 4))
        with self.assertRaises(ValueError):
            resume.unpack(reply, 753)
        for invalid in [reply.replace(b"753", b"754"), reply.replace(b"12 ", b"64 "),
                        reply.replace(b"12243145", b"11999999"), reply[:-2],
                        b"normal 193 753 64 1 64000000 1 0"]:
            with self.assertRaises(ValueError):
                resume.unpack(invalid, 753, fuel_only=True)

    def test_execution_reference_preserves_script_boundaries_and_bytes(self):
        case = dict(flags=[], locale=[], scope="edition-review")
        packet = run.packet(case, "strict", b"//x\r\n42", [b"'use strict';", b"//y\r1"])
        self.assertEqual(execution_reference.parts(packet),
                         ['"use strict";\n//x\r\n42', "'use strict';", "//y\r1"])
        for i in range(len(packet)):
            with self.assertRaises(ValueError):
                execution_reference.parts(packet[:i])
        for extra in [packet + b"0", bytes([run.ASYNC]) + packet[1:],
                      bytes([run.MODULE]) + packet[1:], bytes([run.RAW]) + packet[1:]]:
            with self.assertRaises(ValueError):
                execution_reference.parts(extra)

    def test_reference_replays_only_the_delivered_script(self):
        case = dict(flags=[], locale=[], scope="edition-review", phase="parse", error="SyntaxError")
        script = b"// before\rlet a;let a"
        packet = run.packet(case, "strict", script, [b"not script"])
        self.assertEqual(parse_reference.extract(case, "strict", packet),
                         (run.STRICT + script).decode())
        for invalid in [case | {"phase": "runtime"}, case | {"error": "RangeError"}]:
            with self.assertRaises(ValueError):
                parse_reference.extract(invalid, "strict", packet)
        with self.assertRaises(ValueError):
            parse_reference.extract(case, "module", packet)
        with self.assertRaises(ValueError):
            parse_reference.extract(case, "strict", packet[:9])

    def test_negative_requires_exact_match(self):
        case = {"phase": "parse", "error": "SyntaxError"}
        self.assertEqual(run.classify(case, "parse-SyntaxError"), "parse-match")
        self.assertEqual(run.classify(case, "normal"), "mismatch")
        self.assertEqual(run.classify(case, "unsupported-syntax"), "unsupported")
        self.assertEqual(run.classify(case, "limit"), "limit")
        for wrong in [{"phase": "runtime"}, {"error": "TypeError"}, {"phase": "resolution"}]:
            self.assertEqual(run.classify(case | wrong, "parse-SyntaxError"), "mismatch")

    def test_guest_errors_require_phase_and_class(self):
        for error in ("RangeError", "TypeError", "ReferenceError", "SyntaxError"):
            case = dict(phase="runtime", error=error)
            self.assertEqual(run.classify(case, "runtime-" + error), "execution-match")
            self.assertEqual(run.classify(case, "runtime-OtherError"), "mismatch")
            self.assertEqual(run.classify(case | {"phase": "parse"}, "runtime-" + error), "mismatch")
            for status in run.LIMITS:
                self.assertEqual(run.classify(case, status), "limit")
            self.assertEqual(run.classify(case, "storage-error"), "storage-error")

    def test_outcome_integrity(self):
        batch = [({}, "raw", b"x")]
        with patch("run.subprocess.run") as driver:
            driver.return_value.returncode = 0
            for invalid in (b"", b"normal -1", b"foo 1", b"\xff\n", b"normal 0\nnormal 0"):
                driver.return_value.stdout = invalid
                self.assertEqual(run.probe("example", batch, perf_counter()+1)[0][0], "driver-error")
            driver.side_effect = subprocess.TimeoutExpired("example", 1)
            self.assertEqual(run.probe("example", batch, perf_counter()+1)[0][0], "timeout")
            self.assertEqual(run.probe("example", batch, perf_counter()-1)[0][0], "unrun")

    def test_split_preserves_order_and_reports_individual_timeout(self):
        batch = [({"path": p}, "strict", p.encode()) for p in "abc"]
        splits = []
        def host(args, *, input, timeout, capture_output):
            if b"b" in input:
                raise subprocess.TimeoutExpired("example", timeout)
            return subprocess.CompletedProcess(args, 0, b"normal 1" if input == b"a" else b"runtime-TypeError 2")
        with patch.object(subprocess, "run", side_effect=host):
            answers = run.probe("example", batch, perf_counter()+2, splits)
        self.assertEqual(answers, [("normal", 1), ("timeout", 0), ("runtime-TypeError", 2)])
        self.assertEqual([s["size"] for s in splits], [3, 2])

    def test_dropped_modes_and_regressions(self):
        before = {("a", "strict"): "execution-match", ("a", "sloppy"): "unsupported"}
        with self.assertRaises(ValueError):
            compare.diff(before, {("a", "sloppy"): "unsupported"})
        after = {("a", "strict"): "unsupported", ("a", "sloppy"): "parse-match"}
        report = compare.diff(before, after)
        self.assertEqual(report["gains"][0]["mode"], "sloppy")
        self.assertEqual(report["regressions"][0]["mode"], "strict")
        self.assertEqual(report["lost_matches"], 1)
        after["a", "sloppy"] = "storage-error"
        report = compare.diff(before, after)
        self.assertEqual(len(report["regressions"]), 2)
        self.assertEqual(report["lost_matches"], 1)
        self.assertEqual(report["new_faults"], {"storage-error": 1})
