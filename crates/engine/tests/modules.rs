use ruvex_engine::{
    ModuleError, ModuleSource, Progress, Task, Value, compile_module_scripts, compile_modules,
};

fn run(input: &[(&str, &str)]) {
    let table: Vec<_> = input
        .iter()
        .map(|&(specifier, source)| ModuleSource { specifier, source })
        .collect();
    let p = compile_modules(&table, "main").unwrap_or_else(|e| panic!("{input:?}: {e:?}"));
    for slice in [1, 1024] {
        let mut task = Task::start(&p, 1 << 18).unwrap();
        for _ in 0..5000 {
            if slice == 1 {
                task.collect().unwrap();
            }
            match task.resume(&mut { slice }) {
                Progress::Paused => continue,
                Progress::Done(Value::Undefined) => break,
                other => panic!("{input:?} {other:?}"),
            }
        }
        assert_eq!(task.resume(&mut 0), Progress::Done(Value::Undefined));
    }
}
#[test]
fn exported_patterns_expose_only_live_bound_names() {
    run(&[
        (
            "dep",
            "export let {key:[x=40], ...rest}={key:[],extra:2};export function inc(){x+=rest.extra}",
        ),
        (
            "main",
            "import * as ns from 'dep';if ('key' in ns || ns.x!==40)throw 1;ns.inc();if(ns.x!==42)throw 2;",
        ),
    ]);
    run(&[
        ("dep", "export var {value = await 42} = {};"),
        ("main", "import {value} from 'dep';if(value!==42)throw 3;"),
    ]);
}

#[test]
fn rejected_sibling_prevents_parent_execution() {
    let graph = [
        ModuleSource {
            specifier: "main",
            source: "import 'wait';import 'fail';throw 1;",
        },
        ModuleSource {
            specifier: "wait",
            source: "await new Promise(()=>{});",
        },
        ModuleSource {
            specifier: "fail",
            source: "await 0; throw 42;",
        },
    ];
    let program = compile_modules(&graph, "main").unwrap();
    let mut task = Task::start(&program, 1 << 18).unwrap();
    assert_eq!(
        task.resume(&mut 100000),
        Progress::Raised(Value::Number(42.))
    );
}

#[test]
fn independent_modules_start_before_await_resumes() {
    run(&[
        (
            "main",
            "import 'first';import 'other';import 'first';if(globalThis.trace!=='abc')throw 1;",
        ),
        (
            "first",
            "globalThis.trace='a';await 0;globalThis.trace+='c'",
        ),
        ("other", "globalThis.trace+='b'"),
    ]);
    run(&[
        (
            "main",
            "import 'a';import {check} from 'b';if(check!==false||!globalThis.ready)throw 1;",
        ),
        ("a", "globalThis.ready=false;await 0;globalThis.ready=true;"),
        ("b", "export const {ready:check}=globalThis;"),
    ]);
    run(&[
        (
            "main",
            "import {x,inc} from 'a';import * as ns from 'a';import 'b';inc();if(x!==42||ns.x!==42)throw 1;",
        ),
        (
            "a",
            "export let x=await new Promise(resolve=>globalThis.wake=resolve);export function inc(){x++}",
        ),
        ("b", "globalThis.wake(41);"),
    ]);
}

#[test]
fn json_modules_are_data_and_share_identity() {
    run(&[
        (
            "main",
            r#"import x from 'data.json' with {type:'json'};import * as ns from 'data.json' with {type:'json'};if(x!==ns.default||x.n!==42||x.__proto__!==3||Object.getPrototypeOf(x)!==Object.prototype)throw 1;x.extra=42;if((await import('data.json',{with:{type:'json'}})).default.extra!==42)throw 2;"#,
        ),
        (
            "data.json",
            r#"{"__proto__":3,"n":0,"n":4.2e1,"items":[true,false,null,"中\uD800"]}"#,
        ),
    ]);
    for source in [
        "01",
        "-",
        "[1,]",
        "{bad:1}",
        "true;throw 1",
        "1e+",
        "{}",
        r#""\x41""#,
    ] {
        let graph = [
            ModuleSource {
                specifier: "main",
                source: "import x from 'v.json' with {type:'json'}",
            },
            ModuleSource {
                specifier: "v.json",
                source,
            },
        ];
        if source == "{}" {
            assert!(compile_modules(&graph, "main").is_ok());
        } else {
            assert!(
                matches!(
                    compile_modules(&graph, "main"),
                    Err(ModuleError::DependencySyntax(_))
                ),
                "{source}"
            );
        }
    }
}

