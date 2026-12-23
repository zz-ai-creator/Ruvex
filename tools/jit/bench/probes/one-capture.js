const n=10000;
function main(){let s=0;for(let i=0;i<n;i++){const x=i;const f=z=>x*z;s+=f(i+1)}return s}
