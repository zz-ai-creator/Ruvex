# Template literals

The scanner retains the source range of each fragment. It returns to the expression grammar at an unescaped `${` and continues scanning the next fragment after the matching brace. Nested substitutions can contain calls, object literals, comma expressions and further templates.

[Template literal lexical components](https://tc39.es/ecma262/2026/multipage/ecmascript-language-lexical-grammar.html#sec-template-literal-lexical-components) have two spellings. Both normalize CR and CRLF to LF. The raw form preserves escapes and line continuations. The cooked form decodes escapes into UTF-16 code units, including lone surrogates. A malformed escape rejects an ordinary literal. For a tagged literal it leaves just that cooked entry undefined.

```js
let trace = "";
const input = {
    toString() { trace += "a"; return 4; }
};
const text = `${input}${(trace += "b", 2)}`;
trace === "ab" && text === "42";
```

The compiler emits a string conversion before the next substitution. Conversion uses the string hint and can call guest methods. A Symbol throws. The result uses register concatenation and requires no global `String` binding. Repeated concatenation can copy the prefix more than once.

## Tagged calls

```js
function tag(parts, value) { return [parts, value]; }
function read(value) { return tag`before ${value} after`; }
const key = Symbol();
read(key)[0] === read(1)[0] && read(key)[1] === key;
```

The tag and receiver are resolved first. [GetTemplateObject](https://tc39.es/ecma262/2026/multipage/ecmascript-language-expressions.html#sec-gettemplateobject) uses a separate [pool table](bytecode-files.md) for each syntactic site. Evaluation creates frozen cooked and raw arrays once in the executing realm. The non-enumerable `raw` property points to the raw array. A charged step initializes one pair of entries. The collector traces both partial arrays until publication. The tag receives the cooked array followed by the original substitution values.

Run `cargo templates` to compare uninterrupted execution with single-step execution and forced collections. The tests cover receiver identity, getters, symbol handling, proxy calls, escapes and generator suspension. Dynamic code compilation, cross-realm execution and regular expression literals in substitutions remain outside this coverage.
