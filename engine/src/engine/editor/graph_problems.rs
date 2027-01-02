//! What a graph error says to the person who has to fix it.
//!
//! `GraphError`'s own `Display` is for logs and the compiler: node ids and pin
//! slugs. The editor shows the error next to the node it is about, so the text
//! here names things as the canvas does and ends in what to do.

use super::graph_editor::{pin_type_label, GraphEditorState};
use crate::engine::node_graph::{label_of_slug, DocDescriptors, ErrorAnchor, GraphError};

/// One problem, as the error list and the Details panel show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Problem {
    /// The id of the node it is about; `None` for a problem of the whole graph.
    pub node: Option<u64>,
    pub text: String,
    pub warning: bool,
    /// The name in the file of the variable that is not there.
    pub missing: Option<String>,
}

/// A name in a sentence.
pub(super) fn quoted(name: &str) -> String {
    format!("\u{201c}{name}\u{201d}")
}

/// `text` with the straight quotes around its names curled: a message of the compiler is for
/// logs too. An apostrophe stays.
fn curled(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut is_open = false;
    let mut letters = text.chars().peekable();
    let mut before = ' ';
    while let Some(letter) = letters.next() {
        let after = letters.peek().is_some_and(|it| it.is_alphanumeric());
        let shown = match letter {
            '\'' if is_open && !after => '\u{201d}',
            '\'' if !is_open && !before.is_alphanumeric() => '\u{201c}',
            _ => letter,
        };
        is_open = match shown {
            '\u{201c}' => true,
            '\u{201d}' => false,
            _ => is_open,
        };
        before = letter;
        out.push(shown);
    }
    out
}

/// The node an anchor belongs to. A wire belongs to the node it arrives at.
pub(super) fn anchor_node(anchor: &ErrorAnchor) -> Option<u64> {
    match anchor {
        ErrorAnchor::Node(id) => Some(*id),
        ErrorAnchor::Pin { node, .. } | ErrorAnchor::GhostPin { node, .. } => Some(*node),
        ErrorAnchor::Edge(edge) => Some(edge.to_node),
        ErrorAnchor::Document => None,
    }
}

/// Every problem of the document, in the order F8 walks them.
pub(super) fn problems(state: &GraphEditorState, docd: &DocDescriptors) -> Vec<Problem> {
    let graph = state.errors.iter().chain(&state.ref_errors);
    graph
        .map(|e| Problem {
            node: anchor_node(&e.anchor()),
            text: explain(e, docd),
            warning: false,
            missing: match e {
                GraphError::UnknownVariable { slug, .. } if !slug.is_empty() => Some(slug.clone()),
                _ => None,
            },
        })
        .chain(state.domain_errors.iter().map(|e| Problem {
            node: e.node,
            text: plain_message(&e.message),
            warning: e.warning,
            missing: None,
        }))
        .collect()
}

/// The file and the message of a graph inside this one: "state 'Loco': in
/// 'graphs/loco.animgraph': state 'Run' names no clip". The innermost, when
/// one is inside another.
fn nested(message: &str) -> Option<(&str, &str)> {
    let at = message.rfind("': in '")?;
    message[at + "': in '".len()..].split_once("': ")
}

/// The property a compiler message is about: `clip` in "(property `clip`)".
/// None for a message about a graph inside this one: the row is not here.
pub(super) fn property_of(message: &str) -> Option<&str> {
    if nested(message).is_some() {
        return None;
    }
    let (_, rest) = message.split_once(" (property `")?;
    rest.split('`').next()
}

/// A message of the animation compiler as shown next to its node, whose name
/// it leaves out: "play-once slot 'Slot 5' names no trigger (property
/// `trigger`)" is "No trigger is set." The property is the name in the file;
/// the row on the node has its own.
pub(super) fn plain_message(message: &str) -> String {
    curled(&unquoted_message(message))
}

