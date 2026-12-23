function reduce(n){let a=1,b=2,c=3,d=4;for(let i=0;i<n;i++){a+=i;b+=i;c-=i;d-=i}return a+b-c-d}
function main(){return reduce(150000)}
