use super::*;

fn found(palette: &CommandPalette) -> Vec<&str> {
    palette.rows().map(|entry| entry.name.as_str()).collect()
}

fn open_all(names: &[(Kind, &str, &str)], recent: &[&str]) -> CommandPalette {
    let entry = |&(kind, name, detail): &(Kind, &str, &str)| {
        let action = EditorAction::Undo;
        Entry::new(
            kind,
            format!("id:{name}"),
            name.into(),
            detail.into(),
            action,
        )
    };
    let recent: Vec<String> = recent.iter().map(|name| format!("id:{name}")).collect();
    let mut palette = CommandPalette::default();
    palette.open(&ALL_WORDS, names.iter().map(entry).collect(), &recent);
    palette
}

fn search<'a>(palette: &'a mut CommandPalette, query: &str) -> Vec<&'a str> {
    palette.query = query.into();
    palette.search();
    found(palette)
}

#[test]
fn both_graph_panel_names_find_the_outline() {
    let mut palette = CommandPalette::default();
    palette.open(
        &ALL_WORDS,
        commands(&Keymap::default(), "Save Scene", |_| None),
        &[],
    );
    for query in ["outline", "variables"] {
        assert!(search(&mut palette, query).contains(&"Show Graph Outline"));
    }
}

#[test]
fn a_search_for_save_finds_the_document_in_front_first() {
    let mut palette = CommandPalette::default();
    let all = commands(&Keymap::default(), "Save Graph", |_| None);
    palette.open(&ALL_WORDS, all, &["command:file.save_all".to_string()]);
    assert_eq!(search(&mut palette, "save")[0], "Save Graph");
}

#[test]
fn the_best_name_comes_first() {
    use Kind::*;
    let names = [
        (Command, "Save Scene", "File"),
        (Command, "Save Scene As", "File"),
        (Command, "Toggle Hierarchy", "View"),
        (Entity, "Scene Light", "Street"),
        (Entity, "Duck", ""),
        (Asset, "demo.scene", "scenes"),
        (Asset, "duck.glb", "models"),
    ];
    let mut palette = open_all(&names, &[]);
    assert_eq!(found(&palette).len(), names.len());
    assert_eq!(search(&mut palette, "duck"), ["Duck", "duck.glb"]);
    let scenes = ["Save Scene", "Save Scene As"];
    assert_eq!(search(&mut palette, "save scene"), scenes);
    assert_eq!(search(&mut palette, "  SCENE save "), scenes);
    let all = ["Scene Light", "Save Scene", "Save Scene As", "demo.scene"];
    assert_eq!(search(&mut palette, "scene"), all);
    assert_eq!(search(&mut palette, "hierachy"), ["Toggle Hierarchy"]);
    // Where it is finds it, too.
    assert_eq!(search(&mut palette, "models"), ["duck.glb"]);
    assert_eq!(search(&mut palette, "models duck"), ["duck.glb"]);
    assert!(search(&mut palette, "duck scene").is_empty());
    assert!(palette.choose(0).is_none());
}

#[test]
fn a_row_says_why_it_was_found() {
    let mut palette = CommandPalette::default();
    let all = commands(&Keymap::default(), "Save Scene", |_| None);
    palette.open(&ALL_WORDS, all, &[]);
    for (query, name, why) in [
        ("sky", "New Basic Scene", vec!["sky"]),
        ("new", "New Basic Scene", vec![]),
        ("create", "New Basic Scene", vec![]),
        // Its group is beside it.
        ("file exit", "Exit", vec![]),
        ("outl", "Toggle Hierarchy", vec!["outliner"]),
    ] {
        search(&mut palette, query);
        let row = palette.rows().find(|entry| entry.name == name);
        let row = row.unwrap_or_else(|| panic!("{query} finds {name}"));
        assert_eq!(row.found_by(query), why, "{query}");
    }
}

#[test]
fn commands_that_match_as_well_stay_in_the_order_of_the_menu() {
    use Kind::*;
    let names = [
        (Command, "Add Directional Light", ""),
        (Command, "Add Point Light", ""),
        (Command, "Add Spot Light", ""),
        (Command, "Flag Hit", ""),
    ];
    let mut palette = open_all(&names, &[]);
    // And what has only its letters somewhere is not beside them.
    let lights = [names[0].1, names[1].1, names[2].1];
    assert_eq!(search(&mut palette, "light"), lights);
}

