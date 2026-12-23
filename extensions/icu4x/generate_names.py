"""Extract display names from Unicode CLDR 48 core.zip."""
import struct
import sys
import xml.etree.ElementTree as ET
from pathlib import Path
from zipfile import ZipFile

FIELDS = {"era": "era", "year": "year", "quarter": "quarter", "month": "month",
          "week": "weekOfYear", "weekday": "weekday", "day": "day",
          "dayperiod": "dayPeriod", "hour": "hour", "minute": "minute",
          "second": "second", "zone": "timeZoneName"}
CALENDARS = {"gregorian": "gregory", "ethiopic-amete-alem": "ethioaa"}


def entries(tree):
    names = tree.find("localeDisplayNames")
    if names is not None:
        for path, prefix in [("languages/language", "l"), ("scripts/script", "s"),
                             ("territories/territory", "r"), ("variants/variant", "v"),
                             ("types/type[@key='calendar']", "c")]:
            for node in names.findall(path):
                code = node.get("type").replace("_", "-")
                if prefix == "c":
                    code = CALENDARS.get(code, code)
                if prefix == "v":
                    code = code.lower()
                yield prefix + code, node
        for key in ("localePattern", "localeSeparator"):
            yield key, names.find("localeDisplayPattern/" + key)
    for field in tree.findall("dates/fields/field"):
        code, _, width = field.get("type").partition("-")
        if code in FIELDS:
            yield "f" + FIELDS[code] + (":" + width if width else ""), field.find("displayName")
    for currency in tree.findall("numbers/currencies/currency"):
        yield "m" + currency.get("type"), currency.find("displayName")


def generate(archive):
    for path in sorted(archive.namelist(), key=lambda p: p.replace("_", "-").removesuffix(".xml")):
        if not path.startswith("common/main/") or not path.endswith(".xml"):
            continue
        tag = Path(path).stem.replace("_", "-")
        rows = {}
        for key, node in entries(ET.fromstring(archive.read(path))):
            if node is None or not node.text or node.text in {"↑↑↑", "∅∅∅"}:
                continue
            if node.get("alt") not in (None, "short", "narrow") or node.get("count"):
                continue
            assert not any(c in node.text for c in "\t\n\r")
            rows[key + (":" + node.get("alt") if node.get("alt") else "")] = node.text
        for key, value in sorted(rows.items()):
            yield tag, key, value


def pack(source):
    # Two sorted dictionaries of offsets into a shared UTF-8 pool. Each
    # locale owns a contiguous run of (u16 code, u24 name offset) records.
    rows = list(generate(source))
    assert rows == sorted(rows)
    codes = {key: i for i, key in enumerate(sorted({key for _, key, _ in rows}))}
    pool = bytearray()
    offsets = {}

    def intern(value):
        if value not in offsets:
            assert "\0" not in value
            offsets[value] = len(pool)
            pool.extend(value.encode() + b"\0")
        return offsets[value].to_bytes(3, "little")

    tags = {}
    records = bytearray()
    for index, (tag, key, value) in enumerate(rows):
        tags.setdefault(tag, index)
        records.extend(struct.pack("<H", codes[key]) + intern(value))
    data = bytearray(struct.pack("<HHI", len(tags), len(codes), len(rows)))
    for tag, start in tags.items():
        data.extend(intern(tag) + start.to_bytes(3, "little"))
    for key in codes:
        data.extend(intern(key))
    return data + records + pool


if __name__ == "__main__":
    with ZipFile(sys.argv[1]) as source:
        Path(sys.argv[2]).write_bytes(pack(source))
