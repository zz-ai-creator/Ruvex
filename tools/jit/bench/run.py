"""Run from target/j with the compiled drivers beside kernels/."""
import json,os,pathlib as pl,subprocess as sp,sys,time,selectors
root=pl.Path('../boa/benches/scripts')
engines=['interp','auto','boa22','qjs']
if pl.Path('previous').is_file():
    engines.insert(0,'previous')
for i,path in enumerate(sorted(root.glob('*/*.js'))):
    name=str(path.relative_to(root))
    if not name.startswith(sys.argv[1]):continue
    if name.startswith('v8-'):path=pl.Path('kernels')/path.name
    for engine in engines[i%len(engines):]+engines[:i%len(engines)]:
        env=os.environ.copy()
        env.pop("BENCH_JIT",None)
        if engine in ('previous','auto'):env['BENCH_JIT']='1'
        exe='jitbench' if engine in ('auto','interp') else engine
        p=sp.Popen(['taskset','-c','2','./'+exe,str(path)],env=env,bufsize=0,stdout=sp.PIPE,stderr=sp.PIPE)
        start=time.monotonic()
        with selectors.DefaultSelector() as sel:
            sel.register(p.stdout,selectors.EVENT_READ)
            line=p.stdout.readline() if sel.select(100) else b''
        peak=0
        while p.poll() is None and time.monotonic()-start<180:
            try:
                mem=pl.Path('/proc/%s/smaps_rollup'%p.pid).read_text()
                peak=max(peak,int(mem.split('Rss:')[1].split()[0]))
            except (OSError,IndexError):pass
            time.sleep(.005)
        if p.poll() is None:p.kill()
        out,err=p.communicate()
        print(json.dumps([name,engine,p.returncode,peak,(line+out).decode().splitlines(),err.decode()[:2048]]),flush=True)
