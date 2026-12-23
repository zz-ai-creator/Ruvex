import contextlib
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import portable
import validation
import validate


class Validation(unittest.TestCase):
    def test_scope(self):
        for paths in ([], ["Cargo.lock"], ["research/a", "apps/a.rs"], ["tools/foo.py"]):
            self.assertEqual(validation.scope(paths), (True, True))
        self.assertEqual(validation.scope(["research/a.rs"]), (False, True))
        self.assertEqual(validation.scope(["crates/calendar/src/lib.rs"]), (True, False))

    def test_assignment_target_dependencies(self):
        for path in ("crates/syntax/src/script.rs", "crates/compiler/src/functions/enumeration.rs"):
            selected = validate.groups([path])
            self.assertIn("language/expressions/assignmenttargettype/", selected)
            self.assertIn("language/statements/for-in/", selected)

    def test_buffer_and_view_dependencies(self):
        for path in ("crates/heap/src/waiters.rs", "crates/buffer/src/lib.rs", "crates/engine/src/library/binary/indexed.rs",
                     "crates/heap/src/object/binary.rs", "crates/engine/tests/elements.rs"):
            for name in ("Atomics", "SharedArrayBuffer", "ArrayBuffer", "DataView", "TypedArray"):
                self.assertIn(f"built-ins/{name}/", validate.groups([path]), path)

    def test_weak_collection_and_job_dependencies(self):
        for path in ("crates/heap/src/collect.rs", "crates/engine/src/library/weak.rs",
                     "crates/engine/tests/host_memory.rs", "crates/engine/src/library/promise.rs"):
            selected = validate.groups([path])
            for name in ("WeakRef", "FinalizationRegistry", "WeakMap", "WeakSet", "Promise"):
                self.assertIn(f"built-ins/{name}/", selected, path)

    def test_unknown_escalates(self):
        level, commands = validate.plan(0, ["Cargo.toml"])
        self.assertEqual(level, 3)
        self.assertEqual(sum("ruvex-cli" in cmd for cmd in commands), 1)
        self.assertIn(["cargo", "host-memory", "--release"], commands)

    def test_consumer_closure(self):
        level, commands = validate.plan(2, ["crates/calendar/src/lib.rs"])
        self.assertEqual(level, 2)
        self.assertIn("ruvex-cli", commands[0])
        self.assertNotIn("ruvex-compiler", commands[0])
        self.assertIn(["cargo", "host-memory"], commands)

    def test_auto(self):
        self.assertEqual(validate.incremental([]), (0, []))
        self.assertEqual(validate.incremental(["docs/build.md"])[0], 1)
        self.assertEqual(validate.incremental(["crates/calendar/src/deleted.rs"])[0], 3)
        self.assertIn("@createRealm", validate.groups(["crates/heap/src/realms.rs"]))
        self.assertIn("built-ins/Number/", validate.groups(["crates/engine/src/library/wrappers.rs"]))
        self.assertIn("language/eval-code/", validate.groups(["crates/vm/src/memory.rs"]))
        self.assertIn("language/global-code/", validate.groups(["crates/compiler/src/bindings.rs"]))
        self.assertIn("language/identifier-resolution/", validate.groups(["crates/vm/src/names.rs"]))
        self.assertIn("built-ins/Temporal/", validate.groups(["crates/engine/src/library/instant.rs"]))
        self.assertIn("built-ins/Temporal/", validate.groups(["crates/engine/src/library/instant/partial.rs"]))
        self.assertIn("built-ins/Temporal/", validate.groups(["crates/engine/src/library/instant/zoned.rs"]))
        self.assertIn("built-ins/Temporal/", validate.groups(["crates/engine/src/library/instant/civil.rs"]))
        self.assertIn("built-ins/Temporal/", validate.groups(["crates/engine/src/library/instant/clock.rs"]))
        self.assertIn("built-ins/Temporal/", validate.groups(["crates/engine/src/library/instant/plain.rs"]))
        self.assertIn("built-ins/Temporal/", validate.groups(["crates/engine/src/library/instant/span.rs"]))
        self.assertIn("built-ins/Date/",validate.groups(["crates/calendar/src/lib.rs"]))
        self.assertIn("language/expressions/call/",validate.groups(["crates/vm/src/lib.rs"]))

    def test_keys(self):
        key = portable.image_key
        values = ["compiler", "input", "format", ("compile",)]
        for i in range(4):
            changed = values.copy()
            changed[i] = "changed"
            self.assertNotEqual(key(*values), key(*changed))

    def test_corrupt_image(self):
        def compile_image(cmd, **kwargs):
            cmd[-1].write_bytes(b"image")

        with tempfile.TemporaryDirectory() as tmp, patch.object(portable, "CASES", {"a": ("42","42")}), \
                patch.object(portable.subprocess, "run", side_effect=compile_image) as build, \
                contextlib.redirect_stdout(io.StringIO()):
            root = Path(tmp)
            binary, cache = root/"cli", root/"cache"
            binary.write_bytes(b"one")
            self.assertEqual(portable.produce(binary, root/"a", cache), 0)
            self.assertEqual(portable.produce(binary, root/"b", cache), 1)
            next(cache.iterdir()).write_bytes(b"bad")
            self.assertEqual(portable.produce(binary, root/"c", cache), 0)
            binary.write_bytes(b"two")
            self.assertEqual(portable.produce(binary, root/"d", cache), 0)
            with patch.dict(portable.os.environ, {"RUSTFLAGS": "changed"}):
                self.assertEqual(portable.produce(binary, root/"e", cache), 0)
            self.assertEqual(build.call_count, 4)
