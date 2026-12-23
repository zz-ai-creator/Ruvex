"""Generate the bundled locale preference tables from CLDR 48 and tzdb 2025b."""
import argparse
from collections import defaultdict
import json
import re
from pathlib import Path
import xml.etree.ElementTree as ET
from zipfile import ZipFile


def read_tables(archive):
    numbers = {}
    formats = defaultdict(dict)
    collations = {}
    aliases = {}
    registered = set()
    # Explicit parent exceptions differ by CLDR component.
    parents = {"numbers": {}, "collations": {}}
    for group in ET.fromstring(archive.read('common/supplemental/supplementalData.xml')).iter('parentLocales'):
        component = group.get('component', 'numbers')
        if component not in parents:
            continue
        for item in group:
            for name in item.get('locales').split():
                parents[component][name.replace('_', '-')] = item.get('parent').replace('_', '-')
    for key in ET.fromstring(archive.read('common/bcp47/collation.xml')).iter('key'):
        if key.get('name') == 'co':
            for item in key.iter('type'):
                registered.add(item.attrib['name'])
                for alias in item.get('alias', '').split():
                    aliases[alias] = item.get('name')
    for name in sorted(archive.namelist()):
        if not name.endswith('.xml'):
            continue
        locale = Path(name).stem.replace('_', '-')
        if name.startswith('common/main/'):
            data = ET.fromstring(archive.read(name)).find('numbers')
            if data is None:
                continue
            for group in data:
                system = group.get("numberSystem")
                if system and group.tag in ("symbols", "percentFormats"):
                    for node in group.iter():
                        if node.tag in ("percentSign", "exponential", "pattern", "nan", "infinity") and node.text and not node.get("alt") and node.text != "↑↑↑":
                            formats[system].setdefault(locale, {})[node.tag] = node.text
            values = {}
            for field in ('defaultNumberingSystem', 'otherNumberingSystems/native',
                          'otherNumberingSystems/traditional', 'otherNumberingSystems/finance'):
                for element in data.findall(field):
                    if not element.get('alt') and element.text and element.text != '↑↑↑':
                        values[field] = element.text
            numbers[locale] = values
        elif name.startswith('common/collation/'):
            kinds = set()
            for element in ET.fromstring(archive.read(name)).iter('collation'):
                kind = element.get('type', '')
                # Tailoring files also contain draft rules without a Unicode
                # locale keyword. ICU resolves these to the default ordering.
                kind = aliases.get(kind, kind)
                if kind in registered and kind not in ('standard', 'search'):
                    kinds.add(kind)
            collations[locale] = kinds

    def inherited(table, locale):
        overrides = parents['numbers' if table is not collations else 'collations']
        chain = []
        while locale != 'root':
            if locale in chain:
                raise ValueError('cyclic locale inheritance')
            chain.append(locale)
            locale = overrides.get(locale, locale.rpartition('-')[0] or 'root')
        yield table['root']
        for key in reversed(chain):
            yield table.get(key, {})

    def systems(locale):
        values = {}
        for entry in inherited(numbers, locale):
            values.update(entry)
        return tuple(dict.fromkeys(values.values()))

    def sorts(locale):
        return tuple(sorted(set().union(*inherited(collations, locale))))

    if systems("root") != ("latn",) or not {"emoji", "eor"} <= set(sorts("root")):
        raise ValueError("unexpected root locale data")
    def symbols(table, locale):
        values = formats["latn"]["root"].copy()
        for item in inherited(table, locale):
            values.update(item)
        pattern = values["pattern"].split(";")[0]
        gap = pattern.strip("#,0%")
        if gap and not gap.isspace():
            raise ValueError(pattern)
        return ("prefix" if pattern.startswith("%") else "suffix", gap, values["percentSign"], values["exponential"], values["nan"], values["infinity"])

    tables = {}
    for system, table in formats.items():
        table.setdefault("root", {})
        tables[system] = {k: symbols(table, k) for k in table.keys() | parents["numbers"].keys()}
    return ({k: systems(k) for k in numbers.keys() | parents["numbers"].keys()},
            {k: sorts(k) for k in collations.keys() | parents["collations"].keys()}, tables)


