"""Own data records, property changes and primitive bit operations."""
import math


def word(n):
    return math.trunc(n) & 0xffffffff if math.isfinite(n) else 0


def signed(n):
    return (n + 0x80000000) % 0x100000000 - 0x80000000


def corpus():
    rows = []
    for a, b in [
        ("-0", "31"), ("NaN", "-Infinity"), ("Infinity", "-1.9"),
        ("-2147483649.75", "32"), ("4294967295", "1"),
        ("9223372036854777856", "65"), ("-9223372036854777856", "0"),
        ("1.2e40", "4294967298"),
    ]:
        x, y = word(float(a)), word(float(b))
        shift = y & 31
        for expr, expected in [
            ("~x", signed(~x)), ("x|0", signed(x)),
            ("x&y", signed(x & y)), ("x|y", signed(x | y)),
            ("x^y", signed(x ^ y)), ("x<<y", signed(x << shift)),
            ("x>>y", signed(x) >> shift), ("x>>>y", x >> shift),
        ]:
            rows.append((f"let x={a},y={b};({expr})===({expected})?42:0", "42"))
    for name in ("a", "xy", "speed", "longPropertyName", "00", "7", "length", "\\u03c0"):
        prefix = f"let k='{name}',o={{base:1,'{name}':20,end:2}};"
        for body, expected in [
            ("let x=o[@];o[@]=22;x+o[@]", 42),
            ("let x=o[@];delete o[@];o[@]=22;x+o[@]", 42),
            ("let x=o[@];delete o.base;o[@]+=2;x+o[@]", 42),
            ("let x=o[@];o[0]=80;o[@]+=2;x+o[@]", 42),
            ("let x=o[@];Object.defineProperty(o,k,{get(){return 22}});x+o[@]", 42),
            ("let x=o[@];Object.defineProperty(o,k,{writable:false});o[@]=8;x+o[@]", 40),
            ("let p={extra:4,other:6};p[k]=22;o[@]+p[@]", 42),
            ("function read(p){return p[@]}let x=read(o);o[k]=22;x+read(o)", 42),
        ]:
            rows.append((prefix + body.replace("@", f"'{name}'"), str(expected)))
    return rows
