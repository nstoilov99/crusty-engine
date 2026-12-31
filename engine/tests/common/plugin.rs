//! A plugin that is off, with a component of its own.

use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::plugins::{
    EnginePlugin, PluginContext, PluginError, PluginManifest, PluginSet,
};
use uuid::Uuid;

#[derive(Debug, Clone, Default, PartialEq, schema::Schema)]
pub struct Follows {
    pub whom: Option<Uuid>,
    #[schema(range(0.0..))]
    pub speed: f32,
}

struct Followers;

impl EnginePlugin for Followers {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("followers", "Followers")
    }

    fn components(&self, registry: &mut ComponentRegistry) {
        registry.add::<Follows>();
    }

    fn build(&self, _: &mut PluginContext) -> Result<(), PluginError> {
        panic!("it is off")
    }
}

/// All of the engine and that one.
pub fn with_plugin() -> ComponentRegistry {
    let mut set = PluginSet::new();
    set.add(Followers);
    set.component_registry()
}
