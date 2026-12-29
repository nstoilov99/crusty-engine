//! Every type of component that a scene can hold: its description, and how to
//! read, insert and remove it without knowing its Rust type (ADR 0008).

use std::any::TypeId;
use std::sync::Arc;

use hecs::{Entity, EntityBuilder, World};
use schema::{Components, Kept, Name, Schema, Shape, Type, Value};

use super::components::*;
use crate::engine::animation::graph::AnimGraphRunner;
use crate::engine::audio::{AudioEmitter, AudioListener};
use crate::engine::physics::{Collider, RigidBody, StaticCollision};
use crate::engine::scripting::{ClawScript, GraphRunner};

/// One type of component.
pub struct ComponentType {
    /// Its key is the `type` in a scene file.
    pub ty: &'static Arc<Type>,
    /// Where its fields are in this build, in the order of the description.
    pub offsets: &'static [usize],
    id: TypeId,
    read: fn(&World, Entity) -> Option<Value>,
    build: fn(&Value, &mut Kept, &mut EntityBuilder) -> bool,
    remove: fn(&mut World, Entity),
}

impl ComponentType {
    fn of<T: Schema + Send + Sync + 'static>() -> Self {
        Self {
            ty: T::describe(),
            offsets: T::offsets(),
            id: TypeId::of::<T>(),
            read: |world, entity| Some(world.get::<&T>(entity).ok()?.to_value()),
            build: |value, kept, builder| {
                let read = T::from_value(value, kept);
                read.map(|component| builder.add(component)).is_some()
            },
            remove: |world, entity| {
                let _ = world.remove_one::<T>(entity);
            },
        }
    }

    pub fn is<T: 'static>(&self) -> bool {
        self.id == TypeId::of::<T>()
    }

    /// The one of `entity`, with what its file says that Rust has no place for.
    pub fn read(&self, world: &World, entity: Entity) -> Option<Value> {
        let mut value = (self.read)(world, entity)?;
        if let Ok(data) = world.get::<&KeptData>(entity) {
            if let Some((_, kept)) = data.parts.iter().find(|(key, _)| *key == self.ty.key) {
                kept.put_back(&mut value);
            }
        }
        Some(value)
    }

    /// Gives `entity` this value, in place of the one that it has. `false` if it
    /// cannot have it: then nothing changed.
    pub fn insert(&self, world: &mut World, entity: Entity, value: &Value) -> bool {
        let (mut kept, mut builder) = (Kept::default(), EntityBuilder::new());
        if !(self.build)(value, &mut kept, &mut builder) {
            return false;
        }
        let mut data = world.remove_one::<KeptData>(entity).unwrap_or_default();
        data.forget(&self.ty.key);
        data.keep(&self.ty.key, kept);
        data.add_to(&mut builder);
        world.insert(entity, builder.build()).is_ok()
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
    /// Whole components: of one that nobody knows the source text.
    unknown: Vec<(Name, Value)>,
}

impl KeptData {
    fn keep(&mut self, component: &Name, kept: Kept) {
        if !kept.is_empty() {
            self.parts.push((component.clone(), kept));
        }
    }

    fn forget(&mut self, component: &str) {
        self.parts.retain(|(key, _)| key != component);
        self.unknown.retain(|(key, _)| key != component);
    }

    fn add_to(self, builder: &mut EntityBuilder) {
        if !self.parts.is_empty() || !self.unknown.is_empty() {
            builder.add(self);
        }
    }
}

/// The components of an entity that have kept parts, as they were before an edit.
pub struct BeforeEdit(Vec<(Name, Value)>);

/// The components of the engine, of `game_shared` and of the plugins.
#[derive(Default)]
pub struct ComponentRegistry {
    types: Vec<ComponentType>,
}

