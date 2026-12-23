"""Extract relative time forms from Unicode CLDR 48 core.zip."""
import sys
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile

UNITS = ("second", "minute", "hour", "day", "week", "month", "quarter", "year")
CATEGORIES = ("zero", "one", "two", "few", "many", "other")


def generate(archive):
    rows = {}
    for path in sorted(archive.namelist()):
        if not path.startswith("common/main/") or not path.endswith(".xml"):
            continue
        tag = Path(path).stem.replace("_", "-")
        data = archive.read(path)
        if b"<fields>" not in data:
            continue
        fields = data.split(b"<fields>")[1].split(b"</fields>")[0]
        for field in ET.fromstring(b"<fields>" + fields + b"</fields>"):
            name = field.get("type")
            if name.split("-")[0] not in UNITS:
                continue
            forms = [""] * 18
            for item in field.findall("relative"):
                if not item.get("alt") and item.text != "↑↑↑":
                    forms[int(item.get("type")) + 2] = item.text
            for group in field.findall("relativeTime"):
                offset = {"past": 6, "future": 12}[group.get("type")]
                for item in group.findall("relativeTimePattern"):
                    if not item.get("alt") and item.text != "↑↑↑":
                        forms[offset + CATEGORIES.index(item.get("count"))] = item.text
            if any(forms):
                assert all(not any(c in value for c in "\n\r\t") for value in forms)
                rows[tag, name] = "\t".join(forms).rstrip("\t")
    for (tag, key), value in sorted(rows.items()):
        yield f"{tag}\t{key}\t{value}"


if __name__ == "__main__":
    with ZipFile(sys.argv[1]) as source:
        Path(sys.argv[2]).write_text("\n".join(generate(source)) + "\n", encoding="utf8", newline="\n")
