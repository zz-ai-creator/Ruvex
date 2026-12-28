"""Sweep argv[0] lengths without relocating the signed-integer binaries."""

import argparse
from hashlib import sha256
import json
from pathlib import Path
import subprocess


def fingerprint(path):
    return sha256(path.read_bytes()).hexdigest()


def sample(binary, length, seed, flags, args):
    # The executable path stays fixed. No shell or filesystem alias is involved.
    operations = 2 if args.shifts else 4
    group = "--shifts" if args.shifts else "--logic"
    argv = ["a" * (length - 4) + ".exe", str(seed), group, *flags]
    result = subprocess.check_output(argv, executable=str(binary), text=True, timeout=15)
    rows = []
    for line in result.splitlines():
        fields = line.split()
        row = list(map(int, fields[-7:]))
        if len(row) != 7 or row[3] != 256 or row[2] != len(rows) % operations:
            raise ValueError("unexpected operation or pass count")
        prefix = []
        if args.duration > 1:
            batches = row[3] * 64 // args.live
            prefix.extend([str(args.duration), str((batches + args.duration - 1) // args.duration)])
        if args.scatter:
            prefix.append("scatter")
        prefix.extend(str(n) for n in (args.retain, args.live) if n)
        if fields[:-7] != prefix:
            raise ValueError(f"unexpected lifecycle counters: {fields[:-7]} vs {prefix}")
        rows.append(row)
    if len(rows) != 12 * operations or any(len(row) != 7 or min(row[3:5]) <= 0 for row in rows):
        raise ValueError(f"expected {12 * operations} complete {group} timings")
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--shifts", action="store_true", help="Use the 24 native shift rows")
    parser.add_argument("--reference", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--rounds", type=int, default=6)
    parser.add_argument("--lengths", type=int, nargs="+", default=list(range(8, 129, 8)))
    parser.add_argument("--seed", type=int, default=840720)
    parser.add_argument("--live", type=int, choices=(1, 2, 4, 8, 16, 32, 64), default=0)
    parser.add_argument("--retain", type=int, default=0)
    parser.add_argument("--scatter", action="store_true")
    parser.add_argument("--duration", type=int, default=1)
    parser.add_argument("--destination", action="store_true",
                        help="Also measure caller-owned output slots on the Rust arms")
    parser.add_argument("--spare-slots", type=int, nargs="+", choices=(16, 64), default=[16])
    parser.add_argument("--spare-words", type=int, nargs="+", default=[1024])
    args = parser.parse_args()
    if args.shifts and args.live and args.reference:
        parser.error("the native reference does not support live shifts")
    if not 0 <= args.retain <= args.live or not 1 <= args.duration <= 256:
        parser.error("invalid retention or duration")
    if not args.live and (args.scatter or args.duration > 1):
        parser.error("scatter and duration require live results")
    for sizes in (args.spare_slots, args.spare_words):
        if min(sizes) <= 0 or len(set(sizes)) != len(sizes):
            parser.error("pool dimensions must be positive and unique")
    lifecycle = []
    if args.live:
        lifecycle.append(f"--live={args.live}")
    if args.retain:
        lifecycle.append(f"--retain={args.retain}")
    if args.scatter:
        lifecycle.append("--scatter")
    if args.duration > 1:
        lifecycle.append(f"--duration={args.duration}")
    if not 1 <= args.rounds <= 120 or not 0 < args.seed <= 2**32 - args.rounds:
        parser.error("invalid seed or round count")
    if len(set(args.lengths)) != len(args.lengths) or not all(5 <= n <= 512 for n in args.lengths):
        parser.error("expected unique lengths between 5 and 512")
    paths = {"current": args.binary.resolve(strict=True)}
    for name in ("baseline", "reference"):
        binary = getattr(args, name)
        if binary:
            paths[name] = binary.resolve(strict=True)
    digests = {k: fingerprint(v) for k, v in paths.items()}
    arms = [(k, []) for k in paths]
    if args.destination:
        arms.extend((k, ["--destination"]) for k in paths if k != "reference")
    for words in args.spare_words:
        for slots in args.spare_slots:
            options = [f"--spare-words={words}"]
            if slots != 16 or len(args.spare_slots) > 1:
                options.append(f"--spare-slots={slots}")
            arms.extend((k, options) for k in paths if k != "reference")
    for i in range(args.rounds):
        expected = None
        for j, length in enumerate(args.lengths[::1 - 2 * (i % 2)]):
            offset = (i + j) % len(arms)
            order = arms[offset:] + arms[:offset]
            for name, flags in order[::1 - 2 * ((i // len(arms)) % 2)]:
                rows = sample(paths[name], length, args.seed + i, lifecycle + flags, args)
                signature = [r[:4] + r[5:] for r in rows]
                if expected is None:
                    expected = signature
                elif signature != expected:
                    raise ValueError(f"result mismatch at round {i}, length {length}, arm {name}")
                pooled = any(flag.startswith("--spare-words=") for flag in flags)
                print(json.dumps(dict(
                    group="shifts" if args.shifts else "logic", arm=name, sha256=digests[name], pooled=pooled,
                    flags=lifecycle + flags, seed=args.seed + i, length=length, rows=rows,
                )))
    if any(fingerprint(path) != digests[name] for name, path in paths.items()):
        raise RuntimeError("binary changed during the sweep")


if __name__ == "__main__":
    main()
