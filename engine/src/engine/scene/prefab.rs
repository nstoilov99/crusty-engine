//! Prefab system for reusable entity templates

use std::collections::HashSet;

use hecs::{Entity, World};

pub use super::scene_format::Prefab;
use super::scene_serializer::{copy_of, spawn_entity};
use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::ecs::{ComponentRegistry, EntityGuid};
use crate::engine::utils::run_seed;

impl Prefab {
    /// Load a prefab by its content-relative path.
    pub fn load(
        registry: &ComponentRegistry,
        files: &AssetFiles,
        path: &str,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut messages = Vec::new();
        let prefab = Self::parse(&files.read_string(path)?, registry, &mut messages)?;
        println!("Loaded prefab: {} from {}", prefab.name, path);
        for message in messages {
            println!("{path}: {message}");
        }
        Ok(prefab)
    }

    /// Save prefab to file
    pub fn save(&self, registry: &ComponentRegistry, path: &str) -> std::io::Result<()> {
        let text = self.to_text(registry);
        crate::engine::utils::atomic_file::atomic_write(path.as_ref(), text)?;
        println!("💾 Saved prefab: {} to {}", self.name, path);
        Ok(())
    }

    /// Instantiate prefab into world, with a new id
    pub fn instantiate(&self, registry: &ComponentRegistry, world: &mut World) -> Entity {
        // What refers to the template itself is then about the new entity.
        let mut taken = HashSet::new();
        if run_seed::is_set() {
            // The ids of a seed can be those that the scene got in the last run.
            let mut ids = world.query::<&EntityGuid>();
            taken.extend(ids.iter().map(|(_, id)| id.0));
        }
        let copies = copy_of(registry, &[vec![self.template.clone()]], taken);
        spawn_entity(registry, world, &copies[0][0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::ParticleEffect;
    use crate::engine::scene::EntityData;
    use crate::engine::scripting::{GraphRunner, ObjectValue};

    /// A prefab can hold whatever an entity of a scene can.
    #[test]
    fn a_prefab_with_particles_is_spawned() {
        let registry = ComponentRegistry::engine();
        let effect = ParticleEffect {
            capacity: 512,
            ..Default::default()
        };
        let prefab = Prefab {
            name: "Smoke".into(),
            description: String::new(),
            template: EntityData::new("Smoke").with(&effect),
        };
        let mut messages = Vec::new();
        let text = prefab.to_text(&registry);
        let prefab = Prefab::parse(&text, &registry, &mut messages).expect("its own text");
        assert_eq!(messages, [""; 0]);
        let mut world = World::new();
        let entity = prefab.instantiate(&registry, &mut world);
        assert_eq!(world.get::<&ParticleEffect>(entity).unwrap().capacity, 512);
        assert!(world.get::<&EntityGuid>(entity).is_ok());
    }

    #[test]
    fn a_graph_value_of_the_template_itself_follows_each_instance() {
        let object = |id: &str| ObjectValue::Object { id: id.into() };
        let own = EntityGuid::new().0.to_string();
        let other = EntityGuid::new().0.to_string();
        let values = [("me", &own), ("door", &other)];
        let prefab = Prefab {
            name: "Button".into(),
            description: String::new(),
            template: EntityData::new("Button")
                .with_id(own.clone())
                .with(&GraphRunner {
                    values: values.map(|(k, id)| (k.into(), object(id))).into(),
                    ..GraphRunner::new("graphs/t.graph")
                }),
        };
        let registry = ComponentRegistry::engine();
        let mut world = World::new();
        let both = [
            prefab.instantiate(&registry, &mut world),
            prefab.instantiate(&registry, &mut world),
        ];
        let ids = both.map(|e| {
            let id = world.get::<&EntityGuid>(e).unwrap().0.to_string();
            let runner = world.get::<&GraphRunner>(e).unwrap();
            assert_eq!(runner.values["me"], object(&id));
            assert_eq!(runner.values["door"], object(&other));
            id
        });
        assert_ne!(ids[0], ids[1]);
    }
}
