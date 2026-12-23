function sum(a,n){let s=0;for(let i=0;i<n;i++)s+=a[i];return s}
const a=new Int32Array(16384),b=new Float32Array(16384),c=new Uint32Array(16384);
for(let i=0;i<a.length;i++){a[i]=i-200;b[i]=i*0.25;c[i]=i+2147483648}
function main(){return sum(a,a.length)+sum(b,b.length)+sum(c,c.length)}
