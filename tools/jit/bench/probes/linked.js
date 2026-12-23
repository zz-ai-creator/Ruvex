let op=function(x,y){return ((x+y)*x-y+x)*2+y+x+y+x+y+x+y+x+y+x+y+x};
function main(){let s=0;for(let i=0;i<20000;i++)s+=op(i,i);return s}
