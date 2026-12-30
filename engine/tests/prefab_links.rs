//! What a scene gets for the links that it holds: ADR 0008, decisions 8 to 14.

use std::collections::BTreeMap;
use std::io;

use rust_engine::engine::ecs::components::{EntityGuid, PointLight, Transform};
use rust_engine::engine::ecs::guid::object_by_id;
use rust_engine::engine::ecs::hierarchy::Parent;
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::physics::{Collider, ColliderShape};
use rust_engine::engine::scene::scene_serializer::{
    copy_of, serialize_subtree, spawn_scene, spawn_subtree,
};
use rust_engine::engine::scene::{
    prefab_to_binary, read_scene_with, scene_to_binary, EntityData, Prefab, ReadScene, SceneFile,
};
use rust_engine::engine::scripting::{GraphRunner, ObjectValue};
use schema::Value;
use uuid::Uuid;

/// The files of a project, by their paths.
#[derive(Clone, Default)]
struct Files(BTreeMap<String, String>);

impl Files {
    /// `entities` as the file has them, the root first.
    fn prefab(mut self, path: &str, entities: &str) -> Self {
        let text =
            format!(r#"(version: 2, name: "{path}", description: "", entities: [{entities}])"#);
        self.0.insert(path.into(), text);
        self
    }

    fn read(&self, entities: &str) -> Result<ReadScene, String> {
        read_scene_with(&engine(), scene(entities), "s.scene", &mut |path| {
            let file = self.0.get(path).map(|text| text.clone().into_bytes());
            file.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no '{path}'")))
        })
    }

    fn load(&self, entities: &str) -> Vec<EntityData> {
        let read = self.read(entities).expect(entities);
        assert_eq!(read.messages, [""; 0], "{entities}");
        read.file.entities
    }
}

fn engine() -> ComponentRegistry {
    ComponentRegistry::engine()
}

fn scene(entities: &str) -> String {
    format!(r#"(version: 2, name: "s", entities: [{entities}])"#)
}

fn id(number: u128) -> Uuid {
    Uuid::from_u128(number)
}

/// `below`: the id of its parent.
fn entity(name: &str, own: u128, below: Option<Uuid>, components: &str) -> String {
    let parent =
        below.map(|id| format!(r#"(type: "Parent", parent_name: "", parent_guid: Some("{id}")),"#));
    format!(
        r#"(name: "{name}", guid: Some("{}"), components: [{components}{}]),"#,
        id(own),
        parent.unwrap_or_default()
    )
}

fn link(name: &str, own: u128, below: Option<Uuid>, prefab: &str, overrides: &str) -> String {
    let parent =
        below.map(|id| format!(r#"parent: (parent_name: "", parent_guid: Some("{id}")),"#));
    format!(
        r#"(name: "{name}", guid: Some("{}"), prefab: "{prefab}", {} overrides: [{overrides}]),"#,
        id(own),
        parent.unwrap_or_default()
    )
}

fn at(ids: &[u128]) -> String {
    let ids: Vec<_> = ids.iter().map(|own| format!("\"{}\"", id(*own))).collect();
    format!("[{}]", ids.join(", "))
}

/// Another intensity of the light there.
fn bright(ids: &[u128], intensity: f32) -> String {
    format!(
        r#"Set(at: {}, path: [Component("PointLight"), Field("intensity")], value: {intensity:?}),"#,
        at(ids)
    )
}

fn light(intensity: f32) -> String {
    format!(r#"(type: "PointLight", intensity: {intensity:?}),"#)
}

/// The id of a part, from that of the instance.
fn part(instance: Uuid, steps: &[u128]) -> Uuid {
    let steps = steps.iter();
    steps.fold(instance, |id, step| {
        Uuid::new_v5(&id, Uuid::from_u128(*step).as_bytes())
    })
}

fn find(entities: &[EntityData], id: Uuid) -> &EntityData {
    let found = entities.iter().find(|entity| entity.id() == Some(id));
    found.unwrap_or_else(|| panic!("no {id} in {entities:#?}"))
}

fn intensity(entities: &[EntityData], id: Uuid) -> f32 {
    let light = find(entities, id).get::<PointLight>();
    light.expect("a light").intensity
}

const LAMP: &str = "lamp.prefab";
const POST: &str = "post.prefab";
const STREET: &str = "street.prefab";

/// A bulb in a lamp, two of these on a post, and one of that in a street. `on_post` and
/// `in_street` are the overrides there.
fn street(on_post: &str, in_street: &str) -> Files {
    let lamp = entity("lamp", 1, None, "") + &entity("bulb", 2, Some(id(1)), &light(10.0));
    let post = entity("post", 1, None, "")
        + &link("left", 3, Some(id(1)), LAMP, on_post)
        + &link("right", 4, Some(id(1)), LAMP, "");
    let street = entity("street", 1, None, "") + &link("post", 5, Some(id(1)), POST, in_street);
    Files::default()
        .prefab(LAMP, &lamp)
        .prefab(POST, &post)
        .prefab(STREET, &street)
}

#[test]
fn of_the_overrides_of_one_field_the_outermost_counts() {
    let load = |post: &str, inner: &str, scene: &str| {
        let all = street(post, inner).load(&link("s", 9, None, STREET, scene));
        assert_eq!(all.len(), 6);
        let bulb = |lamp: u128| intensity(&all, part(id(9), &[5, lamp, 2]));
        assert_eq!(bulb(4), 10.0, "the other one of the same prefab");
        bulb(3)
    };
    let (post, inner) = (bright(&[2], 20.0), bright(&[3, 2], 30.0));
    let scene = bright(&[5, 3, 2], 40.0);
    assert_eq!(load(&post, &inner, &scene), 40.0);
    assert_eq!(load(&post, &inner, ""), 30.0);
    assert_eq!(load(&post, "", ""), 20.0);
    assert_eq!(load("", "", ""), 10.0);

    let both = bright(&[3, 2], 1.0) + &bright(&[4, 2], 2.0);
    let all = street("", "").load(&link("s", 9, None, POST, &both));
    let bulbs = [3, 4].map(|lamp| intensity(&all, part(id(9), &[lamp, 2])));
    assert_eq!(bulbs, [1.0, 2.0]);
}

#[test]
fn each_instance_has_its_own_place_name_and_ids() {
    let files = street("", "");
    let mut two = link("one", 8, None, POST, "") + &link("", 9, Some(id(8)), POST, "");
    two = two.replacen("overrides", "position: (1.0, 2.0, 3.0), overrides", 1);
    let all = files.load(&two);
    assert_eq!(all.len(), 10);
    let one = find(&all, id(8));
    assert_eq!(one.name, "one");
    let place = one.get::<Transform>().expect("a place").position;
    assert_eq!(place.to_array(), [1.0, 2.0, 3.0]);
    let other = find(&all, id(9));
    assert_eq!(other.name, "post", "as in the prefab");
    let parent = |entity: &EntityData| entity.parent.as_ref().and_then(|it| it.guid.clone());
    assert_eq!(parent(other), Some(id(8).to_string()));
    let bulb = find(&all, part(id(9), &[4, 2]));
    assert_eq!(parent(bulb), Some(part(id(9), &[4]).to_string()));
}

#[test]
fn what_refers_to_a_part_finds_the_one_of_its_instance() {
    let runner = |to: Uuid| {
        let runner =
            r#"(type: "GraphRunner", graph: "g.graph", values: {"it": (type: "Object", id: ID)}),"#;
        runner.replace("ID", &format!("\"{to}\""))
    };
    let far = id(77);
    let button = entity("button", 1, None, &runner(part(id(3), &[2])))
        + &entity("sign", 2, Some(id(1)), &runner(far))
        + &link("lamp", 3, Some(id(1)), LAMP, "");
    let files = street("", "").prefab("button.prefab", &button);
    let instances = link("a", 8, None, "button.prefab", "")
        + &link("b", 9, None, "button.prefab", "")
        // In the scene, and in an override: an id is as the scene sees it.
        + &entity("c", 10, None, &runner(part(id(9), &[3, 2])))
        + &link("d", 11, None, "button.prefab", &format!(
            r#"Set(at: [], path: [Component("GraphRunner"), Field("values"), Key("it"), Case("Object")], value: (type: "Object", id: "{}"))"#,
            part(id(8), &[3, 2])
        ));
    let all = files.load(&instances);
    let refers = |from: Uuid| {
        let runner = find(&all, from).get::<GraphRunner>().expect("a runner");
        match &runner.values["it"] {
            ObjectValue::Object { id } => Uuid::parse_str(id).expect("an id"),
            other => panic!("{other:?}"),
        }
    };
    for instance in [id(8), id(9)] {
        assert_eq!(refers(instance), part(instance, &[3, 2]));
        assert_eq!(refers(part(instance, &[2])), far, "not of the prefab");
    }
    assert_eq!(refers(id(10)), part(id(9), &[3, 2]));
    assert_eq!(refers(id(11)), part(id(8), &[3, 2]));
}

/// The entities of the base have no step for the link that is the root.
#[test]
fn a_variant_of_a_variant_has_the_ids_of_its_base() {
    let base = |path: &str, overrides: &str, more: &str| link("", 1, None, path, overrides) + more;
    let mine = entity("mine", 6, Some(part(id(1), &[2])), "");
    let files = street("", "")
        .prefab("blue.prefab", &base(LAMP, &bright(&[2], 20.0), ""))
        .prefab(
            "dark.prefab",
            &base("blue.prefab", &bright(&[2], 1.0), &mine),
        );
    for (path, count, expected) in [
        (LAMP, 2, 10.0),
        ("blue.prefab", 2, 20.0),
        ("dark.prefab", 3, 1.0),
    ] {
        let all = files.load(&link("x", 9, None, path, ""));
        assert_eq!((all.len(), all[0].id()), (count, Some(id(9))));
        assert_eq!(intensity(&all, part(id(9), &[2])), expected, "{path}");
    }
    let all = files.load(&link("x", 9, None, "dark.prefab", ""));
    let mine = find(&all, part(id(9), &[6]));
    let parent = mine.parent.as_ref().and_then(|it| it.guid.clone());
    assert_eq!(parent, Some(part(id(9), &[2]).to_string()));
}

#[test]
fn an_instance_can_have_more_and_less_than_its_prefab() {
    let capsule =
        r#"(type: "Collider", shape: {"type": "Capsule", "half_height": 1.0, "radius": 0.5}),"#;
    let runner = r#"(type: "GraphRunner", graph: "g", values: {"a": (type: "Int", value: 1), "b": (type: "Int", value: 2)}),"#;
    let parts = entity("root", 1, None, capsule)
        + &entity("arm", 2, Some(id(1)), runner)
        + &entity("hand", 3, Some(id(2)), &light(5.0))
        + &entity("leg", 4, Some(id(1)), "");
    let files = Files::default().prefab("p", &parts);
    let load = |overrides: &str| files.load(&link("x", 9, None, "p", overrides));
    let is_there = |all: &[EntityData], own: u128| {
        let id = Some(part(id(9), &[own]));
        all.iter().any(|entity| entity.id() == id)
    };

    let all = load(&format!(
        r#"Remove(at: {}, path: []), Set(at: {}, path: [Name], value: "Bein")"#,
        at(&[2]),
        at(&[4])
    ));
    assert!(
        !is_there(&all, 2) && !is_there(&all, 3),
        "with what is below"
    );
    assert_eq!(find(&all, part(id(9), &[4])).name, "Bein");

    let all = load(&format!(
        r#"Remove(at: {hand}, path: [Component("PointLight")]),
        Add(at: {hand}, path: [Component("Collider")], value: (type: "Collider")),
        Remove(at: {arm}, path: [Component("GraphRunner"), Field("values"), Key("a"), Case("Int")]),
        Set(at: {arm}, path: [Component("GraphRunner"), Field("values"), Key("c"), Case("Int")], value: (type: "Int", value: 3)),
        Set(at: [], path: [Component("Collider"), Field("shape"), Case("Capsule"), Field("radius")], value: 3.0)"#,
        hand = at(&[3]),
        arm = at(&[2]),
    ));
    let hand = find(&all, part(id(9), &[3]));
    assert!(hand.get::<PointLight>().is_none() && hand.get::<Collider>().is_some());
    let arm = find(&all, part(id(9), &[2])).get::<GraphRunner>();
    let values: Vec<_> = arm.expect("a runner").values.into_keys().collect();
    assert_eq!(values, ["b", "c"]);
    let shape = find(&all, id(9)).get::<Collider>().expect("one").shape;
    assert!(matches!(
        shape,
        ColliderShape::Capsule {
            half_height: 1.0,
            radius: 3.0
        }
    ));
}

/// They stay in the file, and the game goes on without them.
#[test]
fn an_override_without_a_target_changes_nothing() {
    let ball = r#"(type: "Collider", shape: {"type": "Ball", "radius": 0.5}),"#;
    let files = Files::default().prefab("p", &entity("root", 1, None, ball));
    let gone = [
        bright(&[], 3.0),
        bright(&[2], 3.0),
        format!("Remove(at: {}, path: [])", at(&[2])),
        r#"Set(at: [], path: [Component("Collider"), Field("shape"), Case("Capsule"), Field("radius")], value: 3.0)"#.into(),
        r#"Set(at: [], path: [Component("Collider"), Field("former")], value: 3.0)"#.into(),
        r#"Remove(at: [], path: [Component("PointLight")])"#.into(),
        // The ball has a radius, too, and this one is of nothing known.
        r#"Set(at: [], path: [Component("Collider"), Field("shape"), Field("radius")], value: 3.0)"#.into(),
    ];
    let plain = files.load(&link("x", 9, None, "p", ""));
    for gone in gone {
        let read = files.read(&link("x", 9, None, "p", &gone)).expect("reads");
        assert_eq!(read.file.entities, plain, "{gone}");
        assert_eq!(read.messages.len(), 1, "{:?}", read.messages);
        assert!(read.messages[0].contains("1 of the changes of 'x'"));
    }
}

#[test]
fn a_prefab_that_contains_itself_is_refused_with_the_names() {
    let files = Files::default()
        .prefab(
            "a.prefab",
            &(entity("a", 1, None, "") + &link("", 2, Some(id(1)), "./b.prefab", "")),
        )
        .prefab("b.prefab", &link("", 1, None, "a.prefab", ""));
    let error = files.read(&link("x", 9, None, "b.prefab", ""));
    assert_eq!(
        error.expect_err("a circle"),
        "'b.prefab' contains 'a.prefab' contains 'b.prefab'"
    );
}

#[test]
fn where_a_prefab_is_missing_its_instance_stands_alone() {
    let below = entity("cup", 10, Some(id(9)), "");
    let files = Files::default()
        .prefab("broken", "")
        .prefab(
            "loose",
            &(entity("a", 1, None, "") + &entity("b", 2, None, "")),
        )
        .prefab("lost", &entity("a", 1, Some(id(5)), ""));
    for (path, why) in [
        ("none", "no 'none'"),
        ("broken", "'broken': "),
        ("loose", "'loose': 'b' is not below"),
        ("lost", "'lost': its first entity is not the root"),
    ] {
        let mut table = link("table", 9, None, path, &bright(&[2], 3.0));
        table = table.replacen("overrides", "position: (4.0, 0.0, 0.0), overrides", 1);
        let read = files.read(&(table + &below)).expect("reads");
        assert_eq!(read.missing.len(), 1, "{:?}", read.missing);
        assert!(read.missing[0].contains(why), "{:?}", read.missing);
        assert!(read.messages.contains(&read.missing[0]));
        let entities = read.file.entities;
        assert_eq!((entities.len(), &*entities[0].name), (2, "table"));
        let place = entities[0].get::<Transform>().expect("its own").position;
        assert_eq!(place.x, 4.0);
    }
}

/// The lamp lost its bulb, to which the variant had given a shade.
#[test]
fn what_hung_on_a_lost_part_of_a_prefab_inside_is_still_there() {
    let shade = entity("shade", 6, Some(part(id(1), &[2])), "");
    let files = Files::default()
        .prefab(LAMP, &entity("lamp", 1, None, ""))
        .prefab("v", &(link("", 1, None, LAMP, "") + &shade));
    let read = files.read(&link("x", 9, None, "v", "")).expect("reads");
    assert_eq!((read.missing.len(), read.messages.len()), (0, 1));
    let shade = find(&read.file.entities, part(id(9), &[6]));
    let parent = shade.parent.as_ref().and_then(|it| it.guid.clone());
    assert_eq!(parent, Some(id(9).to_string()));
}

/// Also what this engine does not know, as a file and in a package.
#[test]
fn a_link_comes_back_the_same_from_its_file() {
    let overrides = format!(
        r#"{}
        Set(at: [], path: [Component("Transform"), Field("scale")], value: (2.0, 2.0, 2.0)),
        Set(at: [], path: [Component("Wings"), Field("span")], value: Wide(3)),
        Set(at: [], path: [Component("PointLight"), Field("former")], value: [1, 2]),
        Set(at: {at4}, path: [Name], value: "a \"b\""),
        Add(at: [], path: [Component("Wings")], value: (type: "Wings", span: 'x')),
        Add(at: {}, path: [Component("Collider")], value: (type: "Collider")),
        Remove(at: [], path: [Component("GraphRunner"), Field("values"), Key("a b"), Case("Int")]),
        Remove(at: {}, path: []),"#,
        bright(&[3, 2], 40.0),
        at(&[2]),
        at(&[4]),
        at4 = at(&[4]),
    );
    let text = scene(&link("x", 9, Some(id(8)), "p", &overrides));
    let registry = engine();
    let mut messages = Vec::new();
    let first = SceneFile::parse(&registry, &text, &mut messages).expect("reads");
    assert_eq!(messages, [""; 0]);
    let read = first.entities[0].link.as_ref().expect("a link");
    assert_eq!(read.overrides.len(), 9);
    let once = first.to_text(&registry);
    let again = SceneFile::parse(&registry, &once, &mut messages).expect("reads");
    assert_eq!(again.entities, first.entities, "{once}");
    assert_eq!(again.to_text(&registry), once);

    let known = scene(&link("x", 9, None, "p", &bright(&[3, 2], 40.0)));
    let binary = scene_to_binary(known.as_bytes()).expect("binary");
    let read = |file: &[u8]| SceneFile::parse(&registry, file, &mut Vec::new()).expect("reads");
    assert_eq!(read(&binary).entities, read(known.as_bytes()).entities);
    let prefab = &street("", "").0[POST];
    let binary = prefab_to_binary(prefab.as_bytes()).expect("binary");
    let read = |file: &[u8]| Prefab::parse(&registry, file, &mut Vec::new()).expect("reads");
    assert_eq!(read(&binary).entities, read(prefab.as_bytes()).entities);
}

/// An older engine can read a scene that has no link.
#[test]
fn only_a_file_with_a_link_has_version_2() {
    let mut scene = SceneFile {
        name: "s".into(),
        entities: vec![EntityData::new("e").with_id(id(1))],
    };
    let registry = engine();
    assert!(scene.to_text(&registry).contains("version: 1,"));
    scene.entities[0].link = Some(Default::default());
    assert!(scene.to_text(&registry).contains("version: 2,"));
}

#[test]
fn an_override_that_makes_no_sense_is_refused() {
    let files = street("", "");
    let twice = bright(&[2], 1.0) + &bright(&[2], 2.0);
    let steps = r#", Key("x")"#.repeat(100_000);
    let deep = format!(r#"Remove(at: [], path: [Component("a"){steps}])"#);
    for (wrong, why) in [
        (twice.as_str(), "two changes of one thing"),
        (r#"Set(at: ["x"], path: [Name], value: "a")"#, "no id"),
        (r#"Set(at: [], path: [], value: 1)"#, "'Set' cannot"),
        (r#"Put(at: [], path: [Name], value: 1)"#, "'Put' cannot"),
        (r#"Remove(at: [], path: [Name])"#, "'Remove' cannot"),
        (
            r#"Remove(at: [], path: [Field("a")])"#,
            "a path starts with",
        ),
        (
            r#"Remove(at: [], path: [Component("a"), Index("1")])"#,
            "no step",
        ),
        (
            r#"Add(at: [], path: [Component("a")], value: (type: "b"))"#,
            "no 'a'",
        ),
        (r#"Remove(at: [], path: [Component])"#, "a path starts with"),
        (
            r#"Remove(at: [], path: [Component("a"), Field])"#,
            "'Field' is no step",
        ),
        (
            r#"Remove(at: [], path: [Component("Parent")])"#,
            "its parent",
        ),
        // The link says that itself.
        (r#"Set(at: [], path: [Name], value: "a")"#, "its own"),
        (
            r#"Remove(at: [], path: [Component("Transform")])"#,
            "its own",
        ),
        (r#"Remove(at: [], path: [])"#, "its own"),
        (
            r#"Set(at: ["00000000-0000-0000-0000-000000000002"], path: [Name, Field("x")], value: "a")"#,
            "nothing in it",
        ),
        (
            r#"Set(at: [], path: [Component("Transform"), Field("position")], value: (1.0, 0.0, 0.0))"#,
            "its own",
        ),
        (
            r#"Remove(at: [], path: [Component("GraphRunner"), Field("values"), Key("a")])"#,
            "what it is of",
        ),
        (
            r#"Set(at: [], path: [Component("GraphRunner"), Field("values"), Key("a"), Case("Int")], value: (type: "Bool", value: true))"#,
            "no 'Int'",
        ),
        (
            r#"Remove(at: [], path: [Component("Collider"), Field("shape"), Case("Ball")])"#,
            "only after a key",
        ),
        (&deep, "more than 64 steps"),
    ] {
        let error = files.read(&link("x", 9, None, LAMP, wrong));
        let error = error.expect_err(wrong);
        assert!(error.contains(why) && error.starts_with("line"), "{error}");
    }
}

/// It lost the arm, or all of it: what the scene had put there is below the instance, and
/// names the arm in the file.
#[test]
fn what_hung_on_a_lost_part_is_below_its_instance() {
    let arm = part(id(9), &[2]);
    let instance = format!(
        r#"parent_guid: Some("{arm}"), parent_instance: Some("{}")"#,
        id(9)
    );
    let sign = entity("sign", 10, Some(arm), "");
    let sign = sign.replace(&format!(r#"parent_guid: Some("{arm}")"#), &instance);
    let text = link("lamp", 9, None, LAMP, "") + &sign;
    let arm_and_root = entity("lamp", 1, None, "") + &entity("arm", 2, Some(id(1)), "");
    let whole = Files::default().prefab(LAMP, &arm_and_root);
    let less = Files::default().prefab(LAMP, &entity("lamp", 1, None, ""));
    let registry = engine();
    for (files, above) in [(whole, arm), (less, id(9)), (Files::default(), id(9))] {
        let read = files.read(&text).expect("reads");
        let data = find(&read.file.entities, id(10)).clone();
        let mut world = hecs::World::new();
        let loaded = spawn_scene(&registry, &mut world, read);
        assert!(loaded.has_links);
        assert_eq!(loaded.roots.len(), 1);
        let the_one = |id| object_by_id(&world, &EntityGuid(id)).expect("there");
        let parent = world.get::<&Parent>(the_one(id(10))).map(|it| it.0);
        assert_eq!(parent, Ok(the_one(above)));

        // As Play, a delete that is undone, and a copy have it.
        let mut all = serialize_subtree(&registry, &world, loaded.roots[0]);
        let sign = all.iter().find(|it| it.id() == Some(id(10)));
        let parent = sign.and_then(|it| it.parent.clone()).expect("one");
        assert_eq!(parent.guid, Some(arm.to_string()));
        if above != arm {
            assert_eq!(Some(parent), data.parent);
        }
        // Somebody can write an id in capitals.
        for parent in all.iter_mut().filter_map(|it| it.parent.as_mut()) {
            for id in [&mut parent.guid, &mut parent.instance]
                .into_iter()
                .flatten()
            {
                *id = id.to_uppercase();
            }
        }
        let copy = copy_of(&registry, std::slice::from_ref(&all), Default::default()).remove(0);
        for entities in [all, copy] {
            let mut world = hecs::World::new();
            spawn_subtree(&registry, &mut world, &entities).expect("a root");
            let roots = world.query::<()>().without::<&Parent>().iter().len();
            assert_eq!(roots, 1, "{entities:?}");
        }
    }
}

/// Of a prefab in a prefab, too, and there is no trace of it in the scene.
#[test]
fn what_hung_on_a_lost_part_inside_is_below_the_instance_there() {
    let post = link("left", 3, Some(id(1)), LAMP, "")
        + &entity("shade", 6, Some(part(id(3), &[2])), "").replace(
            r#"")),"#,
            &format!(r#""), parent_instance: Some("{}")),"#, id(3)),
        );
    let files = Files::default()
        .prefab(LAMP, &entity("lamp", 1, None, ""))
        .prefab(POST, &(entity("post", 1, None, "") + &post));
    let read = files.read(&link("x", 9, None, POST, "")).expect("reads");
    let shade = find(&read.file.entities, part(id(9), &[6]));
    let parent = shade.parent.as_ref().and_then(|it| it.guid.clone());
    assert_eq!(parent, Some(part(id(9), &[3]).to_string()));
}

/// A number that somebody set is not for the object that has the name now.
#[test]
fn an_entry_that_is_of_something_else_now_is_left_alone() {
    let door = id(77).to_string();
    let runner = format!(
        r#"(type: "GraphRunner", graph: "g", values: {{"a": (type: "Object", id: "{door}")}}),"#
    );
    let files = Files::default().prefab("p", &entity("root", 1, None, &runner));
    let path = r#"path: [Component("GraphRunner"), Field("values"), Key("a"), Case("Int")]"#;
    let inside = path.replace(r#"Case("Int")"#, r#"Field("id")"#);
    for change in [
        format!("Remove(at: [], {path})"),
        format!(r#"Set(at: [], {path}, value: (type: "Int", value: 3))"#),
        format!("Remove(at: [], {inside})"),
    ] {
        let read = files
            .read(&link("x", 9, None, "p", &change))
            .expect("reads");
        assert_eq!(read.messages.len(), 1, "{:?}", read.messages);
        let runner = read.file.entities[0].get::<GraphRunner>().expect("one");
        let expected = ObjectValue::Object { id: door.clone() };
        assert_eq!(runner.values["a"], expected);
    }
}

/// The scene has an instance of the same prefab with the id that the inner one has in its
/// file.
#[test]
fn what_refers_to_a_part_that_was_taken_out_finds_no_other_one() {
    let runner = format!(
        r#"(type: "GraphRunner", graph: "g", values: {{"a": (type: "Object", id: "{}")}}),"#,
        id(2)
    );
    let base = entity("base", 1, None, &runner) + &entity("part", 2, Some(id(1)), "");
    let without = format!("Remove(at: {}, path: [])", at(&[2]));
    let files = Files::default()
        .prefab("base", &base)
        .prefab("variant", &link("", 5, None, "base", &without));
    let all = files.load(&(link("x", 9, None, "variant", "") + &link("y", 5, None, "base", "")));
    assert_eq!(all.len(), 3);
    let runner = find(&all, id(9)).get::<GraphRunner>().expect("one");
    let expected = ObjectValue::Object {
        id: part(id(9), &[2]).to_string(),
    };
    assert_eq!(runner.values["a"], expected);
}

/// The whole first, and then what is in it. What the instance added stays when the prefab
/// gets one, too.
#[test]
fn the_order_of_the_overrides_does_not_matter() {
    let one = r#"Add(at: [], path: [Component("PointLight")], value: (type: "PointLight", intensity: 5.0, radius: 7.0)),"#;
    let changes = [one.to_string(), bright(&[], 9.0)];
    for (base, order) in [("", [0, 1]), ("", [1, 0]), (&light(1.0), [1, 0])] {
        let files = Files::default().prefab("p", &entity("root", 1, None, base));
        let overrides = order.map(|at| &*changes[at]).concat();
        let all = files.load(&link("x", 9, None, "p", &overrides));
        let light = all[0].get::<PointLight>().expect("a light");
        assert_eq!((light.intensity, light.radius), (9.0, 7.0));
    }

    // Two kinds for one name: whichever is there, or the first that comes.
    let path = |kind: &str| {
        format!(r#"path: [Component("GraphRunner"), Field("values"), Key("a"), Case("{kind}")]"#)
    };
    let set = |kind: &str, value: &str| {
        let path = path(kind);
        format!(r#"Set(at: [], {path}, value: (type: "{kind}", value: {value})),"#)
    };
    let (int, float) = (set("Int", "3"), set("Float", "2.0"));
    let no_int = format!("Remove(at: [], {}),", path("Int"));
    for (there, one, other, expected) in [
        ("", &int, &float, Some(ObjectValue::Float { value: 2.0 })),
        (
            r#""a": (type: "Int", value: 1)"#,
            &int,
            &float,
            Some(ObjectValue::Int { value: 3 }),
        ),
        (r#""a": (type: "Int", value: 1)"#, &no_int, &float, None),
    ] {
        let runner = format!(r#"(type: "GraphRunner", graph: "g", values: {{{there}}}),"#);
        let files = Files::default().prefab("p", &entity("root", 1, None, &runner));
        for overrides in [format!("{one}{other}"), format!("{other}{one}")] {
            let read = files.read(&link("x", 9, None, "p", &overrides));
            let read = read.expect("reads").file.entities;
            let runner = read[0].get::<GraphRunner>().expect("one");
            assert_eq!(runner.values.get("a").cloned(), expected);
        }
    }

    // A part and what is below it.
    let parts = entity("root", 1, None, "") + &entity("arm", 2, Some(id(1)), "");
    let files = Files::default().prefab("p", &(parts + &entity("hand", 3, Some(id(2)), "")));
    for order in [[2, 3], [3, 2]] {
        let gone = order.map(|own| format!("Remove(at: {}, path: []),", at(&[own])));
        assert_eq!(
            files.load(&link("x", 9, None, "p", &gone.concat())).len(),
            1
        );
    }
}

/// It has the child that the variant took out, by hand: an override of it would be of
/// both, and what refers to the one that is gone would find the other.
#[test]
fn a_part_with_the_id_of_one_from_the_prefab_inside_is_refused() {
    let base = entity("base", 1, None, "") + &entity("part", 2, Some(id(1)), "");
    let without = format!("Remove(at: {}, path: [])", at(&[2]));
    for overrides in ["", &without] {
        let variant = link("", 5, None, "base", overrides) + &entity("mine", 2, Some(id(5)), "");
        let files = Files::default()
            .prefab("base", &base)
            .prefab("variant", &variant);
        let read = files
            .read(&link("x", 9, None, "variant", ""))
            .expect("reads");
        assert!(
            read.missing[0].contains("has the id of a part"),
            "{:?}",
            read.missing
        );
    }
}

/// In the file the name was enough, and each instance has another one.
#[test]
fn a_child_that_names_its_parent_is_below_it_in_each_instance() {
    let child = entity(
        "child",
        2,
        None,
        r#"(type: "Parent", parent_name: "root"),"#,
    );
    let files = Files::default().prefab("p", &(entity("root", 1, None, "") + &child));
    let all = files.load(&(link("x", 8, None, "p", "") + &link("y", 9, None, "p", "")));
    for instance in [id(8), id(9)] {
        let child = find(&all, part(instance, &[2]));
        let parent = child.parent.as_ref().and_then(|it| it.guid.clone());
        assert_eq!(parent, Some(instance.to_string()));
    }
}

/// Its id would come from its place, and be another one's after the next edit.
#[test]
fn a_prefab_with_a_part_without_an_id_is_refused() {
    let root = entity("root", 1, None, "");
    let loose = r#"(name: "child", components: [])"#;
    let both =
        r#"(name: "p", description: "", template: (name: "a", components: []), entities: [])"#;
    for (entities, why) in [
        (format!("{root}{loose}"), "'child' has no id of its own"),
        (format!("{root}{root}"), "'root' has no id of its own"),
    ] {
        let read = Files::default().prefab("p", &entities);
        let read = read.read(&link("x", 9, None, "p", "")).expect("reads");
        assert!(read.missing[0].contains(why), "{:?}", read.missing);
    }
    let error = Prefab::parse(&engine(), both, &mut Vec::new());
    assert!(error.is_err_and(|error| error.contains("'template' or 'entities'")));
}

#[test]
fn prefabs_that_would_fill_the_memory_are_refused() {
    let chain = |count: usize, links: u128, scene: &str| {
        let mut files = Files::default().prefab("0", &entity("e", 1, None, ""));
        for number in 1..=count {
            let below = (number - 1).to_string();
            let inside = (0..links).map(|own| link("", own + 2, Some(id(1)), &below, ""));
            let entities = entity("e", 1, None, "") + &inside.collect::<String>();
            files = files.prefab(&number.to_string(), &entities);
        }
        files.read(&(scene.to_string() + &link("x", 9, None, &count.to_string(), "")))
    };
    assert_eq!(chain(63, 1, "").expect("reads").file.entities.len(), 64);
    // Those inside were read before.
    let each = (0..64).map(|number: u128| link("y", 100 + number, None, &number.to_string(), ""));
    for scene in ["", &each.collect::<String>()] {
        let error = chain(64, 1, scene).expect_err("too deep");
        assert!(error.contains("more than 64 prefabs"), "{error}");
    }
    let error = chain(40, 2, "").expect_err("too many");
    assert!(error.contains("more than 1000000 entities"), "{error}");

    // Each takes out what makes the one inside big, and few are left at the end.
    let two = entity("a", 2, Some(id(1)), "") + &entity("b", 3, Some(id(1)), "");
    let mut files = Files::default().prefab("0", &(entity("e", 1, None, "") + &two));
    for number in 1..=40 {
        let below = (number - 1).to_string();
        let none = [2, 3].map(|own| format!("Remove(at: {}, path: []),", at(&[own])));
        let two = [2, 3].map(|own| link("", own, Some(id(1)), &below, &none.concat()));
        files = files.prefab(
            &number.to_string(),
            &(entity("e", 1, None, "") + &two.concat()),
        );
    }
    let error = files.read(&link("x", 9, None, "40", ""));
    let error = error.expect_err("too many");
    assert!(error.contains("more than 1000000 entities"), "{error}");
}

#[test]
fn a_prefab_from_before_version_2_is_a_tree_of_one() {
    let text = r#"(name: "p", description: "", template: (name: "Old", components: []))"#;
    let mut files = Files::default();
    files.0.insert("p".into(), text.into());
    let all = files.load(&link("", 9, None, "p", ""));
    assert_eq!((all.len(), &*all[0].name), (1, "Old"));
    assert_eq!(all[0].component("Transform"), None::<&Value>);
}
