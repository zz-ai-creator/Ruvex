function sum(a,n) { let s=0; for(let i=0;i<n;i++) s+=a[i]; return s; }
const a = new Float64Array(65536);
for (let i=0;i<a.length;i++) a[i]=i%257;
function main(){return sum(a,a.length);}
