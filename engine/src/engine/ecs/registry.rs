//! Every type of component that a scene can hold: its description, and how to
//! read, insert and remove it without knowing its Rust type (ADR 0008).

use std::any::TypeId;
use std::sync::Arc;

use hecs::{Entity, EntityBuilder, World};
use schema::{Components, Kept, Name, Schema, Type, Value};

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
        if let Ok(kept) = world.get::<&KeptData>(entity) {
            if let Some(parts) = kept.of(&self.ty.key) {
                parts.put_back(&mut value);
            }
        }
        Some(value)
    }

    /// Gives `entity` this value, in place of the one that it has.
    pub fn insert(&self, world: &mut World, entity: Entity, value: &Value) {
        let mut data = world.remove_one::<KeptData>(entity).unwrap_or_default();
        let mut builder = EntityBuilder::new();
        data.build(self, value, &mut builder);
        if !data.is_empty() {
            builder.add(data);
        }
        let _ = world.insert(entity, builder.build());
    }

    pub fn remove(&self, world: &mut World, entity: Entity) {
        (self.remove)(world, entity);
        if let Ok(mut data) = world.get::<&mut KeptData>(entity) {
            data.parts.retain(|(key, _)| *key != self.ty.key);
        }
    }
}

/// What the file of an entity says that this build does not know. It is written
/// back when the entity is saved or copied.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeptData {
    /// Of components that are known, by their key.
    parts: Vec<(Name, Kept)>,
    /// Whole components, each with its source text.
    unknown: Vec<(Name, Value)>,
}

impl KeptData {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.unknown.is_empty()
    }

    fn of(&self, component: &str) -> Option<&Kept> {
        let mut parts = self.parts.iter();
        parts
            .find(|(key, _)| key == component)
            .map(|(_, kept)| kept)
    }

    /// Puts `value` into the builder, and what does not fit in here.
    fn build(&mut self, component: &ComponentType, value: &Value, builder: &mut EntityBuilder) {
        let key = &component.ty.key;
        self.parts.retain(|(other, _)| other != key);
        let mut kept = Kept::default();
        if (component.build)(value, &mut kept, builder) && !kept.is_empty() {
            self.parts.push((key.clone(), kept));
        }
    }
}

/// The components of the engine, of `game_shared` and of the plugins.
#[derive(Default)]
pub struct ComponentRegistry {
    types: Vec<ComponentType>,
}

impl Components for ComponentRegistry {
    fn add<T: Schema + Send + Sync + 'static>(&mut self) {
        let new = ComponentType::of::<T>();
        // Files know a component by its key alone: with two of one key, one would
        // get the data of the other.
        match self.get(&new.ty.key) {
            Some(known) if !known.is::<T>() => log::error!(
                "the component '{}' is left out: its key '{}' is that of '{}'",
                new.ty.rust,
                new.ty.key,
                known.ty.rust
            ),
            Some(_) => {}
            None => self.types.push(new),
        }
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
            all.extend(kept.unknown.iter().cloned());
        }
        all
    }

    /// Adds components to an entity that is not there yet. A value whose key
    /// nobody knows is its source text.
    pub fn build<'a>(
        &self,
        components: impl IntoIterator<Item = (&'a Name, &'a Value)>,
        builder: &mut EntityBuilder,
    ) {
        let mut data = KeptData::default();
        for (key, value) in components {
            match self.get(key) {
                Some(component) => data.build(component, value, builder),
                None => data.unknown.push((key.clone(), value.clone())),
            }
        }
        if !data.is_empty() {
            builder.add(data);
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
        let mut builder = EntityBuilder::new();
        registry.build(
            components.iter().map(|(key, value)| (key, value)),
            &mut builder,
        );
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

        // An edit through the value, as commands do it.
        *value.field_mut("falloff").expect("there") = LightFalloff::Linear.to_value();
        light.insert(&mut world, entity, &value);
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
