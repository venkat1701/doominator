//! Reads a file into its named pieces.

use crate::language::Language;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::{Node, Parser};

/// Files larger than this are generated or data, and are not worth reading.
const MAX_SIZE: usize = 2 * 1024 * 1024;

/// One named piece of code, without the named pieces inside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Symbol {
    /// What its users can see: name, parameters, types, decorators.
    pub shape: Tokens,
    pub body: Tokens,
    /// Every name mentioned in it.
    pub uses: BTreeSet<String>,
}

/// The words of some code, without the space between them. One piece of text
/// for all of them, because a file has thousands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tokens(String);

impl Tokens {
    fn push(&mut self, token: &str) {
        self.0.push_str(token);
        self.0.push('\0');
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.split_terminator('\0')
    }
}

/// A place in the walk. Kept on the heap, so deep nesting cannot overflow the stack.
#[derive(Clone, Copy)]
struct Step<'t> {
    node: Node<'t>,
    /// Where its named piece is in the list of those found.
    owner: usize,
    in_shape: bool,
    /// The node inside the current definition where its shape ends.
    body: Option<usize>,
    look_for_definitions: bool,
}

thread_local! {
    /// Kept, because making one costs as much as reading a small file.
    static PARSER: RefCell<Parser> = RefCell::new(Parser::new());
}

/// `None` when the file is in a language this cannot read.
pub(crate) fn symbols(path: &str, source: &str) -> Option<BTreeMap<String, Symbol>> {
    let language = Language::of(path)?;
    if source.len() > MAX_SIZE {
        return None;
    }
    let tree = PARSER.with_borrow_mut(|parser| {
        parser.set_language(&language.grammar()).ok()?;
        parser.parse(source, None)
    })?;
    // The first one is the code outside any named piece.
    let mut found = vec![(String::new(), Symbol::default())];
    let mut places = BTreeMap::new();
    let mut cursor = tree.walk();
    let mut todo = vec![Step {
        node: tree.root_node(),
        owner: 0,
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
            let name = match found[step.owner].0.as_str() {
                "" => definition.name,
                outer => format!("{outer}.{}", definition.name),
            };
            // The same name again adds to the same piece.
            step.owner = *places.entry(name.clone()).or_insert_with(|| {
                found.push((name, Symbol::default()));
                found.len() - 1
            });
            step.in_shape = true;
            step.look_for_definitions = definition.container;
            step.body = None;
            if !definition.all_shape {
                // `const f = (a) => {…}` keeps its body inside its value.
                let holder = node.child_by_field_name("declarator").unwrap_or(node);
                let value = holder.child_by_field_name("value");
                step.body = [Some(node), value]
                    .into_iter()
                    .flatten()
                    .find_map(|n| n.child_by_field_name("body"))
                    .or(value)
                    .map(|body| body.id());
            }
        }
        if node.child_count() == 0 {
            let text = source[node.byte_range()].trim();
            if text.is_empty() {
                continue;
            }
            let symbol = &mut found[step.owner].1;
            if node.kind().ends_with("identifier") && !symbol.uses.contains(text) {
                symbol.uses.insert(text.to_owned());
            }
            let place = if step.in_shape {
                &mut symbol.shape
            } else {
                &mut symbol.body
            };
            place.push(text);
            continue;
        }
        // The last one added is read first, so this puts them back in order.
        let first = todo.len();
        todo.extend(node.children(&mut cursor).map(|node| Step { node, ..step }));
        todo[first..].reverse();
        todo.extend(decorators.into_iter().map(|node| Step { node, ..step }));
    }
    let outside = &found[0].1;
    if *outside == Symbol::default() {
        found.remove(0);
    }
    Some(found.into_iter().collect())
}
