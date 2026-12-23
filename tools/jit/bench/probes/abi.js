let op=function(x,y){return ((x+y)*x-y+x)*2+y+x+y};
function sum(n){let s=0;for(let i=0;i<n;i++)s+=op(i,n);return s}
function main(){return sum(30000);}
