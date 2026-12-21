"""Exact function spellings, independent of call style and inferred names."""
import json


def corpus():
    rows = []
    forms = [
        ("function f(a){return a}", "%s;let v=f"),
        ("function  (x) {return x + 1}", "let v=(%s)"),
        ("function* gen(){yield 1}", "%s;let v=gen"),
        ("function* (){yield 0}", "let v=(%s)"),
        ("a => a+1", "let v=(%s)"),
        ("(a=1)=> (a + 1)", "let v=%s"),
        ("()=>{return 2;}", "let v=(%s)"),
        ("m (x) {return x}", "let v=({%s}).m"),
        ("['m'](){}", "let v=({%s}).m"),
        ("*m(){yield 1}", "let v=({%s}).m"),
        ("get x(){return 1}", "let v=Object.getOwnPropertyDescriptor({%s},'x').get"),
        ("set x(a){this.y=a}", "let v=Object.getOwnPropertyDescriptor({%s},'x').set"),
        ("class C {m(){}}", "%s;let v=C"),
        ("class {constructor(x){this.x=x}}", "let v=(%s)"),
        ("m(){return 1}", "class C{static %s}let v=C.m"),
        ("m(){ return 2 }", "class C{%s}let v=C.prototype.m"),
    ]
    for i, (text, site) in enumerate(forms):
        for j, gap in enumerate(["", " ", "\t", " /*gap*/ ", "/**/", "/*a*/ /*b*/", "\n", "\r\n"]):
            # Put trivia after an opening delimiter or the arrow token.
            offset = text.index("=>") + 2 if "=>" in text else text.index("{") + 1
            spelling = text[:offset] + gap + text[offset:]
            original = json.dumps(spelling)
            setup = site % ("/*before*/" + spelling + "/*after*/") + ";"
            lookup = ["v.toString()", "String(v)", "Function.prototype.toString.call(v)",
                      "Reflect.apply(Function.prototype.toString,v,[])"][(i+j) % 4]
            if j >= 4:
                setup += "Object.defineProperty(v,'name',{value:'changed'});"
            rows.append((setup + f"{lookup}==={original}?42:0", "42"))
    assert len(rows) == len(set(rows)) == 128
    return rows
