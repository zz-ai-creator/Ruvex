"""Report registered independent performance inputs, not executed coverage."""
import json
import op_baseline as ops
import op_native


# Diagnostic variants do not enlarge the denominator of the primary groups.
LAYERS = (
    ("native", 20, (), None),
    ("instruction", 20, (), None),
    ("primitive", 30, ("primitives",), "holdout-l2"),
    ("builtin", 30, ("builtins",), "holdout-l3"),
    ("combined", 40, ("combined",), "holdout"),
    ("specialized", 40, ("conversion", "division", "fallback", "scaling"), "holdout-l5"),
    ("general", 50, (), None),
    ("application", None, (), None),
)


def coverage():
    seen = set()
    result = {}
    for level, (name, target, groups, reserve) in enumerate(LAYERS):
        row = dict(layer=level, target_percent=target, status="unverified")
        result[name] = row
        if name == "native":
            counts = [len(op_native.ORDER), len(op_native.RESERVE)]
            if set(op_native.ORDER) & set(op_native.RESERVE):
                raise ValueError("duplicate native cases")
        elif name == "instruction":
            counts = list(op_native.LAYOUTS)
            row["scope"] = "numeric register layouts only"
        elif groups and reserve:
            if not ops.reserved(reserve) or any(ops.reserved(g) for g in groups):
                raise ValueError("misclassified group")
            counts = []
            for suite in (*groups, reserve):
                cases = ops.workloads(suite)
                for source, _ in cases.values():
                    if source in seen:
                        raise ValueError("repeated source across groups")
                    seen.add(source)
                counts.append(len(cases))
        else:
            continue
        total = sum(counts)
        missing = max(0, (target*total - counts[-1]*100 + 99-target)//(100-target))
        row.update(development=sum(counts[:-1]), independent=counts[-1],
                   percent=round(100*counts[-1]/total, 2), additional_required=missing,
                   status="short" if missing else "count-only")
    return result


if __name__ == "__main__":
    print(json.dumps(coverage(), indent=2))
