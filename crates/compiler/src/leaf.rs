//! Substitute small return expressions at direct call sites. The two
//! call-header registers are available for temporaries after evaluating the
//! argument list. Calls needing more scratch retain their activation.
use super::*;

const MAX_NODES: usize = 7;

pub(super) fn formal(f: &Function, source: &Source, span: Span) -> Option<usize> {
    let name = span.spelling(source)?;
    if name == "arguments" {
        return None;
    }
    // A supplied value for an earlier duplicate does not initialize the last.
    f.bindings
        .iter()
        .rposition(|p| p.spelling(source) == Some(name))
}

pub(super) fn eligible(f: &Function, source: &Source, root: usize) -> bool {
    fn fits(f: &Function, source: &Source, index: usize, temps: u8) -> bool {
        let node = f.body.nodes[index];
        match node.form {
            Form::Name => formal(f, source, node.span).is_some(),
            Form::Literal => true,
            Form::Numeric {
                radix: 10,
                bigint: false,
            } => node
                .span
                .spelling(source)
                .is_some_and(|s| s.len() <= 20 && !s.contains('_')),
            Form::Unary(op, x) => unary_op(op, node.span).is_ok() && fits(f, source, x, temps),
            Form::Binary(op, x, y) => {
                temps > 1
                    && binary_op(op, node.span).is_ok()
                    && fits(f, source, x, temps)
                    && fits(f, source, y, temps - 1)
            }
            _ => false,
        }
    }
    f.body.nodes.len() <= MAX_NODES && fits(f, source, root, 2)
}

struct Inputs<'s> {
    function: &'s Function,
    start: u16,
    argc: u8,
}

impl Emitter<'_> {
    pub(super) fn substitute(&mut self, id: usize, depth: u16, argc: u8) -> Result<u32, Error> {
        let function = &self.children[id];
        let [Statement::Return(Some(root))] = function.body.statements.as_slice() else {
            unreachable!()
        };
        let args = Inputs {
            function,
            start: depth + 2,
            argc,
        };
        let placed = self.leaf_operand(&args, *root, depth)?;
        debug_assert_eq!(u16::from(placed), depth);
        Ok(self.words.pop().expect("expression result"))
    }

    fn leaf_operand(&mut self, args: &Inputs<'_>, index: usize, depth: u16) -> Result<u8, Error> {
        let n = args.function.body.nodes[index];
        let span = n.span;
        let dst = self
            .region
            .name(depth, span)
            .ok_or(Error::Limit(span))?
            .register;
        let word = match n.form {
            Form::Name => {
                let i = formal(args.function, self.source, span).expect("checked parameter");
                if i < usize::from(args.argc) {
                    return u8::try_from(args.start + i as u16).map_err(|_| Error::Limit(span));
                }
                Op::Empty.abc(dst, 0, 0)
            }
            Form::Numeric { .. } => {
                let number = span
                    .spelling(self.source)
                    .expect("decimal")
                    .parse::<f64>()
                    .map_err(|_| Error::Unsupported(span))?;
                self.constant(span, dst, number)?
            }
            Form::Literal => literal_op(self.source, span)?.abc(dst, 0, 0),
            Form::Unary(token, arg) => {
                let x = self.leaf_operand(args, arg, depth)?;
                unary_op(token, span)?.abc(dst, x, 0)
            }
            Form::Binary(token, l, r) => {
                let x = self.leaf_operand(args, l, depth)?;
                let y = self.leaf_operand(args, r, depth + 1)?;
                binary_op(token, span)?.abc(dst, x, y)
            }
            _ => unreachable!("checked expression"),
        };
        self.words.push(word);
        Ok(dst)
    }
}
