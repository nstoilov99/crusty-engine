//! What Build Game in the editor does: hands its settings to `crates/cook`.

use cook::{Package, Profile};
use game_shared::net::protocol::ModuleAddr;
use rust_engine::engine::editor::build_dialog::{
    BuildProfile, BuildSettings, BuildTarget, Packager,
};

pub const PACKAGER: Packager = Packager {
    build: |settings, log| {
        let profile = match settings.profile {
            BuildProfile::Release => Profile::Release,
            BuildProfile::Shipping => Profile::Shipping,
        };
        cook::build(profile, &settings.features, log)
    },
    pack: |settings, game, log| cook::pack(&package(settings), game, log),
};

fn package(settings: &BuildSettings) -> Package {
    let server = ModuleAddr {
        host: settings.server_uri.clone(),
        module: settings.module.clone(),
    };
    Package {
        output: (&settings.output_dir).into(),
        scene: settings.scene.clone(),
        server: (settings.target == BuildTarget::MpClient).then_some(server),
    }
}

// Of the editor as it is built by default. One with other plugins gives a game
// those, and `cargo xtask package` does not.
#[cfg(all(test, feature = "graph-scripting", not(feature = "claw")))]
mod tests {
    use rust_engine::assets::asset_source::AssetFiles;
    use rust_engine::engine::plugins::{export_features, PluginEntry};

    /// `cargo xtask package` does not know this crate's plugins.
    #[test]
    fn the_command_builds_with_the_features_that_the_editor_does() {
        let project = std::env::temp_dir().join(format!("crusty_features_{}", std::process::id()));
        std::fs::create_dir(&project).expect("a folder of its own");
        let plugins = crate::plugin::client_plugin_set(AssetFiles::in_folder("no scripts"));
        let plugins = plugins.manifests();
        let off = plugins
            .iter()
            .map(|plugin| PluginEntry::new(&plugin.id, false));
        for entries in [Vec::new(), off.collect()] {
            let text = ron::to_string(&entries).expect("written");
            std::fs::write(project.join("project.ron"), format!("(plugins: {text})"))
                .expect("written");
            let editors = export_features(&plugins, &entries);
            assert_eq!(cook::features(&project), Ok(editors));
        }
        std::fs::remove_dir_all(&project).expect("removed");
    }
}
