"""Array iteration over sparse, inherited and changing properties."""


def corpus():
    rows = []
    for i in range(8):
        n = i + 2
        h = 50000 + 137 * i
        result = str(i + 42)
        checks = [
            f"let a=[,{n},0],s=0;a.forEach((v,i,r)=>s+=r===a?v*i:999);s==={n}",
            f"let k=0;[{n},0].forEach(function(v){{k+=this.n*v}},{{n:2}});k==={2*n}",
            f"let a=[{n},2];a.forEach((v,i)=>a.push(i+v));a.length===4&&a[2]==={n}&&a[3]===3",
            f"let a=[{n},1],m=0;a.forEach(x=>{{m+=x;delete a[1]}});m==={n}",
            f"let o={{length:{h+1},{h}:{n}}};let k=0;Array.prototype.forEach.call(o,(v,i)=>k+=i+v);k==={h+n}",
            f"let p={{{n}:3}},a=Object.create(p);a.length={n+1};Array.prototype.some.call(a,(x,i)=>x===3&&i==={n})",
            f"let k=0;let b=[,,{n},0].some(v=>{{k++;return v}});b&&k===1",
            f"let k=0;let b=[,0,,{n}].every(v=>{{k++;return v}});!b&&k===1",
            f"let a=[{n},,1],k=0;a.every((v,i)=>{{k+=v;a[1]=1;return true}})&&k==={n+2}",
            f"let a=[,{n}];a.findIndex((x,i,r)=>x===undefined&&r===a)===0",
            f"let a=[{n}];a.find((v,i,r)=>{{r[i]=0;return true}})==={n}&&a[0]===0",
            f"let a=[{n},,3],k=0;a.findLastIndex(x=>{{k++;return x===undefined}})===1&&k===2",
            f"let a=[{n},0,{n+1}];a.findLast(x=>x>0)==={n+1}",
            f"let k=0;let o={{get length(){{k++;return 1}},get 0(){{k++;return {n}}}}};Array.prototype.find.call(o,x=>x)==={n}&&k===2",
            f"let k=0;try{{[{n},0].forEach(x=>{{throw x}})}}catch(e){{k=e}}k==={n}",
            f"let k=0;[0,{n}].forEach((x,i)=>[x].forEach(y=>k+=y+i));k==={n+1}",
        ]
        rows.extend((f"{c}?{result}:-1", result) for c in checks)
    return rows
