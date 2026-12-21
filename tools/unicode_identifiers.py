"""Rebuild the identifier tables from Unicode 17.0 DerivedCoreProperties.txt."""
import argparse
import hashlib
from pathlib import Path

ORIGIN = "https://www.unicode.org/Public/17.0.0/ucd/DerivedCoreProperties.txt"
DIGEST = "24c7fed1195c482faaefd5c1e7eb821c5ee1fb6de07ecdbaa64b56a99da22c08"
TABLE = Path(__file__).resolve().parents[1] / "crates/identifier/src/unicode.rs"


def generate(raw):
    if hashlib.sha256(raw).hexdigest() != DIGEST:
        raise ValueError(f"expected the unmodified Unicode data file at {ORIGIN}")
    values = bytearray(0x110000)
    for line in raw.decode("utf-8").splitlines():
        fields = [f.strip() for f in line.split("#")[0].split(";")]
        if len(fields) != 2 or fields[1] not in ("ID_Start", "ID_Continue"):
            continue
        bounds = fields[0].split("..")
        mask = 1 if fields[1] == "ID_Start" else 2
        for cp in range(int(bounds[0], 16), int(bounds[-1], 16) + 1):
            values[cp] |= mask
    if 1 in values or values[0x200C:0x200E] != bytes([2, 2]):
        raise ValueError("invalid identifier property sets")
    entries = [cp * 4 + values[cp] for cp in range(128, len(values))
               if cp == 128 or values[cp] != values[cp-1]]
    lines = [
        "// Derived from the Unicode Character Database 17.0.0.",
        "// See UNICODE-LICENSE.txt and tools/unicode_identifiers.py.",
        "// Upper bits hold the first scalar. Bits 0 and 1 encode ID_Start and ID_Continue.",
        "#[rustfmt::skip]",
        "pub(super) static RANGES: &[u32] = &[",
    ]
    for start in range(0, len(entries), 8):
        lines.append("    " + " ".join(f"0x{v:06x}," for v in entries[start:start+8]))
    return "\n".join([*lines, "];", ""])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("data", type=Path, help=ORIGIN)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    text = generate(args.data.read_bytes())
    if args.check:
        if text != TABLE.read_text(encoding="utf-8"):
            raise SystemExit("Unicode table differs")
    else:
        TABLE.write_text(text, encoding="utf-8", newline="\n")
