function make(x){return [function(y){return x+y},function(y){return x+y},function(y){return x+y}]}
const fs=make(3);
function main(){let s=0;for(let i=0;i<10000;i++)s+=fs[i%3](i);return s}