#[test]
fn live_cells_and_aliases() {
    run(&[
        (
            "main",
            "import {n as a, inc} from 'dep'; if(a!==40)throw 1;inc();inc();if(a!==42)throw 2;",
        ),
        ("dep", "export let n=40;export function inc(){n++}"),
    ]);
    run(&[
        ("a", "let n=40;export {n};export function add(){n+=2}"),
        ("b", "export {n as value} from 'a';export * from 'a';"),
        (
            "main",
            "import {value,add} from 'b';function read(){return value}add(); if(read()!==42)throw 1",
        ),
    ]);
    run(&[
        ("main", "import v from 'dep'; if(v!==42)throw 2"),
        ("dep", "export default 6*7;"),
    ]);
}
#[test]
fn cycles_and_instantiation() {
    run(&[
        (
            "main",
            "import {n} from 'dep';export function get(){return 42}if(n!==42)throw 1",
        ),
        ("dep", "import {get} from 'main';export const n=get();"),
    ]);
    run(&[
        (
            "main",
            "import {ok} from 'dep';export let n=1;if(!ok)throw 1",
        ),
        (
            "dep",
            "import {n} from 'main';export let ok=false;try{n}catch(e){ok=e instanceof ReferenceError}",
        ),
    ]);
}
#[test]
fn isolated_strict_bindings() {
    run(&[
        (
            "main",
            "import {x} from 'dep';let ok=false;try{x=0}catch(e){ok=e instanceof TypeError}if(!ok||x!==42||this!==undefined||(()=>this)()!==undefined)throw 0;",
        ),
        ("dep", "export let x=42;"),
    ]);
    let p = compile_module_scripts(
        &["var count=0;"],
        &[
            ModuleSource {
                specifier: "main",
                source: "import 'a';import 'b';if(count!==1||typeof hidden!=='undefined')throw 1",
            },
            ModuleSource {
                specifier: "a",
                source: "let hidden=1;count++",
            },
            ModuleSource {
                specifier: "b",
                source: "import 'a'",
            },
        ],
        "main",
    )
    .unwrap();
    assert_eq!(
        Task::start(&p, 1 << 18).unwrap().resume(&mut 10000),
        Progress::Done(Value::Undefined)
    );
}
#[test]
fn reject_unresolved_and_ambiguous() {
    let err = |src: &str| {
        compile_modules(
            &[
                ModuleSource {
                    specifier: "main",
                    source: src,
                },
                ModuleSource {
                    specifier: "a",
                    source: "export let x=1",
                },
                ModuleSource {
                    specifier: "b",
                    source: "export let x=2",
                },
                ModuleSource {
                    specifier: "both",
                    source: "export * from 'a';export * from 'b'",
                },
            ],
            "main",
        )
        .err()
    };
    assert_eq!(err("import 'missing'"), Some(ModuleError::MissingModule));
    assert_eq!(
        err("import {missing} from 'a'"),
        Some(ModuleError::MissingExport)
    );
    assert_eq!(
        err("import {x} from 'both'"),
        Some(ModuleError::AmbiguousExport)
    );
    for s in [
        "export {missing};",
        "import {x} from 'a';let x;",
        "export let x=0;export {x}",
    ] {
        assert!(matches!(err(s), Some(ModuleError::Compile(_))), "{s}");
    }
}

#[test]
fn top_level_jobs() {
    for s in [
        "if(await 42!==42)throw 1;",
        "let a='';Promise.resolve().then(()=>a+='a').then(()=>a+='c');await 0;a+='b';await 0;if(a!=='abc')throw 1",
        "try{await Promise.reject(42);throw 1}catch(e){if(e!==42)throw 2}",
        "async function f(){return await 42}if(await f()!==42)throw 1;",
        "let n=0;for await(const x of [Promise.resolve(40),2])n+=x;if(n!==42)throw 0",
    ] {
        run(&[("main", s)]);
    }
    run(&[
        ("main", "import {n} from 'dep';if(n!==42)throw 1"),
        ("dep", "export const n=await 42;"),
    ]);
}

#[test]
fn distinct_module_metadata() {
    run(&[
        (
            "main",
            "import {C,meta} from 'dep';let c=new C();if(c.x!==meta||C.x!==meta||C.y!==meta||c.get()!==meta||meta===import.meta)throw 1",
        ),
        (
            "dep",
            "export const meta=import.meta;export class C{x=import.meta;static x=import.meta;static {this.y=import.meta}get=()=>import.meta}",
        ),
    ]);
    run(&[
        (
            "main",
            "import {meta,get} from 'a';if(meta!==get()||meta===import.meta||Object.getPrototypeOf(meta)!==null)throw 1;import.meta.x=1;if(import.meta.x!==1)throw 2",
        ),
        (
            "a",
            "export const meta=import.meta;export function get(){return import.meta}",
        ),
    ]);
}

#[test]
fn idle_module_does_not_run_past_unsettled_await() {
    let program = compile_modules(
        &[ModuleSource {
            specifier: "entry",
            source: "await new Promise(()=>{});throw 1",
        }],
        "entry",
    )
    .unwrap();
    let mut task = Task::start(&program, 1 << 18).unwrap();
    assert_eq!(
        task.resume(&mut 10000),
        Progress::Unsupported(ruvex_engine::Feature::PendingModule)
    );
}

#[test]
fn dependency_link_errors_precede_importer_attribute_errors() {
    let graph = [
        ModuleSource {
            specifier: "main",
            source: "import 'child'; import 'other' with {custom:'data'}",
        },
        ModuleSource {
            specifier: "child",
            source: "import {absent} from 'child'",
        },
        ModuleSource {
            specifier: "other",
            source: "throw 1",
        },
    ];
    assert!(matches!(
        compile_modules(&graph, "main"),
        Err(ModuleError::MissingExport)
    ));
}

#[test]
fn source_linker_does_not_silently_ignore_attributes() {
    run(&[("main", "import 'dep' with {};"), ("dep", "export {};")]);
    let graph = [
        ModuleSource {
            specifier: "main",
            source: "import 'dep' with {type:'json'};",
        },
        ModuleSource {
            specifier: "dep",
            source: "throw 1;",
        },
    ];
    assert!(matches!(
        compile_modules(&graph, "main"),
        Err(ModuleError::UnsupportedAttributes)
    ));
}