def rust_array(values):
    if all(v.isascii() for v in values):
        return json.dumps(values)
    return "[" + ",".join('"' + "".join(c if c.isascii() and c.isalnum() else "\\u{%x}" % ord(c) for c in v) + '"' for v in values) + "]"


def emit(name, data):
    zones = name == 'time_zones'
    default = data.get('root', ())
    groups = defaultdict(list)
    for key in sorted(data):
        parent = key
        while '-' in parent:
            parent = parent.rsplit('-', 1)[0]
            if parent in data:
                break
        else:
            parent = 'root'
        if data[key] != data.get(parent, default):
            groups[data[key]].append(key)
    print(f"pub fn {name}(key:&str)->&'static [&'static str]{{")
    if not zones:
        print("let mut key=key; loop{")
    print('match key {')
    for values, keys in groups.items():
        print('|'.join(map(json.dumps, keys)), '=> &' if zones else '=> return &', rust_array(values), ',')
    if zones:
        print('_=> &[],}')
    else:
        print('_=>match key.rsplit_once(\'-\'){Some((parent,_))=>key=parent,None=>return &',
              rust_array(default), '}}}')
    print('}')


UNITS = frozenset("""acre bit byte celsius centimeter day degree fahrenheit fluid-ounce foot gallon gigabit gigabyte gram hectare hour inch kilobit kilobyte kilogram kilometer liter megabit megabyte meter microsecond mile mile-scandinavian milliliter millimeter millisecond minute month nanosecond ounce percent petabyte pound second stone terabit terabyte week yard year""".split())

def affixes(archive, output):
    units = UNITS
    import re
    rows = {}
    def add(tag, key, value):
        if value and value != "↑↑↑":
            if any(c in value for c in "\t\r\n"):
                raise ValueError(value)
            rows[tag, key] = value
    for name in sorted(archive.namelist()):
        if not name.startswith("common/main/") or not name.endswith(".xml"):
            continue
        tag = Path(name).stem.replace("_", "-")
        data = ET.fromstring(archive.read(name))
        for length in data.findall("units/unitLength"):
            width = length.get("type")[0]
            for unit in length.findall("unit"):
                key = unit.get("type").partition("-")[2]
                if not all(part in units for part in key.split("-per-")):
                    continue
                for node in unit.findall("unitPattern"):
                    if not node.get("case") and not node.get("alt"):
                        add(tag, width + ":" + node.get("count") + ":" + key, node.text)
            for node in length.findall('compoundUnit[@type="per"]/compoundUnitPattern'):
                add(tag, width + ":per", node.text)
        for currency in data.findall("numbers/currencies/currency"):
            for symbol in currency.findall("symbol"):
                if symbol.get("alt") in (None, "narrow"):
                    key = currency.get("type") + ("*" if symbol.get("alt") else "")
                    add(tag, key, symbol.text)
        for group in data.findall("numbers/currencyFormats"):
            for length in group.findall("currencyFormatLength"):
                if length.get("type"):
                    continue
                for fmt in length.findall("currencyFormat"):
                    for node in fmt.findall("pattern"):
                        if not node.get("alt") and node.text:
                            pattern = re.sub(r"[#,0]+(?:\.0+)?", "@", node.text)
                            add(tag, group.get("numberSystem", "latn") + ":" + fmt.get("type", "standard"), pattern)
        for patterns in data.findall("numbers/miscPatterns"):
            for node in patterns.findall("pattern"):
                if node.get("type") in ("range", "approximately") and not node.get("alt"):
                    add(tag, patterns.get("numberSystem", "latn")+":"+node.get("type"), node.text)
        for symbols in data.findall("numbers/symbols"):
            for key in ("minusSign","plusSign"):
                add(tag, symbols.get("numberSystem", "latn")+":"+key, symbols.findtext(key))
    for group in ET.fromstring(archive.read("common/supplemental/supplementalData.xml")).iter("parentLocales"):
        if not group.get("component"):
            for rule in group:
                for tag in rule.get("locales").split():
                    add(tag.replace("_","-"),"parent",rule.get("parent").replace("_","-"))
    output.write_text("".join(f"{tag}\t{key}\t{value}\n" for (tag,key),value in sorted(rows.items())),
                      encoding="utf8",newline="\n")


