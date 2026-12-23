"""Generate finite string properties from Unicode 17 emoji data."""
import hashlib
import sys
from pathlib import Path

# https://www.unicode.org/Public/17.0.0/emoji/
FILES = {
    "emoji-sequences.txt": "12cc8267dc33cbd11ed32bcf6fc5dc2ad9c7a77bae1bdfba2f41b1b9b3ead8dd",
    "emoji-zwj-sequences.txt": "5b25441daed2322b068c5e70cda522946a4f0274df864445a1965a92e5fc5cad",
}


def generate(directory):
    groups = {}
    for name, digest in FILES.items():
        data = (directory / name).read_bytes()
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(name)
        for line in data.decode().splitlines():
            if not line.partition("#")[0].strip():
                continue
            points, prop, _ = map(str.strip, line.split(";", 2))
            words = groups.setdefault(prop, [])
            if ".." in points:
                start, end = (int(x, 16) for x in points.split(".."))
                words.extend(chr(x) for x in range(start, end + 1))
            else:
                words.append("".join(chr(int(x, 16)) for x in points.split()))
    lines = ["// Unicode 17.0.0. See UNICODE-LICENSE.txt and tools/unicode_emoji.py.",
             "#[rustfmt::skip]", "pub(super) const GROUPS: &[(&str, &str)] = &["]
    for key, words in sorted(groups.items()):
        lines.append(f'    ("{key}", "{" ".join(words)}"),')
    lines.append("];")
    dest = Path(__file__).resolve().parents[1] / "crates/regexp/src/emoji.rs"
    dest.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    generate(Path(sys.argv[1]))
