"""Materialize immutable primary, holdout and paired variant workloads."""
from pathlib import Path
import hashlib, json, sys
boa,out=map(Path,sys.argv[1:3])
out.mkdir(parents=True,exist_ok=True)
cases={'boa/'+name:(boa/(name+'.js')).read_text() for name in
       ('basic/call-loop','basic/nested-loop','strings/replace','strings/slice','json/stringify_deep','properties/access')}
cases.update({
 'compute/sum':'function main(){let s=0;for(let i=0;i<18000;i++){s+=i*3;}return s;}',
 'compute/branch':'function main(){let a=1;for(let i=0;i<10000;i++){if(i&1)a+=3;else a-=2;}return a;}',
 'compute/calls':'function add(a,b){return a+b;} function main(){let s=0;for(let i=0;i<8000;i++)s=add(s,i);return s;}',
 'compute/recursion':'function f(n){return n<2?n:f(n-1)+f(n-2);} function main(){return f(16);}',
 'app/cart':'function main(){let rows=[{n:4,p:50},{n:3,p:10}],s=0;for(let i=0;i<1200;i++){let r=rows[i%2];s+=r.n*r.p;}return s;}',
 'app/text':'function main(){let a="a,b,c,d",n=0;for(let i=0;i<200;i++)n+=a.split(",").join("/").length;return n;}',
 'app/json':'function main(){let a={n:12,t:[true,null]},s=0;for(let i=0;i<120;i++)s+=JSON.stringify(a).length;return s;}',
 'holdout/series':'function main(){let x=11,y=7;for(let j=0;j<7123;j++){let t=x;x=(x+y)%65521;y=t;}return y;}',
 'holdout/format':'function main(){let s=0;for(let i=0;i<310;i++)s+=("key"+i).length;return s;}',
 'holdout/reduce':'function main(){let a=[9,4,6,1,2],n=3;for(let j=0;j<3341;j++)n+=a[j%5];return n;}',
 'variant/sum':'function main(){let k=1,r=0;while(k<=18000){r=3*(k-1)+r;k++;}return r;}',
 'variant/branch':'function main(){let k=0,v=1;while(k<10000){if((k&1)===0)v-=2;else v+=3;++k;}return v;}',
 'variant/calls':'function main(){function plus(y,x){return x+y;}let j=8000,total=0;while(j>0){--j;total=plus(j,total);}return total;}',
 'variant/recursion':'function main(){function g(x){if(x<=1)return x;return g(x-2)+g(x-1);}return g(16);}'})
manifest={}
for name,source in cases.items():
    data=source.encode()
    manifest[name]=hashlib.sha256(data).hexdigest()
lock=Path(__file__).with_name('suite.json')
if sys.argv[3:]==['--initialize']:
    lock.write_text(json.dumps(manifest,indent=2)+'\n')
if json.loads(lock.read_text())!=manifest:
    raise SystemExit('frozen suite changed')
for name,source in cases.items():
    (out/(name.replace('/','-')+'.js')).write_bytes(source.encode())
