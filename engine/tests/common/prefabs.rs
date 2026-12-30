//! The text of scenes and prefabs with links, for tests.
#![allow(dead_code)]

use rust_engine::engine::ecs::ComponentRegistry;
use uuid::Uuid;

pub fn engine() -> ComponentRegistry {
    ComponentRegistry::engine()
}

pub fn scene(entities: &str) -> String {
    format!(r#"(version: 2, name: "s", entities: [{entities}])"#)
}

/// `entities` as the file has them, the root first.
pub fn prefab(name: &str, entities: &str) -> String {
    format!(r#"(version: 2, name: "{name}", description: "", entities: [{entities}])"#)
}

pub fn id(number: u128) -> Uuid {
    Uuid::from_u128(number)
}

/// `below`: the id of its parent.
pub fn entity(name: &str, own: u128, below: Option<Uuid>, components: &str) -> String {
    let parent =
        below.map(|id| format!(r#"(type: "Parent", parent_name: "", parent_guid: Some("{id}")),"#));
    format!(
        r#"(name: "{name}", guid: Some("{}"), components: [{components}{}]),"#,
        id(own),
        parent.unwrap_or_default()
    )
}

pub fn link(name: &str, own: u128, below: Option<Uuid>, prefab: &str, overrides: &str) -> String {
    let parent =
        below.map(|id| format!(r#"parent: (parent_name: "", parent_guid: Some("{id}")),"#));
    format!(
        r#"(name: "{name}", guid: Some("{}"), prefab: "{prefab}", {} overrides: [{overrides}]),"#,
        id(own),
        parent.unwrap_or_default()
    )
}

pub fn at(ids: &[u128]) -> String {
    let ids: Vec<_> = ids.iter().map(|own| format!("\"{}\"", id(*own))).collect();
    format!("[{}]", ids.join(", "))
}

/// Another intensity of the light there.
pub fn bright(ids: &[u128], intensity: f32) -> String {
    format!(
        r#"Set(at: {}, path: [Component("PointLight"), Field("intensity")], value: {intensity:?}),"#,
        at(ids)
    )
}

pub fn light(intensity: f32) -> String {
    format!(r#"(type: "PointLight", intensity: {intensity:?}),"#)
}

/// The id of a part, from that of the instance.
pub fn part(instance: Uuid, steps: &[u128]) -> Uuid {
    let steps = steps.iter();
    steps.fold(instance, |id, step| {
        Uuid::new_v5(&id, Uuid::from_u128(*step).as_bytes())
    })
}
