//! Tree-sitter symbol and edge extraction. Unknown languages stay text-only.

use std::cell::RefCell;
use tree_sitter::{Node, Parser};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lang {
    Rust,
    TypeScript,
    Tsx,
    JavaScript,
    Python,
    Json,
    Text,
}

pub struct Symbol {
    pub name: String,
    pub kind: String,
    pub start_line: i64,
    pub end_line: i64,
    pub parent: Option<String>,
}

pub struct Edge {
    pub to_name: String,
    pub kind: String,
    pub line: i64,
}

pub struct Extracted {
    pub lang: &'static str,
    pub symbols: Vec<Symbol>,
    pub edges: Vec<Edge>,
}

pub struct Indexer {
    rust: Parser,
    typescript: Parser,
    tsx: Parser,
    javascript: Parser,
    python: Parser,
    json: Parser,
}

impl Indexer {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            rust: parser_for(tree_sitter_rust::LANGUAGE.into(), "rust")?,
            typescript: parser_for(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(), "typescript")?,
            tsx: parser_for(tree_sitter_typescript::LANGUAGE_TSX.into(), "tsx")?,
            javascript: parser_for(tree_sitter_javascript::LANGUAGE.into(), "javascript")?,
            python: parser_for(tree_sitter_python::LANGUAGE.into(), "python")?,
            json: parser_for(tree_sitter_json::LANGUAGE.into(), "json")?,
        })
    }

    pub fn extract(&mut self, rel: &str, src: &str) -> Extracted {
        let lang = detect(rel);
        let Some(parser) = self.parser_mut(lang) else {
            return Extracted {
                lang: lang_name(lang),
                symbols: Vec::new(),
                edges: Vec::new(),
            };
        };
        let Some(tree) = parser.parse(src, None) else {
            return Extracted {
                lang: lang_name(lang),
                symbols: Vec::new(),
                edges: Vec::new(),
            };
        };
        let mut acc = Acc::default();
        walk(tree.root_node(), src, None, &mut acc);
        Extracted {
            lang: lang_name(lang),
            symbols: acc.symbols,
            edges: acc.edges,
        }
    }
}

fn parser_for(language: tree_sitter::Language, name: &str) -> Result<Parser, String> {
    let mut parser = Parser::new();
    parser
        .set_language(&language)
        .map_err(|e| format!("load {name} grammar: {e:?}"))?;
    Ok(parser)
}

impl Indexer {
    fn parser_mut(&mut self, lang: Lang) -> Option<&mut Parser> {
        Some(match lang {
            Lang::Rust => &mut self.rust,
            Lang::TypeScript => &mut self.typescript,
            Lang::Tsx => &mut self.tsx,
            Lang::JavaScript => &mut self.javascript,
            Lang::Python => &mut self.python,
            Lang::Json => &mut self.json,
            Lang::Text => return None,
        })
    }
}

fn detect(rel: &str) -> Lang {
    let lower = rel.to_ascii_lowercase();
    if lower.ends_with(".rs") {
        Lang::Rust
    } else if lower.ends_with(".tsx") || lower.ends_with(".jsx") {
        Lang::Tsx
    } else if lower.ends_with(".ts") || lower.ends_with(".mts") || lower.ends_with(".cts") {
        Lang::TypeScript
    } else if lower.ends_with(".js") || lower.ends_with(".mjs") || lower.ends_with(".cjs") {
        Lang::JavaScript
    } else if lower.ends_with(".py") {
        Lang::Python
    } else if lower.ends_with(".json") {
        Lang::Json
    } else {
        Lang::Text
    }
}

fn lang_name(lang: Lang) -> &'static str {
    match lang {
        Lang::Rust => "rust",
        Lang::TypeScript => "typescript",
        Lang::Tsx => "tsx",
        Lang::JavaScript => "javascript",
        Lang::Python => "python",
        Lang::Json => "json",
        Lang::Text => "text",
    }
}

#[derive(Default)]
struct Acc {
    symbols: Vec<Symbol>,
    edges: Vec<Edge>,
    nodes: u32,
}

const MAX_NODES: u32 = 50_000;
const MAX_SYMBOLS: usize = 400;
const MAX_EDGES: usize = 400;

