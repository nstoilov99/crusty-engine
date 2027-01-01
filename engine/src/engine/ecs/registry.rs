//! Every type of component that a scene can hold: its description, and how to
//! read, insert and remove it without knowing its Rust type (ADR 0008).

use std::any::TypeId;
use std::sync::Arc;

use hecs::{Entity, EntityBuilder, World};
use schema::{Components, Field, Fields, Kept, Kind, Name, Schema, Shape, Type, Value};

use super::components::*;
use crate::engine::animation::graph::AnimGraphRunner;
use crate::engine::audio::{AudioEmitter, AudioListener};
use crate::engine::physics::{Collider, RigidBody, StaticCollision};
use crate::engine::scripting::{ClawScript, GraphRunner};

/// Under this key a file has the parent of an entity, among its components.
pub const PARENT_KEY: &str = "Parent";

/// The field of a component in a file that has its key.
pub const TYPE_FIELD: &str = "type";

/// One type of component.
pub struct ComponentType {
    /// Its key is the `type` in a scene file.
    pub ty: &'static Arc<Type>,
    /// Where its fields are in this build, in the order of the description.
    pub offsets: &'static [usize],
    id: TypeId,
    has: fn(&World, Entity) -> bool,
    read: fn(&World, Entity) -> Option<Value>,
    live: fn(&World, Entity) -> Option<Fields>,
    build: fn(&Value, &mut Kept, &mut EntityBuilder) -> bool,
    insert: fn(&Value, &mut Kept, &mut World, Entity) -> bool,
    remove: fn(&mut World, Entity),
}

impl ComponentType {
    fn of<T: Schema + Send + Sync + 'static>() -> Self {
        Self {
            ty: T::describe(),
            offsets: T::offsets(),
            id: TypeId::of::<T>(),
            has: |world, entity| world.satisfies::<&T>(entity).unwrap_or(false),
            read: |world, entity| Some(world.get::<&T>(entity).ok()?.to_value()),
            live: |world, entity| Some(world.get::<&T>(entity).ok()?.live()),
            build: |value, kept, builder| {
                let read = T::from_value(value, kept);
                read.map(|component| builder.add(component)).is_some()
            },
            insert: |value, kept, world, entity| {
                let Some(mut new) = T::from_value(value, kept) else {
                    return false;
                };
                if let Ok(mut old) = world.get::<&mut T>(entity) {
                    new.swap_state(&mut old);
                    *old = new;
                    return true;
                }
                world.insert_one(entity, new).is_ok()
            },
            remove: |world, entity| {
                let _ = world.remove_one::<T>(entity);
            },
        }
    }

    pub fn is<T: 'static>(&self) -> bool {
        self.id == TypeId::of::<T>()
    }

    /// Only the fields this build understands, for copying values to another component.
    pub(crate) fn read_known(&self, world: &World, entity: Entity) -> Option<Value> {
        (self.read)(world, entity)
    }

    /// The one of `entity`, with what its file says that Rust has no place for.
    pub fn read(&self, world: &World, entity: Entity) -> Option<Value> {
        let mut value = self.read_known(world, entity)?;
        KeptData::put_back(world, entity, &self.ty.key, &mut value);
        Some(value)
    }

    /// What the `transient` fields of the one of `entity` have now, which
    /// [`read`](Self::read) leaves out.
    pub fn live(&self, world: &World, entity: Entity) -> Option<Fields> {
        (self.live)(world, entity)
    }

    /// Gives `entity` this value, in place of the one that it has. `false` if it
    /// cannot have it: then nothing changed. What the component has beside its value,
    /// such as a handle, stays.
    pub fn insert(&self, world: &mut World, entity: Entity, value: &Value) -> bool {
        let mut kept = Kept::default();
        if !(self.insert)(value, &mut kept, world, entity) {
            return false;
        }
        if !kept.is_empty() && world.get::<&KeptData>(entity).is_err() {
            let _ = world.insert_one(entity, KeptData::default());
        }
        if let Ok(mut data) = world.get::<&mut KeptData>(entity) {
            data.forget(&self.ty.key);
            data.keep(&self.ty.key, kept);
        }
        true
    }

    /// Whether `entity` has it.
    pub fn is_in(&self, world: &World, entity: Entity) -> bool {
        (self.has)(world, entity)
    }

    /// Whether `entity` has one in its file with a value that the type refuses. It is
    /// kept, and there is no component.
    pub fn is_refused(&self, world: &World, entity: Entity) -> bool {
        let kept = world.get::<&KeptData>(entity);
        kept.is_ok_and(|kept| kept.whole.iter().any(|(key, _)| *key == self.ty.key))
            && (self.read)(world, entity).is_none()
    }

    /// Whether a component can have this value.
    pub fn takes(&self, value: &Value) -> bool {
        value.field(TYPE_FIELD).is_none()
            && self.ty.is_of(value)
            && (self.build)(value, &mut Kept::default(), &mut EntityBuilder::new())
    }

    /// The fields in which `value` says something that this build cannot use: none of
    /// them if it uses all of it. `None` if the type refuses the value as a whole.
    pub fn unknown_in(&self, value: &Value) -> Option<Vec<Name>> {
        let mut kept = Kept::default();
        if !(self.build)(value, &mut kept, &mut EntityBuilder::new()) {
            return None;
        }
        let mut fields: Vec<_> = kept.fields().cloned().collect();
        fields.dedup();
        Some(fields)
    }

    pub fn remove(&self, world: &mut World, entity: Entity) {
        (self.remove)(world, entity);
        if let Ok(mut data) = world.get::<&mut KeptData>(entity) {
            data.forget(&self.ty.key);
        }
    }
}