#[test]
fn escaped_names_link_to_live_cells() {
    run(&[
        (
            "dep",
            r"export let \u0078=41;export { x as \u03bc };export function inc(){x++}",
        ),
        (
            "main",
            r"import {μ as \u0079,inc} from 'dep';import * as ns from 'dep';inc();if(y!==42||ns.x!==42||ns.μ!==42)throw 1;",
        ),
    ]);
    run(&[
        ("dep", r#"let a=42;export {\u0061 as "answer"}"#),
        (
            "main",
            r"import {\u0061nswer} from 'dep';if(answer!==42)throw 1;",
        ),
    ]);
    let input = [ModuleSource {
        specifier: "main",
        source: r"let x=1; export {x as μ,x as \u03bc}",
    }];
    assert!(matches!(
        compile_modules(&input, "main"),
        Err(ModuleError::Compile(_))
    ));
}

#[test]
fn quoted_names_link_to_live_cells() {
    run(&[
        (
            "main",
            r#"import { "a-b" as n, "" as inc } from 'bridge';inc();if(n!==42)throw 1;"#,
        ),
        (
            "bridge",
            r#"export { "\uD83C\uDF19" as "a-b", inc as "" } from 'dep';"#,
        ),
        (
            "dep",
            r#"let value=41;export {value as "🌙"};export function inc(){value++}"#,
        ),
    ]);
}

#[test]
fn star_paths_share_the_original_binding_after_mutation() {
    run(&[
        (
            "main",
            "import {n,inc} from 'main';export * from 'left';export * from 'right';if(n!==41)throw 1;inc();if(n!==42)throw 2;",
        ),
        ("left", "export {n,inc} from 'shared'"),
        (
            "right",
            "import {n as alias} from 'shared';export {alias as n}",
        ),
        ("shared", "export let n=41;export function inc(){n++}"),
    ]);
}

#[test]
fn namespace_cells_are_live_and_unique() {
    run(&[
        (
            "main",
            "import * as a from 'dep';import {ns} from 'bridge';if(a!==ns||a.x!==41)throw 1;a.inc();if(ns.x!==42)throw 2;if(Object.getPrototypeOf(a)!==null||Object.isExtensible(a))throw 3;try{a.x=12;throw 4}catch(e){if(!(e instanceof TypeError))throw 5}if(a.x!==42)throw 6",
        ),
        ("bridge", "export * as ns from 'dep'"),
        ("dep", "export let x=41;export function inc(){x++}"),
    ]);
    run(&[(
        "main",
        "import * as ns from 'main';export const self=ns;if(ns.self!==ns)throw 1;",
    )]);
    run(&[(
        "main",
        "import * as ns from 'main';try{ns.value;throw 1}catch(e){if(!(e instanceof ReferenceError))throw 2}export let value=42",
    )]);
}

#[test]
fn proxy_tracking_does_not_read_uninitialized_exports() {
    run(&[(
        "main",
        "import * as ns from 'main';
         const unrelated = new Proxy({}, {});
         if (!('a' in ns) || !Reflect.has(ns, 'a') || 'missing' in ns) throw 1;
         let threw = false;
         try { ns.a; } catch (e) { threw = e instanceof ReferenceError; }
         if (!threw) throw 2;
         export let a = 42;
         if (ns.a !== 42 || unrelated.x !== undefined) throw 3;",
    )]);
}

#[test]
fn namespace_names_are_ordered_before_initialization() {
    run(&[(
        "main",
        "import * as ns from 'main'; if(!('2' in ns)||!Reflect.has(ns,'2'))throw 1;if(Object.getOwnPropertyNames(ns).join(',')!=='0,10,2,4,5,a')throw 2;let a=1;export {a as '2',a as '10',a as '0',a as '4',a as '5',a}; if(ns[2]!==1||ns[10]!==1||Reflect.set(ns,'a',1))throw 3;",
    )]);
}

#[test]
fn dynamic_lookup_reuses_completed_source_modules() {
    run(&[
        (
            "main",
            "import * as a from 'lib';async function get(name){return await import(name)}let b=await get('lib');if(a!==b||b.x!==41)throw 1;b.inc();if((await import('lib')).x!==42||a.x!==42)throw 2",
        ),
        ("lib", "export let x=await 41;export function inc(){x++}"),
    ]);
    run(&[
        (
            "main",
            "import 'lib';if((await import('l'+'ib')).default!==42)throw 1",
        ),
        ("lib", "export default 42;"),
    ]);
}

#[test]
fn self_import_waits_for_module_completion() {
    run(&[
        (
            "main",
            "import * as a from 'lib';let ns=await a.ready;if(ns!==a||ns.x!==42||a.early)throw 1",
        ),
        (
            "lib",
            "export let early=false;export let x=0;export const ready=import('lib');ready.then(()=>{early=x!==42});await 0;x=42",
        ),
    ]);
    let program = compile_modules(
        &[ModuleSource {
            specifier: "entry",
            source: "await import('entry');throw 1",
        }],
        "entry",
    )
    .unwrap();
    let mut task = Task::start(&program, 1 << 18).unwrap();
    assert_eq!(
        task.resume(&mut 10000),
        Progress::Unsupported(ruvex_engine::Feature::PendingModule)
    );
}

#[test]
fn linked_names_win_over_data_and_do_not_cross_task_boundaries() {
    use ruvex_engine::{DataModule, ExportValue};
    let graph = [
        ModuleSource {
            specifier: "entry",
            source: "import * as lib from 'lib';let p=import('lib'),q=import('lib');if(p===q||(await p)!==lib||(await q).x!==1)throw 1;lib.inc();if((await import('lib')).x!==2||(await import('host')).x!==42)throw 2",
        },
        ModuleSource {
            specifier: "lib",
            source: "export let x=1;export function inc(){x++}",
        },
    ];
    let program = compile_modules(&graph, "entry").unwrap();
    let data = [
        DataModule {
            specifier: "lib",
            exports: &[("x", ExportValue::Number(0.))],
        },
        DataModule {
            specifier: "host",
            exports: &[("x", ExportValue::Number(42.))],
        },
    ];
    for _ in 0..2 {
        let mut task = Task::start(&program, 1 << 18).unwrap();
        task.configure_imports(Some(&data)).unwrap();
        assert_eq!(task.resume(&mut 10000), Progress::Done(Value::Undefined));
    }
}

#[test]
fn json_requests_validate_type_before_reusing_cached_modules() {
    let graph = [
        ModuleSource {
            specifier: "entry",
            source: "await import('v.json',{with:{type:'json'}});let n=0;for(let opts of [undefined,{with:{type:'text'}},{with:{type:'json',extra:'x'}}]){try{await import('v.json',opts)}catch(e){if(e instanceof TypeError)n++}}if(n!==3)throw 1;",
        },
        ModuleSource {
            specifier: "v.json",
            source: "42",
        },
    ];
    let program = ruvex_engine::compile_module_bundle(&[], &graph, "entry").unwrap();
    let mut task = Task::start(&program, 1 << 20).unwrap();
    assert_eq!(task.resume(&mut 100000), Progress::Done(Value::Undefined));
}

#[test]
fn deferred_modules_preserve_json_attributes() {
    let graph = [
        ModuleSource {
            specifier: "entry",
            source: "let a=await import('lazy');let b=await import('v.json',{with:{type:'json'}});if(a.v!==b.default||a.n!==42)throw 1;",
        },
        ModuleSource {
            specifier: "lazy",
            source: "import v from 'v.json' with {type:'json'};import {x} from 'dep';export {v};export const n=v.x+x;",
        },
        ModuleSource {
            specifier: "dep",
            source: "export const x=2;",
        },
        ModuleSource {
            specifier: "v.json",
            source: r#"{"x":40}"#,
        },
    ];
    let program = ruvex_engine::compile_module_bundle(&[], &graph, "entry").unwrap();
    let mut task = Task::start(&program, 1 << 20).unwrap();
    assert_eq!(task.resume(&mut 100000), Progress::Done(Value::Undefined));
}

#[test]
fn bundled_imports_are_lazy_and_cached() {
    let graph = [
        ModuleSource {
            specifier: "entry",
            source: "if(count!==0)throw 1;let p=import('lazy'),q=import('lazy');if(count!==0)throw 2;let ns=await p;if(ns!==await q||ns.n!==41||count!==1)throw 3;ns.inc();if((await import('lazy')).n!==42)throw 4",
        },
        ModuleSource {
            specifier: "lazy",
            source: "count++;export let n=await 41;export function inc(){n++}",
        },
        ModuleSource {
            specifier: "unused",
            source: "count+=10;throw 1",
        },
    ];
    let program = ruvex_engine::compile_module_bundle(&["var count=0;"], &graph, "entry").unwrap();
    let mut task = Task::start(&program, 1 << 20).unwrap();
    assert_eq!(task.resume(&mut 100000), Progress::Done(Value::Undefined));
}

#[test]
fn deferred_errors_reject_import_promises_and_preserve_identity() {
    let graph = [
        ModuleSource {
            specifier: "entry",
            source: "let first;try{await import('bad');throw 1}catch(e){if(!(e instanceof SyntaxError))throw 2}try{await import('fail');throw 3}catch(e){first=e}try{await import('fail');throw 4}catch(e){if(e!==first||!(e instanceof RangeError))throw 5}",
        },
        ModuleSource {
            specifier: "bad",
            source: "export default const x=1",
        },
        ModuleSource {
            specifier: "fail",
            source: "await 0;throw new RangeError('reason')",
        },
    ];
    let program = ruvex_engine::compile_module_bundle(&[], &graph, "entry").unwrap();
    let mut task = Task::start(&program, 1 << 20).unwrap();
    for _ in 0..10000 {
        let result = task.resume(&mut 1);
        if result != Progress::Paused {
            assert_eq!(result, Progress::Done(Value::Undefined));
            return;
        }
        task.collect().unwrap();
    }
    panic!("import did not settle");
}

#[test]
fn nested_bundle_requests_share_initialization_across_importers() {
    let graph = [
        ModuleSource {
            specifier: "main",
            source: "let a=import('a'),b=import('b');let first=(await a).ns,second=(await b).ns;if(first!==second||first.count!==1)throw 1;",
        },
        ModuleSource {
            specifier: "a",
            source: "export const ns=await import('shared')",
        },
        ModuleSource {
            specifier: "b",
            source: "export const ns=await import('shared')",
        },
        ModuleSource {
            specifier: "shared",
            source: "hits++;export const count=hits",
        },
        ModuleSource {
            specifier: "missing",
            source: "import 'other'",
        },
    ];
    let program = ruvex_engine::compile_module_bundle(&["var hits=0;"], &graph, "main").unwrap();
    let mut task = Task::start(&program, 1 << 20).unwrap();
    assert_eq!(task.resume(&mut 100000), Progress::Done(Value::Undefined));
}

#[test]
fn deferred_graph_retains_live_imports_across_suspension() {
    let graph = [
        ModuleSource {
            specifier: "main",
            source: "let a=await import('a'),b=await import('b');if(a.get()!==41||a.n!==41||a.ns!==b.ns||hits!==1)throw 1;b.inc();if(a.get()!==42||a.n!==42||a.ns.n!==42)throw 2;a.rejectWrite()",
        },
        ModuleSource {
            specifier: "a",
            source: "import d,{n} from 'shared';export {n};export * as ns from 'shared';if(d!==40)throw 3;export function get(){return n}export function rejectWrite(){try{n=0;throw 4}catch(e){if(!(e instanceof TypeError))throw 5}}",
        },
        ModuleSource {
            specifier: "b",
            source: "import * as ns from 'shared';export {ns};export {inc} from 'shared'",
        },
        ModuleSource {
            specifier: "shared",
            source: "hits++;export default 40;export let n=await 41;export function inc(){n++}",
        },
    ];
    let p = ruvex_engine::compile_module_bundle(&["var hits=0;"], &graph, "main").unwrap();
    for slice in [1, 100000] {
        let mut task = Task::start(&p, 1 << 20).unwrap();
        for _ in 0..10000 {
            if task.resume(&mut { slice }) != Progress::Paused {
                break;
            }
            task.collect().unwrap();
        }
        assert_eq!(task.resume(&mut 0), Progress::Done(Value::Undefined));
    }
}

#[test]
fn failed_dependency_prevents_parent_evaluation() {
    let graph = [
        ModuleSource {
            specifier: "entry",
            source: "let first;try{await import('parent');throw 1}catch(e){first=e}try{await import('child');throw 2}catch(e){if(e!==first||!(e instanceof RangeError)||trace!=='a')throw 3}",
        },
        ModuleSource {
            specifier: "parent",
            source: "import 'child';trace+='b'",
        },
        ModuleSource {
            specifier: "child",
            source: "trace+='a';await 0;throw new RangeError('failed')",
        },
    ];
    let p = ruvex_engine::compile_module_bundle(&["var trace='';"], &graph, "entry").unwrap();
    let mut task = Task::start(&p, 1 << 20).unwrap();
    assert_eq!(task.resume(&mut 100000), Progress::Done(Value::Undefined));
}

#[test]
fn independent_sibling_can_release_an_earlier_await() {
    let graph = [
        ModuleSource {
            specifier: "entry",
            source: "let ns=await import('parent');if(ns.total!==42||trace!=='abcp')throw 1",
        },
        ModuleSource {
            specifier: "parent",
            source: "import {x} from 'wait';import {y} from 'signal';trace+='p';export const total=x+y",
        },
        ModuleSource {
            specifier: "wait",
            source: "trace+='a';export const x=await gate;trace+='c'",
        },
        ModuleSource {
            specifier: "signal",
            source: "trace+='b';release(40);export const y=2",
        },
    ];
    let p = ruvex_engine::compile_module_bundle(
        &["var trace='',release;var gate=new Promise(r=>{release=r});"],
        &graph,
        "entry",
    )
    .unwrap();
    let mut task = Task::start(&p, 1 << 20).unwrap();
    assert_eq!(task.resume(&mut 100000), Progress::Done(Value::Undefined));
}

#[test]
fn deferred_star_exports_keep_only_unambiguous_bindings() {
    let graph = [
        ModuleSource {
            specifier: "entry",
            source: "let ns=await import('facade');if('ambiguous' in ns||'default' in ns||ns.x!==41||ns.local!==7)throw 1;ns.inc();if(ns.x!==42)throw 2",
        },
        ModuleSource {
            specifier: "facade",
            source: "export * from 'a';export * from 'b';export const local=7",
        },
        ModuleSource {
            specifier: "a",
            source: "export * from 'shared';export const ambiguous=1;export const local=9;export default 3",
        },
        ModuleSource {
            specifier: "b",
            source: "export {x} from 'shared';export const ambiguous=2",
        },
        ModuleSource {
            specifier: "shared",
            source: "export let x=41;export function inc(){x++}",
        },
    ];
    let program = ruvex_engine::compile_module_bundle(&[], &graph, "entry").unwrap();
    let mut task = Task::start(&program, 1 << 20).unwrap();
    for _ in 0..10000 {
        let result = task.resume(&mut 1);
        if result != Progress::Paused {
            assert_eq!(result, Progress::Done(Value::Undefined));
            return;
        }
        task.collect().unwrap();
    }
    panic!("import did not settle");
}

#[test]
fn sibling_rejection_does_not_wait_for_unsettled_dependency() {
    let graph = [
        ModuleSource {
            specifier: "entry",
            source: "try{await import('parent');throw 1}catch(e){if(!(e instanceof RangeError))throw 2}",
        },
        ModuleSource {
            specifier: "parent",
            source: "import 'wait';import 'reject';throw 3",
        },
        ModuleSource {
            specifier: "wait",
            source: "await new Promise(()=>{})",
        },
        ModuleSource {
            specifier: "reject",
            source: "throw new RangeError('stop')",
        },
    ];
    let p = ruvex_engine::compile_module_bundle(&[], &graph, "entry").unwrap();
    let mut task = Task::start(&p, 1 << 20).unwrap();
    assert_eq!(task.resume(&mut 100000), Progress::Done(Value::Undefined));
}

#[test]
fn labelled_transfers_across_cleanup_regions() {
    run(&[(
        "main",
        "let x=0; end:{ x++; break end; x++ } if(x!==1)throw 1",
    )]);
    run(&[(
        "main",
        "let x=0;a:b:for(let i=0;i<4;i++){while(true){try{if(i===2)break a;continue b}finally{x++}}}if(x!==3)throw 1",
    )]);
    run(&[(
        "main",
        "let x=0;a:for(let i=0;i<2;i++){for(let j of [1,2]){try{continue a}finally{x+=j}}}if(x!==2)throw 1",
    )]);
    run(&[(
        "main",
        "let x=0; a:{b:{try{try{break a}finally{x++}}finally{x+=2}}x+=10}if(x!==3)throw 1",
    )]);
    run(&[(
        "main",
        "let x=0;a:{b:{try{break a}finally{break b}}x++}if(x!==1)throw 1",
    )]);
    run(&[(
        "main",
        "let x=0;let obj={[Symbol.iterator](){return this},next(){return {value:1,done:false}},return(){x++;return {}}};outer:for(let a of obj){for(let b of obj){break outer}}if(x!==2)throw 1",
    )]);
}

#[test]
fn async_resource_disposal() {
    run(&[(
        "main",
        "let s=new AsyncDisposableStack();s.use(null);s.use(undefined);let n='';let job=x=>Promise.resolve().then(()=>0).then(()=>{n+=x});await Promise.all([job('a'),s.disposeAsync().then(()=>{n+='b'}),job('c')]);if(n!=='abc')throw 1",
    )]);
    run(&[(
        "main",
        "let s=new AsyncDisposableStack(),n=0;s.defer(()=>{n+=2});s.adopt(40,async x=>{await 0;n=x});let p=s.disposeAsync();if(!s.disposed||n!==0)throw 1;await p;if(n!==42)throw 2",
    )]);
    run(&[(
        "main",
        "let s=new AsyncDisposableStack(),n=0;s.use({[Symbol.dispose](){n=42;return {get then(){n=0}}}});await s.disposeAsync();if(n!==42)throw 1",
    )]);
    run(&[(
        "main",
        "let s=new AsyncDisposableStack();s.defer(()=>{throw 40});s.defer(()=>Promise.reject(2));let n=0;try{await s.disposeAsync()}catch(e){if(e instanceof SuppressedError)n=e.error+e.suppressed}if(n!==42)throw 1",
    )]);
    run(&[(
        "main",
        "let s=new AsyncDisposableStack(),n=0;s.use({[Symbol.dispose](){throw 1},[Symbol.asyncDispose](){n++;return Promise.resolve()}});let t=s.move();await s.disposeAsync();await t.disposeAsync();await t.disposeAsync();if(n!==1)throw 1",
    )]);
    run(&[(
        "main",
        "let n=0;let p=AsyncDisposableStack.prototype.disposeAsync.call({});try{await p}catch(e){if(e instanceof TypeError)n++}if(n!==1)throw 1",
    )]);
}

#[test]
fn rejected_sync_values_close_once() {
    run(&[(
        "main",
        "let n=0,e=0;let o={[Symbol.iterator](){return this},next(){return {done:false,value:Promise.reject(42)}},return(){n++;throw 1}};try{for await(let v of o){throw 2}}catch(x){e=x}if(n!==1||e!==42)throw 3",
    )]);
    run(&[(
        "main",
        "let n=0,e=0;let o={[Symbol.iterator](){return this},next(){return {done:false,value:Promise.reject(42)}},get return(){n++;throw 1}};try{for await(let v of o){throw 2}}catch(x){e=x}if(n!==1||e!==42)throw 3",
    )]);
    run(&[(
        "main",
        "let n=0,e=0;let o={[Symbol.iterator](){return this},next(){return {done:true,value:Promise.reject(42)}},return(){n++;throw 1}};try{for await(let v of o){throw 2}}catch(x){e=x}if(n!==0||e!==42)throw 3",
    )]);
    run(&[(
        "main",
        "let n=0,e=0;let o={[Symbol.iterator](){return this},next(){return {done:false,value:Object.defineProperty(Promise.resolve(1),'constructor',{get(){throw 42}})}},return(){n++;throw 1}};try{for await(let v of o){throw 2}}catch(x){e=x}if(n!==1||e!==42)throw 3",
    )]);
    run(&[(
        "main",
        "let n=0,e=0;let o={[Symbol.iterator](){return this},next(){return {done:false,value:Promise.reject(42)}},return(){n++;throw 1}};try{await (async function*(){yield* o})().next()}catch(x){e=x}if(n!==1||e!==42)throw 3",
    )]);
    run(&[(
        "main",
        "let n=0,e=0;let o={[Symbol.iterator](){return this},next(){return {value:1}},return(){n++;return {done:false,value:Promise.reject(42)}}};let g=(async function*(){yield* o})();await g.next();try{await g.return(1)}catch(x){e=x}if(n!==1||e!==42)throw 3",
    )]);
}

#[test]
fn lexical_resources() {
    run(&[(
        "main",
        "let n=0;{using x={[Symbol.dispose](){n=42}}}if(n!==42)throw 1",
    )]);
    run(&[(
        "main",
        "let n='';function f(){using a={[Symbol.dispose](){n+='a'}},b={[Symbol.dispose](){n+='b'}};return 42}if(f()!==42||n!=='ba')throw 1",
    )]);
    run(&[(
        "main",
        "let n=0;try{using x={[Symbol.dispose](){throw 40}};throw 2}catch(e){if(e instanceof SuppressedError)n=e.error+e.suppressed}if(n!==42)throw 1",
    )]);
    run(&[(
        "main",
        "let n=0;outer:for(let i=0;i<3;i++){using x={[Symbol.dispose](){n++}};if(i===1)break outer;continue}if(n!==2)throw 1",
    )]);
    run(&[(
        "main",
        "let n=0;{await using x={async [Symbol.asyncDispose](){await 0;n=42}}}if(n!==42)throw 1",
    )]);
    run(&[(
        "main",
        "let n=0;{await using x={[Symbol.dispose](){n=42}}}if(n!==42)throw 1",
    )]);
    run(&[(
        "main",
        "let n=0;try{using x={[Symbol.dispose](){n=42}},y={}}catch(e){if(!(e instanceof TypeError))throw 1}if(n!==42)throw 2",
    )]);
    run(&[(
        "main",
        "let n=0;{using x=null;await using y=undefined;n++}if(n!==1)throw 1",
    )]);
}

#[test]
fn loop_resources() {
    run(&[(
        "main",
        "let n=0;let x={[Symbol.dispose](){n++}};for(using a of [x,x,x]){if(n===1)break;continue}if(n!==2)throw 1",
    )]);
    run(&[(
        "main",
        "let n=0;for(using a={[Symbol.dispose](){n+=40}};n<2;n++){}if(n!==42)throw 1",
    )]);
    run(&[(
        "main",
        "let n=0;let x={async [Symbol.asyncDispose](){await 0;n++}};for await(await using a of [x,x]){continue}if(n!==2)throw 1",
    )]);
    run(&[(
        "main",
        "let n='';let x={[Symbol.dispose](){n+='x'}};let src={[Symbol.iterator](){return this},next(){return {value:x}},return(){n+='r';return {}}};for(using a of src){break}if(n!=='xr')throw 1",
    )]);
}

#[test]
fn explicit_module_source_and_function_budgets() {
    use ruvex_engine::{ModuleLimits, execute};
    let large = "x".repeat(66000);
    let body = format!("export function f(){{/*{large}*/return 42}}");
    let literal = format!("export const a='{large}'");
    let data = format!(r#""{large}""#);
    let source_only = ModuleLimits::new(128 << 10, 64 << 10);
    let extended = ModuleLimits::new(128 << 10, 128 << 10);
    for (main, name, dependency, needs_function) in [
        (
            "import {a} from 'dep';if(a.length!==66000)throw 1",
            "dep",
            &literal,
            false,
        ),
        (
            "import {f} from 'dep';if(f()!==42||String(f).length<66000)throw 1",
            "dep",
            &body,
            true,
        ),
        (
            "import a from 'd.json' with {type:'json'};if(a.length!==66000)throw 1",
            "d.json",
            &data,
            false,
        ),
    ] {
        let table = [
            ModuleSource {
                specifier: "main",
                source: main,
            },
            ModuleSource {
                specifier: name,
                source: dependency,
            },
        ];
        assert!(
            ModuleLimits::embedded()
                .compile(&[], &table, "main")
                .is_err()
        );
        assert!(compile_modules(&table, "main").is_ok());
        assert_eq!(
            source_only.compile(&[], &table, "main").is_err(),
            needs_function
        );
        let program = extended.compile(&[], &table, "main").unwrap();
        assert_eq!(execute(&program, 20000, 1 << 20), Ok(Value::Undefined));
    }
    let table = [
        ModuleSource {
            specifier: "main",
            source: "if((await import('dep')).f()!==42)throw 1",
        },
        ModuleSource {
            specifier: "dep",
            source: &body,
        },
    ];
    assert!(source_only.bundle(&[], &table, "main").is_err());
    let p = extended.bundle(&[], &table, "main").unwrap();
    assert_eq!(execute(&p, 20000, 1 << 20), Ok(Value::Undefined));
    let script = "import('dep');";
    assert!(source_only.script_bundle(&[script], &table[1..]).is_err());
    assert!(extended.script_bundle(&[script], &table[1..]).is_ok());
}

#[test]
fn extended_module_limits_keep_per_unit_and_total_caps() {
    use ruvex_engine::ModuleLimits;
    let limits = ModuleLimits::custom(256 << 10, 256 << 10, 1 << 20);
    let raw = " ".repeat(256 << 10);
    let graph: Vec<_> = ["main", "a", "b", "c"]
        .into_iter()
        .map(|specifier| ModuleSource {
            specifier,
            source: &raw,
        })
        .collect();
    assert!(limits.compile(&[], &graph, "main").is_ok());
    assert!(matches!(
        limits.compile(&["1"], &graph, "main"),
        Err(ModuleError::Limit)
    ));
    assert!(
        limits
            .compile(
                &[],
                &[ModuleSource {
                    specifier: "main",
                    source: &(raw + " ")
                }],
                "main"
            )
            .is_err()
    );
}

#[test]
fn typed_resources_are_private_bounded_and_cached_by_format() {
    use ruvex_engine::ResourceModule;
    let p = compile_modules(&[ModuleSource {specifier: "main", source: r#"
        let a = await import('payload', {with:{type:'bytes'}});
        let b = await import('payload', {with:{type:'text'}});
        if (a === b || b.default !== 'hi' || a.default[0] !== 104 ||
            !a.default.buffer.immutable || !(a.default instanceof Uint8Array)) throw 1;
        if (a !== await import('payload',{with:{type:'bytes'}})) throw 2;
        if ((await import('binary',{with:{type:'bytes'}})).default[1] !== 255) throw 3;
        let rejected = 0;
        try { await import('binary',{with:{type:'text'}}) } catch (e) { if(e instanceof TypeError) rejected++ }
        try { await import('payload') } catch (e) { if(e instanceof TypeError) rejected++ }
        if(rejected !== 2) throw 4;
    "#}], "main").unwrap();
    let entries = [
        ResourceModule {
            specifier: "payload",
            bytes: b"hi",
        },
        ResourceModule {
            specifier: "binary",
            bytes: &[0, 255],
        },
    ];
    let mut task = Task::start(&p, 1 << 18).unwrap();
    task.configure_resources(&entries).unwrap();
    assert_eq!(task.resume(&mut 20000), Progress::Done(Value::Undefined));
    assert!(task.configure_resources(&[]).is_err());
}

#[test]
fn resource_configuration_fails_atomically_without_exposing_ungranted_bytes() {
    use ruvex_engine::ResourceModule;
    let program = compile_modules(
        &[ModuleSource {
            specifier: "entry",
            source: r#"
        let item=await import('a',{with:{type:"bytes"}});
        if(item.default[0]!==42)throw 1;
        let denied=false;
        try { await import('b',{with:{type:"text"}}) }catch(e){denied=e instanceof TypeError}
        if(!denied)throw 2;
    "#,
        }],
        "entry",
    )
    .unwrap();
    let allowed = [ResourceModule {
        specifier: "a",
        bytes: &[42],
    }];
    let duplicate = [
        ResourceModule {
            specifier: "b",
            bytes: b"x",
        },
        ResourceModule {
            specifier: "b",
            bytes: b"y",
        },
    ];
    let large = vec![0; (256 << 10) + 1];
    let oversized = [ResourceModule {
        specifier: "a",
        bytes: &large,
    }];
    let mut task = Task::start(&program, 1 << 18).unwrap();
    task.configure_resources(&allowed).unwrap();
    assert!(task.configure_resources(&duplicate).is_err());
    assert!(task.configure_resources(&oversized).is_err());
    for _ in 0..10000 {
        match task.resume(&mut 1) {
            Progress::Paused => {
                task.collect().unwrap();
            }
            Progress::Done(Value::Undefined) => return,
            other => panic!("{other:?}"),
        };
    }
    panic!("resource evaluation did not finish");
}

#[test]
fn static_resource_cells_share_dynamic_namespaces_without_executing_source() {
    use ruvex_engine::ResourceModule;
    let modules = [
        ModuleSource {
            specifier: "entry",
            source: r#"
            import bytes, * as ns from 'asset' with {type:'bytes'};
            import {again} from 'other';
            import text from 'asset' with {type:'text'};
            if(bytes !== again || text !== 'hi' || bytes[1] !== 105 || !bytes.buffer.immutable)throw 1;
            if(ns !== await import('asset',{with:{type:'bytes'}})) throw 2;
        "#,
        },
        ModuleSource {
            specifier: "other",
            source: "export {default as again} from 'asset' with {type:'bytes'};",
        },
        ModuleSource {
            specifier: "asset",
            source: "throw 3;",
        },
    ];
    let p = compile_modules(&modules, "entry").unwrap();
    let grants = [ResourceModule {
        specifier: "asset",
        bytes: b"hi",
    }];
    let mut task = Task::start(&p, 1 << 18).unwrap();
    task.configure_resources(&grants).unwrap();
    assert_eq!(task.resume(&mut 50000), Progress::Done(Value::Undefined));
    let mut denied = Task::start(&p, 1 << 18).unwrap();
    assert!(!matches!(denied.resume(&mut 50000), Progress::Done(_)));
}

#[test]
fn resource_exports_are_default_only_and_do_not_leak_through_stars() {
    let graph = [ModuleSource {
        specifier: "main",
        source: "import {absent} from 'file' with {type:'bytes'};",
    }];
    assert!(matches!(
        compile_modules(&graph, "main"),
        Err(ModuleError::MissingExport)
    ));
    let graph = [
        ModuleSource {
            specifier: "main",
            source: "import * as ns from 'bridge';if(Object.keys(ns).length!==0) throw 1;",
        },
        ModuleSource {
            specifier: "bridge",
            source: "export * from 'file' with {type:'text'};",
        },
    ];
    let p = compile_modules(&graph, "main").unwrap();
    let grants = [ruvex_engine::ResourceModule {
        specifier: "file",
        bytes: b"text",
    }];
    let mut task = Task::start(&p, 1 << 18).unwrap();
    task.configure_resources(&grants).unwrap();
    assert_eq!(task.resume(&mut 10000), Progress::Done(Value::Undefined));
}

#[test]
fn deferred_resource_imports_keep_attributes_and_bind_to_namespace_cells() {
    let graph = [
        ModuleSource {
            specifier: "entry",
            source: r#"
            let m=await import('bridge');
            let ns=await import('file',{with:{type:'bytes'}});
            if(m.data!==ns.default || m.text!=='AB' || m.data[1]!==66)throw 1;
            if(Reflect.set(ns,'default',0) || Object.getPrototypeOf(ns)!==null)throw 2;
            if(!Object.getOwnPropertyDescriptor(ns,'default').writable)throw 3;
        "#,
        },
        ModuleSource {
            specifier: "bridge",
            source: r#"
            import data from 'file' with {type:'bytes'};
            import text from 'file' with {type:'text'};
            export {data,text};
        "#,
        },
    ];
    let p = ruvex_engine::compile_module_bundle(&[], &graph, "entry").unwrap();
    let grants = [ruvex_engine::ResourceModule {
        specifier: "file",
        bytes: b"AB",
    }];
    let mut task = Task::start(&p, 1 << 18).unwrap();
    task.configure_resources(&grants).unwrap();
    assert_eq!(task.resume(&mut 50000), Progress::Done(Value::Undefined));
}

#[test]
fn standard_graph_budget_includes_unreachable_sources_and_prelude() {
    use ruvex_engine::CompileLimits;
    let raw = " ".repeat(16 << 20);
    let graph = ["main", "a", "b", "c"].map(|specifier| ModuleSource {
        specifier,
        source: &raw,
    });
    let limits = CompileLimits::standard();
    assert!(limits.compile(&[], &graph, "main").is_ok());
    assert!(matches!(
        limits.compile(&["1"], &graph, "main"),
        Err(ModuleError::Limit)
    ));
    assert!(matches!(
        limits.script_bundle(&["1"], &graph),
        Err(ModuleError::Limit)
    ));
}

#[test]
fn graph_budgets_apply_before_and_after_json_lowering() {
    use ruvex_engine::CompileLimits;
    let check = |raw: &str, source, total, accepted| {
        let config = CompileLimits::custom(source, source, total);
        let graph = [
            ModuleSource {
                specifier: "main",
                source: "1",
            },
            ModuleSource {
                specifier: "v.json",
                source: raw,
            },
        ];
        for result in [
            config.compile(&["42"], &graph, "main"),
            config.bundle(&["42"], &graph, "main"),
            config.script_bundle(&["42"], &graph),
        ] {
            if accepted {
                result.unwrap();
            } else {
                assert!(matches!(result, Err(ModuleError::Limit)));
            }
        }
    };
    // A single digit becomes a 16-byte default export.
    check("1", 16, 19, true);
    check("1", 15, 19, false);
    check("1", 16, 18, false);
    let padded = format!("{}1", " ".repeat(31));
    check(&padded, 32, 35, true);
    check(&padded, 32, 34, false);
    check(&padded, 31, 35, false);
    // Invalid, unreferenced JSON remains deferred.
    check("[", 2, 4, true);
}
