//! Anim event markers on animation clips, as a minimal editable list —
//! Task 41's authoring surface for notifies (a timeline editor is explicitly
//! out of scope). Opened from the asset browser, for the clips of a source or
//! of an `.anim`. Save writes the `.import` file of the source, or the `.anim`
//! itself, and the host invalidates the clip caches so running machines pick
//! the edit up.

use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::assets::import;
use crate::engine::assets::model_loader::{AnimEventMarker, RawAnimationClip};
use crusty_gui::context::Ui;
use crusty_gui::math::Vec2;
use crusty_gui::widgets::{Button, ComboBox, DragValue, Label, SelectableValue, TextEdit, Window};

/// The open dialog: all clips of one asset, markers editable in place. Nothing
/// touches the disk until Save.
pub struct AnimEventsDialog {
    /// Content-relative path of the `.anim` or of the source.
    pub relative: String,
    files: AssetFiles,
    bone_names: Vec<String>,
    clips: Vec<RawAnimationClip>,
    /// The markers of each clip as they are on disk.
    saved: Vec<Vec<AnimEventMarker>>,
    selected: usize,
}

/// What the panel asked the host to do this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimEventsAction {
    None,
    Save,
    Cancel,
}

impl AnimEventsDialog {
    /// Load the clips for editing.
    pub fn load(files: AssetFiles, relative: String) -> Result<Self, String> {
        let (bone_names, clips) =
            import::read_clips(&files, &relative).map_err(|e| e.to_string())?;
        if clips.is_empty() {
            return Err(format!("'{relative}' contains no clips"));
        }
        Ok(Self {
            relative,
            files,
            bone_names,
            saved: saved_events(&clips),
            clips,
            selected: 0,
        })
    }

    pub fn is_dirty(&self) -> bool {
        self.clips.iter().map(|clip| &clip.events).ne(&self.saved)
    }

    /// Write the edited markers back (sorted by time — the order crossing
    /// detection and readers expect).
    pub fn save(&mut self) -> Result<(), String> {
        for clip in &mut self.clips {
            clip.events
                .sort_by(|a, b| a.time_seconds.total_cmp(&b.time_seconds));
        }
        import::save_events(&self.files, &self.relative, &self.bone_names, &self.clips)
            .map_err(|e| e.to_string())?;
        self.saved = saved_events(&self.clips);
        Ok(())
    }

    /// The name and the markers of each clip, for a copy.
    pub fn text(&self) -> Result<String, String> {
        let clips = self.clips.iter();
        let clips: Vec<_> = clips.map(|clip| (&clip.name, &clip.events)).collect();
        ron::to_string(&clips).map_err(|e| e.to_string())
    }

    /// Takes over the markers of a [copy](Self::text). They are not saved with that.
    pub fn restore(&mut self, text: &str) -> Result<(), String> {
        let copy: Vec<(String, Vec<AnimEventMarker>)> =
            ron::from_str(text).map_err(|e| e.to_string())?;
        if !copy
            .iter()
            .map(|(name, _)| name)
            .eq(self.clips.iter().map(|clip| &clip.name))
        {
            return Err("the file has other clips now".into());
        }
        for (clip, (_, events)) in self.clips.iter_mut().zip(copy) {
            clip.events = events;
        }
        Ok(())
    }

    /// The names that graphs know the clips by.
    pub fn clip_names(&self) -> Vec<String> {
        match import::is_source(&self.relative) {
            true => {
                let clips = self.clips.iter();
                let names = clips.map(|clip| import::clip_asset(&self.relative, &clip.name));
                names.collect()
            }
            false => vec![self.relative.clone()],
        }
    }

    /// The markers of the selected clip — what the panel's list edits in
    /// place (and what ticket 04's authoring pickers will read).
    pub fn selected_events_mut(&mut self) -> &mut Vec<AnimEventMarker> {
        &mut self.clips[self.selected].events
    }
}

fn saved_events(clips: &[RawAnimationClip]) -> Vec<Vec<AnimEventMarker>> {
    clips.iter().map(|clip| clip.events.clone()).collect()
}

