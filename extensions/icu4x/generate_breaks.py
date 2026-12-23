"""Pack Unicode 17 break properties into deduplicated 256-code-point pages."""
from pathlib import Path
from zipfile import ZipFile
import struct
import sys

FIELDS = [
    ("Grapheme", "CR LF Control Extend ZWJ Regional_Indicator Prepend SpacingMark L V T LV LVT", 0),
    ("Word", "CR LF Newline Extend ZWJ Format WSegSpace ALetter Hebrew_Letter Numeric Katakana ExtendNumLet MidLetter MidNumLet MidNum Single_Quote Double_Quote Regional_Indicator", 4),
    ("Sentence", "CR LF Sep Extend Format ATerm STerm Upper Lower OLetter Numeric Close Sp SContinue", 9),
]


def records(source, path):
    for line in source.read(path).decode().splitlines():
        fields = [f.strip() for f in line.split("#")[0].split(";")]
        if len(fields) < 2:
            continue
        bounds = fields[0].split("..")
        yield range(int(bounds[0], 16), int(bounds[-1], 16) + 1), fields[1:]


def pack(source):
    data = [0] * 0x110000
    for name, items, shift in FIELDS:
        path = f"auxiliary/{name}BreakProperty.txt"
        if b"17.0.0" not in source.read(path)[:128]:
            raise ValueError("expected Unicode 17.0.0")
        for span, (value,) in records(source, path):
            code = items.split().index(value) + 1
            for cp in span:
                data[cp] |= code << shift
    for span, fields in records(source, "DerivedCoreProperties.txt"):
        if fields[0] == "InCB":
            code = {"Extend": 1, "Linker": 2, "Consonant": 3}[fields[1]]
            for cp in span:
                data[cp] |= code << 13
        if fields[0] == "Alphabetic":
            for cp in span:
                data[cp] |= 1 << 16
    for span, (value,) in records(source, "emoji/emoji-data.txt"):
        if value == "Extended_Pictographic":
            for cp in span:
                data[cp] |= 1 << 15
    pages = {}
    index = bytearray()
    for start in range(0, len(data), 256):
        page = struct.pack("<256I", *data[start:start + 256])
        index.extend(struct.pack("<H", pages.setdefault(page, len(pages))))
    return index + b"".join(pages)


if __name__ == "__main__":
    with ZipFile(sys.argv[1]) as source:
        Path(sys.argv[2]).write_bytes(pack(source))
