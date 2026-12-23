"""Generate flexible day periods from Unicode CLDR 48 core.zip."""
import json
import sys
import xml.etree.ElementTree as ET
from pathlib import Path
from zipfile import ZipFile


def minutes(value):
    h, m = map(int, value.split(":"))
    return 60 * h + m


def quote(text):
    return json.dumps(text, ensure_ascii=False).replace("\u200b", r"\u{200B}")


def generate(data):
    rules = ET.fromstring(data.read("common/supplemental/dayPeriods.xml"))
    yield "// Generated from Unicode CLDR 48. See UNICODE-LICENSE.txt."
    yield "type Rule=(i32,i32,[&'static str;3]);"
    yield "pub(super) fn lookup(lang:&str)->Option<(&'static str,&'static [Rule])>{Some(match lang{"
    for group in rules.find("dayPeriodRuleSet"):
        for language in group.get("locales").split():
            path = f"common/main/{language}.xml"
            if path not in data.namelist():
                continue
            tree = ET.fromstring(data.read(path)).find(".//calendar[@type='gregorian']")
            if tree is None:
                continue
            pattern = tree.findtext(".//dateFormatItem[@id='Bh']", "h B")
            if pattern.count("h") != 1 or pattern.count("B") != 1 or "'" in pattern:
                pattern = "h B"
            names = {}
            for width in tree.findall(".//dayPeriodContext[@type='format']/dayPeriodWidth"):
                for entry in width:
                    if entry.text and "alt" not in entry.attrib and entry.text != "↑↑↑":
                        names[entry.get("type"), width.get("type")] = entry.text
            rows = []
            for rule in sorted(group, key=lambda item: "at" not in item.attrib):
                key = rule.get("type")
                # Flexible B uses the night label at midnight.
                if key == "midnight":
                    continue
                start = minutes(rule.get("at") or rule.get("from"))
                end = minutes(rule.get("before")) if "before" in rule.attrib else start
                wide = names.get((key, "wide")) or names.get((key, "abbreviated"))
                if not wide:
                    continue
                short = names.get((key, "abbreviated"), wide)
                narrow = names.get((key, "narrow"), short)
                rows.append(f"({start},{end},[{quote(short)},{quote(wide)},{quote(narrow)}])")
            if rows:
                yield f'{quote(language.replace("_","-"))}=>({quote(pattern)},&[{",".join(rows)}]),'
    yield "_=>return None,})}"


if __name__ == "__main__":
    with ZipFile(sys.argv[1]) as archive:
        Path(sys.argv[2]).write_text("\n".join(generate(archive))+"\n", encoding="utf8", newline="\n")