/// The modal list: a clip selector when the container holds several, then one
/// row per marker (time in seconds, name, remove), an add button, Save/Cancel.
pub fn anim_events_dialog_panel(ui: &mut Ui, dlg: &mut AnimEventsDialog) -> AnimEventsAction {
    let mut action = AnimEventsAction::None;
    let dim = ui.style().palette.text_secondary;

    // The title names the file; the window is `Anim Events` whichever it is.
    ui.name_next("Anim Events");
    Window::new(format!("Anim Events: {}", dlg.relative))
        .modal(true)
        .resizable(false)
        .collapsible(false)
        .anchor_center(true)
        .default_size(Vec2::new(420.0, 160.0))
        .auto_size(true)
        .show(ui, |ui| {
            if dlg.clips.len() > 1 {
                ui.horizontal(|ui| {
                    Label::new("Clip:").show(ui);
                    ui.name_next("clip");
                    ComboBox::new("anim_events_clip")
                        .selected_text(&dlg.clips[dlg.selected].name)
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            for i in 0..dlg.clips.len() {
                                SelectableValue::new(&mut dlg.selected, i, &dlg.clips[i].name)
                                    .show(ui);
                            }
                        });
                });
                ui.add_space(6.0);
            }

            let clip = &mut dlg.clips[dlg.selected];
            let duration = clip.duration_seconds;
            Label::new(format!(
                "{} — {duration:.2}s, {} marker(s)",
                clip.name,
                clip.events.len()
            ))
            .color(dim)
            .show(ui);
            ui.add_space(6.0);

            let mut remove: Option<usize> = None;
            for (i, ev) in clip.events.iter_mut().enumerate() {
                // `Anim Events/markers/1/time`, `…/name`, `…/Remove`.
                ui.named_in(&["markers", &(i + 1).to_string()], |ui| {
                    ui.horizontal(|ui| {
                        ui.name_next("time");
                        DragValue::new(&mut ev.time_seconds)
                            .speed(0.01)
                            .range(0.0..=duration)
                            .decimals(2)
                            .min_decimals(2)
                            .width(70.0)
                            .show(ui);
                        ui.add_space(6.0);
                        ui.name_next("name");
                        TextEdit::new(&mut ev.name).width(200.0).show_full(ui);
                        ui.add_space(6.0);
                        if Button::new("Remove").ghost().show(ui).clicked {
                            remove = Some(i);
                        }
                    })
                });
            }
            if let Some(i) = remove {
                clip.events.remove(i);
            }
            if clip.events.is_empty() {
                Label::new("No markers on this clip.").color(dim).show(ui);
            }

            ui.add_space(6.0);
            if Button::new("Add Marker").show(ui).clicked {
                clip.events.push(AnimEventMarker {
                    time_seconds: 0.0,
                    name: "event".to_string(),
                });
            }

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let size = Vec2::new(80.0, 26.0);
                if Button::new("Save")
                    .primary()
                    .min_size(size)
                    .show(ui)
                    .clicked
                {
                    action = AnimEventsAction::Save;
                }
                ui.add_space(8.0);
                if Button::new("Cancel")
                    .ghost()
                    .min_size(size)
                    .show(ui)
                    .clicked
                {
                    action = AnimEventsAction::Cancel;
                }
            });
        });

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::assets::mesh_import::{read_anim, write_anim_binary};

    /// Load → edit the list → save → reload: the marker edit is on disk, and
    /// the file stays a valid `.anim` container.
    #[test]
    fn edits_round_trip_through_the_asset() {
        let dir = std::env::temp_dir().join("rust_engine_anim_events_dialog");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("hero.anim");
        write_anim_binary(
            &path,
            &[RawAnimationClip {
                name: "Walk".into(),
                duration_seconds: 1.0,
                channels: vec![],
                events: vec![],
            }],
            &["root".to_string()],
        )
        .expect("fixture written");

        let mut dlg =
            AnimEventsDialog::load(AssetFiles::in_folder(&dir), "hero.anim".into()).expect("loads");
        assert!(
            dlg.selected_events_mut().is_empty(),
            "viewable: starts empty"
        );
        assert!(!dlg.is_dirty());
        dlg.selected_events_mut().extend([
            AnimEventMarker {
                time_seconds: 0.7,
                name: "plant".into(),
            },
            AnimEventMarker {
                time_seconds: 0.2,
                name: "lift".into(),
            },
        ]);
        assert!(dlg.is_dirty());
        dlg.save().expect("saves");
        assert!(!dlg.is_dirty(), "saved means nothing left to save");

        let (_, clips) = read_anim(&AssetFiles::in_folder(&dir), "hero.anim").expect("reloads");
        assert_eq!(
            clips[0]
                .events
                .iter()
                .map(|e| (e.time_seconds, e.name.as_str()))
                .collect::<Vec<_>>(),
            vec![(0.2, "lift"), (0.7, "plant")],
            "edits persist, sorted by time"
        );

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }
}
