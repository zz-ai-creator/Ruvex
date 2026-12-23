//! Module declarations are metadata. Executable items retain original spans.
use super::*;

#[derive(Debug)]
pub struct ImportBinding {
    pub request: usize,
    pub imported: Span,
    pub local: Span,
}
#[derive(Debug)]
pub struct ExportBinding {
    pub request: Option<usize>,
    pub local: Span,
    pub exported: Span,
}
#[derive(Debug, Default)]
pub struct ImportAttribute {
    pub request: usize,
    pub key: Vec<u16>,
    pub value: Vec<u16>,
}
#[derive(Debug, Default)]
pub struct ModuleLinks {
    decoded_names: Vec<(Span, alloc::string::String)>,
    pub attributes: Vec<ImportAttribute>,
    pub requests: Vec<Vec<u16>>,
    pub imports: Vec<ImportBinding>,
    pub exports: Vec<ExportBinding>,
    pub stars: Vec<usize>,
}

impl ModuleLinks {
    /// Resolve the spelling of a module name without normalizing Unicode.
    pub fn name<'a>(&'a self, source: &'a str, span: Span) -> Option<&'a str> {
        match self
            .decoded_names
            .binary_search_by_key(&span.start, |(s, _)| s.start)
        {
            Ok(i) if self.decoded_names[i].0 == span => Some(&self.decoded_names[i].1),
            _ => span.in_text(source),
        }
    }
}

pub fn parse_module(source: &str) -> Result<(Script, ModuleLinks), Error> {
    parse_module_with_limit(source, MAX_BYTES)
}

