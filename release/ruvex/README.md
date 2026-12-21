# Ruvex

This alpha exposes the Ruvex expression parser and source spans. It requires
`alloc` and works without `std`. It does not execute JavaScript.

```rust
use ruvex::{parse, Form};

let input = "1 + 2 * 4";
let tree = parse(input).unwrap();
let root = &tree.nodes[tree.root];
let Form::Binary("+", _, right) = root.form else { panic!() };
assert_eq!(tree.nodes[right].span.in_text(input), Some("2 * 4"));
```

The grammar supports decimal numbers starting with a digit, booleans, null,
parentheses, unary signs and negation, arithmetic, comparisons, strict
equality and conditional expressions. Identifiers, strings and statements
are outside this subset. Input is limited to 65,536 bytes and nesting is
bounded. Errors report UTF-8 byte offsets. Use `Span::utf16_range` for
UTF-16 positions. The API may change during the alpha series.

Licensed under MITNC-1.0.
