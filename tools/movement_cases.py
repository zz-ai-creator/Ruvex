"""Observed ordering, bounds and aliasing during typed byte movement."""


def corpus():
    cases = []
    for i, amount in enumerate([1, 2, 17, 4095, 4096, 4097, 8192, 8197]):
        n = 42 + i
        shift = i + 1
        size = amount + shift
        a = f"let a=new Uint8Array({size});"
        b = "let b=new ArrayBuffer(3,{maxByteLength:4}),a=new Uint8Array(b);"
        tests = [
            a + f"a[{amount}-1]={n};a.set(a.subarray(0,{amount}),{shift});a[{size}-1]==={n}",
            a + f"a[{shift}]={n};a.subarray(0,{amount}).set(a.subarray({shift}));a[0]==={n}",
            a + f"a[{amount}-1]={n};a.copyWithin({shift},0)===a&&a[{size}-1]==={n}",
            a + f"a[{shift}]={n};a.copyWithin(0,-{amount});a[0]==={n}",
            a + f"let x=new Uint8Array({amount});x[0]={n};a.set(x,{shift})===undefined&&a[{shift}]==={n}",
            a + f"a.set([{n}+256],{shift}+.8);a[{shift}]==={n}",
            a + f"a.set({{length:2,0:{n},get 1(){{return a[0]}}}});a[1]==={n}",
            a + "let k=0;a.set({get length(){k++;return 1},get 0(){k++;return {valueOf(){k++;return %d}}}},{valueOf(){k++;return 0}});a[0]===%d&&k===4" % (n, n),
            a + f"let k=0;try{{a.set({{get length(){{throw {n}}}}},Infinity)}}catch(e){{k=e}}k==={n}",
            a + f"let k=0;try{{a.set([{n},1n])}}catch(e){{k=e instanceof TypeError}}k&&a[0]==={n}",
            b + f"a[1]={n};a.copyWithin(0,1,{{valueOf(){{b.resize(2);return 3}}}});a[0]==={n}",
            b + f"a[0]={n};a.copyWithin({{valueOf(){{b.resize(4);return 3}}}},0);a[3]===0&&a[0]==={n}",
            b + f"a.set([{{valueOf(){{b.resize(0);return 1}}}},{{valueOf(){{b.resize(3);return {n}}}}}]);a[0]===0&&a[1]==={n}",
            b + f"let k=0;a.set({{length:2,get 0(){{b.transfer();return 1}},get 1(){{k={n};return 2}}}});k==={n}",
            b + f"let k=0;try{{a.set({{get length(){{b.resize(4);return 4}}}})}}catch(e){{if(e instanceof RangeError)k={n}}}k==={n}",
            b + f"let k=0;a.copyWithin(3,{{valueOf(){{b.transfer();k={n};return 0}}}});k==={n}",
        ]
        cases.extend((f"{src}?{n}:-1", str(n)) for src in tests)
    return cases
