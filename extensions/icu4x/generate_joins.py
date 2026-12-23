"""Generate localized list joins from Unicode CLDR 48 core.zip."""
import json
import sys
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile


def generate(archive):
    supplemental = ET.fromstring(archive.read("common/supplemental/supplementalData.xml"))
    parents = {tag: p.get("parent") for p in supplemental.find("parentLocales")
               for tag in p.get("locales").split()}
    tables = {}
    aliases = {}
    for path in sorted(archive.namelist()):
        if not path.startswith("common/main/") or not path.endswith(".xml"):
            continue
        tag = Path(path).stem
        xml = archive.read(path)
        table = tables[tag] = {}
        if b"<listPatterns>" not in xml:
            continue
        fragment = xml.split(b"<listPatterns>")[1].split(b"</listPatterns>")[0]
        for group in ET.fromstring(b"<root>" + fragment + b"</root>"):
            kind = group.get("type", "standard")
            for part in group:
                if part.tag == "alias":
                    assert tag == "root"
                    link = part.get("path").split("'")
                    aliases[kind] = link[1] if len(link) > 1 else "standard"
                elif part.text != "↑↑↑" and not part.get("alt"):
                    table[kind, part.get("type")] = part.text

    def pattern(tag, kind, part):
        current = tag
        while (kind, part) not in tables.get(current, {}):
            if current == "root":
                return pattern(tag, aliases[kind], part)
            current = parents.get(current, current.rpartition("_")[0] or "root")
        value = tables[current][kind, part]
        assert value.startswith("{0}") and value.count("{1}") == 1
        return value[3:].split("{1}")

    groups = {}
    for tag in sorted(tables):
        row = tuple(tuple(tuple(pattern(tag, kind + style, part))
                          for part in ("2", "start", "middle", "end"))
                    for kind in ("standard", "or", "unit")
                    for style in ("", "-short", "-narrow"))
        groups.setdefault(row, []).append(tag.replace("_", "-"))
    yield "// Generated from Unicode CLDR 48. See UNICODE-LICENSE.txt."
    yield "type Join = (&'static str, &'static str);"
    yield "#[rustfmt::skip]"
    yield "pub(super) fn lookup(tag:&str)->&'static [[Join;4];9]{match tag {"
    def quote(s):
        return json.dumps(s, ensure_ascii=False).replace("\u200b", r"\u{200B}")
    for row, tags in groups.items():
        yield "|".join(map(quote, tags)) + "=>&["
        for joins in row:
            yield "[" + ",".join(f"({quote(a)},{quote(b)})" for a, b in joins) + "],"
        yield "],"
    yield '_=>lookup(tag.rsplit_once(\'-\').map_or("root", |p|p.0)),}}'


if __name__ == "__main__":
    with ZipFile(sys.argv[1]) as source:
        Path(sys.argv[2]).write_text("\n".join(generate(source)) + "\n", encoding="utf8", newline="\n")
