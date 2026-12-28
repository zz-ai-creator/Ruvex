import tempfile
import unittest
from pathlib import Path

from runtime_snapshot import snapshot


class SnapshotTest(unittest.TestCase):
    def test_inventory_contents_and_line_endings(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("Cargo.toml", "Cargo.lock"):
                (root / name).touch()
            package = root / "runtime" / "storage"
            package.mkdir(parents=True)
            source = package / "lib.rs"
            source.write_bytes(b"fn f() {}\n")
            initial = snapshot(root)
            source.write_bytes(b"fn f() {}\r\n")
            self.assertEqual(initial, snapshot(root))
            (package / "new.rs").touch()
            self.assertNotEqual(initial, snapshot(root))
            (package / "new.rs").unlink()
            source.write_bytes(b"fn g() {}\n")
            self.assertNotEqual(initial, snapshot(root))
            source.unlink()
            self.assertNotEqual(initial, snapshot(root))
