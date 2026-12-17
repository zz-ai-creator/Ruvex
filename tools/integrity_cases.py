"""Integrity levels, observable property attributes and retained aliases."""


def corpus():
    rows = []
    for n in (0, 1, 2, 5, 9, 17, 40, 63):
        samples = [
            ("Object.isExtensible(@)?-1:Object.seal(@)", n),
            ("Object.isFrozen(null)&&Object.isSealed('x')?Object.preventExtensions(@):-1", n),
            ("let o={x:@};Object.preventExtensions(o);o.y=1;Object.hasOwn(o,'y')?-1:o.x", n),
            ("let a=Object.preventExtensions({x:@});delete a.x;Object.isFrozen(a)?@:-1", n),
            ("let a=Object.seal({v:0});a.v=@;Object.isSealed(a)&&!delete a.v?a.v:-1", n),
            ("let a=Object.freeze({v:@});a.v=-1;Object.isFrozen(a)?a.v:-1", n),
            ("let a=Object.seal({get x(){throw 1}});Object.isFrozen(a)?@:-1", n),
            ("let x=@;let a=Object.freeze({set y(v){x+=v}});a.y=2;x", n + 2),
            ("let a=Object.seal([@]);a[0]++;Object.isSealed(a)&&!Object.isFrozen(a)?a[0]:-1", n + 1),
            ("let a=Object.seal([]);a.length=@;Object.freeze(a);a.length=0;Object.isFrozen(a)?a.length:-1", n),
            ("let a=Object.seal([@]);try{a.push(1)}catch(e){e instanceof TypeError?a[0]:-1}", n),
            ("function f(x){Object.seal(arguments);x++;return arguments[0]}f(@)", n + 1),
            ("function f(x){Object.freeze(arguments);x++;return arguments[0]}f(@)", n),
            ("let f=Object.freeze(function(x){return x});let b=f.bind(null,@);Object.isExtensible(b)?b():-1", n),
            ("let a=Object.seal(Object.create(null));Object.isFrozen(a)?@:-1", n),
            ("'use strict';let a=Object.preventExtensions({v:@});try{a.x=1}catch(e){e instanceof TypeError?a.v:-1}", n),
        ]
        rows.extend((source.replace("@", str(n)), str(value)) for source, value in samples)
    return rows
