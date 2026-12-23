"""Check local Markdown references and run published CLI examples offline."""

import argparse
import os
from pathlib import Path
import re
import subprocess
import tempfile
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]


def project_files():
    for base, dirs, files in os.walk(ROOT):
        dirs[:] = [name for name in dirs if name not in {".git", ".local", "target", "__pycache__"}]
        for name in files:
            if name.endswith(".md") or name == "Cargo.toml":
                yield Path(base) / name


def pages():
    return (p for p in project_files() if p.suffix == ".md")


def package_paths():
    # Include stand-alone tooling crates as well as the shipping workspace.
    # Read the explicit package name without building or resolving any crates.
    for path in project_files():
        if path.name != "Cargo.toml":
            continue
        section = re.search(r"(?ms)^\[package\]\s*$(.*?)(?=^\[|\Z)",
                            path.read_text(encoding="utf8"))
        if section and (name := re.search(r'(?m)^name\s*=\s*"([\w-]+)"', section[1])):
            yield name[1], path.parent


def package_issues(page, text, packages):
    if page.parent == ROOT / "extensions/c-api":
        header = (page.parent / "ruvex.h").read_text(encoding="utf8")
        declarations = set(re.findall(r"^int32_t (ruvex_\w+)\(", header, re.MULTILINE))
        declarations.update(re.findall(r"^\} (ruvex_\w+);", header, re.MULTILINE))
    else:
        declarations = set()
    for name in sorted(set(re.findall(r"\bruvex[-_][\w-]+\b", text))):
        if name not in declarations and name.replace("_", "-") not in packages:
            yield f"{page.name}: unknown package {name}"
    for command in re.findall(r"(?:^|`)cargo [^`\n]+", text, re.MULTILINE):
        package = re.search(r"(?:-p |--package[= ])([\w-]+)", command)
        target = re.search(r"--test[= ]([\w-]+)", command)
        if package and target and package[1] in packages:
            tests = packages[package[1]] / "tests"
            if not ((tests / f"{target[1]}.rs").is_file()
                    or (tests / target[1] / "main.rs").is_file()):
                yield f"{page.name}: unknown integration target {package[1]}/{target[1]}"


def headings(text):
    seen = set()
    for heading in re.findall(r"^#{1,6} +(.+)$", text, flags=re.MULTILINE):
        stem = re.sub(r"[^\w -]", "", heading.strip().lower()).replace(" ", "-")
        slug = stem
        suffix = 0
        while slug in seen:
            suffix += 1
            slug = f"{stem}-{suffix}"
        seen.add(slug)
    return seen


def issues(page, text, aliases):
    for raw in re.findall(r"\]\(([^ )\n]+)\)", text):
        url = urlsplit(raw)
        if url.scheme or url.netloc:
            continue
        dest = (page.parent / unquote(url.path)).resolve() if url.path else page
        if not dest.is_relative_to(ROOT) or not dest.exists():
            yield f"{page.name}: missing local destination {raw}"
        elif url.fragment and dest.suffix == ".md":
            if unquote(url.fragment) not in headings(dest.read_text(encoding="utf8")):
                yield f"{page.name}: unknown heading {raw}"
    # Commands use paths relative to the workspace or the guide's folder.
    # Check actual inputs only. Outputs can legitimately be absent.
    for path in re.findall(r"(?:--manifest-path(?: |=)|\bpython(?: -B)? )([-\w./]+\.(?:py|toml))\b", text):
        candidates = [(base / path).resolve() for base in (ROOT, page.parent)]
        if not any(p.is_relative_to(ROOT) and p.is_file() for p in candidates):
            yield f"{page.name}: missing command input {path}"
    for command in re.findall(r"(?:^`?|`)cargo ([a-z][-a-z0-9_]*)", text, flags=re.MULTILINE):
        if command not in aliases and command not in {"check", "build", "test", "clippy", "fmt", "fetch",
                                                      "metadata", "run", "doc", "tree", "bench"}:
            yield f"{page.name}: unknown cargo command {command}"


def check():
    config = (ROOT / ".cargo/config.toml").read_text(encoding="utf8")
    aliases = set(re.findall(r'^([\w-]+)\s*=\s*"', config, flags=re.MULTILINE))
    packages = dict(package_paths())
    errors = []
    for page in pages():
        text = page.read_text(encoding="utf8")
        errors.extend(issues(page, text, aliases))
        errors.extend(package_issues(page, text, packages))
    return errors


def examples():
    for page in pages():
        text = page.read_text(encoding="utf8")
        for match in re.finditer(r'cargo rv "([^"\n]+)"', text):
            answer = re.match(r'(?:` returns `([^`\n]+)`| +# (\S+))', text[match.end():])
            if not answer:
                raise ValueError(f"{page.name}: missing example result for {match.group()}")
            yield page, match[1], answer[1] or answer[2]


def verify(exe):
    with tempfile.TemporaryDirectory() as folder:
        def run(*args):
            return subprocess.check_output([exe, *args], cwd=folder, text=True, timeout=10).strip()

        count = 0
        for page, script, expected in examples():
            count += 1
            source = Path(folder) / "example.js"
            image = source.with_suffix(".rvbc")
            direct = run(script)
            source.write_text(script, encoding="utf8")
            run("compile", source.name, "-o", image.name)
            source.unlink()
            if not run("disasm", image.name):
                raise ValueError(f"{page.name}: empty disassembly")
            loaded = run("run", image.name)
            image.unlink()
            if direct != expected or loaded != expected:
                raise ValueError(f"{page.name}: {script} expected {expected}, got {direct!r}, {loaded!r}")
        if not count:
            raise ValueError("no CLI examples found")
        return count


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    errors = check()
    if errors:
        raise SystemExit("\n".join(errors))
    print(f"{verify(args.binary.resolve())} examples matched directly and from source-free images")
