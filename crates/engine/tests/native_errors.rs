#[path = "support/stepped.rs"]
mod stepped;
#[test]
fn native_error_construction() {
    for src in [
        "let p=TypeError.prototype;Object.defineProperty(TypeError,'name',{value:'Changed'});p.name==='TypeError'&&TypeError.name==='Changed'&&42",
        "let p=RangeError.prototype;p.name='Changed';RangeError.name==='RangeError'&&new RangeError().toString()==='Changed'&&42",
        "Object.getOwnPropertyNames(Error.prototype).join(',')==='toString,name,message,constructor'&&Object.getOwnPropertyNames(SyntaxError.prototype).join(',')==='name,message,constructor'&&42",
        "new SuppressedError(1,2,'oops').toString()==='SuppressedError: oops'&&42",
        "let t=Error.prototype.toString;t.call({})==='Error'&&t.call({name:'',message:42})==='42'&&42",
        "let n='';let e={get name(){n+='a';return {toString(){n+='b';return 'N'}}},get message(){n+='c';return {toString(){n+='d';return 'M'}}}};Error.prototype.toString.call(e)==='N: M'&&n==='abcd'&&42",
        "let x=0;try{Error.prototype.toString.call(1)}catch(e){if(e instanceof TypeError)x=42}x",
        "let e=SuppressedError(40,2);e instanceof Error&&e instanceof SuppressedError&&e.error+e.suppressed",
        "let e=new SuppressedError(1,2,'ok',{cause:5});e.message==='ok'&&!('cause' in e)&&Error.isError(e)&&42",
        "let e=SuppressedError();let d=Object.getOwnPropertyDescriptor(e,'error');d.writable&&d.configurable&&!d.enumerable&&e.hasOwnProperty('suppressed')&&42",
        "let n=0;let e=new SuppressedError(1,2,{toString(){n++;return 'x'}});e.message==='x'&&n===1&&42",
        "class S extends SuppressedError{};let e=new S(1,2);e instanceof S&&e.suppressed===2&&42",
        "let n=0;let e=TypeError({toString(){n++;return 'x'}},{get cause(){return n+41}});e.cause",
        "let n=0;let e=Error('x',new Proxy({},{has(){n++;return false},get(){n=10}}));!('cause' in e)&&n+41",
        "let e=RangeError('x',Object.create({cause:42}));e.cause",
        "let n=0;try{SyntaxError('x',{get cause(){throw 42}})}catch(e){n=e}n",
    ] {
        stepped::check(src)
    }
}