/// Parse a module under the same source ceiling as a script.
pub fn parse_module_with_limit(source: &str, limit: usize) -> Result<(Script, ModuleLinks), Error> {
    let mut p = Parser::bounded(source, limit)?;
    p.strict = true;
    p.await_reserved = true;
    p.async_body = true;
    p.module = true;
    let mut links = ModuleLinks::default();
    let mut statements = Vec::new();
    let mut resources = Vec::new();
    loop {
        p.skip()?;
        if p.pos == source.len() {
            break;
        }
        if p.module_word("import") {
            let start = p.pos - 6;
            p.skip()?;
            if p.tail().starts_with(['(', '.']) {
                p.pos = start;
            } else {
                p.import_list(&mut links)?;
                continue;
            }
        }
        let export = p.module_word("export");
        p.skip()?;
        if export && p.take("*") {
            let star = Span {
                start: p.pos as u32 - 1,
                end: p.pos as u32,
            };
            p.skip()?;
            if p.module_word("as") {
                let name = p.external_name(&mut links)?;
                p.add_export(&mut links, star, name)?;
                let request = p.request(&mut links, true)?;
                links.exports.last_mut().expect("namespace export").request = Some(request);
                continue;
            }
            let request = p.request(&mut links, true)?;
            links
                .stars
                .try_reserve(1)
                .map_err(|_| p.error(ErrorKind::Allocation))?;
            links.stars.push(request);
            continue;
        }
        if export && p.take("{") {
            let before = links.exports.len();
            p.skip()?;
            while !p.take("}") {
                let local = p.external_name(&mut links)?;
                let exported = if p.module_word("as") {
                    p.external_name(&mut links)?
                } else {
                    local
                };
                p.add_export(&mut links, local, exported)?;
                if p.take("}") {
                    break;
                }
                p.expect_token(",")?;
                p.skip()?;
            }
            p.skip()?;
            if identifier_prefix(p.tail()) == Some("from") {
                let request = p.request(&mut links, true)?;
                for item in &mut links.exports[before..] {
                    item.request = Some(request)
                }
            } else {
                if links.exports[before..].iter().any(|e| {
                    e.local
                        .in_text(source)
                        .is_some_and(|s| s.starts_with(['\'', '"']))
                }) {
                    return Err(p.error(ErrorKind::InvalidBinding));
                }
                p.module_end(false)?
            }
            continue;
        }
        let default = if export && p.module_word("default") {
            let span = Span {
                start: p.pos as u32 - 7,
                end: p.pos as u32,
            };
            p.skip()?;
            Some(span)
        } else {
            None
        };
        let first = statements.len();
        let word = identifier_prefix(&source[p.pos..]);
        let function = word == Some("function") || p.async_function_ahead()?;
        if let Some(name) = default {
            if matches!(word, Some("var" | "const" | "let")) {
                return Err(p.error(ErrorKind::InvalidToken));
            }
            let init = if function {
                p.function(p.pos as u32, 0, FunctionKind::Expression)?
            } else if word == Some("class") {
                p.class(p.pos as u32, 0, false)?
            } else {
                p.expr(0, 0)?
            };
            if let Form::Function(index) = p.nodes[init].form
                && function
            {
                let local = p.functions[index].name.unwrap_or(name);
                p.functions[index].name = Some(local);
                p.skip()?;
                if p.tail().starts_with("()") {
                    return Err(p.error(ErrorKind::InvalidToken));
                }
                p.functions[index].kind = FunctionKind::Declaration;
                add(
                    &mut statements,
                    Statement::Function {
                        name: local,
                        index,
                        block: false,
                    },
                    &p,
                )?;
                p.add_export(&mut links, local, name)?;
            } else {
                let local = match p.nodes[init].form {
                    Form::Class { name: Some(n), .. } => n,
                    _ => name,
                };
                add(
                    &mut statements,
                    Statement::Declare {
                        kind: if local == name {
                            Kind::Const
                        } else {
                            Kind::Let
                        },
                        name: local,
                        init: Some(init),
                    },
                    &p,
                )?;
                p.add_export(&mut links, local, name)?;
            }
            if !function && word != Some("class") {
                p.module_end(true)?
            }
            continue;
        }
        if function {
            let n = p.function(p.pos as u32, 0, FunctionKind::Declaration)?;
            let Form::Function(index) = p.nodes[n].form else {
                unreachable!()
            };
            let name = p.functions[index]
                .name
                .ok_or_else(|| p.error(ErrorKind::InvalidBinding))?;
            add(
                &mut statements,
                Statement::Function {
                    name,
                    index,
                    block: false,
                },
                &p,
            )?;
        } else {
            if export && !matches!(word, Some("let" | "var" | "const" | "class")) {
                return Err(p.error(ErrorKind::InvalidToken));
            }
            if !p.resources(&mut statements, &mut resources, true, false)? {
                p.statement(&mut statements, true)?;
            }
        }
        if export {
            for item in &statements[first..] {
                match *item {
                    Statement::Declare { name, .. } | Statement::Function { name, .. } => {
                        p.add_export(&mut links, name, name)?
                    }
                    // Destructuring emits one Declare per bound identifier.
                    // Its traversal and initializer steps add no export names.
                    Statement::Pattern(_) | Statement::Unpack { .. } => {}
                    _ => return Err(p.error(ErrorKind::Expected)),
                }
            }
        }
    }
    p.release_resources(&mut statements, resources)?;
    p.check_private()?;
    Ok((
        Script {
            enumerates: p.enumerates,
            functions: p.functions,
            nodes: p.nodes,
            statements,
            strict: true,
        },
        links,
    ))
}
impl Parser<'_> {
    fn module_word(&mut self, word: &str) -> bool {
        if identifier_prefix(self.tail()) != Some(word) {
            return false;
        }
        self.pos += word.len();
        true
    }
    fn external_name(&mut self, links: &mut ModuleLinks) -> Result<Span, Error> {
        self.skip()?;
        if !self.tail().starts_with(['\'', '"']) {
            return self.link_name(false);
        }
        let start = self.pos;
        let mut units = Vec::new();
        self.quoted(Some(&mut units))?;
        let mut name = alloc::string::String::new();
        name.try_reserve(units.len() * 3)
            .map_err(|_| self.error(ErrorKind::Allocation))?;
        for scalar in core::char::decode_utf16(units) {
            name.push(scalar.map_err(|_| self.error(ErrorKind::InvalidToken))?);
        }
        let span = Span {
            start: start as u32,
            end: self.pos as u32,
        };
        links
            .decoded_names
            .try_reserve(1)
            .map_err(|_| self.error(ErrorKind::Allocation))?;
        links.decoded_names.push((span, name));
        self.skip()?;
        Ok(span)
    }
    fn link_name(&mut self, binding: bool) -> Result<Span, Error> {
        self.skip()?;
        let start = self.pos;
        let raw = identifier_prefix(self.tail()).ok_or_else(|| self.error(ErrorKind::Expected))?;
        if binding {
            self.identifier(false)?;
        } else {
            self.pos += raw.len();
        }
        let span = Span {
            start: start as u32,
            end: self.pos as u32,
        };
        self.skip()?;
        Ok(span)
    }
    fn remember_identifier(&self, links: &mut ModuleLinks, span: Span) -> Result<(), Error> {
        let Some(raw) = span.in_text(self.s) else {
            return Ok(());
        };
        if raw.starts_with(['\'', '"']) || !raw.contains('\\') {
            return Ok(());
        }
        // An alias can be quoted and recorded before its local name.
        if let Err(i) = links
            .decoded_names
            .binary_search_by_key(&span.start, |(s, _)| s.start)
        {
            let name = identifier_value(raw)?.into_owned();
            links
                .decoded_names
                .try_reserve(1)
                .map_err(|_| self.error(ErrorKind::Allocation))?;
            links.decoded_names.insert(i, (span, name));
        }
        Ok(())
    }
    fn add_export(
        &self,
        links: &mut ModuleLinks,
        local: Span,
        exported: Span,
    ) -> Result<(), Error> {
        self.remember_identifier(links, local)?;
        self.remember_identifier(links, exported)?;
        if links.exports.len() >= 1024 {
            return Err(self.error(ErrorKind::Limit));
        }
        if links
            .exports
            .iter()
            .any(|e| links.name(self.s, e.exported) == links.name(self.s, exported))
        {
            return Err(self.error(ErrorKind::InvalidBinding));
        }
        links
            .exports
            .try_reserve(1)
            .map_err(|_| self.error(ErrorKind::Allocation))?;
        links.exports.push(ExportBinding {
            local,
            exported,
            request: None,
        });
        Ok(())
    }
    fn module_end(&mut self, expression: bool) -> Result<(), Error> {
        self.skip()?;
        if self.take(";") || self.pos == self.s.len() || self.newline_at == Some(self.pos) {
            Ok(())
        } else {
            let next = identifier_prefix(self.tail());
            // Import attributes and unsupported infix/postfix operators
            // must stay distinguishable from missing separators.
            let continuation = if expression {
                matches!(next, Some("in" | "instanceof"))
                    || (next.is_none() && !self.tail().starts_with(','))
            } else {
                matches!(next, Some("with" | "assert"))
            };
            if !continuation {
                Err(self.error(ErrorKind::InvalidToken))
            } else {
                Err(self.error(ErrorKind::Trailing))
            }
        }
    }
    fn import_attributes(&mut self, links: &mut ModuleLinks, request: usize) -> Result<(), Error> {
        self.skip()?;
        if !self.module_word("with") {
            return Ok(());
        }
        self.skip()?;
        self.expect_token("{")?;
        let first = links.attributes.len();
        self.skip()?;
        while !self.take("}") {
            let mut key = Vec::new();
            if self.tail().starts_with(['\'', '"']) {
                self.quoted(Some(&mut key))?;
            } else {
                let raw = identifier_prefix(self.tail())
                    .ok_or_else(|| self.error(ErrorKind::InvalidToken))?;
                let name = identifier_value(raw)?;
                key.try_reserve(name.len())
                    .map_err(|_| self.error(ErrorKind::Allocation))?;
                key.extend(name.encode_utf16());
                self.pos += raw.len();
            }
            if links.attributes[first..].iter().any(|a| a.key == key) {
                return Err(self.error(ErrorKind::InvalidBinding));
            }
            self.skip()?;
            self.expect_token(":")?;
            self.skip()?;
            let mut value = Vec::new();
            self.quoted(Some(&mut value))?;
            if links.attributes.len() >= 1024 {
                return Err(self.error(ErrorKind::Limit));
            }
            links
                .attributes
                .try_reserve(1)
                .map_err(|_| self.error(ErrorKind::Allocation))?;
            links.attributes.push(ImportAttribute {
                request,
                key,
                value,
            });
            self.skip()?;
            if self.take("}") {
                break;
            }
            self.expect_token(",")?;
            self.skip()?;
        }
        Ok(())
    }
    fn request(&mut self, links: &mut ModuleLinks, from: bool) -> Result<usize, Error> {
        self.skip()?;
        if from && !self.module_word("from") {
            if let Some(raw) = identifier_prefix(self.tail())
                && identifier_value(raw)? == "from"
            {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            return Err(self.error(ErrorKind::Expected));
        }
        self.skip()?;
        if !self.tail().starts_with(['\'', '"']) {
            return Err(self.error(ErrorKind::Expected));
        }
        let mut units = Vec::new();
        self.quoted(Some(&mut units))?;
        let index = links.requests.len();
        if index >= 1024 {
            return Err(self.error(ErrorKind::Limit));
        }
        links
            .requests
            .try_reserve(1)
            .map_err(|_| self.error(ErrorKind::Allocation))?;
        links.requests.push(units);
        self.import_attributes(links, index)?;
        self.module_end(false)?;
        Ok(index)
    }
    fn import_list(&mut self, links: &mut ModuleLinks) -> Result<(), Error> {
        if self.tail().starts_with(['\'', '"']) {
            self.request(links, false)?;
            return Ok(());
        }
        let request = links.requests.len();
        if !self.tail().starts_with(['{', '*']) {
            let local = self.link_name(true)?;
            self.add_import(links, request, Span { start: 0, end: 0 }, local)?;
            if !self.take(",") {
                self.request(links, true)?;
                return Ok(());
            }
        }
        self.skip()?;
        if self.take("*") {
            let star = Span {
                start: self.pos as u32 - 1,
                end: self.pos as u32,
            };
            self.skip()?;
            if !self.module_word("as") {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            let local = self.link_name(true)?;
            self.add_import(links, request, star, local)?;
            self.request(links, true)?;
            return Ok(());
        }
        self.expect_token("{")?;
        self.skip()?;
        while !self.take("}") {
            let start = self.pos;
            let imported = self.external_name(links)?;
            let local = if self.module_word("as") {
                self.link_name(true)?
            } else {
                if self.s[start..].starts_with(['\'', '"']) {
                    return Err(self.error(ErrorKind::InvalidBinding));
                }
                self.pos = start;
                self.link_name(true)?
            };
            self.add_import(links, request, imported, local)?;
            if self.take("}") {
                break;
            }
            if !self.take(",") {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            self.skip()?;
        }
        self.request(links, true)?;
        Ok(())
    }
    fn add_import(
        &self,
        links: &mut ModuleLinks,
        request: usize,
        imported: Span,
        local: Span,
    ) -> Result<(), Error> {
        self.remember_identifier(links, local)?;
        self.remember_identifier(links, imported)?;
        if links.imports.len() >= 256 {
            return Err(self.error(ErrorKind::Limit));
        }
        if links
            .imports
            .iter()
            .any(|e| e.local.in_text(self.s) == local.in_text(self.s))
        {
            return Err(self.error(ErrorKind::InvalidBinding));
        }
        links
            .imports
            .try_reserve(1)
            .map_err(|_| self.error(ErrorKind::Allocation))?;
        links.imports.push(ImportBinding {
            request,
            imported,
            local,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_initializers_keep_the_enclosing_parse_goal() {
        for source in [
            "async () => class { x = await };",
            "class C{static x=await}",
            "class C{x=()=>await}",
            "class C{static {function f(await){}}}",
        ] {
            assert!(parse_module(source).is_err(), "{source}");
            assert!(crate::parse_script(source).is_ok(), "{source}");
        }
        for source in [
            "class C{x=import.meta}",
            "class C{static x=import.meta}",
            "class C{static {this.m=import.meta}}",
            "class C{x=()=>import.meta}",
        ] {
            assert!(parse_module(source).is_ok(), "{source}");
            assert!(crate::parse_script(source).is_err(), "{source}");
        }
    }

    #[test]
    fn module_items_reject_script_comments_and_escaped_alias_keywords() {
        for source in [
            "<!-- comment",
            "function f(){<!-- comment\n}",
            "function f(){/*\n*/--> comment\n}",
            "/*\\n*/-->",
            "?",
            r"import {a \\u0061s b} from 'm'",
        ] {
            assert!(
                matches!(parse_module(source), Err(e) if e.kind==ErrorKind::InvalidToken),
                "{source}"
            );
        }
        assert!(parse_module("let a=1,b=2; a-->b; a<!--b;").is_ok());
    }

    #[test]
    fn labels_obey_function_and_iteration_boundaries() {
        for src in [
            "a:{a:;}",
            r"a:{\u0061:;}",
            "a:{while(true){continue a}}",
            "a:{function f(){break a}}",
            "while(true){break absent}",
        ] {
            assert!(
                matches!(parse_module(src),Err(e) if e.kind==ErrorKind::InvalidBinding),
                "{src}"
            );
        }
        for src in [
            "a:;a:;",
            r"a:b:while(false){continue \u0061}",
            "a:{break a}",
        ] {
            assert!(parse_module(src).is_ok(), "{src}");
        }
    }
    #[test]
    fn resource_head_is_not_an_await_assignment() {
        for s in [
            "for(await using of of []){}",
            "for(await using /*a*/ x of []){}",
        ] {
            assert!(parse_module(s).is_ok(), "{s}");
        }
        assert!(parse_module("for(using of = null;;) break;").is_ok());
        assert!(parse_module("for(using of []){}").is_ok());
        assert!(
            matches!(parse_module("for(await x of []){}"),Err(e) if e.kind==ErrorKind::InvalidBinding)
        );
    }

    #[test]
    fn module_goal_and_assignment_places() {
        for source in [
            "function f(){await 1}",
            "function f(x=await 1){}",
            "function f(){let await=1}",
            "new.target",
            "for(import.meta of []){}",
            "for(import.meta in {}){}",
            "(await 1)=0",
            "1++",
        ] {
            assert!(
                matches!(parse_module(source), Err(e) if e.kind==ErrorKind::InvalidBinding),
                "{source}"
            );
        }
        for source in [
            "function f(){return new.target}",
            "async function f(){await 1}",
            "let x={await:1}; x.await++",
            "for(import.meta.x of []){}",
            "(await x).y=1",
        ] {
            assert!(parse_module(source).is_ok(), "{source}");
        }
    }

    #[test]
    fn string_names_require_well_formed_unicode_and_local_bindings() {
        for source in [
            r#"export { x as "\uD800" }"#,
            r#"import { "\uDC00" as x } from 'm'"#,
            r#"export { "x" as y }"#,
            r#"import { "x" } from 'm'"#,
            r#"export { x, y as "\u0078" }"#,
        ] {
            assert!(
                matches!(parse_module(source), Err(e) if matches!(e.kind, ErrorKind::InvalidToken | ErrorKind::InvalidBinding)),
                "{source}"
            );
        }
    }

    #[test]
    fn attribute_keys_are_decoded_per_request() {
        let (_, links) = parse_module(
            r#"import 'a' with { type: 'json', }; export * from 'b' with { 'type': 'text' }"#,
        )
        .unwrap();
        assert_eq!(links.attributes.len(), 2);
        assert_eq!(links.attributes[1].request, 1);
        assert_eq!(links.attributes[1].value, b"text".map(u16::from));
        assert!(
            matches!(parse_module(r#"import 'a' with {type:'json', 'typ\u0065':'text'}"#), Err(e) if e.kind == ErrorKind::InvalidBinding)
        );
    }

    #[test]
    fn declarations_require_module_item_position() {
        for source in [
            "function f(){export const v=1}",
            "class C{m(){export {}}}",
            "if (true) export default 1",
            "{return 1}",
            "export default var n",
            "export default 1,2",
            "export * from 'a' let n",
            "export {} function f(){}",
        ] {
            assert!(
                matches!(parse_module(source), Err(e) if e.kind == ErrorKind::InvalidToken),
                "{source}"
            );
        }
        for source in [
            "export default (1,2)",
            "export function f(){return {export:1}}",
            "export {}\nfunction f(){}",
            "export * from 'a'\nlet n",
        ] {
            assert!(parse_module(source).is_ok(), "{source}");
        }
    }
}
