"""Independent expected results for primitive receivers and boxed scalars."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 16, 41, 255, 1024):
        samples = [
            ("let a=Object(@);a instanceof Number&&Object(a)===a?a.valueOf():-1", n),
            ("let a=new Boolean(@);a&&!Boolean(a.valueOf())?1:0", int(n == 0)),
            ("let x=Object(-@);Object.is(x.valueOf(),-@)?@:-1", n),
            ("let k=@;let a=new Number({get valueOf(){k++;return ()=>@n}});k+a.valueOf()", 2*n + 1),
            ("let x=Object(@);Object.setPrototypeOf(x,null);Number.prototype.valueOf.call(x)", n),
            ("let x=Object.create(Number.prototype);try{x.valueOf()}catch(e){e instanceof TypeError?@:-1}", n),
            ("let f=Number.bind(null,@);let n=new f();n instanceof f?n.valueOf():-1", n),
            ("function f(){return this===this&&this instanceof Number?+this:-1}f.call(@)", n),
            ("Object.defineProperty(Number.prototype,'x',{get:function(){'use strict';return this===@?@:0}});(@).x", n),
            ("let k=0;Object.defineProperty(Boolean.prototype,'x',{set:function(x){'use strict';k=this===false?x:-1}});false.x=@;k", n),
            ("let x=Object(@);x.valueOf=()=>@+1;+JSON.stringify(x)", n + 1),
            ("let n=Number;Number=0;Object(@).constructor===n?@:-1", n),
            ("let x=Object(@);Number.isInteger(@)&&!Number.isFinite(x)&&Number.isSafeInteger(@)?@:-1", n),
            ("let n=@;n.toString(2).length+n.toString(16).length", len(format(n, "b")) + len(format(n, "x"))),
            ("let i=@;try{new Number({valueOf(){throw ++i}})}catch(e){i+e}", 2*n + 2),
            ("Object.prototype.length=@;true.length+(@).length", 2*n),
        ]
        rows.extend((source.replace("@", str(n)), str(value)) for source, value in samples)
    return rows
