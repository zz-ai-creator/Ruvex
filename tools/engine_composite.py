"""Mixed workloads and independently specified validation cases."""
import engine_matrix


def combined():
    names = ("dsp", "particles", "events", "json", "pipeline", "classes", "tokenize", "dispatch")
    cases = {k: (source, value) for k, source, value in engine_matrix.core_workloads()}
    for name in names:
        yield name, *cases[name]


def holdout():
    """Fixed validation inputs. Never use these to train or select optimizations."""
    yield "window", """(function(){
      let buf=new Int32Array(7), total=0, score=0;
      for(let i=0;i<41;i++){
        let k=i%7,v=(17*i+9)%43;
        total+=v-buf[k];buf[k]=v;score+=total*(i+1);
      }
      return score;
    })()""", sum((i+1)*sum((17*j+9)%43 for j in range(max(0,i-6),i+1)) for i in range(41))

    yield "histogram", """(function(){
      let m=new Map();
      for(let c of "beetle:apple:pear:banana")m.set(c,(m.get(c)??0)+1);
      let sum=0;for(let [k,n] of m)sum+=k.charCodeAt(0)*n*n;
      return sum;
    })()""", sum(ord(c)*"beetle:apple:pear:banana".count(c)**2 for c in set("beetle:apple:pear:banana"))

    yield "ranges", """(function(){
      let a=[[12,19],[2,6],[5,8],[14,15],[20,25],[7,11]];
      a.sort((x,y)=>x[0]-y[0]);
      let end=0,n=0;
      for(let [x,y] of a){n+=Math.max(0,y-Math.max(end,x));end=Math.max(end,y)}
      return n;
    })()""", len(set().union(*(range(x,y) for x,y in [(12,19),(2,6),(5,8),(14,15),(20,25),(7,11)])))

    yield "traversal", """(function(){
      let root={v:0,children:[]};
      for(let i=1;i<=5;i++)root.children.push({v:i,children:[{v:i*i},{v:i+2}]});
      function fold(node,d){
        let v=node.v*d;
        if(node.children)for(let n of node.children)v+=fold(n,d+1);
        return v;
      }
      return fold(root,1);
    })()""", sum(2*i+3*(i*i+i+2) for i in range(1,6))

    yield "inventory", """(function(){
      let items=JSON.parse('[{"id":"a","qty":7},{"id":"b","qty":3},{"id":"a","qty":-2}]');
      let counts=Object.create(null);
      for(let {id,qty} of items)counts[id]=(counts[id]??0)+qty;
      let copy=JSON.parse(JSON.stringify(counts));return copy.a*100+copy.b;
    })()""", 503

    yield "signal", """(function(){
      function channel(gain){let state=0;return v=>state=(state*3+gain*v)>>2}
      let channels=[channel(2),channel(5),channel(7)],sum=0;
      for(let t=0;t<36;t++)sum+=channels[t%3](t-12)*(t+1);
      return sum;
    })()""", signal_reference()


def signal_reference():
    score = 0
    for offset, gain in enumerate((2, 5, 7)):
        state = 0
        for tick in range(offset, 36, 3):
            state = (3 * state + gain * (tick - 12)) // 4
            score += state * (tick + 1)
    return score


SIZES = (4, 16, 64)


def scaling():
    """Compare related stages without assuming their timings are additive."""
    for size in SIZES:
        numbers = list(range(size))
        odds = numbers[1::2]
        prefix = "(function(){let a="
        expressions = (
            ("literal", str(numbers), "a.length+a[0]+a[a.length-1]", 2*size-1),
            ("factory", f"Array.from({{length:{size}}},(_,i)=>i)", "a.length+a[0]+a[a.length-1]", 2*size-1),
            ("filter", str(numbers)+".filter(x=>x%2)", "a.length+a[0]+a[a.length-1]", len(odds)+size),
            ("map", str(odds)+".map(x=>x*x)", "a.length+a[0]+a[a.length-1]", len(odds)+1+(size-1)**2),
            ("reduce", str([n*n for n in odds]), "a.reduce((a,b)=>a+b,0)", sum(n*n for n in odds)),
            ("pipeline", f"Array.from({{length:{size}}},(_,i)=>i).filter(x=>x%2).map(x=>x*x)",
             "a.reduce((a,b)=>a+b,0)", sum(n*n for n in odds)),
        )
        for stage, setup, expression, answer in expressions:
            yield f"{stage}-{size}", prefix + setup + ";return " + expression + "})()", answer


def fallback():
    """Vary receiver eligibility at one site while keeping missing reads identical."""
    patterns = {"plain": "a"*20, "mostly-plain": "a"*19+"b",
                "alternating": "ab"*10, "clustered": "a"*10+"b"*10,
                "mostly-custom": "b"*19+"a", "custom": "b"*20}
    for key in ("missing", "17"):
        for label, pattern in patterns.items():
            source = ("(function(){let a={},b=Object.create({other:1}),r=[" +
                      ",".join(pattern) + "],n=0;for(let i=0;i<10;i++)"
                      "for(let j=0;j<20;j++)if(r[j][" +
                      ("17" if key == "17" else "'missing'") +
                      "]===undefined)n++;return n;})()")
            yield f"read-{key}-{label}", source, 200