#[test]
fn what_was_chosen_last_comes_first() {
    use Kind::*;
    let names = [
        (Command, "Cut", ""),
        (Command, "Copy", ""),
        (Entity, "Cube", ""),
        (Entity, "Cuboid", ""),
    ];
    let mut recent = vec!["Copy".to_string()];
    let mut palette = open_all(&names, &["Cuboid", "Copy"]);
    assert_eq!(found(&palette), ["Cuboid", "Copy", "Cut", "Cube"]);
    assert_eq!(search(&mut palette, "cu"), ["Cuboid", "Cut", "Cube"]);
    // One with that very name is meant, whatever was used before.
    assert_eq!(search(&mut palette, "cube"), ["Cube"]);

    let chosen = palette.choose(0).expect("a row");
    assert!(!palette.is_open());
    chosen.remember(&mut recent);
    chosen.remember(&mut recent);
    assert_eq!(recent, ["id:Cube", "Copy"]);
}

/// Without words the list begins with what was used last, and goes on as the menu bar does.
#[test]
fn without_words_the_commands_are_by_their_menus() {
    let mut palette = CommandPalette::default();
    let all = commands(&Keymap::default(), "Save Scene", |_| None);
    let recent: Vec<String> = all.iter().rev().take(7).map(|it| it.id.clone()).collect();
    palette.open(&ALL_WORDS, all, &recent);
    let headings = |palette: &CommandPalette| -> Vec<String> {
        let rows = 0..palette.rows().len();
        let all = rows.filter_map(|row| palette.heading(row).map(|it| it.to_string()));
        all.collect()
    };
    let groups = headings(&palette);
    let menus = ["Last used", "File", "Edit", "View"];
    assert_eq!(groups[..4], menus, "{groups:?}");
    let mut once = groups.clone();
    once.sort();
    once.dedup();
    assert_eq!(
        once.len(),
        groups.len(),
        "no menu is there twice: {groups:?}"
    );
    let second = (1..palette.rows().len()).find(|row| palette.heading(*row).is_some());
    assert_eq!(second, Some(5), "five were used last");
    // With words it is one list, the best first.
    search(&mut palette, "save");
    assert!(headings(&palette).is_empty());
}

#[test]
fn what_cannot_be_done_now_says_so_and_stays() {
    let why_not = |action: &EditorAction| match action {
        EditorAction::Paste => Some("nothing was copied".into()),
        _ => None,
    };
    let mut palette = CommandPalette::default();
    let recent = ["command:edit.paste".to_string()];
    palette.open(
        &ALL_WORDS,
        commands(&Keymap::default(), "Save Scene", why_not),
        &recent,
    );
    assert_ne!(found(&palette)[0], "Paste");
    palette.query = "paste".into();
    palette.search();
    let row = palette.rows().next().expect("found");
    assert_eq!(
        (row.name.as_str(), row.refused.as_deref()),
        ("Paste", Some("nothing was copied"))
    );
    assert!(palette.choose(0).is_none());
    assert!(palette.is_open());
}

#[test]
fn a_command_has_its_keys_and_an_id_of_its_own() {
    let all = commands(&Keymap::default(), "Save Scene", |_| None);
    let keys = |name: &str| {
        let found = all.iter().find(|entry| entry.name == name);
        found.map(|entry| entry.keys.as_str())
    };
    assert_eq!(keys("Undo"), Some("Ctrl+Z"));
    assert_eq!(keys("New Basic Scene"), Some("Ctrl+N"));
    assert_eq!(keys("Save Scene"), Some("Ctrl+S"));
    assert_eq!(keys("Save All"), Some("Ctrl+Alt+S"));
    assert_eq!(keys("Save Scene As\u{2026}"), Some("Ctrl+Shift+S"));
    let saves = all.iter().filter(|entry| entry.name.starts_with("Save"));
    let saves: Vec<&str> = saves.map(|entry| entry.name.as_str()).collect();
    assert!(
        !saves.contains(&"Save"),
        "one row to save, by its name: {saves:?}"
    );
    assert_eq!(keys("Play or Stop"), Some("F5"));
    assert_eq!(keys("Debug View: Normal"), Some("2"));
    let mut ids: Vec<&str> = all.iter().map(|entry| entry.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), all.len());
}

