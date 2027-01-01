"""Exercise limited Intl packets again using only embedded compilation limits."""
from collections import Counter
from hashlib import sha256
from struct import pack, unpack_from
import subprocess
from time import perf_counter

from probe import run
import resume

# Reviewed harness packaging for the pinned archive. The prefix contains
# only function declarations, ending after the closing brace and newline.
# No initializer runs before the rest of the declarations are installed.
# A new archive requires review, never guess a boundary in arbitrary JS.
HELPER_SHA256 = "59e38bb88aef3e5135055e3abe85c136d01254e002bb21ad320791b2fb2b0009"
BOUNDARY = 41448
UNIT = 64 << 10


def helper_span(case, packet, offset):
    count, guest_size = unpack_from("<II", packet, 1)
    if count != len(case["harness"]) or not 0 <= offset < count:
        raise ValueError("invalid helper index")
    cursor = 9 + guest_size
    for index in range(offset + 1):
        size, = unpack_from("<I", packet, cursor)
        start = cursor + 4
        cursor = start + size
        if cursor > len(packet) or (size > UNIT) != (index == offset):
            raise ValueError("unexplained helper limit")
    return start, cursor


def segment(case, packet, offset):
    if packet[0] & (run.MODULE | run.GRAPH | run.RAW | run.HOST | run.AGENT):
        raise ValueError("expected standalone Script with helpers")
    start, end = helper_span(case, packet, offset)
    source = packet[start:end]
    if (case["harness"][offset] != "testIntl.js" or sha256(source).hexdigest() != HELPER_SHA256
            or not 0 < BOUNDARY <= UNIT or not 0 < len(source) - BOUNDARY <= UNIT):
        raise ValueError("unreviewed helper layout")
    left, right = source[:BOUNDARY], source[BOUNDARY:]
    result = (packet[:1] + pack("<I", len(case["harness"]) + 1) + packet[5:start - 4]
              + pack("<I", len(left)) + left + pack("<I", len(right)) + right + packet[end:])
    return result, [len(left), len(right)]


def continue_task(host, packet, initial, deadline):
    remaining = deadline - perf_counter()
    if remaining <= 0:
        raise TimeoutError("Intl continuation deadline")
    proc = subprocess.run([host, "--resume"], input=packet, capture_output=True,
                          check=True, timeout=min(remaining, 15))
    if proc.stderr:
        raise ValueError("unexpected Intl continuation diagnostic")
    return resume.unpack(proc.stdout, initial)


def recover(host, entry, record, deadline):
    case, mode, packet = entry
    primary = record["primary"]
    status, offset = primary["status"], primary["offset"]
    evidence = {}
    if status == "limit-helper":
        packet, evidence["segments"] = segment(case, packet, offset)
        [(status, offset)] = run.probe(host, [(case, mode, packet)], deadline)
    elif status != "limit-fuel":
        raise ValueError("expected a primary resource limit")
    evidence.update(status=status, offset=offset)
    if status == "limit-fuel":
        replay = continue_task(host, packet, offset, deadline)
        control = record.get("resume")
        if not control or replay["pauses"] > control["pauses"]:
            raise ValueError("additional Intl fuel slices required")
        if "segments" not in evidence and any(
                replay[k] != control[k] for k in ("offset", "used", "pauses")):
            raise ValueError("unchanged Intl packet consumed different fuel")
        evidence["resume"] = replay
        status = replay["status"]
    evidence["outcome"] = run.classify(case, status)
    if evidence["outcome"] != "execution-match":
        raise ValueError(f"bounded Intl execution failed at {case['path']} {mode}: {status}")
    return evidence


def summary(rows):
    counts = Counter()
    for row in rows:
        if "segments" in row:
            counts["segmented"] += 1
        if "resume" in row:
            pauses = row["resume"]["pauses"]
            counts["continued"] += 1
            counts["extra_slices"] += pauses
            counts["max_resumes"] = max(counts["max_resumes"], pauses)
        counts[row["outcome"]] += 1
    return counts
