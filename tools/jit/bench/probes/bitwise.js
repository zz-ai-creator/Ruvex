function mix(x,y){return ((~x ^ (x<<y)) | (x>>y)) & 65535} function main(){let s=0;for(let i=0;i<20000;i++)s+=mix(i,i%32);return s}