impl Components for ComponentRegistry {
    fn add<T: Schema + Send + Sync + 'static>(&mut self) {
        let new = ComponentType::of::<T>();
        let known = self.get(&new.ty.key);
        if known.is_some_and(|known| known.is::<T>()) {
            return;
        }
        let is_type = |field: &schema::Field| field.key == "type";
        let wrong = if let Some(known) = known {
            // Files know a component by its key alone: with two of one key, one
            // would get the data of the other.
            format!("its key '{}' is that of '{}'", new.ty.key, known.ty.rust)
        } else if matches!(new.ty.shape, Shape::Choice(_)) {
            "it is an enum: make it the field of a struct".into()
        } else if new.ty.fields().iter().any(is_type) {
            "files have its key under 'type', so no field can have that name".into()
        } else {
            return self.types.push(new);
        };
        log::error!("the component '{}' is left out: {wrong}", new.ty.rust);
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
            for (key, value) in &kept.unknown {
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
                data.unknown.push((key.clone(), value.clone()));
            }
        }
        data.add_to(&mut builder);
        builder
    }

    /// For code that edits the components of `entity` directly: call it before,
    /// and [`after_edit`](Self::after_edit) after. Otherwise what a file says that
    /// the edit replaced comes back later. `None` if there is nothing of that kind.
    pub fn before_edit(&self, world: &World, entity: Entity) -> Option<BeforeEdit> {
        let data = world.get::<&KeptData>(entity).ok()?;
        let keys = data.parts.iter().map(|(key, _)| key);
        let values =
            keys.filter_map(|key| Some((key.clone(), self.rust_value(key, world, entity)?)));
        Some(BeforeEdit(values.collect()))
    }

    pub fn after_edit(&self, world: &World, entity: Entity, before: &BeforeEdit) {
        let Ok(mut data) = world.get::<&mut KeptData>(entity) else {
            return;
        };
        data.parts.retain_mut(|(key, kept)| {
            let before = before.0.iter().find(|(other, _)| other == key);
            let after = self.rust_value(key, world, entity);
            if let Some(((_, before), after)) = before.zip(after) {
                kept.follow(before, &after);
                return !kept.is_empty();
            }
            // It was removed, or was not there before.
            false
        });
    }

    /// Without the kept parts.
    fn rust_value(&self, key: &str, world: &World, entity: Entity) -> Option<Value> {
        (self.get(key)?.read)(world, entity)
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
        let before = registry.before_edit(world, *entity);
        edit(&mut *world.get::<&mut T>(*entity).expect("there"));
        if let Some(before) = before {
            registry.after_edit(world, *entity, &before);
        }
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

    #[test]
    fn what_an_edit_in_rust_replaced_does_not_come_back() {
        let registry = ComponentRegistry::engine();
        let light = spawn(&registry, "PointLight", r#"(falloff: "Cubic", mood: Dark)"#);
        let falloff = |falloff| {
            let value = after::<PointLight>(&registry, &light, |light| light.falloff = falloff);
            assert!(value.field("mood").is_some());
            value.field("falloff").cloned()
        };
        let cubic = Value::Raw("\"Cubic\"".into());
        assert_eq!(falloff(LightFalloff::Quadratic), Some(cubic), "no edit");
        for new in [LightFalloff::Linear, LightFalloff::Quadratic] {
            assert_eq!(falloff(new), Some(new.to_value()));
        }

        // The component goes and comes, without the registry.
        let (mut world, entity) = light;
        let before = registry.before_edit(&world, entity).expect("a mood");
        world.remove_one::<PointLight>(entity).expect("there");
        registry.after_edit(&world, entity, &before);
        world
            .insert_one(entity, PointLight::default())
            .expect("there");
        let new = PointLight::default().to_value();
        assert_eq!(registry.read(&world, entity)[0].1, new);
    }

    #[test]
    fn what_nobody_knows_of_an_item_goes_where_the_item_goes() {
        let registry = ComponentRegistry::engine();
        let one =
            |value: &str, more: &str| format!(r#"{{"module": "Drag", "value": {value}{more}}}"#);
        let new = r#"{"module": "Vortex"}"#;
        let (a, b, c) = (
            one("1.0", r#", "x": 1"#),
            one("2.0", ""),
            one("3.0", r#", "x": 3"#),
        );
        type Modules = Vec<UpdateModule>;
        let check = |edit: fn(&mut Modules), expected: &[&str]| {
            let text = format!("(update_modules: [{a}, {new}, {b}, {c}])");
            let effect = spawn(&registry, "ParticleEffect", &text);
            let edit = |effect: &mut ParticleEffect| edit(&mut effect.update_modules);
            let value = after(&registry, &effect, edit);
            let ty = registry.get("ParticleEffect").expect("known").ty;
            let expected = format!("(update_modules: [{}])", expected.join(", "));
            let expected = ty.read(&Node::parse(&expected).expect("a text"), "type");
            assert_eq!(
                value.field("update_modules"),
                expected.field("update_modules")
            );
        };
        check(|_| {}, &[&a, new, &b, &c]);
        check(|all| _ = all.remove(0), &[new, &b, &c]);
        check(|all| _ = all.remove(1), &[&a, new, &c]);
        check(|all| _ = all.remove(2), &[&a, new, &b]);
        check(|all| all.swap(0, 2), &[&c, new, &b, &a]);
        check(|all| all.clear(), &[new]);
        let four = one("4.0", "");
        check(
            |all| all.push(UpdateModule::Drag(4.0)),
            &[&a, new, &b, &c, &four],
        );
        check(
            |all| all.insert(0, UpdateModule::Drag(4.0)),
            &[&four, &a, new, &b, &c],
        );
        check(
            |all| all[0] = UpdateModule::Drag(4.0),
            &[&one("4.0", r#", "x": 1"#), new, &b, &c],
        );
        check(
            |all| all[2] = UpdateModule::Wind([0.0; 3]),
            &[&a, new, &b, r#"{"module": "Wind"}"#],
        );
    }

    /// Else each part of the mesh would have the material of the next one.
    #[test]
    fn a_material_that_nobody_knows_keeps_its_place() {
        let registry = ComponentRegistry::engine();
        let text = r#"(material_paths: [New("a"), "b.material"])"#;
        let mesh = spawn(&registry, "MeshRenderer", text);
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
        // Until somebody adds a new one.
        world.insert_one(entity, Even::default()).expect("there");
        let new = Even::default().to_value();
        assert_eq!(registry.read(&world, entity), [(Name::from("Even"), new)]);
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
        let mut registry = ComponentRegistry::default();
        registry.add::<Mode>();
        registry.add::<Typed>();
        assert_eq!(registry.iter().count(), 0);
    }

    #[test]
    fn two_components_cannot_have_one_key() {
        #[derive(Default, Schema)]
        #[schema(key = "PointLight")]
        struct Other;
        let mut registry = ComponentRegistry::engine();
        let count = registry.iter().count();
        registry.add::<Other>();
        registry.add::<PointLight>();
        assert_eq!(registry.iter().count(), count);
        assert!(registry
            .get("PointLight")
            .is_some_and(|known| known.is::<PointLight>()));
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
                    // SAFETY: `offset` is that of a field of `component` with
                    // this type.
                    let read = unsafe { read_as(&field.rust_type, start.add(offset)) };
                    let key = &field.key;
                    if !field.transient {
                        assert_eq!(read.as_ref(), value.field(key), "{}.{key}", ty.key);
                    }
                }
            }
        }
    }

    /// # Safety
    /// A value of the type `rust` is at `at`.
    unsafe fn read_as(rust: &str, at: *const u8) -> Option<Value> {
        macro_rules! read_one_of {
            ($($ty:ty),* $(,)?) => {
                $(if rust == std::any::type_name::<$ty>() {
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
        panic!("the test does not know '{rust}'")
    }

    #[test]
    fn every_field_is_where_the_registry_says() {
        register(&mut Offsets(schema::sample::Dice::new(7)));
    }
}
