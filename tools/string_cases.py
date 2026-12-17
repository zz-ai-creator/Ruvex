"""Generic UTF-16 and receiver cases with independent integer answers."""


def corpus():
    rows = []
    for n in (0, 1, 2, 5, 9, 17, 33, 70):
        text = "a" * n
        samples = [
            (r"'\ufeff \u2028#\u3000'.trim().length", n),
            ("let a=new String('#');a instanceof String&&a.valueOf()==='#'?a.length:-1", n),
            ("let a=Object('#');if(a.length)a[0]='x';a.length=99;Object.freeze(a);Object.isFrozen(a)?Object.keys(a).length:-1", n),
            ("let a=Object('#');let b={...a};Object.keys(b).length", n),
            ("let k=0;let a=new String({toString(){k++;return '#'}});k+a.length", n + 1),
            (r"let a=Object('#\ud800');a[@].charCodeAt()===55296?a.length:-1", n + 1),
            ("let x='##';x.lastIndexOf('#',NaN)", n),
            ("'x#x'.indexOf('#x',1)", 1),
            ("let s='x#b';s.startsWith('#',1)&&s.endsWith('b')&&s.includes('x')?@:-1", n),
            ("let k=0;let x='x#'.slice({valueOf(){k++;return 1}},{valueOf(){k++;return @+1}});k+x.length", n + 2),
            ("'x#b'.split('a').length", n + 1),
            ("let k=0;let x='aa'.split({toString(){k++;return 'a'}},{valueOf(){k++;return @}});k+x.length", min(n, 3) + 2),
            (r"let s='\udfff#\ud800';s.toWellFormed().isWellFormed()?s.length:-1", n + 2),
            ("'ab'.repeat(@).length", 2 * n),
            ("let k=0;let x='x'.padStart(@,{toString(){k++;return 'xy'}});k+x.length", max(n, 1) + int(n > 1)),
            ("let k=0;let x='#'.concat({toString(){k++;return 1}},'x');k+x.length", n + 3),
        ]
        rows.extend((source.replace("@", str(n)).replace("#", text), str(value)) for source, value in samples)
    return rows
