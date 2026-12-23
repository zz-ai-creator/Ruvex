# JavaScript examples

[Documentation](README.md) · [Getting started](getting-started.md)

Run these commands from the repository root. Each command starts a fresh task. The comment gives the expected output.

## Conditional expressions

```sh
cargo rv "false ? 4 : 8+7*2"  # 22
```

## BigInt and object spread

```sh
cargo rv "let a={x:40n}; let b={...a}; b.x++; ++b.x"  # 42n
```

## Closures

```sh
cargo rv "function add(x){return y=>x+y} add(40)(2)"  # 42
```

## Rest parameters and spread

```sh
cargo rv "function f(x,...r){return x+r.length}f(...[40,1,2])"  # 42
```

## Symbol keys

```sh
cargo rv "let k=Symbol('x');let o={[k]:41};o[k]++;o[k]"  # 42
```

## Iterator helpers

```sh
cargo rv "Iterator.from([20,21]).map((v,i)=>v+i).reduce((a,b)=>a+b)"  # 42
```

## Own keys

```sh
cargo rv "let a={x:42};a[Object.keys(a).pop()]"  # 42
```

## Exceptions

```sh
cargo rv "try{null.x}catch(e){if(e instanceof TypeError)42}"  # 42
```

## Nested defaults

```sh
cargo rv "const [a,{b=a+2}]=[40,{}];b"  # 42
```

## Constructors

```sh
cargo rv "class Pair { constructor(a,b){this.sum=a+b} } new Pair(40,2).sum"  # 42
```

## Strict tail calls

```sh
cargo rv "'use strict';function f(n){return n?f(n-1):42}f(10000)"  # 42
```

## Object conversion

```sh
cargo rv "let a={valueOf(){return 40}};a+2"  # 42
```
