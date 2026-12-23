let f=function(x){return (x+1)*3};
function main(){let s=0;for(let i=0;i<20000;i++)s+=f(i<12000?i:i+0.25);return s}
