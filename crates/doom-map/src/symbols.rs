//! Reads a file into its named pieces.

use crate::language::Language;
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::{Node, Parser};

/// Files larger than this are generated or data, and are not worth reading.
const MAX_SIZE: usize = 2 * 1024 * 1024;

/// One named piece of code, without the named pieces inside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Symbol {
    /// What its users can see: name, parameters, types, decorators.
    pub shape: Vec<String>,
    pub body: Vec<String>,
    /// Every name mentioned in it.
    pub uses: BTreeSet<String>,
}

/// A place in the walk. Kept on the heap, so deep nesting cannot overflow the stack.
struct Step<'t> {
    node: Node<'t>,
    owner: String,
    in_shape: bool,
    /// The node inside the current definition where its shape ends.
    body: Option<usize>,
    look_for_definitions: bool,
}

/// `None` when the file is in a language this cannot read.
pub(crate) fn symbols(path: &str, source: &str) -> Option<BTreeMap<String, Symbol>> {
    let language = Language::of(path)?;
    if source.len() > MAX_SIZE {
        return None;
    }
    let mut parser = Parser::new();
    parser.set_language(&language.grammar()).ok()?;
    let tree = parser.parse(source, None)?;
    let mut found: BTreeMap<String, Symbol> = BTreeMap::new();
    let mut todo = vec![Step {
        node: tree.root_node(),
        owner: String::new(),
        in_shape: false,
        body: None,
        look_for_definitions: true,
    }];
    while let Some(mut step) = todo.pop() {
        let mut node = step.node;
        if node.kind().contains("comment") {
            continue;
        }
        let mut decorators = vec![];
        if step.look_for_definitions && node.kind() == "decorated_definition" {
            let mut cursor = node.walk();
            decorators = node
                .children(&mut cursor)
                .filter(|child| child.kind() == "decorator")
                .collect();
            node = node.child_by_field_name("definition").unwrap_or(node);
        }
        let definition = step
            .look_for_definitions
            .then(|| language.definition(node, source))
            .flatten();
        if step.body == Some(node.id()) {
            step.in_shape = false;
        }
        if let Some(definition) = definition {
            step.owner = match step.owner.as_str() {
                "" => definition.name,
                outer => format!("{outer}.{}", definition.name),
            };
            step.in_shape = true;
            step.look_for_definitions = definition.container;
            step.body = None;
            if !definition.all_shape {
                // `const f = (a) => {…}` keeps its body inside its value.
                let value = node.child_by_field_name("value");
                step.body = [Some(node), value]
                    .into_iter()
                    .flatten()
                    .find_map(|n| n.child_by_field_name("body"))
                    .or(value)
                    .map(|body| body.id());
            }
            found.entry(step.owner.clone()).or_default();
        }
        if node.child_count() == 0 {
            let text = source[node.byte_range()].trim();
            if text.is_empty() {
                continue;
            }
            let symbol = found.entry(step.owner).or_default();
            if node.kind().ends_with("identifier") {
                symbol.uses.insert(text.to_owned());
            }
            let place = if step.in_shape {
                &mut symbol.shape
            } else {
                &mut symbol.body
            };
            place.push(text.to_owned());
            continue;
        }
        let mut cursor = node.walk();
        let children: Vec<Node> = node.children(&mut cursor).collect();
        for child in children.into_iter().rev().chain(decorators) {
            todo.push(Step {
                node: child,
                owner: step.owner.clone(),
                in_shape: step.in_shape,
                body: step.body,
                look_for_definitions: step.look_for_definitions,
            });
        }
    }
    Some(found)
}
