//! A direct call to a local projection may borrow its selected input.
//! Keep normal function bodies and static validation, even for removed calls.
use super::*;

#[derive(Clone, Copy)]
pub(crate) enum Projection {
    Argument(usize),
    Read(Span),
    Expression(usize),
}

pub(super) struct Candidate<'s> {
    name: &'s str,
    result: Projection,
    uses: usize,
    calls: usize,
    eligible: bool,
}

impl<'s> Plan<'s> {
    pub(super) fn projections(
        &mut self,
        source: &'s Source<'s>,
        nodes: &[Node],
        statements: &[Statement],
        functions: &[Function],
        captured: &[&str],
    ) -> Result<(), Error> {
        // Only an isolated Script owns its top-level bindings exclusively.
        // Ordinary nested functions have local declarations even in linked units.
        if functions.is_empty()
            || !self.parameters.is_empty()
            || (!self.is_function && self.shared)
            || captured.binary_search(&"eval").is_ok()
        {
            return Ok(());
        }
        for (index, f) in functions.iter().enumerate() {
            if self.sites[index] != 0
                || f.generator
                || f.asynchronous
                || f.kind != FunctionKind::Declaration
                || !f.patterns.is_empty()
                || f.rest
                || f.defaults.iter().any(Option::is_some)
            {
                continue;
            }
            let [Statement::Return(Some(i))] = f.body.statements.as_slice() else {
                continue;
            };
            let name = f.name.expect("declaration").spelling(source).expect("name");
            if name == "arguments"
                || name == "eval"
                || captured.binary_search(&name).is_ok()
                || (!self.is_function && (immutable(name) || requires_realm(name)))
            {
                continue;
            }
            let value = f.body.nodes[*i];
            let result = if matches!(value.form, Form::Name) {
                if value.span.spelling(source) == Some("arguments") {
                    continue;
                }
                if let Some(j) = crate::leaf::formal(f, source, value.span) {
                    Projection::Argument(j)
                } else if self.is_function && self.strict {
                    Projection::Read(value.span)
                } else {
                    continue;
                }
            } else if crate::leaf::eligible(f, source, *i) {
                Projection::Expression(index)
            } else {
                continue;
            };
            self.projections
                .try_reserve(1)
                .map_err(|_| Error::Allocation)?;
            self.projections.push(Candidate {
                name,
                result,
                uses: 0,
                calls: 0,
                eligible: true,
            });
        }
        let candidates = &mut self.projections;
        if candidates.is_empty() {
            return Ok(());
        }
        candidates.sort_unstable_by_key(|c| c.name);
        // A binding can be coalesced with formals or a second declaration.
        // An inner lexical scope could also change the meaning of a moved read.
        let mut declarations = Vec::new();
        declarations
            .try_reserve(statements.len())
            .map_err(|_| Error::Allocation)?;
        for stmt in statements {
            if let Statement::Declare { name, .. }
            | Statement::Function { name, .. }
            | Statement::BindCatch(Some(name)) = stmt
            {
                declarations.push(name.spelling(source).expect("declaration"));
            }
        }
        declarations.sort_unstable();
        let mut shadowed = Vec::new();
        for scope in &self.scopes[1..] {
            shadowed
                .try_reserve(scope.names.len())
                .map_err(|_| Error::Allocation)?;
            shadowed.extend(scope.names.iter().map(|b| b.spelling));
        }
        shadowed.sort_unstable();
        for c in candidates.iter_mut() {
            let low = declarations.partition_point(|n| *n < c.name);
            let high = declarations.partition_point(|n| *n <= c.name);
            let root = &self.scopes[0].names;
            let b = &root[root
                .binary_search_by_key(&c.name, |b| b.spelling)
                .expect("root declaration")];
            c.eligible = high - low == 1 && b.input.is_none();
            if let Projection::Read(span) = c.result {
                let name = span.spelling(source).expect("read");
                c.eligible &= shadowed.binary_search(&name).is_err();
            }
        }
        for node in nodes {
            let (span, call) = match node.form {
                Form::This if !self.is_function => {
                    candidates.clear();
                    return Ok(());
                }
                Form::Name => (node.span, false),
                Form::Assign { target, .. }
                | Form::PatternStep(ruvex_syntax::Pattern::WriteName { target, .. }) => {
                    let key = target.spelling(source).expect("target");
                    if let Ok(i) = candidates.binary_search_by_key(&key, |c| c.name) {
                        candidates[i].eligible = false;
                    }
                    continue;
                }
                Form::Call { callee, mut last } if matches!(nodes[callee].form, Form::Name) => {
                    let mut direct = true;
                    while let Some(id) = last {
                        let Form::Argument {
                            previous, spread, ..
                        } = nodes[id].form
                        else {
                            unreachable!()
                        };
                        if spread {
                            direct = false;
                            break;
                        }
                        last = previous;
                    }
                    if !direct {
                        continue;
                    }
                    (nodes[callee].span, true)
                }
                _ => continue,
            };
            let key = span.spelling(source).expect("name");
            if key == "eval" || (!self.is_function && key == "globalThis") {
                candidates.clear();
                return Ok(());
            }
            if let Ok(i) = candidates.binary_search_by_key(&key, |c| c.name) {
                if call {
                    candidates[i].calls += 1
                } else {
                    candidates[i].uses += 1
                }
            }
        }
        candidates.retain(|c| c.eligible && c.uses > 0 && c.calls == c.uses);
        Ok(())
    }

    pub(crate) fn projection(&self, name: &str) -> Option<Projection> {
        if self.projections.is_empty() || self.initializing.is_some() {
            return None;
        }
        self.projections
            .binary_search_by_key(&name, |c| c.name)
            .ok()
            .map(|i| self.projections[i].result)
    }
}
