# JavaScript execution benchmarks

[Documentation](README.md) · [简体中文](performance.zh-CN.md) · [Test262](test262.md)

## Warm execution

Median nanoseconds per execution, including entry into the engine and numeric result verification. Lower is faster. Each process compiles one script once and reuses its execution context. All 480 processes returned the expected values across the four engines and a separate Ruvex lifecycle control.

| Script | Ruvex | V8 | QuickJS-NG | Boa |
| --- | ---: | ---: | ---: | ---: |
| 6 × 7 | 50 | 85 | 172 | 169 |
| Arithmetic × 64 | 3,428 | 500 | 2,895 | 42,242 |
| Function calls × 32 | 1,968 | 475 | 2,682 | 78,874 |
| Property updates × 32 | 4,454 | 453 | 2,298 | 22,708 |
| String appends × 16 | 3,031 | 484 | 1,424 | 12,817 |
| Sum loop × 100 | 1,502 | 239 | 4,053 | 14,971 |

Ruvex beat QuickJS-NG in 16, 1, 15, 0, 0 and 16 of 16 paired rounds respectively. V8 had the lowest median on all but the scalar script. The scalar measures call overhead as much as arithmetic. The string script includes the final equality check. None of these timings measures startup, compilation, peak memory or latency tails.

## Task lifecycle

| Ruvex (ns) | Scalar | Arithmetic | Calls | Properties | Strings | Loop |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Same task, `restart` | 50 | 3,428 | 1,968 | 4,454 | 3,031 | 1,502 |
| Fresh task, `execute` | 22 | 3,482 | 2,049 | 4,519 | 2,987 | 1,654 |

The one-shot API can take a shorter path for simple results. The difference between rows includes API overhead and retained state. It does not isolate allocation cost. [Restart semantics](scripts.md#repeating-an-entry-in-one-task) matter when a script modifies its realm.

## Measurement protocol

- Windows x86-64, serial execution. Ruvex used Rust 1.88.0 Release, the portable interpreter and no PGO. The measured development snapshot includes changes after [`b11beae`](https://github.com/zz-ai-creator/Ruvex/commit/b11beae17801daaed52537417af17e20b0e44ad6). The source fingerprint below identifies the measured tree, not a release.
- V8 used the Rust `v8` binding 158.1.0 with default JIT settings and `Script::run`. QuickJS-NG 0.18.0 used `rquickjs-sys` 0.15.0 with compile-only evaluation followed by `JS_EvalFunction`. Boa 0.20.0 used `Script::parse`, `codeblock` and `evaluate`. Each adapter ran in its own process. The engines have different compilation and optimization strategies.
- Ruvex used `compile_script`, a 65,536-byte register budget and 1,000,000 fuel units per invocation. The primary path used `Task::resume` with `restart` between runs. The control used `execute` on the same program.
- Rotate script and engine order over 16 rounds. Start a fresh process per round, script and configuration. Exclude file reads, startup and initial compilation. Warm up with 1,000 executions, then time seven batches of 1,000 executions. Check every numeric result. Divide each batch duration by 1,000, take the median of seven means, then the median of 16 process values. Round only the displayed results.
- Source SHA-256: `77cdf1f1c6b3d2d92976ba615479770237197a09499a35510e30f2664a117ee0`. Hash the sorted paths under `crates/` for Cargo.toml files and Rust files under src. For each entry concatenate the repository-relative UTF-8 path with forward slashes, a zero byte, file bytes with LF line endings and a zero byte.

## Inputs

Generate the six source strings outside the timed region. Run each as a Script. Only the final case uses a JavaScript loop. The generator and expected results are shared by all adapters.

```js
const scripts = {
  scalar: "6 * 7;",
  math: "var x=1;" + "x=(x*3+7)%1009;".repeat(64) + "x;",
  call: "function step(a,b){return (a*3+b)%1009;}var x=1;" +
        "x=step(x,7);".repeat(32) + "x;",
  object: "var p={x:1,y:7};" + "p.x=(p.x*3+p.y)%1009;".repeat(32) + "p.x;",
  string: "var s='';" + "s=s+'ab';".repeat(16) +
          "s==='" + "ab".repeat(16) + "'?42:0;",
  loop: "(function(){let s=0;for(let i=0;i<100;i++)s+=i;return s})()"
};
const expected = [42, 66, 393, 393, 42, 4950];
```

See the [evaluation protocol](evaluation.md) for broader workloads. These results establish no application-level performance ranking.