/// [`plain_message`] with the quotes of the compiler, by which it is taken apart.
fn unquoted_message(message: &str) -> String {
    if let Some((file, inner)) = nested(message) {
        let node = inner.split_once("' names no ").map(|(node, _)| node);
        let node = node.map_or(String::new(), |node| format!(", {node}'"));
        return format!("In {file}{node}: {}", unquoted_message(inner));
    }
    let mut text = message.to_string();
    while let Some(start) = text.find(" (property `") {
        let Some(len) = text[start..].find(')') else {
            break;
        };
        text.replace_range(start..=start + len, "");
    }
    let Some((_, what)) = text.split_once("' names no ") else {
        return text;
    };
    let what = what.split(" and has no").next().unwrap_or(what);
    let what = what.trim_end_matches(',');
    let is = if what == "bones" { "are" } else { "is" };
    format!("No {what} {is} set.")
}

/// [`plain_message`] where the node is not in sight: its name comes first, as
/// the canvas has it.
pub(super) fn named_message(message: &str, node: Option<&str>) -> String {
    match node {
        Some(name) => format!("{name}: {}", plain_message(message)),
        None => plain_message(message),
    }
}

/// What to do about `message`, for a view that shows nothing until it is done: "Choose a Blend
/// Space for Jump". The name of the field is that of its row.
pub(super) fn what_to_do(message: &str, node: Option<&str>) -> String {
    let missing = property_of(message).and_then(|property| match property {
        "clip" => Some("a Clip"),
        "space" => Some("a Blend Space"),
        "graph" => Some("a Graph"),
        "trigger" => Some("a Trigger"),
        _ => None,
    });
    match (missing, node, nested(message)) {
        (Some(what), Some(node), None) => format!("Choose {what} for {node}"),
        _ => named_message(message, node),
    }
}

/// `error` in plain words. The node it is about is not named: the text is
/// always shown with that node.
pub(super) fn explain(error: &GraphError, docd: &DocDescriptors) -> String {
    curled(&explained(error, docd))
}