fn walk(node: Node, src: &str, parent: Option<&str>, acc: &mut Acc) {
    if acc.nodes >= MAX_NODES {
        return;
    }
    acc.nodes += 1;
    let kind = node.kind();
    if is_def(kind) {
        if let Some(name) = name_of(node, src) {
            if acc.symbols.len() < MAX_SYMBOLS {
                acc.symbols.push(Symbol {
                    name: name.clone(),
                    kind: kind_of(kind).to_string(),
                    start_line: node.start_position().row as i64 + 1,
                    end_line: node.end_position().row as i64 + 1,
                    parent: parent.map(str::to_string),
                });
            }
            let children = children_of(node);
            for child in children {
                walk(child, src, Some(&name), acc);
            }
            return;
        }
    }
    if is_call(kind) {
        if let Some(name) = callee_name(node, src) {
            if acc.edges.len() < MAX_EDGES && name.len() > 1 {
                acc.edges.push(Edge {
                    to_name: name,
                    kind: "call".into(),
                    line: node.start_position().row as i64 + 1,
                });
            }
        }
    } else if is_import(kind) {
        collect_imports(node, src, acc);
        return;
    }
    for child in children_of(node) {
        walk(child, src, parent, acc);
    }
}

fn children_of(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

fn is_def(kind: &str) -> bool {
    matches!(
        kind,
        "function_item"
            | "function_declaration"
            | "function_definition"
            | "function_signature"
            | "method_definition"
            | "method_signature"
            | "struct_item"
            | "enum_item"
            | "enum_declaration"
            | "trait_item"
            | "interface_declaration"
            | "mod_item"
            | "const_item"
            | "static_item"
            | "type_item"
            | "type_alias_declaration"
            | "macro_definition"
            | "class_declaration"
            | "class_definition"
            | "impl_item"
            | "pair"
    )
}

fn is_call(kind: &str) -> bool {
    matches!(kind, "call_expression" | "call")
}

fn is_import(kind: &str) -> bool {
    matches!(
        kind,
        "use_declaration" | "import_statement" | "import_from_statement"
    )
}

fn kind_of(node_kind: &str) -> &'static str {
    match node_kind {
        "function_item" | "function_declaration" | "function_definition" | "function_signature"
        | "method_definition" | "method_signature" => "function",
        "struct_item" | "class_declaration" | "class_definition" => "class",
        "enum_item" | "enum_declaration" => "enum",
        "trait_item" | "interface_declaration" => "interface",
        "mod_item" => "module",
        "const_item" | "static_item" => "const",
        "type_item" | "type_alias_declaration" => "type",
        "macro_definition" => "macro",
        "impl_item" => "impl",
        "pair" => "key",
        _ => "symbol",
    }
}

fn name_of(node: Node, src: &str) -> Option<String> {
    let raw = if node.kind() == "impl_item" {
        field_text(node, "type", src).or_else(|| field_text(node, "name", src))?
    } else if node.kind() == "pair" {
        field_text(node, "key", src)?
    } else {
        field_text(node, "name", src)?
    };
    let name = clean_name(raw);
    if name.is_empty() || name.len() > 200 {
        None
    } else {
        Some(name)
    }
}

fn field_text<'a>(node: Node, field: &str, src: &'a str) -> Option<&'a str> {
    let child = node.child_by_field_name(field)?;
    let text = slice(src, child);
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn slice<'a>(src: &'a str, node: Node) -> &'a str {
    let start = node.start_byte();
    let end = node.end_byte();
    if start <= end && end <= src.len() && src.is_char_boundary(start) && src.is_char_boundary(end) {
        &src[start..end]
    } else {
        ""
    }
}

fn clean_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'').trim();
    trimmed
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect()
}

fn callee_name(node: Node, src: &str) -> Option<String> {
    let function = node.child_by_field_name("function")?;
    ident_tail(function, src)
}

fn ident_tail(node: Node, src: &str) -> Option<String> {
    match node.kind() {
        "identifier" | "type_identifier" | "field_identifier" | "property_identifier"
        | "shorthand_property_identifier" => {
            let name = clean_name(slice(src, node));
            if name.is_empty() {
                None
            } else {
                Some(name)
            }
        }
        "scoped_identifier" | "field_expression" | "member_expression" | "attribute" => {
            let mut last = None;
            for child in children_of(node) {
                if let Some(name) = ident_tail(child, src) {
                    last = Some(name);
                }
            }
            last
        }
        _ => None,
    }
}

fn collect_imports(node: Node, src: &str, acc: &mut Acc) {
    let mut stack = vec![node];
    let mut seen = 0u32;
    while let Some(n) = stack.pop() {
        if seen > 80 || acc.edges.len() >= MAX_EDGES {
            break;
        }
        seen += 1;
        if matches!(
            n.kind(),
            "identifier" | "type_identifier" | "string" | "string_fragment" | "dotted_name"
        ) {
            let name = clean_name(slice(src, n));
            if name.len() > 1 && !is_noise(&name) {
                acc.edges.push(Edge {
                    to_name: name,
                    kind: "import".into(),
                    line: n.start_position().row as i64 + 1,
                });
            }
        }
        for child in children_of(n) {
            stack.push(child);
        }
    }
}