# Differences between the pinned ICU4X baked category inventory and CLDR 48.
# Generate both selection and metadata from the same supplemental rules.
SUPPLEMENT = {
    "plurals": set("""an asa bal bem bez ce cgg dv ff fur gl gsw gv haw io iu jgo jmc kab kaj
        kcg kkj kl ksb kw lag lg ln mas mg mgo naq nd nnh nr ny nyn os pap rof rwk saq sdh
        se seh sgs shi sma smj smn sms sn ss ssy teo tig ts tzm ve vi vo vun wa wae xog yi""".split()),
    "ordinals": {"af", "bal", "bg", "es", "kw"},
}


def relation(expr):
    match = re.fullmatch(r"([nivf])(?: % (\d+))? (!?=) ([\d.,]+)", expr.strip())
    if not match:
        raise ValueError(expr)
    field, modulus, operator, values = match.groups()
    left = "x.i" if field == "n" else "x." + field
    if modulus:
        left += " % " + modulus
    patterns = values.replace("..", "..=").replace(",", "|")
    test = f"matches!({left},{patterns})"
    if field == "n":
        test = f"matches!((x.f, {left}), (0, {patterns}))"
    return f"!({test})" if operator == "!=" else test


def supplements(archive):
    for file, languages in SUPPLEMENT.items():
        found = set()
        xml = ET.fromstring(archive.read(f"common/supplemental/{file}.xml"))
        for group in xml.iter("pluralRules"):
            tags = languages.intersection(group.get("locales").split())
            if not tags:
                continue
            found.update(tags)
            rules = []
            for item in group:
                category = item.get("count")
                if category != "other":
                    expr = item.text.split("@")[0].strip()
                    condition = " || ".join(" && ".join(map(relation, part.split(" and ")))
                                            for part in expr.split(" or "))
                    rules.append((category, condition))
            yield file == "ordinals", sorted(tags), rules
        if found != languages:
            raise ValueError(languages - found)


def print_supplements(groups):
    print("pub fn supplement(language:&str,ordinal:bool)->Option<super::precision::Supplement>{Some(match (ordinal,language){")
    for ordinal, tags, rules in groups:
        keys = "|".join(map(json.dumps, tags))
        categories = [name for name, _ in rules] + ["other"]
        print(f"({str(ordinal).lower()},{keys})=>super::precision::Supplement{{categories:&{rust_array(categories)},")
        print("select:|x|{" if rules else "select:|_|{")
        for name, condition in rules:
            print(f"if {condition} {{return icu_plurals::PluralCategory::{name.title()};}}")
        print("icu_plurals::PluralCategory::Other}},")
    print("_=>return None,})}")


