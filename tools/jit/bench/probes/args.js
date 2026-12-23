let f=function(x,y){return x+y};
function main(){let s=0;for(let i=0;i<20000;i++)s+=f(i-1,i*3);return s}