#[derive(Debug)]
pub struct SyntaxDiag {
    pub line: i64,
    pub col: i64,
    pub kind: &'static str,
    pub message: String,
}

thread_local! {
    static SYNTAX_INDEXER: std::cell::RefCell<Option<Indexer>> = const { RefCell::new(None) };
}

/// Lightweight tree-sitter check for one buffer. Empty when the language is
/// unknown or the parser cannot be loaded. Caps the walk so an agent write
/// does not stall the core.
pub fn syntax_diagnostics(rel: &str, src: &str) -> Vec<SyntaxDiag> {
    if src.len() > 200_000 {
        return Vec::new();
    }
    let lang = detect(rel);
    if lang == Lang::Text {
        return Vec::new();
    }
    SYNTAX_INDEXER.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Indexer::new().ok();
        }
        let Some(indexer) = slot.as_mut() else {
            return Vec::new();
        };
        let Some(parser) = indexer.parser_mut(lang) else {
            return Vec::new();
        };
        let Some(tree) = parser.parse(src, None) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        collect_syntax(tree.root_node(), src, &mut out, &mut 0);
        out
    })
}

fn collect_syntax(node: Node, src: &str, out: &mut Vec<SyntaxDiag>, seen: &mut u32) {
    if out.len() >= 12 || *seen >= 4_000 {
        return;
    }
    *seen += 1;
    if node.is_error() || node.is_missing() {
        let raw = node.utf8_text(src.as_bytes()).unwrap_or("");
        let raw: String = raw.chars().take(80).collect();
        let raw = raw.replace('\n', " ");
        let message = if raw.trim().is_empty() {
            "syntax error".to_string()
        } else {
            format!("syntax error near {}", raw.trim())
        };
        out.push(SyntaxDiag {
            line: node.start_position().row as i64 + 1,
            col: node.start_position().column as i64 + 1,
            kind: if node.is_missing() { "missing" } else { "error" },
            message,
        });
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_syntax(child, src, out, seen);
    }
}

fn is_noise(name: &str) -> bool {
    matches!(
        name,
        "self" | "super" | "crate" | "as" | "use" | "import" | "from" | "type"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_rust_symbols_and_calls() {
        let mut ix = Indexer::new().unwrap();
        let src = "fn hybrid_marker_alpha() {}\nfn caller() { hybrid_marker_alpha(); }\n";
        let got = ix.extract("src/lib.rs", src);
        assert!(
            got.symbols.iter().any(|s| s.name == "hybrid_marker_alpha" && s.kind == "function"),
            "{:?}",
            got.symbols.iter().map(|s| &s.name).collect::<Vec<_>>()
        );
        assert!(got.symbols.iter().any(|s| s.name == "caller"));
        assert!(got
            .edges
            .iter()
            .any(|e| e.kind == "call" && e.to_name == "hybrid_marker_alpha"));
    }

    #[test]
    fn extracts_other_grammars() {
        let mut ix = Indexer::new().unwrap();
        let py = ix.extract("a.py", "def greet(name):\n    return name\n");
        assert!(py.symbols.iter().any(|s| s.name == "greet"));
        let ts = ix.extract("a.ts", "export function ping(): void { return; }\n");
        assert!(ts.symbols.iter().any(|s| s.name == "ping"), "{:?}", ts.symbols.iter().map(|s| &s.name).collect::<Vec<_>>());
        let js = ix.extract("a.js", "function jsMarker() { return 1; }\n");
        assert!(js.symbols.iter().any(|s| s.name == "jsMarker"));
        let json = ix.extract("a.json", "{\"marker_key\": 1}\n");
        assert!(json.symbols.iter().any(|s| s.name == "marker_key"), "{:?}", json.symbols.iter().map(|s| &s.name).collect::<Vec<_>>());
        let text = ix.extract("notes.txt", "plain_text_marker\n");
        assert!(text.symbols.is_empty());
        assert_eq!(text.lang, "text");
    }

    #[test]
    fn syntax_diagnostics_flag_broken_rust_only() {
        let bad = syntax_diagnostics("src/main.rs", "fn main( {\n");
        assert!(!bad.is_empty(), "expected a tree-sitter error");
        assert_eq!(bad[0].kind, "error");
        assert!(bad[0].line >= 1);
        let good = syntax_diagnostics("src/main.rs", "fn main() {}\n");
        assert!(good.is_empty(), "{good:?}");
        assert!(syntax_diagnostics("notes.txt", "not code (((").is_empty());
    }
}
