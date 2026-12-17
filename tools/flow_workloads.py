"""Completion, exceptional flow and control merges for dispatch_probe."""


def repeat(body, result=124750):
    return ("function f(n){" + body + "}var s=0;for(var i=0;i<500;i++){s+=f(i)}s", result)


def descend(body):
    return ("'use strict';(function next(n){if(n===0)return 42;" + body + "})(1600)", 42)


CASES = {
    "search": repeat("for(let i=0;i<4;i++){if(i===2)return n}return -1"),
    "early_exit": repeat("let i=2;while(i<8){return i+n-2}return -1"),
    "conditional_exit": repeat("let i=0;while(i<3){if(n%2)return n;i++}return n"),
    "selection": repeat("switch(n%3){case 0:return n;case 1:return n;default:return n}"),
    "default": repeat("switch(n){default:return n}"),
    "constant_match": repeat("switch(5){case 0:return -1;case 5:return n;default:return 0}"),
    "no_throw": repeat("try{return n}catch(e){return -1}"),
    "caught": repeat("try{throw 42}catch(e){return n+e-42}"),
    "caught_value": repeat("try{throw n}catch(e){return e}"),
    "cleanup": repeat("let y=n;try{y++}finally{y--}return y"),
    "potential_fault": repeat("let y=n;try{y=null.x}catch(e){return y}return 0"),
    "nested": repeat("try{try{throw n}catch(e){throw e}}catch(x){return x}"),
    "guard_recursion": descend("try{throw 5}catch(e){return next(n-1)}"),
    "cleanup_recursion": descend("try{}finally{return next(n-1)}"),
    "nested_recursion": descend("try{}catch(e){}finally{return next(n-1)}"),
    "loop_recursion": descend("for(let i=0;i<1;i++){return next(n-1)}return 0"),
}
