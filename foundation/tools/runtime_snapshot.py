"""Verify the independently versioned Runtime source snapshot."""
import argparse
import hashlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "runtime.sha256"


def snapshot(root):
    files = [root / "Cargo.toml", root / "Cargo.lock"]
    for path in (root / "runtime").rglob("*"):
        if path.is_file() and (path.name == "Cargo.toml" or path.suffix == ".rs"):
            files.append(path)
    rows = []
    for path in sorted(files, key=lambda p: p.relative_to(root).as_posix()):
        data = path.read_bytes().replace(b"\r\n", b"\n")
        rows.append(f"{hashlib.sha256(data).hexdigest()}  {path.relative_to(root).as_posix()}\n")
    return "".join(rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="replace the reference explicitly")
    current = snapshot(ROOT)
    if parser.parse_args().write:
        MANIFEST.write_text(current, encoding="utf-8", newline="\n")
    elif current != MANIFEST.read_text(encoding="utf-8"):
        raise SystemExit("Runtime source or workspace inputs differ from runtime.sha256")
    print(f"Runtime snapshot: {len(current.splitlines())} files")


if __name__ == "__main__":
    main()
