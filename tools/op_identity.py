"""Private measurement receipts for independent-process serial OP trials."""
import hashlib
import json
import os
import platform
import re
import uuid

import engine_report

PROTOCOL = "op-isolated-2"
HEX = re.compile("[a-f0-9]{64}")
ROLES = ("ruvex", "quickjs-ng", "boa", "v8", "before")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def environment():
    import psutil
    affinity = getattr(psutil.Process(), "cpu_affinity", None)
    group = sorted(affinity()) if affinity else []
    settings = {k: os.environ.get(k) for k in ("RUSTFLAGS", "RAYON_NUM_THREADS", "V8_FLAGS")}
    # These inputs never leave the machine, including in the public projection.
    signature = [platform.system(), platform.release(), platform.machine(), platform.processor(),
                 platform.node(), psutil.cpu_count(logical=False), psutil.cpu_count(), group, settings]
    return digest(json.dumps(signature, sort_keys=True).encode())


def build_records(paths, roles=ROLES):
    if not 1 <= len(paths) <= len(roles) or not set(roles) <= set(ROLES):
        raise ValueError("invalid adapter roles")
    records = []
    for role, path in zip(roles, paths):
        binary = digest(path.read_bytes())
        sidecar = path.with_name(path.name + ".build.json")
        record = dict(role=role, binary=binary, build=None, version=None)
        if sidecar.exists():
            record = json.loads(sidecar.read_bytes(), object_pairs_hook=engine_report.unique_object)
            validate_record(record, role, binary)
            if record["build"] is None:
                raise ValueError("missing build receipt")
        records.append(record)
    return records


def validate_record(record, role, binary):
    if (not isinstance(record, dict) or set(record) != {"role", "binary", "build", "version"}
            or record["role"] != role or record["binary"] != binary):
        raise ValueError("adapter role or binary mismatch")
    if record["build"] is None and record["version"] is None:
        return
    if (not isinstance(record["build"], str) or not HEX.fullmatch(record["build"])
            or not isinstance(record["version"], str)
            or not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9.+_-]{0,95}", record["version"])):
        raise ValueError("invalid build identity")


def start(paths, suite):
    return dict(protocol=PROTOCOL, suite=suite, run=uuid.uuid4().hex,
                environment=environment(), engines=build_records(paths))


def finish(folder, session, paths):
    if session["environment"] != environment() or session["engines"] != build_records(paths):
        raise ValueError("measurement environment or build changed")
    with (folder / "receipt.json").open("x", encoding="utf8") as out:
        json.dump(dict(session=session, ledger=digest((folder / "runs.jsonl").read_bytes())), out)


def validate(folders, captured, suite):
    session = None
    for folder, (hosts, _, ledger) in zip(folders, captured, strict=True):
        file = folder / "receipt.json"
        if not file.exists():
            if session:
                raise ValueError("missing trial receipt")
            session = False
            continue
        obj = json.loads(file.read_bytes(), object_pairs_hook=engine_report.unique_object)
        if (not isinstance(obj, dict) or set(obj) != {"session", "ledger"}
                or obj["ledger"] != ledger):
            raise ValueError("invalid ledger digest")
        data = obj["session"]
        if (not isinstance(data, dict) or set(data) != {"protocol", "suite", "run", "environment", "engines"}
                or data["protocol"] != PROTOCOL or data["suite"] != suite
                or not isinstance(data["run"], str) or not re.fullmatch("[a-f0-9]{32}", data["run"])
                or not isinstance(data["environment"], str) or not HEX.fullmatch(data["environment"])
                or not isinstance(data["engines"], list) or len(data["engines"]) != len(hosts)):
            raise ValueError("invalid measurement session")
        if session is not None and session != data:
            raise ValueError("mixed measurement sessions")
        session = data
        for i, binary in enumerate(hosts.values()):
            validate_record(data["engines"][i], ROLES[i], binary)
    return session or None
