//! Lexical evidence for references. This does not infer types: it records local
//! bindings and receivers whose type is written in the source.

use super::super::lang::Lang;
use tree_sitter::Node;

#[derive(Debug)]
struct Binding {
    name: String,
    position: (u32, u32),
    start: usize,
    end: usize,
    receiver_type: Option<String>,
}

#[derive(Default)]
pub(super) struct Scopes {
    bindings: Vec<Binding>,
    namespaces: std::collections::HashSet<String>,
}

fn text<'a>(node: Node<'_>, source: &'a [u8]) -> &'a str {
    std::str::from_utf8(&source[node.byte_range()]).unwrap_or("")
}

fn callable(kind: &str) -> bool {
    matches!(
        kind,
        "function_declaration"
            | "generator_function_declaration"
            | "function_expression"
            | "arrow_function"
            | "method_definition"
            | "function_item"
            | "closure_expression"
            | "function_definition"
            | "lambda"
            // C++
            | "lambda_expression"
    )
}

fn scope(mut node: Node<'_>, function_only: bool) -> Node<'_> {
    while let Some(parent) = node.parent() {
        node = parent;
        if callable(node.kind())
            || matches!(node.kind(), "program" | "source_file" | "module" | "translation_unit")
            || (!function_only
                && matches!(
                    node.kind(),
                    "statement_block"
                        | "block"
                        | "for_statement"
                        | "for_in_statement"
                        | "class_definition"
                        // C and C++
                        | "compound_statement"
                        | "for_range_loop"
                ))
        {
            return node;
        }
    }
    node
}

fn last_named_child(node: Node<'_>) -> Option<Node<'_>> {
    let last = node.named_child_count().checked_sub(1)?;
    node.named_child(u32::try_from(last).ok()?)
}

/// The words a language uses for "the object this method runs on".
pub(super) fn names_the_current_object(text: &str) -> bool {
    matches!(text, "this" | "self" | "Self" | "$this" | "static")
}

/// The expression a member or a qualified name is read from: `roll` in
/// `roll.Draw()`, `Gesture` in `Gesture::Draw`, `VerticalBar()` in
/// `VerticalBar().Draw()`.
///
/// Every language has to be here. A name with no receiver is resolved as a
/// bare name, and a bare `Draw` means "the `Draw` in this file", so a grammar
/// this table does not know turns every `scrollbar.Draw()` into a call of the
/// file's own `Draw`. That was C, C++, C#, Ruby, PHP, Kotlin and Swift until
/// 2026-11-10 (an agent's report: `VerticalBar().Draw(...)` and `case
/// Gesture::Draw` both counted as calls of `PianoRoll::Draw`).
fn receiver_node(node: Node<'_>) -> Option<Node<'_>> {
    let parent = node.parent()?;
    let is = |field: &str| parent.child_by_field_name(field) == Some(node);
    let field = |name: &str| parent.child_by_field_name(name);
    // Grammars that name neither side: the receiver is what comes first and
    // the member is what comes last.
    let first_before = || {
        let first = parent.named_child(0)?;
        (first != node && last_named_child(parent)? == node).then_some(first)
    };
    match parent.kind() {
        // TypeScript/JavaScript and Dart: `object.property`.
        "member_expression" | "null_aware_member_expression" if is("property") => field("object"),
        // TypeScript: `ns.Type` in a type position, `<Ns.Part>` in JSX.
        "nested_type_identifier" if is("name") => field("module"),
        "nested_identifier" if is("property") => field("object"),
        // Rust `value.field`; C and C++ `argument.field` / `argument->field`.
        "field_expression" if is("field") => field("value").or_else(|| field("argument")),
        // Rust paths (`path::name`) and Java's dotted names (`scope.name`).
        "scoped_identifier" | "scoped_type_identifier" if is("name") => {
            field("path").or_else(|| field("scope"))
        }
        // C++ `Scope::name`, Ruby `Scope::Name`, PHP `Scope::name()`.
        "qualified_identifier"
        | "scope_resolution"
        | "scoped_call_expression"
        | "scoped_property_access_expression"
            if is("name") =>
        {
            field("scope")
        }
        "class_constant_access_expression" => first_before(),
        // Python.
        "attribute" if is("attribute") => field("object"),
        // Go: `operand.field`, and `package.Type`.
        "selector_expression" if is("field") => field("operand"),
        "qualified_type" if is("name") => field("package"),
        // Java.
        "method_invocation" if is("name") => field("object"),
        "field_access" if is("field") => field("object"),
        // C# `expression.name`; PHP `object->name`.
        "member_access_expression" if is("name") => {
            field("expression").or_else(|| field("object"))
        }
        "qualified_name" if is("name") => field("qualifier"),
        // C# `condition?.name`.
        "member_binding_expression" if is("name") => parent
            .parent()
            .filter(|access| access.kind() == "conditional_access_expression")
            .and_then(|access| access.child_by_field_name("condition")),
        // PHP.
        "member_call_expression"
        | "nullsafe_member_call_expression"
        | "nullsafe_member_access_expression"
            if is("name") =>
        {
            field("object")
        }
        // Ruby: `receiver.method`. A call with no receiver has none.
        "call" if is("method") => field("receiver"),
        // Kotlin: `expression.name`.
        "navigation_expression" => first_before(),
        // Swift: `target.suffix`, the name sitting inside the suffix.
        "navigation_suffix" => parent
            .parent()
            .filter(|navigation| navigation.kind() == "navigation_expression")
            .and_then(|navigation| navigation.child_by_field_name("target")),
        _ => None,
    }
}

/// The name a C or C++ declarator introduces, through any pointers,
/// references, array bounds and initialisers. `None` for a function
/// declarator: a prototype declares a function, not a variable.
fn c_declared_name(mut declarator: Node<'_>) -> Option<Node<'_>> {
    for _ in 0..6 {
        match declarator.kind() {
            "identifier" => return Some(declarator),
            "init_declarator"
            | "pointer_declarator"
            | "reference_declarator"
            | "array_declarator" => {
                declarator = declarator
                    .child_by_field_name("declarator")
                    .or_else(|| last_named_child(declarator))?;
            }
            _ => return None,
        }
    }
    None
}

/// The class a C or C++ type names, when it names one plainly: `PianoRoll`,
/// `ui::PianoRoll`, `struct Node`. A template (`std::vector<Note>`), `auto`
/// and the built-in types name no class a method could be looked up on.
pub(super) fn c_type_name(node: Node<'_>, source: &[u8]) -> Option<String> {
    match node.kind() {
        "type_identifier" => Some(text(node, source).to_owned()),
        "qualified_identifier" => c_type_name(node.child_by_field_name("name")?, source),
        "struct_specifier" | "class_specifier" | "union_specifier" => {
            c_type_name(node.child_by_field_name("name")?, source)
        }
        _ => None,
    }
}

/// Longest receiver kept as written. A receiver is looked up by name, and a
/// chain or a call result is never a name, so its text is only there to be
/// read.
const MAX_RECEIVER_CHARS: usize = 80;

fn receiver_text(node: Node<'_>, source: &[u8]) -> String {
    let full = text(node, source);
    if full.len() <= MAX_RECEIVER_CHARS {
        return full.to_owned();
    }
    let mut cut = MAX_RECEIVER_CHARS;
    while !full.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}…", &full[..cut])
}

fn simple_type(node: Node<'_>, source: &[u8]) -> Option<String> {
    match node.kind() {
        "type_identifier" | "identifier" => Some(text(node, source).to_owned()),
        "type_annotation" | "reference_type" | "generic_type" | "parenthesized_type" => {
            let inner = node
                .child_by_field_name("type")
                .or_else(|| node.named_child(0))?;
            simple_type(inner, source)
        }
        _ => None,
    }
}

impl Scopes {
    pub(super) fn collect(root: Node<'_>, source: &[u8], lang: Lang) -> Self {
        if !matches!(
            lang,
            Lang::TypeScript | Lang::Tsx | Lang::Rust | Lang::Python | Lang::C | Lang::Cpp
        ) {
            return Self::default();
        }
        let c_family = matches!(lang, Lang::C | Lang::Cpp);
        let mut result = Self::default();
        let mut stack = vec![root];
        let mut assigned = std::collections::HashSet::new();
        while let Some(node) = stack.pop() {
            if node.kind() == "namespace_import" {
                if let Some(name) = node.named_child(0) {
                    result.namespaces.insert(text(name, source).to_owned());
                }
            }
            if c_family {
                result.collect_c_declaration(node, source);
                let mut cursor = node.walk();
                stack.extend(node.named_children(&mut cursor));
                continue;
            }
            let (pattern, owner, annotation) = match node.kind() {
                "parameters" | "lambda_parameters" if lang == Lang::Python => (Some(node), scope(node, true), None),
                "assignment" if lang == Lang::Python => (node.child_by_field_name("left"), scope(node, true), None),
                "function_definition" | "class_definition" if lang == Lang::Python => (node.child_by_field_name("name"), scope(node, false), None),
                "required_parameter" | "optional_parameter" | "parameter" => (
                    node.child_by_field_name("pattern")
                        .or_else(|| node.child_by_field_name("name")),
                    scope(node, true),
                    node.child_by_field_name("type")
                        .and_then(|ty| simple_type(ty, source)),
                ),
                "variable_declarator" | "let_declaration" => {
                    let explicit = node
                        .child_by_field_name("type")
                        .and_then(|ty| simple_type(ty, source));
                    // Only an immutable JS binding provides reliable constructor evidence.
                    let immutable = node
                        .parent()
                        .is_some_and(|p| text(p, source).trim_start().starts_with("const "));
                    let constructed = immutable
                        .then(|| node.child_by_field_name("value"))
                        .flatten()
                        .filter(|value| value.kind() == "new_expression")
                        .and_then(|value| value.child_by_field_name("constructor"))
                        .and_then(|ty| simple_type(ty, source));
                    let function_only = node
                        .parent()
                        .is_some_and(|p| text(p, source).trim_start().starts_with("var "));
                    (
                        node.child_by_field_name("name")
                            .or_else(|| node.child_by_field_name("pattern")),
                        scope(node, function_only),
                        explicit.or(constructed),
                    )
                }
                "function_declaration"
                | "generator_function_declaration"
                | "function_item"
                | "class_declaration" => {
                    (node.child_by_field_name("name"), scope(node, false), None)
                }
                "arrow_function" => (node.child_by_field_name("parameter"), node, None),
                _ => (None, root, None),
            };
            // A parameter belongs to a function body. One that reaches the top
            // of the file was written in a signature with no body (an
            // interface method, an overload, a function type), and binding it
            // there would give that name, and its type, to the whole file.
            let unowned_parameter = owner.parent().is_none()
                && matches!(
                    node.kind(),
                    "required_parameter" | "optional_parameter" | "parameter"
                );
            if let Some(pattern) = pattern.filter(|_| !unowned_parameter) {
                result.add_pattern(pattern, owner, annotation, source);
            }
            if matches!(
                node.kind(),
                "assignment_expression" | "augmented_assignment_expression" | "update_expression"
            ) {
                if let Some(target) = node
                    .child_by_field_name("left")
                    .or_else(|| node.child_by_field_name("argument"))
                {
                    if target.kind() == "identifier" {
                        assigned.insert(text(target, source).to_owned());
                    }
                }
            }
            let mut cursor = node.walk();
            stack.extend(node.named_children(&mut cursor));
        }
        for binding in &mut result.bindings {
            if assigned.contains(&binding.name) {
                binding.receiver_type = None;
            }
        }
        result
    }

    /// Locals and parameters of a C or C++ function, with the class each one
    /// is declared as. The type is written in the source, so `roll.Draw()`
    /// after `PianoRoll roll;` is a call on a `PianoRoll` without inferring
    /// anything. Assigning to the variable does not change that, unlike a
    /// JavaScript binding.
    fn collect_c_declaration(&mut self, node: Node<'_>, source: &[u8]) {
        let (owner, of_function) = match node.kind() {
            "parameter_declaration" | "optional_parameter_declaration" => (scope(node, true), true),
            "declaration" => (scope(node, false), false),
            "for_range_loop" => (node, false),
            _ => return,
        };
        // A prototype's parameters have no body to be used in.
        if of_function && owner.parent().is_none() {
            return;
        }
        let declared = node
            .child_by_field_name("type")
            .and_then(|ty| c_type_name(ty, source));
        let mut cursor = node.walk();
        let names: Vec<Node<'_>> = node
            .children_by_field_name("declarator", &mut cursor)
            .filter_map(c_declared_name)
            .collect();
        for name in names {
            self.add_pattern(name, owner, declared.clone(), source);
        }
    }

    fn add_pattern(
        &mut self,
        pattern: Node<'_>,
        owner: Node<'_>,
        annotation: Option<String>,
        source: &[u8],
    ) {
        match pattern.kind() {
            "identifier" | "type_identifier" | "shorthand_property_identifier_pattern" => {
                let position = pattern.start_position();
                self.bindings.push(Binding {
                    name: text(pattern, source).to_owned(),
                    position: (position.row as u32 + 1, position.column as u32 + 1),
                    start: owner.start_byte(),
                    end: owner.end_byte(),
                    receiver_type: annotation,
                });
            }
            "pair_pattern" => {
                if let Some(value) = pattern.child_by_field_name("value") {
                    self.add_pattern(value, owner, None, source);
                }
            }
            "assignment_pattern" => {
                if let Some(left) = pattern.child_by_field_name("left") {
                    self.add_pattern(left, owner, None, source);
                }
            }
            "default_parameter" | "typed_default_parameter" | "typed_parameter" => {
                if let Some(name) = pattern.child_by_field_name("name").or_else(|| pattern.named_child(0)) {
                    self.add_pattern(name, owner, None, source);
                }
            }
            "object_pattern" | "array_pattern" | "tuple_pattern" | "rest_pattern"
            | "ref_pattern" | "mut_pattern" | "parameters" | "lambda_parameters" | "list_splat_pattern" | "dictionary_splat_pattern" | "pattern_list" => {
                let mut cursor = pattern.walk();
                for child in pattern.named_children(&mut cursor) {
                    self.add_pattern(child, owner, None, source);
                }
            }
            _ => {}
        }
    }

    fn lookup(&self, name: &str, byte: usize) -> Option<&Binding> {
        self.bindings
            .iter()
            .filter(|b| b.name == name && b.start <= byte && byte < b.end)
            .min_by_key(|b| (b.end - b.start, std::cmp::Reverse(b.position)))
    }

    pub(super) fn binding(&self, node: Node<'_>, source: &[u8]) -> Option<(u32, u32)> {
        if node.kind() == "type_identifier" {
            return None;
        }
        // A member is bound where the thing it is read from is bound: the
        // `count` in `self.count` is not the local variable `count`.
        let binding_node = receiver_node(node).unwrap_or(node);
        self.lookup(text(binding_node, source), node.start_byte())
            .map(|b| b.position)
    }

    /// What `node` is read from: the receiver as written, the class it is
    /// declared as when the source says, and whether it is a module path.
    pub(super) fn receiver(
        &self,
        node: Node<'_>,
        source: &[u8],
    ) -> (Option<String>, Option<String>, bool) {
        let (Some(parent), Some(receiver)) = (node.parent(), receiver_node(node)) else {
            return (None, None, false);
        };
        let name = text(receiver, source);
        let ty = if matches!(name, "this" | "self") {
            let mut ancestor = parent;
            let mut ty = None;
            while let Some(next) = ancestor.parent() {
                ancestor = next;
                if matches!(ancestor.kind(), "class_declaration" | "impl_item") {
                    ty = ancestor
                        .child_by_field_name("name")
                        .or_else(|| ancestor.child_by_field_name("type"))
                        .and_then(|ty| simple_type(ty, source));
                    break;
                }
            }
            ty
        } else {
            self.lookup(name, node.start_byte())
                .and_then(|b| b.receiver_type.clone())
        };
        // A Rust path (`module::name`) or a JavaScript `import * as name`.
        let rust_path =
            parent.kind() == "scoped_identifier" && parent.child_by_field_name("path").is_some();
        let namespace = (self.namespaces.contains(name) || rust_path)
            && self.lookup(name, node.start_byte()).is_none();
        (Some(receiver_text(receiver, source)), ty, namespace)
    }
}
