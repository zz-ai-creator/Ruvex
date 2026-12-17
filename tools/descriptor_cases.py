"""Descriptor map conversion, observable collection order and partial writes."""


def corpus():
    rows = []
    for n in (0, 1, 2, 5, 9, 17, 40, 63):
        samples = [
            ("let p={x:@};Object.create(p,{y:{get(){return this.x+1}}}).y", n + 1),
            ("let d=Object.create({value:@});Object.defineProperties({},{x:d}).x", n),
            ("let a=Object.create(null,{['__proto__']:{value:@}});a.__proto__", n),
            ("let p={get a(){delete this.b;this.c={value:-1};return {value:@}},b:{value:0}};"
             "let a=Object.create(null,p);'b' in a||'c' in a?-1:a.a", n),
            ("let p={get a(){Object.defineProperty(this,'b',{enumerable:true});return {}}};"
             "Object.defineProperty(p,'b',{value:{value:@},configurable:true});Object.create(null,p).b", n),
            ("let i=@;let p={get z(){i*=2;return {}},get 2(){i++;return {}}};Object.create(null,p);i", 2 * n + 2),
            ("let d={value:@};let p={x:d,get y(){d.value=-1;return {}}};Object.create(null,p).x", n),
            ("let i=@;let p={get a(){i++;return {get value(){return ++i}}}};Object.defineProperties({},p).a", n + 2),
            ("let a={x:@};try{Object.defineProperties(a,{x:{value:-1},y:{get:1}})}catch(e){e instanceof TypeError?a.x:-1}", n),
            ("let a={x:@};try{Object.defineProperties(a,{x:{value:-1},get y(){throw 1}})}catch(e){a.x+e}", n + 1),
            ("let a={};Object.defineProperty(a,'y',{value:1});"
             "try{Object.defineProperties(a,{x:{value:@},y:{value:2}})}catch(e){a.x+a.y}", n + 1),
            ("let a={x:{value:@}};Object.defineProperties(a,a);a.x", n),
            ("let i=@;let a=[];Object.defineProperties(a,{length:{value:{valueOf(){i++;return 3}}}});a.length+i", n + 5),
            ("let i=@;let a=[1,2];try{Object.defineProperties(a,{length:{value:{valueOf(){return i++}}}})}"
             "catch(e){e instanceof RangeError?a.length+i:-1}", n + 4),
            ("let a=[0,1,2];Object.defineProperty(a,1,{configurable:false});"
             "try{Object.defineProperties(a,{length:{value:0,writable:false}})}catch(e){2 in a?-1:a.length+@}", n + 2),
            ("let i=0;let a=Object.create(null,{v:{set(n){i=n+1}}});a.v=@;i", n + 1),
        ]
        rows.extend((source.replace("@", str(n)), str(value)) for source, value in samples)
    return rows
