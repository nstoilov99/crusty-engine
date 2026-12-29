//! What Build Game in the editor does: hands its settings to `crates/cook`.

use cook::{Package, Profile};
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
    let server = (settings.server_uri.clone(), settings.module.clone());
    Package {
        output: (&settings.output_dir).into(),
        scene: settings.scene.clone(),
        server: (settings.target == BuildTarget::MpClient).then_some(server),
    }
}

#[cfg(test)]
mod tests {
    /// `cargo xtask package` does not know this crate's plugins.
    #[test]
    fn the_command_builds_with_the_features_that_the_editor_does() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let plugins = crate::plugin::client_plugin_set(
            rust_engine::assets::asset_source::AssetFiles::in_folder("no scripts"),
        )
        .manifests();
        let editors = rust_engine::engine::plugins::export_features(&plugins, &[]);
        assert_eq!(cook::features(&root), Ok(editors));
    }
}
