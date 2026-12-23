//! Parse dynamic functions without giving the display name a lexical binding.
use super::*;
use alloc::string::String;
use ruvex_syntax::ErrorKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynamicError {
    Syntax,
    Unsupported,
    Limit,
    Allocation,
}

/// Compile a standalone Script from UTF-16 code units, preserving lone surrogates.
pub fn compile_script_utf16(units: &[u16]) -> Result<Program, DynamicError> {
    crate::ModuleLimits::standard().script_utf16(units)
}

/// Compile UTF-16 with an explicit bound on mapped source and function text.
pub fn compile_script_utf16_with_large_functions(
    units: &[u16],
    limit: usize,
) -> Result<Program, DynamicError> {
    crate::ModuleLimits::custom(limit, limit, ruvex_bytecode::MAX_SOURCE_BYTES).script_utf16(units)
}

pub(crate) fn compile_utf16_bounded(
    units: &[u16],
    limit: usize,
    function: usize,
) -> Result<Program, DynamicError> {
    let mut source = EvalSource::default();
    source.append(units, false, limit)?;
    compile_mapped(&source.text, limit, function, &source.originals).map_err(dynamic_error)
}

pub fn compile_indirect_eval(source: &str) -> Result<Program, DynamicError> {
    compile_global_eval(source, false)
}
pub fn compile_global_eval(source: &str, strict: bool) -> Result<Program, DynamicError> {
    compile_eval(source, strict, None)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvalAccess {
    /// A simple catch parameter shadows reads but permits sloppy var declarations.
    CatchParameter,
    ObjectEnvironment,
    Mutable,
    Lexical,
    LexicalConstant,
    Variable,
    Constant,
    FunctionName,
    Parameter,
}
/// A parser-compatible source plus the spelling of unpaired UTF-16 units.
/// Only synthetic escapes are reversed when emitting regular expressions and raw template fragments.
#[derive(Default)]
pub struct EvalSource {
    text: String,
    originals: Vec<(usize, usize, u16)>,
}

impl EvalSource {
    pub fn from_units(units: &[u16]) -> Result<Self, DynamicError> {
        let mut source = Self::default();
        source.append(units, false, ruvex_bytecode::MAX_FUNCTION_BYTES)?;
        Ok(source)
    }

    /// Append a constructor parameter fragment, including its separator when needed.
    pub fn append_parameter(&mut self, units: &[u16], separator: bool) -> Result<(), DynamicError> {
        self.append(units, separator, ruvex_bytecode::MAX_FUNCTION_BYTES)
    }

    /// Apply a tighter task budget to the complete mapped dynamic source.
    /// A failed append leaves the text and surrogate offsets unchanged.
    pub fn append_with_limit(
        &mut self,
        units: &[u16],
        separator: bool,
        limit: usize,
    ) -> Result<(), DynamicError> {
        self.append(
            units,
            separator,
            limit.min(ruvex_bytecode::MAX_FUNCTION_BYTES),
        )
    }

    fn append(&mut self, units: &[u16], separator: bool, limit: usize) -> Result<(), DynamicError> {
        // Preflight the mapped byte length before touching either output.
        // A lone surrogate following an unescaped backslash reuses that slash.
        let available = limit
            .checked_sub(self.text.len())
            .ok_or(DynamicError::Limit)?;
        let mut bytes = usize::from(separator);
        if bytes > available || units.len() > available - bytes {
            return Err(DynamicError::Limit);
        }
        if units.iter().all(|&u| u <= 0x7f) {
            self.text
                .try_reserve(bytes + units.len())
                .map_err(|_| DynamicError::Allocation)?;
            if separator {
                self.text.push(',');
            }
            self.text.extend(units.iter().map(|&u| char::from(u as u8)));
            return Ok(());
        }
        let mut mappings = 0;
        let mut escaped = false;
        for ch in char::decode_utf16(units.iter().copied()) {
            match ch {
                Ok(ch) => {
                    bytes += ch.len_utf8();
                    escaped = ch == '\\' && !escaped;
                }
                Err(_) => {
                    bytes += if escaped { 5 } else { 6 };
                    mappings += 1;
                    escaped = false;
                }
            }
            if bytes > available {
                return Err(DynamicError::Limit);
            }
        }
        let Self { text, originals } = self;
        text.try_reserve(bytes)
            .map_err(|_| DynamicError::Allocation)?;
        originals
            .try_reserve(mappings)
            .map_err(|_| DynamicError::Allocation)?;
        if separator {
            text.push(',');
        }
        let mut escaped = false;
        for ch in char::decode_utf16(units.iter().copied()) {
            match ch {
                Ok(ch) => {
                    text.push(ch);
                    escaped = ch == '\\' && !escaped;
                }
                Err(err) => {
                    let start = text.len();
                    let code = err.unpaired_surrogate();
                    if !escaped {
                        text.push('\\');
                    }
                    text.push('u');
                    for shift in [12, 8, 4, 0] {
                        text.push(b"0123456789abcdef"[usize::from((code >> shift) & 15)] as char);
                    }
                    originals.push((start, text.len(), code));
                    escaped = false;
                }
            }
        }
        Ok(())
    }

    pub fn compile_constructor(
        mut self,
        kind: DynamicKind,
        body: Self,
    ) -> Result<Program, DynamicError> {
        // Include the opening parenthesis inserted around the wrapper expression.
        let first = 1 + kind.prefix().len() + PARAMETER_OPEN.len();
        let second = first + self.text.len() + BODY_OPEN.len();
        for (start, end, _) in &mut self.originals {
            *start += first;
            *end += first;
        }
        self.originals
            .try_reserve(body.originals.len())
            .map_err(|_| DynamicError::Allocation)?;
        self.originals.extend(
            body.originals
                .into_iter()
                .map(|(a, b, u)| (second + a, second + b, u)),
        );
        compile_with_units(kind, &self.text, &body.text, &self.originals)
    }
    pub fn compile_script(&self) -> Result<Program, DynamicError> {
        functions::nested_script(&self.text, &self.originals).map_err(dynamic_error)
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn compile(
        &self,
        strict: bool,
        bindings: Option<&[(String, EvalAccess)]>,
    ) -> Result<Program, DynamicError> {
        functions::global_eval(&self.text, strict, bindings, &self.originals).map_err(dynamic_error)
    }
}

pub fn compile_eval(
    source: &str,
    strict: bool,
    bindings: Option<&[(String, EvalAccess)]>,
) -> Result<Program, DynamicError> {
    functions::global_eval(source, strict, bindings, &[]).map_err(dynamic_error)
}

/// Compile a standalone Script for entry from a running task.
pub fn compile_nested_script(source: &str) -> Result<Program, DynamicError> {
    functions::nested_script(source, &[]).map_err(dynamic_error)
}

fn dynamic_error(e: Error) -> DynamicError {
    match e {
        Error::Syntax(e) => syntax(e),
        Error::Limit(_) => DynamicError::Limit,
        Error::Allocation => DynamicError::Allocation,
        _ => DynamicError::Unsupported,
    }
}

fn syntax(e: ruvex_syntax::Error) -> DynamicError {
    match e.kind {
        ErrorKind::Limit => DynamicError::Limit,
        ErrorKind::Allocation => DynamicError::Allocation,
        _ => DynamicError::Syntax,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynamicKind {
    Ordinary,
    Generator,
    Async,
    AsyncGenerator,
}
impl DynamicKind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Ordinary => "function ",
            Self::Generator => "function* ",
            Self::Async => "async function ",
            Self::AsyncGenerator => "async function* ",
        }
    }
}
const PARAMETER_OPEN: &str = "         (";
const BODY_OPEN: &str = "\n) {\n";
const BODY_CLOSE: &str = "\n}";
fn wrapper(kind: DynamicKind, parameters: &str, body: &str) -> Result<String, DynamicError> {
    let mut s = String::new();
    let size = parameters
        .len()
        .checked_add(body.len())
        // Include the parentheses added by compile_with_units.
        .and_then(|n| {
            n.checked_add(
                kind.prefix().len() + PARAMETER_OPEN.len() + BODY_OPEN.len() + BODY_CLOSE.len() + 2,
            )
        })
        .ok_or(DynamicError::Limit)?;
    if size > ruvex_bytecode::MAX_FUNCTION_BYTES {
        return Err(DynamicError::Limit);
    }
    s.try_reserve_exact(size)
        .map_err(|_| DynamicError::Allocation)?;
    s.push_str(kind.prefix());
    s.push_str(PARAMETER_OPEN);
    s.push_str(parameters);
    s.push_str(BODY_OPEN);
    s.push_str(body);
    s.push_str(BODY_CLOSE);
    Ok(s)
}
fn check(s: &str) -> Result<(), DynamicError> {
    let tree = ruvex_syntax::parse(s).map_err(syntax)?;
    let Form::Function(0) = tree.nodes[tree.root].form else {
        return Err(DynamicError::Syntax);
    };
    if tree.functions.len() != 1
        || tree.functions[0].source
            != Some(Span {
                start: 0,
                end: s.len() as u32,
            })
    {
        return Err(DynamicError::Syntax);
    }
    Ok(())
}

/// Compile an anonymous function against the realm Script environment.
/// The first non-entry function is the callable. The entry is never executed.
pub fn compile_function(
    kind: DynamicKind,
    parameters: &str,
    body: &str,
) -> Result<Program, DynamicError> {
    compile_with_units(kind, parameters, body, &[])
}

fn compile_with_units(
    kind: DynamicKind,
    parameters: &str,
    body: &str,
    originals: &[(usize, usize, u16)],
) -> Result<Program, DynamicError> {
    check(&wrapper(kind, parameters, "")?)?;
    check(&wrapper(kind, "", body)?)?;
    let mut source = wrapper(kind, parameters, body)?;
    check(&source)?;
    source.insert(0, '(');
    source.push(')');
    let program = functions::constructor_script(&source, originals).map_err(|e| match e {
        Error::Syntax(e) => syntax(e),
        Error::Limit(_) => DynamicError::Limit,
        Error::Allocation => DynamicError::Allocation,
        _ => DynamicError::Unsupported,
    })?;
    let data = program.function_text().ok_or(DynamicError::Unsupported)?;
    let Some(&(start, end)) = data.ranges.get(1) else {
        return Err(DynamicError::Unsupported);
    };
    if start != 0 || end as usize != source.len() - 2 || data.text != source[1..source.len() - 1] {
        return Err(DynamicError::Unsupported);
    }
    source.pop();
    source.remove(0);
    let start = kind.prefix().len();
    source.replace_range(start..start + 9, "anonymous");
    let mut ranges = Vec::new();
    ranges
        .try_reserve_exact(data.ranges.len())
        .map_err(|_| DynamicError::Allocation)?;
    ranges.extend_from_slice(&data.ranges);
    let mut offsets = Vec::new();
    offsets
        .try_reserve_exact(program.synthetic_offsets().len())
        .map_err(|_| DynamicError::Allocation)?;
    offsets.extend_from_slice(program.synthetic_offsets());
    program
        .with_function_text(ruvex_bytecode::FunctionText {
            text: source,
            ranges,
        })
        .and_then(|p| p.with_synthetic_offsets(offsets))
        .map_err(|_| DynamicError::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapped_fragments_are_bounded_before_mutation() {
        let mut source = EvalSource::default();
        source.append(&[97], false, 1).unwrap();
        for (units, bytes) in [
            (&[0x3bb][..], 2),
            (&[0x4e00][..], 3),
            (&[0xd83c, 0xdf10][..], 4),
            (&[0xd800][..], 6),
            (&[92, 0xd800][..], 6),
            (&[92, 92, 0xd800][..], 8),
        ] {
            let old = source.text.clone();
            let offsets = source.originals.clone();
            let total = old.len() + 1 + bytes;
            assert_eq!(
                source.append(units, true, total - 1),
                Err(DynamicError::Limit)
            );
            assert_eq!(source.text, old);
            assert_eq!(source.originals, offsets);
            source.append(units, true, total).unwrap();
            assert_eq!(source.text.len(), total);
        }
        assert!(matches!(
            EvalSource::from_units(&alloc::vec![0xd800;11000]),
            Err(DynamicError::Limit)
        ));
    }

    #[test]
    fn constructor_budget_uses_actual_wrapper_width() {
        for kind in [
            DynamicKind::Ordinary,
            DynamicKind::Generator,
            DynamicKind::Async,
            DynamicKind::AsyncGenerator,
        ] {
            let overhead = wrapper(kind, "x", "").unwrap().len() + 2;
            let mut body = " ".repeat(ruvex_bytecode::MAX_FUNCTION_BYTES - overhead);
            assert!(compile_function(kind, "x", &body).is_ok(), "{kind:?}");
            body.push(' ');
            assert!(matches!(
                compile_function(kind, "x", &body),
                Err(DynamicError::Limit)
            ));
        }
    }
}
