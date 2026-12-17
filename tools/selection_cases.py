"""Script checks for ordered case search, fallthrough, cleanup and prototype tests."""


def corpus():
    rows = []
    # Record evaluated case expressions in the high digits, visited statements
    # in the low digits, and any cleanup separately. No source rewriting.
    for default in (None, 0, 1, 2):
        layout = [1, 2]
        if default is not None:
            layout.insert(default, 3)
        for selector in ("1", "2", "'1'", "NaN"):
            for mode in ("fall", "first", "last", "all", "cleanup", "nested"):
                clauses = []
                for pos, label in enumerate(layout):
                    test = ("default" if label == 3
                            else f"case test({label})")
                    stop = (mode in ("all", "cleanup", "nested")
                            or mode == "first" and pos == 0
                            or mode == "last" and pos == len(layout)-1)
                    effect = "break;" if stop else ""
                    if mode == "cleanup":
                        effect = "try{break}finally{done++}"
                    if mode == "nested":
                        effect = "try{try{break}finally{done++}}finally{done++}"
                    clauses.append(f"{test}: trace=trace*10+{label};{effect}")
                source = ("var checks=0,trace=0,done=0;"
                          "function test(x){checks=checks*10+x;return x}"
                          f"switch({selector}){{{''.join(clauses)}}}"
                          "checks*10000+trace*10+done")
                entry = layout.index(int(selector)) if selector in ("1", "2") else default
                checks = 1 if selector == "1" else 12
                visited = [] if entry is None else layout[entry:]
                if mode in ("all", "cleanup", "nested") or mode == "first" and entry == 0:
                    visited = visited[:1]
                trace = int("".join(map(str, visited)) or 0)
                cleaned = {"cleanup": 1, "nested": 2}.get(mode, 0) if visited else 0
                rows.append((source, str(checks*10000+trace*10+cleaned)))
    for depth in range(8):
        x = "new C()"
        for _ in range(depth):
            x = "{__proto__:" + x + "}"
        init = f"function C(){{}}let x={x};"
        rows.extend([
            (init + "x instanceof C", "true"),
            (init + "C.prototype={};x instanceof C", "false"),
            (init + "C.prototype=null; x instanceof C", "runtime-TypeError"),
            (init + "let n=0;let f=()=>0;Object.defineProperty(f,'prototype',"
                    "{get(){n++;return C.prototype}});x instanceof f&&n", "1"),
        ])
    return rows
