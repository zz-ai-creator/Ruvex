"""Independent integer answers for conversion, width and method calls."""


def digits(n, base):
    parts = []
    rest = abs(n)
    while rest:
        rest, d = divmod(rest, base)
        parts.append("0123456789abcdefghijklmnopqrstuvwxyz"[d])
    return ("-" if n < 0 else "") + ("".join(reversed(parts)) or "0")


def corpus():
    rows = []
    for i, width in enumerate((0, 1, 7, 32, 33, 64, 127, 256)):
        modulus = 1 << width
        n = (1 << (width + 12)) + (modulus >> 1) + 37 * i + 1
        if i & 1:
            n = -n
        low = n % modulus
        signed = low - modulus if low * 2 >= modulus else low
        label = 42 + i
        base = (2, 3, 4, 8, 10, 16, 31, 36)[i]
        shift = (1, 33, 51, 52, 53, 64, 164, 900)[i]
        conditions = [
            f"BigInt(' {n} ')==={n}n",
            f"BigInt('0x{abs(n):x}').toString()==='{abs(n)}'",
            f"BigInt('0b{abs(n):b}')==={abs(n)}n",
            f"BigInt({1 << shift})==={1 << shift}n",
            f"BigInt.asIntN({width},{n}n)==={signed}n",
            f"BigInt.asUintN({width},'{n}')==={low}n",
            f"BigInt.asIntN({width}.75,Object({n}n))==={signed}n",
            f"BigInt.asUintN({width},'{n}')===BigInt.asUintN({width},{signed}n)",
            f"({n}n).toString({base})==='{digits(n,base)}'",
            f"Object(BigInt('{n}')).toString(32)==='{digits(n,32)}'",
            f"BigInt.prototype.valueOf.call(Object({n}n))==={n}n",
            f"Object.getPrototypeOf({n}n)===BigInt.prototype",
            f"BigInt.bind(null,'{n}')()==={n}n",
            f"Object.freeze(Object({n}n))+1n==={n+1}n",
            f"let k=0;BigInt({{valueOf(){{k++;return '{n}'}}}})==={n}n&&k===1",
            f"let t='';BigInt.asUintN({{valueOf(){{t+='a';return {width}}}}},{{valueOf(){{t+='b';return '{n}'}}}})==={low}n&&t==='ab'",
        ]
        rows.extend((f"{condition}?{label}:-1", str(label)) for condition in conditions)
    return rows
