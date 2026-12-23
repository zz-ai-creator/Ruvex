from pathlib import Path
Path('kernels').mkdir(exist_ok=True)
for p in Path('../boa/benches/scripts/v8-benches').glob('*.js'):
 s=p.read_text()
 assert s.count('function main()')==1
 s=s.replace('function main()', 'function __originalMain()')
 s+="""
var __list=BenchmarkSuite.suites[0].benchmarks;
var __round=0;
for(var __i=0;__i<__list.length;__i++) __list[__i].Setup();
function main(){
 if (++__round===21){for(var k=0;k<__list.length;k++)__list[k].TearDown();return;}
 for(var j=0;j<__list.length;j++)__list[j].run();
 return __list.length;
}
"""
 (Path('kernels')/p.name).write_text(s)
