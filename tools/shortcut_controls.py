"""Additional positive controls for shortcut groups with overlapping paths."""
import json


def controls(flag):
    if flag == "disable-hinted-reads":
        return {
            "view-length": ("(function(){let m=new DataView(new ArrayBuffer(32)),n=0;for(let i=0;i<32;i++)n+=m.byteLength;return n})()",1024),
            "typed-size": ("(function(){let a=new Uint16Array(16),s=0;for(let i=0;i<32;i++)s+=a.length;return s})()",512),
        }
    if flag == "disable-field-fusion":
        return {
            "repeated-fields": ("(function(){let a=[{x:2,y:3}],s=0;for(let i=0;i<32;i++){let p=a[0];s+=p.x*p.x+p.y*p.y}return s})()",416),
            "in-place": ("(function(){let a=[{x:2,y:1}];for(let i=0;i<32;i++){let p=a[0];p.x+=p.y}return a[0].x})()",34),
        }
    if flag == "disable-json-batching":
        rows = {}
        for width,count in ((4,12),(8,6),(12,4)):
            records = [{chr(97+j):i+j for j in range(width)} for i in range(count)]
            text = json.dumps(records,separators=(",",":"))
            rows[f"records-{width}"] = (f"JSON.parse('{text}')[{count-1}].c",count+1)
        return rows
    if flag == "disable-call-shortcuts":
        return {
            "identity": ("(function(){function f(x){return x}let n=0;for(let i=0;i<32;i++)n+=f(i);return n})()",496),
            "binary": ("(function(){function f(x,y){return x+y}let n=0;for(let i=0;i<32;i++)n+=f(i,3);return n})()",592),
        }
    raise ValueError("no additional controls")
