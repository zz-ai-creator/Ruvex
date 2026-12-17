"""Ordered array folds with a fixed independent arithmetic oracle."""


def corpus():
    rows = []
    for n in range(2, 10):
        checks = [
            f"[,{n},,1].reduce((a,b)=>a*10+b)==={n*10+1}",
            f"[1,,{n},,].reduceRight((a,b)=>a*10+b)==={n*10+1}",
            f"let a=[{n}];a.reduce((x,y)=>x===undefined?y:-1,undefined)==={n}",
            f"let k=0;try{{Array({n}).reduceRight(()=>0)}}catch(e){{k=e instanceof TypeError}}k",
            f"let k=0;let a=[,,{n}];a.reduceRight(()=>k++)==={n}&&k===0",
            f"let a=[{n}];a.reduce(function(x,y,i,r){{'use strict';return this===undefined&&arguments.length===4&&r===a&&i===0&&x+y}},2)==={n+2}",
            f"let a=[{n},,4];a.reduce((x,y,i,r)=>{{if(!i){{r[1]=1;delete r[2];r.push(9)}}return x+y}},0)==={n+1}",
            f"let a=[4,,{n}];a.reduceRight((x,y,i,r)=>{{if(i===2){{Array.prototype[1]=1;delete r[0]}}return x+y}},0)==={n+1}",
            f"let a=Array(50001);a[{n}]=1;a[40000]=2;a.reduceRight((x,y,i)=>x+i,0)==={40000+n}",
            f"Array.prototype.reduce.call('{n}2',(x,y)=>x*10+ +y,0)==={n*10+2}",
            f"let a=Object.create({{3:{n}}});a.length=7;a[6]=1;Array.prototype.reduceRight.call(a,(x,y)=>x+y)==={n+1}",
            f"[{n},1].reduce(function(k,x,y){{return k+x+y}}.bind(null,1))==={n+2}",
            f"let k=0;let a={{get length(){{k++;return 2}},get 1(){{k++;return {n}}}}};Array.prototype.reduce.call(a,(x,y)=>x+y,0)==={n}&&k===2",
            f"let k=0;try{{[{n},1].reduce((x,y)=>{{throw y}},0)}}catch(e){{k=e}}k==={n}",
            f"[{{x:{n}}},1,2].reduce((a,b)=>({{x:a.x+b}})).x==={n+3}",
            f"let k=0;try{{Array.prototype.reduceRight.call({{length:2,get 1(){{throw {n}}}}},()=>0)}}catch(e){{k=e}}k==={n}",
        ]
        rows.extend((f"{test}?{n+40}:-1", str(n+40)) for test in checks)
    return rows