/// What the file of an entity says that this build does not know. It is written
/// back when the entity is saved or copied.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeptData {
    /// Of components that are known, by their key.
    parts: Vec<(Name, Kept)>,
    /// Whole components: those that nobody knows, and those that are known but whose
    /// type refused the value.
    whole: Vec<(Name, Value)>,
    fields: UnknownFields,
}

/// What the file of an entity says beside its components that this build does not know, as
/// source text.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UnknownFields {
    pub entity: Fields,
    /// Of what it says about its parent.
    pub parent: Fields,
}

impl UnknownFields {
    pub fn is_empty(&self) -> bool {
        self.entity.is_empty() && self.parent.is_empty()
    }

    /// Those of `entity`.
    pub fn of(world: &World, entity: Entity) -> Self {
        let kept = world.get::<&KeptData>(entity);
        kept.map_or_else(|_| Self::default(), |kept| kept.fields.clone())
    }

    /// Gives them to `entity`, in place of its own.
    pub fn insert(self, world: &mut World, entity: Entity) {
        let kept = world.remove_one::<KeptData>(entity);
        let mut kept = kept.unwrap_or_default();
        kept.fields = self;
        if !kept.is_empty() {
            let _ = world.insert_one(entity, kept);
        }
    }
}

impl KeptData {
    /// Restore the parts of this entity's component that a Rust value cannot carry.
    pub(crate) fn put_back(world: &World, entity: Entity, key: &str, value: &mut Value) {
        if let Ok(data) = world.get::<&Self>(entity) {
            if let Some(kept) = data.of(key) {
                kept.put_back(value);
            }
        }
    }

    fn of(&self, component: &str) -> Option<&Kept> {
        let mut parts = self.parts.iter();
        parts
            .find(|(key, _)| key == component)
            .map(|(_, kept)| kept)
    }

    fn keep(&mut self, component: &Name, kept: Kept) {
        if !kept.is_empty() {
            self.parts.push((component.clone(), kept));
        }
    }

    fn forget(&mut self, component: &str) {
        self.parts.retain(|(key, _)| key != component);
        self.whole.retain(|(key, _)| key != component);
    }

    /// The components of `entity` that this build cannot make, in the order of its file:
    /// a field for each, under its key.
    pub fn components_of(world: &World, entity: Entity) -> Value {
        let kept = world.get::<&Self>(entity);
        Value::Struct(kept.map_or_else(|_| Vec::new(), |kept| kept.whole.clone()))
    }

    /// The other way round. What it keeps of the components that are there stays.
    pub fn set_components(world: &mut World, entity: Entity, whole: Vec<(Name, Value)>) {
        let kept = world.remove_one::<Self>(entity);
        let mut kept = kept.unwrap_or_default();
        kept.whole = whole;
        if !kept.is_empty() {
            let _ = world.insert_one(entity, kept);
        }
    }

    fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.whole.is_empty() && self.fields.is_empty()
    }
}

/// The components of the engine, of `game_shared` and of the plugins.
#[derive(Default)]
pub struct ComponentRegistry {
    types: Vec<ComponentType>,
}

impl Components for ComponentRegistry {
    fn add<T: Schema + Send + Sync + 'static>(&mut self) {
        self.add::<T>();
    }
}

