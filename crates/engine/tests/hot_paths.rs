use ruvex_engine::{Progress, Task, Value, compile_script};

fn check(source: &str) {
    let program = compile_script(source).unwrap();
    let mut task = Task::start(&program, 65536).unwrap();
    for _ in 0..1000 {
        match task.resume(&mut 127) {
            Progress::Paused => task.collect().unwrap(),
            result => {
                assert_eq!(result, Progress::Done(Value::Boolean(true)));
                return;
            }
        };
    }
    panic!("script did not finish");
}

#[test]
fn captured_load_observes_writes_and_distinct_owners() {
    check(
        "function make(x){return [()=>x, v=>{x=v}]} let a=make(1), b=make(2);
        let ok=a[0]()===1 && b[0]()===2; a[1](3);
        ok && a[0]()===3 && b[0]()===2",
    );
}

#[test]
fn deep_json_allows_siblings_and_rejects_back_edges() {
    check("let a=[1], x=[a], root=[x,x], top=root;
        for(let i=0;i<20;i++) top=[top];
        let ok=JSON.stringify(top)==='['.repeat(20)+'[[[1]],[[1]]]'+']'.repeat(20);
        function cyclic(){try{JSON.stringify(top)}catch(e){return e instanceof TypeError}return false}
        a[0]=root; ok=ok && cyclic(); a[0]=top; ok && cyclic()");
}

#[test]
fn inherited_load_rechecks_shadowing_and_links() {
    check(
        "let mid={x:1}, a=Object.create(mid), o=a;
        for(let i=0;i<10;i++) o=Object.create(o);
        function read(){return o.x}
        let ok=read()===1; a.x=2; ok=ok && read()===2;
        delete a.x; Object.setPrototypeOf(a,{get x(){return 3}});
        ok && read()===3",
    );
}

#[test]
fn literal_replacement_uses_utf16_code_units() {
    check(
        r#"'aba'.replaceAll('a','$')==='$b$' &&
        'abc'.replaceAll('x','y')==='abc' &&
        '😀'.replaceAll('\ud83d','a')==='a\ude00' &&
        'ab'.replaceAll('a',"$&$&")==='aab'"#,
    );
}

#[test]
fn literal_replacement_and_json_keep_special_units() {
    check(
        r#"'abcabc'.replace('abc','x')==='xabc' &&
 'foo'.replace('','abc')==='abcfoo' && 'ab'.replace('ab','$&$&')==='abab' &&
 JSON.stringify('abc😀')==='"abc😀"' && JSON.stringify('\ud800')==='"\\ud800"'"#,
    );
}

#[test]
fn json_keys_getters_and_replacer() {
    check(
        r#"let k=0;let a={get plain(){k++;return 1},'a"b':true,'😀':null,x:undefined};
JSON.stringify(a)==='{"plain":1,"a\\"b":true,"😀":null}' && k===1 &&
JSON.stringify([undefined,2],(key,v)=>v===2?3:v)==='[null,3]'"#,
    )
}

#[test]
fn primitive_replace_and_callback_order() {
    check(
        r#"let n=0;let x='abcabc'.replace('bc',s=>{n++;return s+'!'});
 x==='abc!abc' && n===1 && 'ab'.replaceAll('','$&-')==='-a-b-' &&
 'abc'.replace('b',"$&$$")==='ab$c' && 'abc'.replace('x','y')==='abc'"#,
    )
}

#[test]
fn mixed_closure_widths_keep_old_bindings() {
    check(
        "let a=[];for(let i=0;i<30;i++){let x=i; if(i%2){let y=i*2;a.push(()=>x+y)}else a.push(()=>x)}a[0]()===0 && a[17]()===51 && a[28]()===28",
    )
}
