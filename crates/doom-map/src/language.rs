//! The few facts about each language that the rest of the crate needs.

use tree_sitter::{Language as Grammar, Node};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    Go,
    Java,
    JavaScript,
    Python,
    Rust,
    TypeScript,
    Tsx,
}

/// A piece of code with a name.
pub(crate) struct Definition {
    pub name: String,
    /// Holds other definitions that deserve their own names.
    pub container: bool,
    /// All of it is visible to its users, as with a struct's fields.
    pub all_shape: bool,
}

impl Language {
    pub fn of(path: &str) -> Option<Self> {
        Some(match path.rsplit_once('.')?.1 {
            "go" => Self::Go,
            "java" => Self::Java,
            "js" | "jsx" | "mjs" | "cjs" => Self::JavaScript,
            "py" | "pyi" => Self::Python,
            "rs" => Self::Rust,
            "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::Tsx,
            _ => return None,
        })
    }

    pub fn grammar(self) -> Grammar {
        match self {
            Self::Go => tree_sitter_go::LANGUAGE,
            Self::Java => tree_sitter_java::LANGUAGE,
            Self::JavaScript => tree_sitter_javascript::LANGUAGE,
            Self::Python => tree_sitter_python::LANGUAGE,
            Self::Rust => tree_sitter_rust::LANGUAGE,
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX,
        }
        .into()
    }

    pub fn definition(self, node: Node, source: &str) -> Option<Definition> {
        // (container, all_shape)
        let (container, all_shape) = match (self, node.kind()) {
            (Self::Python, "function_definition") => (false, false),
            (Self::Python, "class_definition") => (true, false),
            (Self::Go, "function_declaration" | "method_declaration") => (false, false),
            (Self::Go, "type_spec" | "type_alias") => (false, true),
            (Self::Go, "const_spec" | "var_spec") => (false, false),
            (Self::Java, kind) => match kind {
                "class_declaration" | "interface_declaration" | "enum_declaration" => (true, false),
                "record_declaration" | "annotation_type_declaration" => (true, false),
                "method_declaration" | "constructor_declaration" => (false, false),
                "compact_constructor_declaration" | "field_declaration" => (false, false),
                "constant_declaration" => (false, false),
                "enum_constant" | "annotation_type_element_declaration" => (false, true),
                _ => return None,
            },
            (Self::Rust, "function_item" | "macro_definition") => (false, false),
            (Self::Rust, "const_item" | "static_item") => (false, false),
            (Self::Rust, "struct_item" | "enum_item" | "union_item" | "type_item") => (false, true),
            (Self::Rust, "function_signature_item") => (false, true),
            (Self::Rust, "impl_item" | "trait_item" | "mod_item") => (true, false),
            (Self::JavaScript | Self::TypeScript | Self::Tsx, kind) => match kind {
                "function_declaration" | "generator_function_declaration" => (false, false),
                "method_definition" | "variable_declarator" => (false, false),
                "field_definition" | "public_field_definition" => (false, false),
                "class_declaration" | "abstract_class_declaration" => (true, false),
                "interface_declaration" | "type_alias_declaration" | "enum_declaration" => {
                    (false, true)
                }
                _ => return None,
            },
            _ => return None,
        };
        let text = |node: Node| source[node.byte_range()].to_owned();
        // `int limit = 3` keeps its name beside its value.
        let named = node.child_by_field_name("declarator").unwrap_or(node);
        let mut name = ["name", "property", "type"]
            .into_iter()
            .find_map(|field| named.child_by_field_name(field))
            .map(text)?;
        if let Some(receiver) = node.child_by_field_name("receiver") {
            // `(s *Auth[T])` belongs to `Auth`.
            let owner = text(receiver);
            let owner = owner.split('[').next().unwrap_or_default();
            let owner = owner.trim_end_matches(')').trim();
            let owner = owner.rsplit([' ', '*', '(']).next().unwrap_or_default();
            name = format!("{owner}.{name}");
        }
        if node.kind() == "impl_item" {
            name.truncate(name.find('<').unwrap_or(name.len()));
        }
        Some(Definition {
            name,
            container,
            all_shape,
        })
    }
}
