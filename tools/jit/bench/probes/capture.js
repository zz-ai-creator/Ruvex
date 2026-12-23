function make(x){return function(y){x+=y;return x}}
let f=make(1);
function main(){let s=0;for(let i=0;i<20000;i++)s+=f(i);return s}