fn explained(error: &GraphError, docd: &DocDescriptors) -> String {
    let pin = |node: u64, slug: &str, output: bool| {
        let d = docd.descriptor(node);
        d.as_ref()
            .and_then(|d| {
                if output {
                    d.output(slug)
                } else {
                    d.input(slug)
                }
            })
            .map(|p| p.label.clone())
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| slug.to_string())
    };
    let name = |node: u64| {
        docd.display_name(node)
            .unwrap_or_else(|| format!("node {node}"))
    };
    let side = |output: bool| if output { "output" } else { "input" };
    match error {
        GraphError::DuplicateNodeId(_) => {
            "Two nodes in the file have the same id. Give one of them another id in a text editor, \
             and correct the wires that lead to it. Deleting here would remove both."
                .to_string()
        }
        GraphError::UnknownNodeType { type_id, .. } => format!(
            "This version of the editor has no node of the type '{type_id}'. Delete the node, \
             or open the graph in a build that has it."
        ),
        GraphError::MissingCurve { path, .. } if path.is_empty() => {
            "No curve is chosen. Choose one in the Curve row.".to_string()
        }
        GraphError::MissingCurve { path, .. } => {
            format!("The curve '{path}' was not found. Choose another in the Curve row.")
        }
        GraphError::DanglingEdgeNode { .. } => {
            "A wire leads to a node that does not exist any more.".to_string()
        }
        GraphError::UnknownPin { pin, output, .. } => format!(
            "A wire is connected to the {} '{pin}', which this node does not have any more. \
             Delete the wire.",
            side(*output)
        ),
        GraphError::ExecOutputFanOut { edge } => format!(
            "'{}' of {} already runs another node. Add a Sequence node to run more than one.",
            pin(edge.from_node, &edge.from_pin, true),
            name(edge.from_node)
        ),
        GraphError::TypeMismatch {
            edge,
            from_ty,
            to_ty,
        } => format!(
            "'{}' needs a {}, but the wire from {} carries a {}.",
            pin(edge.to_node, &edge.to_pin, false),
            pin_type_label(to_ty),
            name(edge.from_node),
            pin_type_label(from_ty)
        ),
        GraphError::InputMultiplyConnected { node, pin: slug } => format!(
            "'{}' has more than one wire. An input takes one: delete the others.",
            pin(*node, slug, false)
        ),
        GraphError::RealmViolation {
            node_realm,
            graph_realm,
            ..
        } => format!(
            "This node only runs on {node_realm:?}, and the graph is set to {graph_realm:?}."
        ),
        GraphError::UnknownDomainPin { domain, .. } => {
            format!("This pin has the type '{domain}', which the editor does not know.")
        }
        GraphError::MissingSubgraph { path, .. } => {
            format!("The subgraph '{path}' was not found. It may have been moved or deleted.")
        }
        GraphError::SubgraphPinUnknown { pin, output, .. } => format!(
            "The subgraph has no {} '{pin}' any more. Delete the wire.",
            side(*output)
        ),
        GraphError::SubgraphCycle { chain } => format!(
            "These graphs contain each other: {}.",
            chain.join(" \u{2192} ")
        ),
        GraphError::DataCycle { nodes } => {
            let names: Vec<String> = nodes.iter().map(|n| name(*n)).collect();
            format!(
                "These nodes feed their own input, so there is no first value: {}.",
                names.join(" \u{2192} ")
            )
        }
        GraphError::UnknownVariable { slug, .. } if slug.is_empty() => {
            "No variable is chosen. Pick one in the Variable row.".to_string()
        }
        GraphError::UnknownVariable { slug, .. } => format!(
            "The variable '{}' is missing. Choose another one, or add it.",
            label_of_slug(slug)
        ),
        GraphError::InterfaceNodeInvalid { output, .. } => format!(
            "This graph has no {}s for the node to show. Declare one, or delete the node.",
            side(*output)
        ),
        GraphError::InterfacePinUnbound { pin, output } => format!(
            "The graph's {} '{pin}' is not connected to anything.",
            side(*output)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::node_graph::{Edge, GraphDoc, NodeRegistry, PinType};

    /// A mistake in a graph inside this one names the file and the node: the
    /// node on this canvas has nothing wrong.
    #[test]
    fn a_mistake_in_a_nested_graph_names_its_file() {
        let inner = "state 'Run' names no clip (property `clip`), nested graph (property \
                     `graph`) or blend space (property `space`), and has no blend tree";
        let message = format!("state 'Loco': in 'graphs/loco.animgraph': {inner}");
        assert_eq!(property_of(inner), Some("clip"));
        assert_eq!(property_of(&message), None);
        let text = plain_message(&message);
        assert!(
            text.starts_with("In graphs/loco.animgraph, state \u{201c}Run\u{201d}: No clip"),
            "{text}"
        );
        assert_eq!(
            plain_message("state 'A': in 'a.animgraph': the rule has no result"),
            "In a.animgraph: the rule has no result"
        );
    }

    #[test]
    fn an_error_names_what_the_canvas_shows() {
        let mut registry = NodeRegistry::new();
        crate::engine::node_graph::register_std_nodes(&mut registry).unwrap();
        crate::engine::node_graph::register_std_events(&mut registry).unwrap();
        let node = |id: u64, type_id: &str| crate::engine::node_graph::NodeInst {
            id,
            type_id: type_id.to_string(),
            type_version: 1,
            position: [0.0, 0.0],
            properties: Default::default(),
            subgraph: None,
            tint: None,
            title: None,
        };
        let doc = GraphDoc {
            nodes: vec![node(1, "event_tick"), node(2, "print")],
            ..Default::default()
        };
        let docd = DocDescriptors::new(&doc, &registry);
        let text = explain(
            &GraphError::TypeMismatch {
                edge: Edge {
                    from_node: 1,
                    from_pin: "dt".into(),
                    to_node: 2,
                    to_pin: "text".into(),
                },
                from_ty: PinType::Float,
                to_ty: PinType::String,
            },
            &docd,
        );
        assert_eq!(
            text,
            "\u{201c}Text\u{201d} needs a String, but the wire from Tick carries a Float."
        );
    }

    #[test]
    fn a_compiler_message_says_what_is_missing() {
        for (message, shown) in [
            (
                "clip 'Walk' names no clip (property `clip`)",
                "No clip is set.",
            ),
            (
                "state 'Idle' names no clip (property `clip`), nested graph (property `graph`) \
                 or blend space (property `space`), and has no blend tree",
                "No clip, nested graph or blend space is set.",
            ),
            (
                "layer 'Upper' names no bones (property `bones`: comma-separated mask roots)",
                "No bones are set.",
            ),
            ("no Output Pose", "no Output Pose"),
        ] {
            assert_eq!(plain_message(message), shown);
        }
        assert_eq!(property_of("x (property `clip`: y)"), Some("clip"));
        assert_eq!(property_of("no Output Pose"), None);
        let space = "state 'Jump' names no blend space (property `space`)";
        let told = what_to_do(space, Some("Jump"));
        assert_eq!(told, "Choose a Blend Space for Jump");
        let bones = "layer 'Upper' names no bones (property `bones`)";
        assert_eq!(what_to_do(bones, Some("Upper")), "Upper: No bones are set.");
    }

    /// `property_of` and `plain_message` read the compiler's text. Its real
    /// messages, so that new words there fail here and not on the canvas.
    #[test]
    fn the_real_compiler_still_words_it_this_way() {
        use crate::engine::editor::graph_editor::GraphDomain;
        let key = "graphs/locomotion_demo.animgraph";
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../content/graphs/locomotion_demo.animgraph"
        );
        let doc = crate::engine::node_graph::load_graph(std::path::Path::new(file)).unwrap();
        for (title, property, shown) in [
            ("Idle", "clip", "No clip is set."),
            ("Upper idle", "clip", "No clip is set."),
            ("Upper body", "bones", "No bones are set."),
            ("Upper body", "weight_param", "No weight parameter is set."),
            ("foot_l", "bones", "No bones are set."),
            ("foot_l", "weight_param", "No weight parameter is set."),
        ] {
            let mut doc = doc.clone();
            let node = doc
                .nodes
                .iter_mut()
                .find(|n| n.title.as_deref() == Some(title))
                .unwrap();
            node.properties.remove(property).unwrap();
            let id = node.id;
            let report = GraphDomain::Animation.compile_report(&doc, key);
            let error = report.errors.iter().find(|e| !e.warning).unwrap();
            assert_eq!(error.node, Some(id), "{}", error.message);
            assert_eq!(property_of(&error.message), Some(property));
            assert_eq!(plain_message(&error.message), shown);
        }
    }

    #[test]
    fn quotes_are_curled_and_apostrophes_stay() {
        assert_eq!(
            curled("'Text' of 'a.graph' can't"),
            "\u{201c}Text\u{201d} of \u{201c}a.graph\u{201d} can't"
        );
        assert_eq!(curled("The graph's output"), "The graph's output");
    }

    #[test]
    fn an_empty_reference_says_what_to_pick() {
        let (doc, registry) = (GraphDoc::default(), NodeRegistry::new());
        let docd = DocDescriptors::new(&doc, &registry);
        let curve = GraphError::MissingCurve {
            node: 1,
            path: String::new(),
        };
        assert!(explain(&curve, &docd).starts_with("No curve is chosen."));
        let variable = GraphError::UnknownVariable {
            node: 1,
            slug: String::new(),
        };
        assert!(explain(&variable, &docd).starts_with("No variable is chosen."));
    }
}
