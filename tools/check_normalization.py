"""Exercise Unicode normalization conformance via the script host."""
import argparse
import hashlib
import json
from pathlib import Path
import struct
import subprocess
from zipfile import ZipFile

from unicode_normalization import DIGEST


def vectors(path):
    if hashlib.sha256(path.read_bytes()).hexdigest() != DIGEST:
        raise ValueError("unexpected Unicode archive")
    with ZipFile(path) as archive:
        for line in archive.read("NormalizationTest.txt").decode().splitlines():
            data = line.partition("#")[0].strip()
            if not data or data.startswith("@"):
                continue
            yield ["".join(chr(int(cp, 16)) for cp in col.split())
                   for col in data.split(";")[:5]]


def packet(rows):
    script = """
function verify(v) {
  for (let i = 0; i < 5; i++) {
    if (v[i].normalize("NFC") !== v[i < 3 ? 1 : 3]) throw 1;
    if (v[i].normalize("NFD") !== v[i < 3 ? 2 : 4]) throw 2;
    if (v[i].normalize("NFKC") !== v[3]) throw 3;
    if (v[i].normalize("NFKD") !== v[4]) throw 4;
  }
}
"""
    script += "".join("verify(" + json.dumps(row) + ");" for row in rows)
    body = script.encode("ascii")
    return struct.pack("<BII", 8, 0, len(body)) + body


def verify(host, archive):
    rows = list(vectors(archive))
    batch = 24
    for start in range(0, len(rows), 64 * batch):
        chunks = [rows[i:i+batch] for i in range(start, min(len(rows), start+64*batch), batch)]
        out = subprocess.run([host], input=b"".join(map(packet, chunks)), check=True,
                             capture_output=True, timeout=60)
        for i, (group, reply) in enumerate(zip(chunks, out.stdout.splitlines(), strict=True)):
            if not reply.startswith(b"normal "):
                raise ValueError((start + i * batch, reply, group[0]))
    print(f"{len(rows)} vectors, {20 * len(rows)} checks")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", type=Path)
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    verify(args.host, args.archive)
