let get=function(o){return o.x+o.x+o.x+o.x};
function main(){let s=0,o={x:1};for(let i=0;i<20000;i++)s+=get(o);return s}