impl ComponentRegistry {
    /// Makes `T` a component.
    ///
    /// # Panics
    /// If it has the key of another one, is an enum, or has a field called `type`.
    /// Each is a mistake in the program, and its data would only be found missing
    /// in a scene.
    pub fn add<T: Schema + Send + Sync + 'static>(&mut self) {
        let new = ComponentType::of::<T>();
        let known = self.get(&new.ty.key);
        if known.is_some_and(|known| known.is::<T>()) {
            return;
        }
        let is_type = |field: &schema::Field| !field.transient && field.is_called(TYPE_FIELD);
        let wrong = if let Some(known) = known {
            // Files know a component by its key alone: with two of one key, one
            // would get the data of the other.
            format!("its key '{}' is that of '{}'", new.ty.key, known.ty.rust)
        } else if new.ty.key == PARENT_KEY {
            "files have the parent of an entity under its key".into()
        } else if matches!(new.ty.shape, Shape::Choice(_)) {
            "it is an enum: make it the field of a struct".into()
        } else if new.ty.fields().iter().any(is_type) {
            "files have its key under 'type', so no field can have that name".into()
        } else {
            return self.types.push(new);
        };
        panic!("'{}' cannot be a component: {wrong}", new.ty.rust);
    }
}

/// The order is that of the components of an entity in a file.
fn register(all: &mut impl Components) {
    all.add::<Transform>();
    all.add::<MeshRenderer>();
    all.add::<Camera>();
    all.add::<DirectionalLight>();
    all.add::<PointLight>();
    all.add::<SpotLight>();
    all.add::<Sky>();
    all.add::<Player>();
    all.add::<StaticCollision>();
    all.add::<RigidBody>();
    all.add::<Collider>();
    all.add::<GraphRunner>();
    all.add::<ClawScript>();
    all.add::<AnimGraphRunner>();
    game_shared::components::register(all);
    all.add::<AudioEmitter>();
    all.add::<AudioListener>();
    all.add::<ParticleEffect>();
}

impl ComponentRegistry {
    /// Without those of plugins: [`PluginSet::component_registry`] has them all.
    ///
    /// [`PluginSet::component_registry`]: crate::engine::plugins::PluginSet::component_registry
    pub fn engine() -> Self {
        let mut all = Self::default();
        register(&mut all);
        all
    }

    pub fn iter(&self) -> impl Iterator<Item = &ComponentType> {
        self.types.iter()
    }

    /// The components, fields and cases without a help text that the editor can show on
    /// F1, for a test: it comes from their doc comments.
    pub fn without_help(&self) -> Vec<String> {
        let mut all = Vec::new();
        for ty in self.iter().map(|component| component.ty) {
            if is_wrong(&ty.help) {
                all.push(ty.key.to_string());
            }
            missing_in_type(ty, &ty.key, &mut all);
        }
        all
    }

    /// By the key that files have.
    pub fn get(&self, key: &str) -> Option<&ComponentType> {
        self.types.iter().find(|component| component.ty.key == key)
    }

    /// All components of `entity`, those that nobody knows last.
    pub fn read(&self, world: &World, entity: Entity) -> Vec<(Name, Value)> {
        let known = self.types.iter().filter_map(|component| {
            Some((component.ty.key.clone(), component.read(world, entity)?))
        });
        let mut all: Vec<_> = known.collect();
        if let Ok(kept) = world.get::<&KeptData>(entity) {
            for (key, value) in &kept.whole {
                if !all.iter().any(|(known, _)| known == key) {
                    all.push((key.clone(), value.clone()));
                }
            }
        }
        all
    }

    /// Makes an entity with these components, no two of one key. A value whose key
    /// nobody knows is its source text.
    pub fn build<'a>(
        &self,
        components: impl IntoIterator<Item = (&'a Name, &'a Value)>,
    ) -> EntityBuilder {
        let (mut data, mut builder) = (KeptData::default(), EntityBuilder::new());
        for (key, value) in components {
            let mut kept = Kept::default();
            let component = self.get(key);
            if component.is_some_and(|known| (known.build)(value, &mut kept, &mut builder)) {
                data.keep(key, kept);
            } else {
                data.whole.push((key.clone(), value.clone()));
            }
        }
        if !data.is_empty() {
            builder.add(data);
        }
        builder
    }
}

/// The editor shows the text as it is: a mark of Rustdoc would be in it.
fn is_wrong(help: &str) -> bool {
    help.is_empty() || help.contains(['`', '[', '*'])
}

