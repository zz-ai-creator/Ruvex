"""Discover physical cores and prepare disjoint, cost-balanced case assignments."""
import ctypes
import math
from pathlib import Path
import struct
import sys


def windows_cores():
    # A flat affinity mask cannot address multiple Windows processor groups.
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    if kernel.GetActiveProcessorGroupCount() != 1 or ctypes.sizeof(ctypes.c_void_p) != 8:
        return []
    query = kernel.GetLogicalProcessorInformationEx
    length = ctypes.c_uint32()
    query(0, None, ctypes.byref(length))
    buf = ctypes.create_string_buffer(length.value)
    if not query(0, buf, ctypes.byref(length)):
        raise ctypes.WinError(ctypes.get_last_error())
    return parse_cores(buf.raw[:length.value])


def parse_cores(raw):
    cores = []
    pos = 0
    while pos < len(raw):
        relation, size, _, efficiency = struct.unpack_from("<IIBB", raw, pos)
        if relation or size < 48 or pos + size > len(raw):
            raise ValueError("invalid processor information")
        count, mask, group = struct.unpack_from("<HQH", raw, pos+30)
        if count != 1 or group or not mask:
            raise ValueError("unsupported processor group")
        cores.append((efficiency, tuple(i for i in range(64) if mask & (1 << i))))
        pos += size
    return cores


def linux_cores(allowed):
    groups = {}
    for cpu in allowed:
        root = Path(f"/sys/devices/system/cpu/cpu{cpu}")
        siblings = (root / "topology/thread_siblings_list").read_text().strip()
        if not siblings:
            raise ValueError("empty sibling list")
        capacity = root / "cpu_capacity"
        rank = int(capacity.read_text()) if capacity.exists() else 0
        groups.setdefault((rank, siblings), []).append(cpu)
    return [(rank, tuple(ids)) for (rank, _), ids in groups.items()]


def select_cores(cores, allowed):
    seen = set()
    candidates = []
    for rank, ids in cores:
        if seen.intersection(ids):
            raise ValueError("overlapping physical cores")
        seen.update(ids)
        group = sorted(set(ids).intersection(allowed))
        if group:
            candidates.append((rank, group[0]))
    if not candidates or not set(allowed).issubset(seen):
        return []
    fastest = max(rank for rank, _ in candidates)
    return sorted(cpu for rank, cpu in candidates if rank == fastest)


def available():
    import psutil
    try:
        allowed = psutil.Process().cpu_affinity()
        if sys.platform == "win32":
            cores = windows_cores()
        elif sys.platform == "linux":
            cores = linux_cores(allowed)
        else:
            return []
        return select_cores(cores, allowed)
    except (AttributeError, OSError, ValueError, struct.error, psutil.Error):
        return []


def partition(cases, jobs, costs=None):
    if jobs < 1 or not cases or len(set(cases)) != len(cases):
        raise ValueError("invalid partition")
    costs = costs or {}
    weights = {case: costs.get(case, 1) for case in cases}
    if not all(type(c) in (int, float) and math.isfinite(c) and c > 0 for c in weights.values()):
        raise ValueError("invalid case cost")
    shards = [[] for _ in range(min(jobs, len(cases)))]
    totals = [0.] * len(shards)
    for case in sorted(cases, key=lambda key: -weights[key]):
        index = min(range(len(shards)), key=totals.__getitem__)
        shards[index].append(case)
        totals[index] += weights[case]
    return shards


if __name__ == "__main__":
    import op_baseline
    cores = available()
    groups = partition(op_baseline.workloads(), max(1, len(cores)//2))
    print("Eligible physical cores:", cores)
    print("Uncalibrated plan only:", [len(group) for group in groups])
