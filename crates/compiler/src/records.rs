//! Scalar replacement of private local records in compiler output.
//! Keep instruction positions and source control flow intact. Never rely
//! on this proof for externally supplied bytecode.
use alloc::vec::Vec;
use ruvex_bytecode::{Decoded, MAX_SLOTS, Op};

struct Field {
    key: u16,
    define: usize,
    value: u8,
}

pub(super) fn replace(words: &mut [u32], strings: &[Vec<u16>], slots: u16, inputs: usize) -> u16 {
    // Bound total analysis to a constant number of linear body scans.
    let mut attempts = 0;
    for start in 0..words.len() {
        if words[start] as u8 != Op::NewObject as u8 {
            continue;
        }
        attempts += 1;
        if let Some(width) = candidate(words, strings, slots, inputs, start) {
            return width;
        }
        if attempts == 4 {
            break;
        }
    }
    slots
}

fn candidate(
    words: &mut [u32],
    strings: &[Vec<u16>],
    slots: u16,
    inputs: usize,
    start: usize,
) -> Option<u16> {
    use Op::*;
    let at = |pc| Decoded::decode(*words.get(pc)?);
    let create = at(start)?;
    let count = usize::from(create.b);
    let width = slots.checked_add(u16::from(create.b.checked_sub(1)?))?;
    if !(1..=3).contains(&count) || width > MAX_SLOTS {
        return None;
    }
    let mut fields = [const {
        Field {
            key: 0,
            define: 0,
            value: 0,
        }
    }; 3];
    let mut pc = start + 1;
    for field in &mut fields[..count] {
        let name = at(pc)?;
        if name.op != Text || name.a == create.a {
            return None;
        }
        let key = strings.get(usize::from(name.bc()))?;
        if key.len() > 16 {
            return None;
        }
        pc += 1;
        loop {
            let op = at(pc)?;
            pc += 1;
            if op.op == Define {
                if op.a != create.a || op.b != name.a || op.c == create.a {
                    return None;
                }
                *field = Field {
                    key: name.bc(),
                    define: pc - 1,
                    value: op.c,
                };
                break;
            }
            if !matches!(
                op.op,
                Constant
                    | Text
                    | Copy
                    | Empty
                    | True
                    | False
                    | Null
                    | Plus
                    | Minus
                    | Times
                    | Quotient
                    | Rem
                    | Less
                    | Greater
                    | AtLeast
                    | AtMost
                    | Equal
                    | NotEqual
                    | StrictEq
                    | StrictNe
                    | BitAnd
                    | BitOr
                    | BitXor
                    | ShiftLeft
                    | ShiftRight
                    | LogicalRight
                    | Negate
                    | Positive
            ) || op.a == name.a
                || op.a == create.a
                || op.register_effects()?.0.any(|r| r == create.a)
            {
                return None;
            }
        }
    }
    let bind = at(pc)?;
    let local = bind.a;
    if bind.op != Copy || bind.b != create.a || local == create.a || usize::from(local) < inputs {
        return None;
    }
    // A local binding is emitted as two copies via the expression
    // temporary. Discover candidate aliases first so that the whole-body
    // proof below also checks earlier uses and implicit argument windows.
    let mut aliases = [(pc, local); 4];
    let mut bindings = 1;
    for (index, &word) in words.iter().enumerate().skip(pc + 1) {
        if word as u8 != Copy as u8 {
            continue;
        }
        let copy = Decoded::decode(word)?;
        if copy.a != create.a || !aliases[..bindings].iter().any(|&(_, r)| r == copy.b) {
            continue;
        }
        let next = at(index + 1)?;
        if next.op != Copy
            || next.b != create.a
            || next.a == create.a
            || usize::from(next.a) < inputs
            || aliases[..bindings].iter().any(|&(_, r)| r == next.a)
        {
            return None;
        }
        *aliases.get_mut(bindings)? = (index + 1, next.a);
        bindings += 1;
    }
    let aliases = &aliases[..bindings];
    let is_record = |r| aliases.iter().any(|&(_, slot)| slot == r);
    // Require the temporary alias to die on a straight-line path.
    // Computed accesses also need an uninterrupted literal key definition.
    let mut alias_live = true;
    let mut straight = pc;
    let mut key: Option<(u8, u16)> = None;
    let lookup = |key: u16| {
        let name = strings.get(usize::from(key))?;
        fields[..count]
            .iter()
            .rposition(|f| strings[usize::from(f.key)] == *name)
    };
    let mut last = pc;
    for (index, &word) in words.iter().enumerate() {
        let d = Decoded::decode(word)?;
        if matches!(
            d.op,
            Guard | EvalCall | StrictEvalCall | EvalList | StrictEvalList
        ) {
            return None;
        }
        if aliases.iter().any(|&(bind, _)| index == bind) {
            continue;
        }
        if index > pc && aliases.iter().any(|&(bind, _)| index + 1 == bind) {
            // The next copy is the sole permitted use of this temporary
            // until it is overwritten. No edge can bypass either copy.
            alias_live = true;
            straight = index + 1;
            last = index + 1;
            key = None;
            continue;
        }
        let (reads, write) = d.register_effects()?;
        let mut uses_local = false;
        let mut uses_alias = false;
        for r in reads {
            if is_record(r) {
                if aliases
                    .iter()
                    .any(|&(bind, slot)| slot == r && index <= bind)
                {
                    return None;
                }
                uses_local = true;
            }
            uses_alias |= r == create.a;
        }
        if write.is_some_and(is_record) {
            return None;
        }
        if index > pc && alias_live {
            if matches!(d.op, Jump | IfTrue | IfFalse | Return | Throw | Raise) || uses_alias {
                return None;
            }
            if write == Some(create.a) {
                alias_live = false;
                straight = index;
            }
        }
        if uses_local {
            if index <= pc {
                return None;
            }
            let name = match d.op {
                GetLiteral if is_record(d.b) => u16::from(d.c),
                Get if is_record(d.b) && !is_record(d.c) => {
                    straight = index;
                    key.filter(|(r, _)| *r == d.c)?.1
                }
                Set | StrictSet if is_record(d.a) && !is_record(d.b) && !is_record(d.c) => {
                    straight = index;
                    key.filter(|(r, _)| *r == d.b)?.1
                }
                _ => return None,
            };
            lookup(name)?;
            last = index;
        }
        if index > pc && d.op == Text {
            key = Some((d.a, d.bc()));
        } else if key.is_some_and(|(r, _)| write == Some(r)) {
            key = None;
        }
    }
    if alias_live || last == pc {
        return None;
    }
    // Any entry after allocation must originate after initialization.
    // In particular reject a back edge that could reuse a previous value.
    for (index, &word) in words.iter().enumerate() {
        let d = Decoded::decode(word)?;
        if matches!(d.op, Jump | IfTrue | IfFalse) {
            let target = (index as i64 + 1 + i64::from(d.displacement())) as usize;
            if start < target
                && target <= last.max(straight)
                && !(straight < target && pc < index && index < target)
            {
                return None;
            }
        }
    }
    // The binding is unobservable until the initializer completes.
    // Reuse its register for the first field, even at full frame width.
    let register = |i: usize| {
        if i == 0 {
            local
        } else {
            (slots + (i - 1) as u16) as u8
        }
    };
    words[start] = Empty.abc(create.a, 0, 0);
    words[pc] = Empty.abc(create.a, 0, 0);
    for &(bind, alias) in &aliases[1..] {
        words[bind - 1] = Empty.abc(create.a, 0, 0);
        words[bind] = Empty.abc(alias, 0, 0);
    }
    for (i, field) in fields[..count].iter().enumerate() {
        words[field.define] = Copy.abc(register(i), field.value, 0);
    }
    let field_register = |k| register(lookup(k).expect("checked field"));
    let mut name = 0;
    for word in &mut words[pc + 1..=last] {
        let d = Decoded::decode(*word).expect("checked body");
        match d.op {
            Text => name = d.bc(),
            GetLiteral if is_record(d.b) => {
                *word = Copy.abc(d.a, field_register(u16::from(d.c)), 0)
            }
            Get if is_record(d.b) => *word = Copy.abc(d.a, field_register(name), 0),
            Set | StrictSet if is_record(d.a) => *word = Copy.abc(field_register(name), d.c, 0),
            _ => {}
        }
    }
    Some(width)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn refuse_external_entries_and_preserve_register_limits() {
        use Op::*;
        let names = [vec![97], vec![98]];
        let mut words = [
            IfFalse.branch(2, 5).unwrap(),
            NewObject.abc(5, 1, 0),
            Text.indexed(6, 0),
            Constant.indexed(7, 0),
            Define.abc(5, 6, 7),
            Copy.abc(4, 5, 0),
            GetLiteral.abc(5, 4, 0),
            Return.abc(5, 0, 0),
        ];
        let before = words;
        assert_eq!(replace(&mut words, &names, MAX_SLOTS, 3), MAX_SLOTS);
        assert_eq!(words, before);
        words[0] = Empty.abc(3, 0, 0);
        assert_eq!(replace(&mut words, &names, MAX_SLOTS, 3), MAX_SLOTS);
        assert_eq!(words[4], Copy.abc(4, 7, 0));
        assert_eq!(words[6], Copy.abc(5, 4, 0));
    }

    #[test]
    fn field_updates_require_dominating_key_and_dead_alias() {
        use Op::*;
        let names = [vec![97]];
        let valid = [
            NewObject.abc(5, 1, 0),
            Text.indexed(6, 0),
            Constant.indexed(7, 0),
            Define.abc(5, 6, 7),
            Copy.abc(4, 5, 0),
            GetLiteral.abc(5, 4, 0),
            Text.indexed(6, 0),
            Empty.abc(7, 0, 0),
            StrictSet.abc(4, 6, 7),
            Return.abc(5, 0, 0),
        ];
        let mut optimized = valid;
        replace(&mut optimized, &names, 8, 3);
        assert_eq!(optimized[8], Copy.abc(4, 7, 0));
        for (pc, word) in [
            (5, Copy.abc(5, 5, 0)),
            (6, IfTrue.branch(2, 1).unwrap()),
            (7, Copy.abc(6, 2, 0)),
            (7, IfFalse.branch(2, 0).unwrap()),
            (8, Set.abc(4, 6, 4)),
        ] {
            let mut words = valid;
            words[pc] = word;
            let before = words;
            replace(&mut words, &names, 8, 3);
            assert_eq!(words, before);
        }
    }

    #[test]
    fn alias_bindings_must_dominate_all_uses_and_not_escape() {
        use Op::*;
        let names = [vec![97]];
        let valid = [
            Empty.abc(7, 0, 0),
            NewObject.abc(5, 1, 0),
            Text.indexed(6, 0),
            Constant.indexed(7, 0),
            Define.abc(5, 6, 7),
            Copy.abc(4, 5, 0),
            Copy.abc(5, 4, 0),
            Copy.abc(3, 5, 0),
            GetLiteral.abc(5, 3, 0),
            Return.abc(5, 0, 0),
        ];
        let mut optimized = valid;
        replace(&mut optimized, &names, 8, 3);
        assert_eq!(optimized[8], Copy.abc(5, 4, 0));
        for (index, escape) in [
            (0, IfTrue.branch(2, 6).unwrap()),
            (0, GetLiteral.abc(7, 3, 0)),
            (0, Constant.indexed(3, 0)),
            (8, Copy.abc(7, 5, 0)),
            (9, Call.abc(7, 1, 1)),
            (9, Return.abc(3, 0, 0)),
            (9, Set.abc(4, 6, 3)),
        ] {
            let mut words = valid;
            words[index] = escape;
            let before = words;
            replace(&mut words, &names, 8, 3);
            assert_eq!(words, before);
        }
    }

    #[test]
    fn reject_back_edges_and_escaping_registers() {
        use Op::*;
        let names = [vec![97]];
        for extra in [
            Call.abc(6, 2, 1),
            IfTrue.branch(2, -2).unwrap(),
            Return.abc(4, 0, 0),
        ] {
            let mut words = [
                NewObject.abc(5, 1, 0),
                Text.indexed(6, 0),
                Copy.abc(7, 2, 0),
                Define.abc(5, 6, 7),
                Copy.abc(4, 5, 0),
                GetLiteral.abc(5, 4, 0),
                extra,
                Return.abc(5, 0, 0),
            ];
            let before = words;
            replace(&mut words, &names, 8, 3);
            assert_eq!(words, before);
        }
    }
}
