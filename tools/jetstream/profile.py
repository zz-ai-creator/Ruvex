"""Collect counters from a single bounded evaluation, separate from wall timing."""

import argparse
import hashlib
import json
import subprocess

from run import BIN, CACHE, cases


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("label")
    parser.add_argument("--clock", action="store_true")
    parser.add_argument("--restart", action="store_true")
    args = parser.parse_args()
    flags = [
        flag
        for flag, on in [("--clock", args.clock), ("--restart", args.restart)]
        if on
    ]
    if not args.label.isidentifier():
        parser.error("use an identifier label")
    binary = BIN / "profile"
    digest = hashlib.sha256(binary.read_bytes()).hexdigest()
    path = CACHE / (args.label + ".js")
    with (CACHE / (args.label + ".jsonl")).open("x") as out:
        for mode in ("array", "kernel", "once"):
            for name, body, expected in cases(mode, False):
                path.write_text("(function(){\n" + body + "\n})()")
                p = subprocess.run(
                    [binary, path, *flags],
                    capture_output=True,
                    text=True,
                    check=True,
                    timeout=5,
                )
                fields = {}
                for line in p.stdout.splitlines():
                    key, value = line.split(" ", 1)
                    fields[key] = value if key.endswith("outcome") else int(value)
                if (
                    fields["outcome"].startswith("Done(")
                    and fields["outcome"] != f"Done(Number({expected}.0))"
                ):
                    raise ValueError((name, fields["outcome"], expected))
                fields.update(flags=flags, case=name, mode=mode, sha256=digest)
                print(json.dumps(fields), file=out, flush=True)


if __name__ == "__main__":
    main()
