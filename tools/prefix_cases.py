"""Iterator observability when short array binding patterns read a dense prefix."""


def corpus():
    rows = []
    for n in (0, 1, 2, 7, 15, 31, 63, 127):
        for program, expected in [
            ("let [x,y]=[@,2];x+y", n+2),
            ("const [x,,z]=[@,0,3];x+z", n+3),
            ("function f([x,y]){return ()=>x+y}f([@,3])()", n+3),
            ("function f([x]){return x}let a=[@],u=f(a);a[0]=1;u+f(a)", n+1),
            ("let a=[@],u=0;Object.defineProperty(a,0,{get(){u++;return @}});let [x]=a;x+u", n+1),
            ("let a=[0];a[Symbol.iterator]=function(){return [@].values()};let [x]=a;x", n),
            ("let a=[0];Object.setPrototypeOf(a,{[Symbol.iterator](){return [@].values()}});let [x]=a;x", n),
            ("let a=[0,1];Object.defineProperty(a,0,{get(){a[1]=@;return 2}});let [x,y]=a;x+y", n+2),
            ("let v=@,p=Object.getPrototypeOf([].values());p.return=function(){v++;return {}};let [x]=[2];delete p.return;x+v", n+3),
            ("let p=Object.getPrototypeOf([].values()),f=p.next;p.next=function(){return {value:@}};let [x,y]=[0,1];p.next=f;x+y", n*2),
            ("let a=[undefined,0];let [x=(a[1]=@),y]=a;x+y", n*2),
            ("let v=0;function f([x,y]){return y===undefined?x:0}f([@])", n),
            ("let a=[@,1,2];let [x,...r]=a;x+r.length", n+2),
            ("try{throw [@,2]}catch([x,y]){x+y}", n+2),
            ("let a=Object.create({get 255(){return this.x+arguments.length}});a.x=@;a[255]", n),
            ("let a={get 0(){throw @}},v=0;try{a[0]}catch(e){v=e}v", n),
        ]:
            rows.append((program.replace("@", str(n)), str(expected)))
    return rows
