"""Independent UTF-16 join answers and observable conversion order."""

import json


def corpus():
    rows = []
    for i, sep in enumerate(("", ":", ",", " - ", "\0", "\ud800", "\U0001f331", "42")):
        label = 42 + i
        a, b = str(13 + i), str(91 - i)
        delimiter = json.dumps(sep)

        def joined(*parts):
            return json.dumps(sep.join(parts))

        conditions = [
            f"[{a},null,,undefined,{b}n].join({delimiter})==={joined(a, '', '', '', b)}",
            f"[{a},true,false,-0,{b}].join({delimiter})==={joined(a, 'true', 'false', '0', b)}",
            f"[[{a},{b}],[],[{b}]].join({delimiter})==={joined(a + ',' + b, '', b)}",
            f"Array.prototype.join.call('{a}',{delimiter})==={joined(*a)}",
            f"Array.prototype.join.call({{length:'2.9',0:{a},1:{b}}},{delimiter})==={joined(a,b)}",
            f"let a=[{a},,];Array.prototype[1]={b};a.join({delimiter})==={joined(a,b)}",
            f"let a=[{a},0];let x={{toString(){{a[1]={b};return {delimiter}}}}};a.join(x)==={joined(a,b)}",
            f"let a=[{a},0];let x={{toString(){{a.length=0;return {delimiter}}}}};a.join(x)==={joined('', '')}",
            f"let a=[{a}];a[1]=a;a[2]={b};a.join({delimiter})==={joined(a,'',b)}",
            f"let x=[{b}];[x,x].join({delimiter})==={joined(b,b)}",
            f"let a={{get 0(){{this[1]={b};return {a}}},length:2}};Array.prototype.join.call(a,{delimiter})==={joined(a,b)}",
            f"let a=[{a},{b}];a.join=a.join.bind(a,{delimiter});a.toString('ignored')==={joined(a,b)}",
            f"let a=[{a},{b}];a.join=function(){{return this[0]+arguments.length}};a.toString({delimiter})==={a}",
            f"let x={{toString(){{return {{}}}},valueOf(){{return {a}}}}};[x,{b}].join({delimiter})==={joined(a,b)}",
            f"let j=Array.prototype.join.bind([{a},{b}],{delimiter});j()==={joined(a,b)}",
            f"let n=0;let x={{get length(){{n++;return {i}}}}};Array.prototype.join.call(x,{delimiter})==={joined(*(['']*i))}&&n===1",
        ]
        rows.extend((f"{condition}?{label}:-1", str(label)) for condition in conditions)
    return rows
