//! Parameter initializers run before the body declaration environment.
//! Reuse the activation's register file and give escaping bindings distinct
//! cells only where a body declaration would otherwise change the lookup.
use super::*;

impl<'s> Plan<'s> {
    pub(super) fn new_cell(&mut self, at: Span) -> Result<u8, Error> {
        let c = u8::try_from(self.cells).map_err(|_| Error::Limit(at))?;
        self.cells += 1;
        Ok(c)
    }

    pub(super) fn prepare_parameters(
        &mut self,
        source: &'s Source<'s>,
        f: &Function,
        statements: &[Statement],
    ) -> Result<(), Error> {
        if self.parameter_arguments.is_some() {
            self.parameter_arguments_cell = Some(
                self.new_cell(
                    f.bindings
                        .first()
                        .copied()
                        .unwrap_or_else(|| f.patterns[0].span),
                )?,
            );
        }
        self.parameter_cells
            .try_reserve_exact(f.bindings.len())
            .map_err(|_| Error::Allocation)?;
        for span in &f.bindings {
            let name = span.spelling(source).expect("formal");
            let mut cell = self.binding(name);
            if cell.is_some()
                && statements.iter().any(|stmt| match stmt {
                    Statement::Declare {
                        name: n,
                        kind: Kind::Var,
                        ..
                    }
                    | Statement::Function {
                        name: n,
                        block: false,
                        ..
                    } => n.spelling(source) == Some(name),
                    _ => false,
                })
            {
                cell = Some(self.new_cell(*span)?);
            }
            self.parameter_cells.push(cell);
        }
        Ok(())
    }

    pub(in crate::bindings) fn parameter_cell(&self, index: usize) -> Option<u8> {
        self.parameter_cells.get(index).copied().flatten()
    }

    // A body var declared by direct eval may hide an outer formal. A
    // statically declared body var already has its own distinct cell.
    pub(super) fn shadowable_parameter(&self, b: &Binding<'_>) -> bool {
        if !self.open_variables || !self.separate_formals || self.initializing.is_some() {
            return false;
        }
        if self.arguments && b.spelling == "arguments" && b.span.start == b.span.end {
            return true;
        }
        b.input.is_some_and(|input| {
            b.cell.is_some() && self.parameter_cell(usize::from(input - 2)) == b.cell
        })
    }

    pub(super) fn parameter_access(&self, input: u8, cell: Option<u8>) -> Access {
        match cell {
            Some(index) => Access::Cell(Cell {
                depth: 0,
                index,
                constant: false,
                identity: false,
                parameter: false,
                element: None,
            }),
            None => Access::Local(input),
        }
    }

    // Outer None means the name is outside this scope. Inner None means
    // the current scope already resolves it without a captured cell.
    pub(super) fn child_binding(&self, child: usize, name: &str) -> Option<Option<Cell>> {
        let at_entry = child < self.parameter_children;
        if at_entry
            && name == "arguments"
            && let Some(index) = self.parameter_arguments_cell
        {
            return Some(Some(Cell {
                depth: 1,
                index,
                constant: false,
                identity: false,
                parameter: false,
                element: None,
            }));
        }
        let (scope, i) = self.lookup_in(self.sites[child], name)?;
        let b = self.scopes[scope].names[i];
        let cell = if !at_entry || self.arguments && name == "arguments" {
            b.cell
        } else {
            self.parameter_cell(usize::from(b.input? - 2))
        };
        Some(cell.map(|index| Cell {
            depth: 1,
            index,
            constant: b.kind == Kind::Const,
            identity: false,
            parameter: !at_entry && self.shadowable_parameter(&b),
            element: None,
        }))
    }

    pub(crate) fn initial_arguments(&self, words: &mut Vec<u32>) {
        if let Some(r) = self.parameter_arguments {
            words.push(Op::Arguments.abc(r, 0, 0));
            if let Some(c) = self.parameter_arguments_cell {
                words.push(Op::InitCell.abc(r, 0, c));
            }
        }
    }

    pub(crate) fn bind_parameter(&mut self, words: &mut Vec<u32>, src: u8) {
        let index = self.initializing.expect("parameter initialization");
        let dst = 2 + index as u8;
        if src != dst {
            words.push(Op::Copy.abc(dst, src, 0));
        }
        if let Some(c) = self.parameter_cell(index) {
            words.push(Op::InitCell.abc(dst, 0, c));
        }
        self.initializing = Some(index + 1);
    }

    pub(crate) fn copy_body_arguments(&self, words: &mut Vec<u32>) {
        if !self.copy_arguments {
            return;
        }
        let r = self
            .parameter_arguments
            .expect("separate arguments binding");
        if let Some(c) = self.parameter_arguments_cell {
            words.push(Op::LoadCell.abc(r, 0, c));
        }
        if let Some(c) = self.binding("arguments") {
            words.push(Op::StoreCell.abc(r, 0, c));
        } else if let Some(dst) = self.slot("arguments") {
            words.push(Op::Copy.abc(dst, r, 0));
        }
    }
}