def currency_codes(archive):
    # Use the same unqualified names as DisplayNames, including historical
    # currencies and accounting units. NumberFormat accepts these codes too.
    data = ET.fromstring(archive.read("common/main/en.xml"))
    return {node.attrib["type"] for node in data.findall("numbers/currencies/currency")
            if (name := node.find("displayName")) is not None
            and name.text and name.text not in {"↑↑↑", "∅∅∅"}
            and not name.get("count") and not name.get("alt")}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("core", type=Path)
    parser.add_argument("zones", type=Path)
    parser.add_argument("--locales", type=Path, help="write the conformance locale inventory")
    parser.add_argument("--affixes", type=Path)
    args = parser.parse_args()
    with ZipFile(args.core) as archive:
        groups = list(supplements(archive))
        currencies = currency_codes(archive)
        zone_aliases = {}
        for item in ET.fromstring(archive.read("common/bcp47/timezone.xml")).iter("type"):
            names = item.get("alias", "").split()
            if not names:
                continue
            primary = item.get("iana", names[0])
            if item.get("name") in ("gmt", "utc"):
                primary = "UTC"
            # The CLDR unknown-zone placeholder is not an IANA identifier.
            for alias in names:
                zone_aliases[alias] = alias if item.get("name") == "unk" else primary
        numbers, collations, tables = read_tables(archive)
        systems = ET.fromstring(archive.read("common/supplemental/numberingSystems.xml"))
        numeric = sorted((item.get("id"),item.get("digits")) for item in systems.iter("numberingSystem")
                         if item.get("type") == "numeric" and len(item.get("digits", "")) == 10)
        if args.affixes:
            affixes(archive, args.affixes)
        available = {Path(name).stem for name in archive.namelist()
                     if name.startswith("common/main/") and name.endswith(".xml")
                     and name != "common/main/root.xml"}
        likely = ET.fromstring(archive.read("common/supplemental/likelySubtags.xml"))
        scripts = {e.get("from"): e.get("to").split("_")[1] for e in likely.iter("likelySubtag")}
        aliases = {}
        for tag in sorted(available):
            fields = tag.split("_")
            if len(fields) != 3 or len(fields[1]) != 4:
                continue
            language, script, region = fields
            short = language + "_" + region
            if short not in available and scripts.get(short, scripts.get(language)) == script:
                aliases[short.replace("_", "-")] = tag.replace("_", "-")
        if args.locales:
            tags = sorted({name.replace("_", "-") for name in available} | aliases.keys())
            args.locales.write_text("\n".join(tags) + "\n", encoding="ascii", newline="\n")
    zones = defaultdict(set)
    for line in args.zones.read_text(encoding="utf8").splitlines():
        if line and not line.startswith('#'):
            region, _, zone, *_ = line.split('\t')
            zones[region].add(zone)
    print('//! Generated by generate_lists.py from Unicode CLDR 48 (UNICODE-LICENSE.txt)')
    print('//! and IANA tzdb 2025b zone.tab (public domain).')
    # Keep names from zone.tab primary even if a link shares another country's rules.
    for members in zones.values():
        for zone in members:
            zone_aliases[zone] = zone
    print("pub const ZONE_NAMES:&[(&str,&str)]=&[")
    for alias, primary in sorted(zone_aliases.items(), key=lambda item: item[0].lower()):
        print(f'("{alias}","{primary}"),')
    print("];")
    for key, values in {
        "CURRENCIES": currencies,
        "UNITS": UNITS,
        "ZONES": set(zone_aliases.values()) - {"Etc/Unknown", "Factory"},
        "NUMBERING": {name for name, _ in numeric},
        "COLLATIONS": set().union(*collations.values()) - {"default", "standard", "search"},
    }.items():
        print(f"pub const {key}: &[&str]=&{rust_array(sorted(values))};")
    print_supplements(groups)
    print("pub fn digits(system:&str)->Option<&'static [char;10]>{Some(match system{")
    for name, digits in numeric:
        print(json.dumps(name), "=> &[", ",".join("'\\u{%x}'" % ord(d) for d in digits), "],")
    print("_=>return None,})}")
    print("pub fn data_tag(tag:&str)->&str{match tag{")
    for tag, full in aliases.items():
        print(f'"{tag}"=>"{full}",')
    print("_=>tag}}")
    print("pub fn symbols(locale:&str, system:&str)->&'static [&'static str]{match system{")
    for system, table in sorted(tables.items()):
        if system != "latn":
            if len(set(table.values())) == 1:
                print(f'"{system}"=>&{rust_array(table["root"])},')
            else:
                print(f'"{system}"=>symbols_{system}(locale),')
    print("_=>symbols_latn(locale)}}")
    for system, table in sorted(tables.items()):
        if system == "latn" or len(set(table.values())) > 1:
            emit("symbols_" + system, table)
    emit('numbering_systems', numbers)
    emit('collations', collations)
    emit('time_zones', {k: tuple(sorted(v)) for k, v in zones.items()})


if __name__ == "__main__":
    main()
