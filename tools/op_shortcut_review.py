"""Validate full paired shortcut evidence without automatically deciding retention."""
import argparse
import json
from pathlib import Path

import engine_report
import op_identity
import op_shortcuts


def verify(root, flag, reverse, extra=False):
    data = json.loads((root/"summary.json").read_bytes(), object_pairs_hook=engine_report.unique_object)
    if data.get("extra", False) != extra or data["flag"] != flag or data["reverse"] is not reverse:
        raise ValueError("wrong shortcut or order")
    hashes = {}
    sizes = []
    for name, record in zip(("disabled","default"),data["builds"],strict=True):
        path, = [p for p in (root/name,root/(name+".exe")) if p.is_file()]
        hashes[name] = op_identity.digest(path.read_bytes())
        sizes.append(path.stat().st_size)
        op_identity.validate_record(record,"ruvex",hashes[name])
        if not record["build"] or record["version"].partition("+")[2] != (flag if name=="disabled" else ""):
            raise ValueError("wrong configuration")
    cases = op_shortcuts.shortcut_controls.controls(flag) if extra else op_shortcuts.cases(flag)
    capture = []
    rows = engine_report.summarize(Path(),sorted(root.glob("trials-*")),paired=("disabled","default"),
        operation_suite=((k,*v) for k,v in cases.items()),capture=capture)
    if len(capture)!=8 or rows!=data["results"] or sizes!=data["sizes"]:
        raise ValueError("unexpected results")
    names = list(cases)
    order = list(hashes)[::-1] if reverse else list(hashes)
    for index,(hosts,records,_) in enumerate(capture):
        expected = []
        for t in (index*2,index*2+1):
            offset = t%len(names)
            expected.extend((t,n,e) for n in names[offset:]+names[:offset]
                            for e in (order[::-1] if t%2 else order))
        if hashes!=hosts or expected!=[(r["trial"],r["case"],r["engine"]) for r in records]:
            raise ValueError("unexpected trial rotation")
    return data


def review(first,second,extra=None,flag_only=None):
    common = None
    result = {}
    for flag in ([extra or flag_only] if extra or flag_only else op_shortcuts.PROBES):
        a,b = (verify(folder/flag,flag,rev,bool(extra)) for folder,rev in [(first,False),(second,True)])
        key = (a["builds"][1],a["environment"])
        if (a["builds"]!=b["builds"] or a["environment"]!=b["environment"]
                or (common is not None and common!=key)):
            raise ValueError("different builds or environments")
        common = key
        effects = {}
        for case in a["results"]:
            pairs = [run["results"][case]["paired"] for run in (a,b)]
            state = "inconclusive"
            if all(p["ratio"]<1 and p["faster"]>=12 for p in pairs):
                state = "win"
            elif all(p["ratio"]>1.05 and p["slower"]>=12 for p in pairs):
                state = "regression"
            effects[case] = dict(state=state,ratios=[p["ratio"] for p in pairs])
        result[flag] = dict(bytes_added=a["sizes"][1]-a["sizes"][0],cases=effects)
    return result


if __name__=="__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("forward",type=Path)
    parser.add_argument("reverse",type=Path)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--extra", choices=op_shortcuts.PROBES)
    group.add_argument("--flag", choices=op_shortcuts.PROBES)
    args = parser.parse_args()
    print(json.dumps(review(args.forward,args.reverse,args.extra,args.flag),indent=2,allow_nan=False))