#[test]
fn a_letter_is_not_found_twice_and_a_whole_path_is_found() {
    let mut all = commands(&Keymap::default(), "Save Scene", |_| None);
    let path = "scenes/main.scene".to_string();
    all.push(Entry {
        rest_key: path.clone(),
        ..Entry::new(
            Kind::Asset,
            String::new(),
            "main.scene".into(),
            "scenes".into(),
            EditorAction::OpenAsset(path),
        )
    });
    let mut palette = CommandPalette::default();
    palette.open(&ALL_WORDS, all, &[]);
    palette.query = "save s".into();
    palette.search();
    assert_eq!(found(&palette)[0], "Save Scene");
    for path in ["scenes/main.scene", "scenes\\Main"] {
        palette.query = path.into();
        palette.search();
        assert_eq!(found(&palette), ["main.scene"], "{path}");
    }
}

/// The time is for the owner's PC (M18.12); here it is only not to be silly.
#[test]
fn twenty_thousand_names_are_searched_in_no_time() {
    let name = |n: usize| match n % 2 {
        0 => (Kind::Entity, format!("Block {n} of the harbour wall")),
        _ => (Kind::Asset, format!("rock_{n}_mossy_large.mesh")),
    };
    let entries = (0..20_000).map(name).map(|(kind, name)| {
        let id = format!("id:{name}");
        Entry::new(
            kind,
            id,
            name,
            "props/harbour/walls".into(),
            EditorAction::Undo,
        )
    });
    let mut palette = CommandPalette::default();
    palette.open(&ALL_WORDS, entries.collect(), &[]);
    assert_eq!((palette.rows().len(), palette.more), (MOST, 20_000 - MOST));
    let mut worst = std::time::Duration::ZERO;
    for query in [
        "b",
        "blo",
        "wall",
        "rckms",
        "mossy large 77",
        "hrbr",
        "props rock",
    ] {
        palette.query = query.into();
        let start = std::time::Instant::now();
        palette.search();
        worst = worst.max(start.elapsed());
        assert!(palette.rows().len() > 0, "{query}");
    }
    println!("the slowest letter took {worst:?}");
    assert!(worst.as_millis() < 250, "{worst:?}");
}

#[test]
fn prefabs_of_one_name_are_told_apart_by_their_folders() {
    use crate::engine::assets::metadata::AssetMetadata;
    let mut registry = AssetRegistry::new("no such folder".into());
    for path in ["indoor/lamp.prefab", "outdoor/lamp.prefab", "Tree.prefab"] {
        let name = path.rsplit(['/', '.']).nth(1).unwrap().to_string();
        registry.register(AssetMetadata::new(path.into(), AssetType::Prefab, name, 1));
    }
    let mut palette = CommandPalette::default();
    let all = additions(&registry, &hecs::World::new(), None);
    palette.open(&ALL_WORDS, all, &[]);
    let rows = |palette: &CommandPalette, name: &str| -> Vec<_> {
        let rows = palette.rows().filter(|entry| entry.name == name);
        let row = |it: &Entry| (it.widget.clone(), it.detail.clone(), it.has_namesake);
        rows.map(row).collect()
    };
    let lamp = |folder: &str| {
        let widget = format!("Add {folder}/lamp.prefab");
        (widget, folder.to_string(), true)
    };
    let both = [lamp("indoor"), lamp("outdoor")];
    assert_eq!(rows(&palette, "Add Lamp"), both);
    let tree = ("Add Tree".to_string(), "Prefab".to_string(), false);
    assert_eq!(rows(&palette, "Add Tree"), [tree]);
    search(&mut palette, "add lamp outdoor");
    assert_eq!(rows(&palette, "Add Lamp"), [lamp("outdoor")]);
}
