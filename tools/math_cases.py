"""Numeric built-ins with independent results for each complete Script."""

import math
import struct


# Pin the CPython math reference values so a host library upgrade cannot
# change the workload hash. Only approximations use a tolerance.
# x, sin(x), cos(x), atan2(x,-1), asinh(x), tanh(x), log1p(42+i)
REFERENCE = (
    (-17.5, 0.9756260054681576, 0.2194399632114593, -1.6278771092011612, -3.556163390245946, -0.9999999999999988, 3.7612001156935624),
    (-1.125, -0.9022675940990952, 0.4311765167986662, -2.297438667476622, -0.9670596312833237, -0.809301070201781, 3.784189633918261),
    (-0.5, -0.479425538604203, 0.8775825618903728, -2.677945044588987, -0.48121182505960347, -0.46211715726000974, 3.8066624897703196),
    (-0.0, -0.0, 1.0, -3.141592653589793, -0.0, -0.0, 3.828641396489095),
    (0.49999999999999994, 0.47942553860420295, 0.8775825618903728, 2.677945044588987, 0.4812118250596034, 0.46211715726000974, 3.8501476017100584),
    (1.5, 0.9974949866040544, 0.0707372016677029, 2.158798930342464, 1.1947632172871094, 0.9051482536448664, 3.871201010907891),
    (17.125, -0.9882022645319962, -0.1531544461445194, 1.6291242505209027, 3.534537946209811, 0.9999999999999973, 3.8918202981106265),
    (99.75, -0.703965062742588, 0.7102346023940429, 1.580821053625903, 5.295839360853354, 1.0, 3.912023005428146),
)


def corpus():
    rows = []
    for i, (number, sine, cosine, angle, inverse, tangent, log) in enumerate(REFERENCE):
        x = repr(number)
        n = 42 + i
        f = struct.unpack("!f", struct.pack("!f", number))[0]
        whole = math.trunc(number)
        near = math.floor(number) + int(number - math.floor(number) >= 0.5)
        def signed(value):
            return "-0" if value == 0 and math.copysign(1, number) < 0 else str(value)
        u32 = (whole * (2**30 + 1)) & 0xffffffff
        product = (u32 * 4294967291) & 0xffffffff
        if product >= 2**31:
            product -= 2**32
        conditions = [
            f"Object.is(Math.round({x}),{signed(near)})&&Object.is(Math.trunc({x}),{signed(whole)})",
            f"Object.is(Math.floor({x}),{signed(math.floor(number))})&&Object.is(Math.ceil({x}),{signed(math.ceil(number))})",
            f"Object.is(Math.fround({x}),{f})&&Math.abs({x})==={abs(number)}",
            f"Math.imul({u32},-5)==={product}&&Math.clz32({u32})==={32-u32.bit_length()}",
            f"let a={{valueOf(){{return {x}}}}};Math.max(a,-100)==={x}&&Math.min.call(null,a,100)==={x}",
            f"let k=0;let a={{get valueOf(){{k++;return function(){{k++;return {x}}}}}}};isNaN(Math.min(NaN,a))&&k===2",
            f"let k=0;try{{Math.hypot(Infinity,{{valueOf(){{throw {n}}}}})}}catch(e){{k=e}}k==={n}",
            f"Math.pow({n},2)==={n*n}&&Math.sqrt({n*n})==={n}&&Math.cbrt({-n**3})===-{n}",
            f"Math.hypot({3*n},{4*n})==={5*n}&&Math.log2({2**n})==={n}",
            f"let x={x};Math.abs(Math.sin(x)-({sine}))<1e-14&&Math.abs(Math.cos(x)-({cosine}))<1e-14",
            f"let x={x};Math.abs(Math.atan2(x,-1)-({angle}))<1e-14",
            f"let x={x};Math.abs(Math.asinh(x)-({inverse}))<1e-14",
            f"let x={x};Math.abs(Math.tanh(x)-({tangent}))<1e-14",
            f"Math.abs(Math.log1p({n})-({log}))<1e-14",
            f"let x={x};isFinite(''+x)&&!Number.isFinite(''+x)&&!isNaN(x)",
            f"let a=Math.max;Math.max=null;let f=a.bind(null,{n});f.apply(null,[0,1])==={n}",
        ]
        rows.extend((f"{test}?{n}:-1", str(n)) for test in conditions)
    return rows
