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

pub fn compile_indirect_eval(source: &str) -> Result<Program, DynamicError> {
    compile_global_eval(source, false)
}
pub fn compile_global_eval(source: &str, strict: bool) -> Result<Program, DynamicError> {
    compile_eval(source, strict, None)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvalAccess {
    ObjectEnvironment,
    Mutable,
    Lexical,
    LexicalConstant,
    Variable,
    Constant,
    FunctionName,
}
pub fn compile_eval(
    source: &str,
    strict: bool,
    bindings: Option<&[(String, EvalAccess)]>,
) -> Result<Program, DynamicError> {
    functions::global_eval(source, strict, bindings).map_err(|e| match e {
        Error::Syntax(e) => syntax(e),
        Error::Limit(_) => DynamicError::Limit,
        Error::Allocation => DynamicError::Allocation,
        _ => DynamicError::Unsupported,
    })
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
fn wrapper(kind: DynamicKind, parameters: &str, body: &str) -> Result<String, DynamicError> {
    let mut s = String::new();
    let size = parameters
        .len()
        .checked_add(body.len())
        .and_then(|n| n.checked_add(40))
        .ok_or(DynamicError::Limit)?;
    if size > ruvex_bytecode::MAX_FUNCTION_BYTES {
        return Err(DynamicError::Limit);
    }
    s.try_reserve_exact(size)
        .map_err(|_| DynamicError::Allocation)?;
    s.push_str(kind.prefix());
    s.push_str("         (");
    s.push_str(parameters);
    s.push_str("\n) {\n");
    s.push_str(body);
    s.push_str("\n}");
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
    check(&wrapper(kind, parameters, "")?)?;
    check(&wrapper(kind, "", body)?)?;
    let mut source = wrapper(kind, parameters, body)?;
    check(&source)?;
    source.insert(0, '(');
    source.push(')');
    let program = compile_scripts(&[&source]).map_err(|e| match e {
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
    program
        .with_function_text(ruvex_bytecode::FunctionText {
            text: source,
            ranges,
        })
        .map_err(|_| DynamicError::Unsupported)
}
