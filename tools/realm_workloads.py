"""Short-lived realm setup and repeated calls on supported intrinsic paths."""


def repeat(expr, required=42):
    return ("var sum=0;for(var i=0;i<100;i++){sum+=" + expr + "}sum", required * 100)


CASES = {
    "constant": ("6*7", 42),
    "plain": ("var a={x:42};a.x", 42),
    "function": ("function f(x){return x}f(42)", 42),
    "builtin": ("Array.isArray([])?42:0", 42),
    "default_parent": ("Object.getPrototypeOf({})===Object.prototype?42:0", 42),
    "prototype": ("var a=[42];a.pop()", 42),
    "own": ("Object.hasOwn({a:42},'a')?42:0", 42),
    "numeric": ("String.fromCharCode(42).charCodeAt(0)", 42),
    "throw": ("try{null.x}catch(e){e instanceof TypeError?42:0}", 42),
    "define": ("var a={};Object.defineProperty(a,'x',{value:42});a.x", 42),
    "has_own_loop": repeat("(Object.hasOwn({x:i},'x')?42:0)"),
    "string_loop": repeat("'abc'.charCodeAt(0)", 97),
    "prototype_loop": repeat("[42].pop()"),
    "predicate_loop": repeat("(Array.isArray([])?42:0)"),
    "stringify_loop": repeat("(+JSON.stringify(42))"),
    "keys_loop": repeat("Object.keys({a:42,b:2}).length", 2),
}