/// Adds what has no help text for the editor below `at`.
fn missing_in(fields: &[Field], at: &str, all: &mut Vec<String>) {
    for field in fields.iter().filter(|field| !field.is_flagged_hidden()) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::audio::AudioBus;
    use crate::engine::physics::{ColliderShape, RigidBodyType};
    use crate::engine::scripting::ObjectValues;
    use schema::{Data, Node, Writer};

    fn read(component: &ComponentType, text: &str) -> Value {
        component
            .ty
            .read(&Node::parse(text).expect("a text"), "type")
    }

    /// An entity with one component, from its text.
    fn spawn(registry: &ComponentRegistry, key: &'static str, text: &str) -> (World, Entity) {
        let value = read(registry.get(key).expect("known"), text);
        let mut world = World::new();
        let entity = world.spawn(registry.build([(&Name::from(key), &value)]).build());
        (world, entity)
    }

    /// What an entity is saved with after an edit of a component in Rust.
    fn after<T: Send + Sync + 'static>(
        registry: &ComponentRegistry,
        (world, entity): &(World, Entity),
        edit: impl FnOnce(&mut T),
    ) -> Value {
        edit(&mut *world.get::<&mut T>(*entity).expect("there"));
        registry.read(world, *entity).remove(0).1
    }

    #[test]
    fn an_edit_of_a_component_leaves_alone_what_nobody_knows() {
        let registry = ComponentRegistry::engine();
        let light = registry.get("PointLight").expect("known");
        let text = r#"(radius: 3.0, falloff: "Cubic", mood: Dark)"#;
        let later = (
            Name::from("Later"),
            Value::Raw("(type: \"Later\", x: 1)".into()),
        );
        let components = [(light.ty.key.clone(), read(light, text)), later.clone()];
        let mut builder = registry.build(components.iter().map(|(key, value)| (key, value)));
        let mut world = World::new();
        let entity = world.spawn(builder.build());

        world.get::<&mut PointLight>(entity).expect("there").radius = 4.0;
        let mut value = light.read(&world, entity).expect("there");
        assert_eq!(value.field("radius"), Some(&Value::F32(4.0)));
        assert_eq!(
            value.field("falloff"),
            Some(&Value::Raw("\"Cubic\"".into()))
        );
        assert_eq!(value.field("mood"), Some(&Value::Raw("Dark".into())));

        // What is no light at all changes nothing.
        let old = registry.read(&world, entity);
        assert!(!light.insert(&mut world, entity, &Value::Raw("3".into())));
        assert_eq!(registry.read(&world, entity), old);

        // An edit through the value, as commands do it.
        *value.field_mut("falloff").expect("there") = LightFalloff::Linear.to_value();
        assert!(light.insert(&mut world, entity, &value));
        assert_eq!(
            world.get::<&PointLight>(entity).expect("there").falloff,
            LightFalloff::Linear
        );
        assert_eq!(light.read(&world, entity), Some(value));
        assert_eq!(registry.read(&world, entity)[1], later);

        light.remove(&mut world, entity);
        assert_eq!(registry.read(&world, entity), [later]);
        light.insert(&mut world, entity, &light.ty.default_value());
        let new = light.read(&world, entity).expect("there");
        assert_eq!(new, light.ty.default_value(), "nothing of the old one");
    }

    /// Also of two items that are equal for Rust, so an edit of the list is made on
    /// the value.
    #[test]
    fn what_nobody_knows_of_an_item_goes_where_the_item_goes() {
        let registry = ComponentRegistry::engine();
        let effect = registry.get("ParticleEffect").expect("known");
        let one = |x: i32| format!(r#"{{"module": "Drag", "value": 1.0, "x": {x}}}"#);
        let new = r#"{"module": "Vortex"}"#;
        let modules = |all: &[&str]| {
            let text = format!("(update_modules: [{}])", all.join(", "));
            let value = read(effect, &text);
            (
                value.field("update_modules").cloned().expect("a list"),
                text,
            )
        };
        let (a, b, c) = (one(1), one(2), one(3));
        let (_, text) = modules(&[new, &a, new, new, &b, &c, new]);
        let check = |edit: fn(&mut Vec<Value>), expected: &[&str]| {
            let (mut world, entity) = spawn(&registry, "ParticleEffect", &text);
            let mut value = effect.read(&world, entity).expect("there");
            let Some(Value::List(list)) = value.field_mut("update_modules") else {
                panic!("no list");
            };
            edit(list);
            assert!(effect.insert(&mut world, entity, &value));
            let value = effect.read(&world, entity).expect("there");
            assert_eq!(value.field("update_modules"), Some(&modules(expected).0));
        };
        check(|_| {}, &[new, &a, new, new, &b, &c, new]);
        check(|all| _ = all.remove(1), &[new, new, new, &b, &c, new]);
        check(|all| _ = all.remove(4), &[new, &a, new, new, &c, new]);
        check(|all| _ = all.remove(5), &[new, &a, new, new, &b, new]);
        check(|all| all.swap(1, 5), &[new, &c, new, new, &b, &a, new]);

        // One that is changed at its place needs no value.
        let effect = spawn(&registry, "ParticleEffect", &text);
        let value = after(&registry, &effect, |effect: &mut ParticleEffect| {
            effect.update_modules[1] = UpdateModule::Wind([1.0; 3]);
            effect.update_modules.push(UpdateModule::Drag(1.0));
        });
        let wind = r#"{"module": "Wind", "value": (1.0, 1.0, 1.0)}"#;
        let drag = r#"{"module": "Drag", "value": 1.0}"#;
        let expected = modules(&[new, &a, new, new, wind, &c, new, drag]).0;
        assert_eq!(value.field("update_modules"), Some(&expected));
    }

    /// Else each part of the mesh would have the material of the next one.
    #[test]
    fn a_material_that_nobody_knows_keeps_its_place() {
        let registry = ComponentRegistry::engine();
        let text_of_paths = r#"(material_paths: [New("a"), "b.material"])"#;
        let mesh = spawn(&registry, "MeshRenderer", text_of_paths);
        let paths = mesh
            .0
            .get::<&MeshRenderer>(mesh.1)
            .expect("there")
            .material_paths
            .clone();
        assert_eq!(paths, ["", "b.material"]);
        let paths = |edit: fn(&mut Vec<String>)| {
            let value =
                after::<MeshRenderer>(&registry, &mesh, |mesh| edit(&mut mesh.material_paths));
            value.field("material_paths").cloned()
        };
        let text = |text: &str| Value::Text(text.into());
        let new = Value::Raw(r#"New("a")"#.into());
        assert_eq!(
            paths(|all| all[1] = "c".into()),
            Some(Value::List(vec![new, text("c")]))
        );
        // The Inspector fills up the list to the parts of the mesh.
        let mesh = spawn(&registry, "MeshRenderer", text_of_paths);
        let value = after::<MeshRenderer>(&registry, &mesh, |mesh| {
            mesh.material_paths = vec!["d".into(), "b.material".into(), "".into()];
        });
        let expected = ["d", "b.material", ""].map(text);
        assert_eq!(
            value.field("material_paths"),
            Some(&Value::List(expected.into()))
        );
        assert_eq!(
            paths(|all| all[0] = "d".into()),
            Some(Value::List(vec![text("d"), text("c")]))
        );
    }

    /// It would hide the value that the graph has.
    #[test]
    fn a_graph_value_that_nobody_can_read_sets_nothing() {
        let registry = ComponentRegistry::engine();
        let text = r#"(graph: "a.graph", values: {
            "a": (type: "Float", value: New(7)), "b": (type: "Vec3", value: (1.0, 2.0)),
            "c": (type: "Int", value: 99999999999), "d": (type: "Int", value: 1),
            "e": (type: "Float", future: 7),
        })"#;
        let (world, entity) = spawn(&registry, "GraphRunner", text);
        let runner = world.get::<&GraphRunner>(entity).expect("there");
        assert_eq!(runner.values.keys().collect::<Vec<_>>(), ["d"]);
        let saved = registry.read(&world, entity).remove(0).1;
        assert_eq!(
            saved,
            read(registry.get("GraphRunner").expect("known"), text)
        );
    }

    #[test]
    fn what_the_type_of_a_component_refuses_is_kept_whole() {
        #[derive(Debug, Default, Schema)]
        #[schema(fits = is_even)]
        struct Even {
            number: i32,
        }
        fn is_even(even: &Even) -> bool {
            even.number % 2 == 0
        }
        let mut registry = ComponentRegistry::default();
        registry.add::<Even>();
        let (mut world, entity) = spawn(&registry, "Even", "(number: 3)");
        assert!(world.get::<&Even>(entity).is_err());
        let three = read(registry.get("Even").expect("known"), "(number: 3)");
        assert_eq!(registry.read(&world, entity), [(Name::from("Even"), three)]);
        // Until somebody adds a new one, also after that is gone.
        world.insert_one(entity, Even::default()).expect("there");
        let new = Even::default().to_value();
        assert_eq!(registry.read(&world, entity), [(Name::from("Even"), new)]);
        let even = registry.get("Even").expect("known");
        assert!(even.insert(&mut world, entity, &Even::default().to_value()));
        even.remove(&mut world, entity);
        assert_eq!(registry.read(&world, entity), []);
    }

    /// What the program stops with, when `T` comes after the engine's components.
    fn refused<T: Schema + Send + Sync + 'static>() -> String {
        let add = || ComponentRegistry::engine().add::<T>();
        let error = std::panic::catch_unwind(add).expect_err("refused");
        *error.downcast::<String>().expect("a message")
    }

    #[test]
    fn what_a_file_could_not_have_is_no_component() {
        #[derive(Default, Schema)]
        #[allow(dead_code)]
        enum Mode {
            #[default]
            Idle,
            Moving {
                speed: f32,
            },
        }
        #[derive(Default, Schema)]
        struct Typed {
            #[schema(key = "type")]
            ty: String,
        }
        #[derive(Default, Schema)]
        struct TypedOnce {
            #[schema(was("type"))]
            label: String,
        }
        assert!(refused::<Mode>().contains("it is an enum"));
        for error in [refused::<Typed>(), refused::<TypedOnce>()] {
            assert!(error.contains("no field can have that name"), "{error}");
        }
    }

    #[test]
    fn two_components_cannot_have_one_key() {
        #[derive(Default, Schema)]
        #[schema(key = "PointLight")]
        struct Other;
        let mut registry = ComponentRegistry::engine();
        let count = registry.iter().count();
        registry.add::<PointLight>();
        assert_eq!(registry.iter().count(), count, "the same one again is fine");
        assert!(refused::<Other>().contains("its key 'PointLight' is that of"));
    }

    #[test]
    fn a_component_is_written_with_its_type_first() {
        let registry = ComponentRegistry::engine();
        let player = registry.get("Player").expect("known");
        let mut writer = Writer::new();
        writer.component(player.ty, &player.ty.default_value(), ("type", "Player"));
        assert_eq!(writer.finish(), "(\n    type: \"Player\",\n)");
    }

    /// Components, each with values of all kinds and read in both ways.
    struct Offsets(schema::sample::Dice);

    impl Components for Offsets {
        fn add<T: Schema + Send + Sync + 'static>(&mut self) {
            let (ty, offsets) = (T::describe(), T::offsets());
            assert_eq!(ty.fields().len(), offsets.len(), "{}", ty.key);
            for _ in 0..20 {
                let value = self.0.of_type(ty, 0);
                let component = T::from_value(&value, &mut Kept::default()).expect("fits");
                let start = (&raw const component).cast::<u8>();
                for (field, &offset) in ty.fields().iter().zip(offsets) {
                    let id = field.type_id.expect("a Rust type");
                    // SAFETY: `offset` is that of a field of `component` with
                    // the type of `id`.
                    let read = unsafe { read_as(id, start.add(offset)) };
                    let key = &field.key;
                    if !field.transient {
                        assert_eq!(read.as_ref(), value.field(key), "{}.{key}", ty.key);
                    }
                }
            }
        }
    }

    /// # Safety
    /// A value of the type with the id `id` is at `at`.
    unsafe fn read_as(id: TypeId, at: *const u8) -> Option<Value> {
        macro_rules! read_one_of {
            ($($ty:ty),* $(,)?) => {
                $(if id == TypeId::of::<$ty>() {
                    return Some((*at.cast::<$ty>()).to_value());
                })*
            };
        }
        read_one_of!(f32, bool, u32, i32, String, Vec<String>);
        read_one_of!(Option<f32>, Option<uuid::Uuid>);
        read_one_of!(
            glam::Vec3,
            glam::Quat,
            [f32; 2],
            [f32; 3],
            [f32; 4],
            [bool; 3]
        );
        read_one_of!(CameraProjection, LightFalloff, RigidBodyType, ColliderShape);
        read_one_of!(
            AudioBus,
            ObjectValues,
            SpawnShape,
            Vec<UpdateModule>,
            RenderMode
        );
        panic!("the test does not know {id:?}")
    }

    #[test]
    fn every_field_is_where_the_registry_says() {
        register(&mut Offsets(schema::sample::Dice::new(7)));
    }
}
