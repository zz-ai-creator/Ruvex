let mix=function(x){return ((255&x)+100)*2};
function main(){let s=0;for(let i=0;i<20000;i++)s+=mix(i-1);return s}
