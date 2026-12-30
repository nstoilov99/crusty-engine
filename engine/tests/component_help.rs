//! What the editor shows on F1 comes from the doc comments of the components: none may
//! be missing, and none is for programmers.

use rust_engine::engine::ecs::registry::ComponentRegistry;
use schema::{Field, Kind, Shape, Type};

/// The editor shows the text as it is: a mark of Rustdoc would be in it.
fn is_wrong(help: &str) -> bool {
    help.is_empty() || help.contains(['`', '[', '*'])
}

/// Adds what has no help text for the editor below `at`.
fn missing_in(fields: &[Field], at: &str, all: &mut Vec<String>) {
    for field in fields
        .iter()
        .filter(|field| !field.flags.iter().any(|flag| flag == "hidden"))
    {
        let at = format!("{at}.{}", field.key);
        if is_wrong(&field.help) {
            all.push(at.clone());
        }
        missing_in_kind(&field.kind, &at, all);
    }
}

fn missing_in_kind(kind: &Kind, at: &str, all: &mut Vec<String>) {
    match kind {
        Kind::Optional(inner) | Kind::List(inner) | Kind::Array(inner, _) | Kind::Map(inner) => {
            missing_in_kind(inner, at, all);
        }
        Kind::Type(ty) => missing_in_type(ty, at, all),
        _ => {}
    }
}

fn missing_in_type(ty: &Type, at: &str, all: &mut Vec<String>) {
    match &ty.shape {
        Shape::Struct(fields) => missing_in(fields, at, all),
        Shape::Choice(choice) => {
            for case in &choice.cases {
                let at = format!("{at}/{}", case.key);
                if is_wrong(&case.help) {
                    all.push(at.clone());
                }
                missing_in(&case.fields, &at, all);
            }
        }
    }
}

#[test]
fn each_component_and_field_has_a_help_text() {
    let mut all = Vec::new();
    for component in ComponentRegistry::engine().iter() {
        let key = &component.ty.key;
        if is_wrong(&component.ty.help) {
            all.push(key.to_string());
        }
        missing_in_type(component.ty, key, &mut all);
    }
    assert!(
        all.is_empty(),
        "These need a doc comment without marks such as ` or [, because the editor shows it on F1:\n{}",
        all.join("\n")
    );
}
