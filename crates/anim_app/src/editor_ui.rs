use anim_commands::Command;
use anim_core::{FramePos, NodeId, Rational, Revision, SceneId};
use anim_editor::{
    active_rig, deformation_command, rig_choices, rig_key_command, weighted_art_choices,
};
use anim_project::schema::deformation::{
    FfdControlV1, FfdLatticeV1, MorphTargetV1, SkinDeformationV1, SKIN_DEFORMATION_VERSION,
};
use anim_project::{ProjectDocument, PropertyKey, PropertyTrack, PropertyValue};
use egui_winit::State;
use winit::window::{Theme, Window};

#[derive(Debug)]
pub(crate) struct UiRender {
    pub(crate) primitives: Vec<egui::epaint::ClippedPrimitive>,
    pub(crate) textures: egui::TexturesDelta,
    pub(crate) pixels_per_point: f32,
}

#[derive(Debug)]
pub(crate) enum UiAction {
    Submit { label: &'static str, commands: Vec<Command>, clear_draft: bool },
}

pub(crate) struct UiUpdate {
    pub(crate) render: UiRender,
    pub(crate) actions: Vec<UiAction>,
}

#[derive(Debug, Clone)]
struct DeformationDraft {
    art: NodeId,
    base_revision: Revision,
    base_value: Option<SkinDeformationV1>,
    value: SkinDeformationV1,
}

pub(crate) struct EditorUi {
    ctx: egui::Context,
    state: State,
    scene: Option<SceneId>,
    owner: Option<NodeId>,
    selected_rig: Option<uuid::Uuid>,
    art: Option<NodeId>,
    draft: Option<DeformationDraft>,
    selected_morph: usize,
    selected_vertex: usize,
    selected_lattice: usize,
    selected_control: usize,
    error: Option<String>,
}

impl EditorUi {
    pub(crate) fn new(window: &Window) -> Self {
        let ctx = egui::Context::default();
        ctx.set_visuals(egui::Visuals::dark());
        let state = State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            window,
            None,
            Some(Theme::Dark),
            None,
        );
        Self {
            ctx,
            state,
            scene: None,
            owner: None,
            selected_rig: None,
            art: None,
            draft: None,
            selected_morph: 0,
            selected_vertex: 0,
            selected_lattice: 0,
            selected_control: 0,
            error: None,
        }
    }

    pub(crate) fn on_window_event(
        &mut self,
        window: &Window,
        event: &winit::event::WindowEvent,
    ) -> egui_winit::EventResponse {
        self.state.on_window_event(window, event)
    }

    pub(crate) fn set_error(&mut self, error: impl Into<String>) {
        self.error = Some(error.into());
    }

    pub(crate) fn clear_draft(&mut self) {
        self.draft = None;
        self.selected_morph = 0;
        self.selected_vertex = 0;
        self.selected_lattice = 0;
        self.selected_control = 0;
    }

    pub(crate) fn update(
        &mut self,
        window: &Window,
        document: &ProjectDocument,
        scene_id: SceneId,
        frame: i64,
    ) -> UiUpdate {
        self.reconcile(document, scene_id, frame);
        let input = self.state.take_egui_input(window);
        let ctx = self.ctx.clone();
        let mut actions = Vec::new();
        let output =
            ctx.run(input, |ctx| self.draw(ctx, document, scene_id, frame, &mut actions));
        self.state.handle_platform_output(window, output.platform_output.clone());
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        UiUpdate {
            render: UiRender {
                primitives,
                textures: output.textures_delta,
                pixels_per_point: output.pixels_per_point,
            },
            actions,
        }
    }

    fn reconcile(&mut self, document: &ProjectDocument, scene_id: SceneId, frame: i64) {
        if self.scene != Some(scene_id) {
            self.scene = Some(scene_id);
            self.owner = None;
            self.selected_rig = None;
            self.art = None;
            self.clear_draft();
        }
        let Some(scene) = document.scenes.get(&scene_id) else {
            self.owner = None;
            self.art = None;
            self.clear_draft();
            return;
        };
        if self.owner.is_none_or(|owner| !scene.characters.contains_key(&owner)) {
            self.owner = scene.characters.keys().next().copied();
            self.selected_rig = None;
            self.art = None;
            self.clear_draft();
        }
        let Some(owner) = self.owner else { return };
        if let Ok(choices) = rig_choices(scene, owner) {
            if self.selected_rig.is_none_or(|selected| {
                !choices.iter().any(|choice| choice.rig_id == selected)
            }) {
                self.selected_rig = active_rig(scene, document.frame_rate, owner, frame)
                    .ok()
                    .or_else(|| choices.first().map(|choice| choice.rig_id));
            }
        }
        let choices = weighted_art_choices(scene, owner);
        if self.art.is_none_or(|art| !choices.iter().any(|choice| choice.art == art)) {
            self.art = choices.first().map(|choice| choice.art);
            self.clear_draft();
        }
        let mut discard_draft = false;
        if let Some(draft) = &mut self.draft {
            if draft.base_revision != document.revision {
                let current = scene.skin_deformations.get(&draft.art).cloned();
                if current == draft.base_value {
                    draft.base_revision = document.revision;
                } else {
                    discard_draft = true;
                }
            }
        }
        if discard_draft {
            self.clear_draft();
        }
    }

    fn draw(
        &mut self,
        ctx: &egui::Context,
        document: &ProjectDocument,
        scene_id: SceneId,
        frame: i64,
        actions: &mut Vec<UiAction>,
    ) {
        egui::Window::new("Character authoring").default_size([390.0, 680.0]).show(
            ctx,
            |ui| {
                ui.heading("Rig and deformation");
                if let Some(error) = &self.error {
                    ui.colored_label(egui::Color32::from_rgb(255, 120, 120), error);
                    if ui.button("Dismiss error").clicked() {
                        self.error = None;
                    }
                }
                let Some(scene) = document.scenes.get(&scene_id) else {
                    ui.label("Scene is unavailable.");
                    return;
                };
                if scene.characters.is_empty() {
                    ui.label("This scene has no character bindings.");
                    return;
                }
                self.draw_character(ui, document, scene, scene_id, frame, actions);
            },
        );
    }

    fn draw_character(
        &mut self,
        ui: &mut egui::Ui,
        document: &ProjectDocument,
        scene: &anim_project::SceneData,
        scene_id: SceneId,
        frame: i64,
        actions: &mut Vec<UiAction>,
    ) {
        let owners: Vec<_> = scene
            .characters
            .keys()
            .map(|owner| {
                let label = scene
                    .nodes
                    .get(owner)
                    .map(|node| node.name.clone())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| owner.to_string());
                (*owner, label)
            })
            .collect();
        let mut owner = self.owner.unwrap_or(owners[0].0);
        egui::ComboBox::from_label("Character")
            .selected_text(
                owners
                    .iter()
                    .find(|(id, _)| *id == owner)
                    .map(|(_, label)| label.as_str())
                    .unwrap_or("character"),
            )
            .show_ui(ui, |ui| {
                for (id, label) in &owners {
                    if ui.selectable_label(owner == *id, label).clicked() {
                        owner = *id;
                    }
                }
            });
        if self.owner != Some(owner) {
            self.owner = Some(owner);
            self.selected_rig = None;
            self.art = None;
            self.clear_draft();
        }

        let rigs = match rig_choices(scene, owner) {
            Ok(rigs) => rigs,
            Err(error) => {
                self.error = Some(error.to_string());
                return;
            }
        };
        let resolved = active_rig(scene, document.frame_rate, owner, frame).ok();
        if self
            .selected_rig
            .is_none_or(|selected| !rigs.iter().any(|rig| rig.rig_id == selected))
        {
            self.selected_rig = resolved.or_else(|| rigs.first().map(|rig| rig.rig_id));
        }
        let mut selected_rig = self.selected_rig.unwrap_or(rigs[0].rig_id);
        egui::ComboBox::from_label("Rig")
            .selected_text(
                rigs.iter()
                    .find(|rig| rig.rig_id == selected_rig)
                    .map(|rig| rig.label.as_str())
                    .unwrap_or("rig"),
            )
            .show_ui(ui, |ui| {
                for rig in &rigs {
                    if ui.selectable_label(selected_rig == rig.rig_id, &rig.label).clicked()
                    {
                        selected_rig = rig.rig_id;
                    }
                }
            });
        self.selected_rig = Some(selected_rig);
        if let Some(active) = resolved {
            ui.label(format!("Resolved at frame {frame}: {}", short_uuid(active)));
        }
        ui.label("Cut/shot overrides may win at this frame.");
        if ui.button("Key selected rig at playhead").clicked() {
            match rig_key_command(document, scene_id, owner, selected_rig, frame) {
                Ok(command) => actions.push(UiAction::Submit {
                    label: "character.set_rig",
                    commands: vec![command],
                    clear_draft: false,
                }),
                Err(error) => self.error = Some(error.to_string()),
            }
        }

        ui.separator();
        let weighted = weighted_art_choices(scene, owner);
        if weighted.is_empty() {
            ui.label("This character has no weighted artwork.");
            return;
        }
        let mut art = self.art.unwrap_or(weighted[0].art);
        egui::ComboBox::from_label("Weighted art")
            .selected_text(
                weighted
                    .iter()
                    .find(|choice| choice.art == art)
                    .map(|choice| choice.label.as_str())
                    .unwrap_or("art"),
            )
            .show_ui(ui, |ui| {
                for choice in &weighted {
                    if ui.selectable_label(art == choice.art, &choice.label).clicked() {
                        art = choice.art;
                    }
                }
            });
        if self.art != Some(art) {
            self.art = Some(art);
            self.clear_draft();
        }
        let vertex_count = weighted
            .iter()
            .find(|choice| choice.art == art)
            .map(|choice| choice.vertex_count)
            .unwrap_or(0);
        ui.label(format!("{vertex_count} vertices"));
        self.draw_deformation(ui, document, scene, (art, vertex_count), frame, actions);
    }

    fn draw_deformation(
        &mut self,
        ui: &mut egui::Ui,
        document: &ProjectDocument,
        scene: &anim_project::SceneData,
        art: (NodeId, usize),
        frame: i64,
        actions: &mut Vec<UiAction>,
    ) {
        let (art, vertex_count) = art;
        let scene_id = self.scene.expect("reconciled scene");
        let existing = scene.skin_deformations.get(&art);
        if existing.is_none() {
            ui.label("No authored deformation.");
        } else {
            ui.label(format!(
                "Authored: {} morphs, {} FFD lattices",
                existing.map(|value| value.morphs.len()).unwrap_or(0),
                existing.map(|value| value.ffd_lattices.len()).unwrap_or(0)
            ));
        }
        ui.horizontal(|ui| {
            if ui.button("New morph draft").clicked() {
                let mut value = existing.cloned().unwrap_or(SkinDeformationV1 {
                    version: SKIN_DEFORMATION_VERSION,
                    morphs: Vec::new(),
                    ffd_lattices: Vec::new(),
                });
                let index = value.morphs.len();
                value.morphs.push(MorphTargetV1 {
                    name: unique_name("morph", index),
                    weight: PropertyTrack::new(Some(PropertyValue::Float(0.0))),
                    deltas: vec![[0.0, 0.0]; vertex_count],
                });
                self.draft = Some(DeformationDraft {
                    art,
                    base_revision: document.revision,
                    base_value: existing.cloned(),
                    value,
                });
                self.selected_morph = index;
                self.selected_vertex = 0;
            }
            if ui.button("Edit existing").clicked() {
                if let Some(value) = existing {
                    self.draft = Some(DeformationDraft {
                        art,
                        base_revision: document.revision,
                        base_value: Some(value.clone()),
                        value: value.clone(),
                    });
                }
            }
        });

        let Some(time) = frame_time(document, frame) else {
            self.error =
                Some("playhead cannot be represented as exact rational time".into());
            return;
        };
        if self.draft.is_some() && ui.button("Reset draft").clicked() {
            self.clear_draft();
            return;
        }
        let Some(draft) = self.draft.as_mut() else { return };
        if draft.art != art {
            return;
        }
        ui.separator();
        ui.label("Draft — Apply commits one undoable transaction");
        ui.horizontal(|ui| {
            if ui.button("Add morph").clicked() {
                let index = draft.value.morphs.len();
                draft.value.morphs.push(MorphTargetV1 {
                    name: unique_name("morph", index),
                    weight: PropertyTrack::new(Some(PropertyValue::Float(0.0))),
                    deltas: vec![[0.0, 0.0]; vertex_count],
                });
                self.selected_morph = index;
            }
            if ui.button("Add 2×2 FFD").clicked() {
                let index = draft.value.ffd_lattices.len();
                let zero = || PropertyTrack::new(Some(PropertyValue::Float(0.0)));
                draft.value.ffd_lattices.push(FfdLatticeV1 {
                    name: unique_name("ffd", index),
                    bounds: [-1.0, -1.0, 1.0, 1.0],
                    grid: [2, 2],
                    controls: vec![
                        FfdControlV1 { x: zero(), y: zero() },
                        FfdControlV1 { x: zero(), y: zero() },
                        FfdControlV1 { x: zero(), y: zero() },
                        FfdControlV1 { x: zero(), y: zero() },
                    ],
                });
                self.selected_lattice = index;
                self.selected_control = 0;
            }
        });

        if !draft.value.morphs.is_empty() {
            self.selected_morph = self.selected_morph.min(draft.value.morphs.len() - 1);
            egui::ComboBox::from_label("Morph")
                .selected_text(&draft.value.morphs[self.selected_morph].name)
                .show_ui(ui, |ui| {
                    for (index, morph) in draft.value.morphs.iter().enumerate() {
                        if ui
                            .selectable_label(self.selected_morph == index, &morph.name)
                            .clicked()
                        {
                            self.selected_morph = index;
                            self.selected_vertex = 0;
                        }
                    }
                });
            let morph = &mut draft.value.morphs[self.selected_morph];
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut morph.name);
            });
            let mut weight = float_at(&morph.weight, time);
            if ui
                .add(egui::DragValue::new(&mut weight).speed(0.01).prefix("weight "))
                .changed()
            {
                set_float_at(&mut morph.weight, time, weight);
            }
            if vertex_count > 0 {
                self.selected_vertex = self.selected_vertex.min(vertex_count - 1);
                ui.add(
                    egui::DragValue::new(&mut self.selected_vertex)
                        .speed(1)
                        .prefix("vertex ")
                        .range(0..=(vertex_count - 1) as i64),
                );
                let delta = &mut morph.deltas[self.selected_vertex];
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut delta[0]).speed(0.01).prefix("dx "));
                    ui.add(egui::DragValue::new(&mut delta[1]).speed(0.01).prefix("dy "));
                });
            }
            if ui.button("Remove selected morph").clicked() {
                draft.value.morphs.remove(self.selected_morph);
                self.selected_morph = self.selected_morph.saturating_sub(1);
                self.selected_vertex = 0;
            }
        }

        if !draft.value.ffd_lattices.is_empty() {
            self.selected_lattice =
                self.selected_lattice.min(draft.value.ffd_lattices.len() - 1);
            egui::ComboBox::from_label("FFD lattice")
                .selected_text(&draft.value.ffd_lattices[self.selected_lattice].name)
                .show_ui(ui, |ui| {
                    for (index, lattice) in draft.value.ffd_lattices.iter().enumerate() {
                        if ui
                            .selectable_label(self.selected_lattice == index, &lattice.name)
                            .clicked()
                        {
                            self.selected_lattice = index;
                            self.selected_control = 0;
                        }
                    }
                });
            let lattice = &mut draft.value.ffd_lattices[self.selected_lattice];
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut lattice.name);
            });
            ui.horizontal(|ui| {
                for (index, value) in lattice.bounds.iter_mut().enumerate() {
                    ui.add(
                        egui::DragValue::new(value)
                            .speed(0.01)
                            .prefix(format!("b{index} ")),
                    );
                }
            });
            self.selected_control = self.selected_control.min(lattice.controls.len() - 1);
            ui.add(
                egui::DragValue::new(&mut self.selected_control)
                    .speed(1)
                    .prefix("control ")
                    .range(0..=(lattice.controls.len() - 1) as i64),
            );
            let control = &mut lattice.controls[self.selected_control];
            let mut x = float_at(&control.x, time);
            let mut y = float_at(&control.y, time);
            ui.horizontal(|ui| {
                if ui.add(egui::DragValue::new(&mut x).speed(0.01).prefix("x ")).changed() {
                    set_float_at(&mut control.x, time, x);
                }
                if ui.add(egui::DragValue::new(&mut y).speed(0.01).prefix("y ")).changed() {
                    set_float_at(&mut control.y, time, y);
                }
            });
            if ui.button("Remove selected FFD").clicked() {
                draft.value.ffd_lattices.remove(self.selected_lattice);
                self.selected_lattice = self.selected_lattice.saturating_sub(1);
                self.selected_control = 0;
            }
        }

        ui.separator();
        if ui.button("Apply deformation").clicked() {
            match deformation_command(scene, scene_id, art, Some(draft.value.clone())) {
                Ok(command) => actions.push(UiAction::Submit {
                    label: "character.set_skin_deformation",
                    commands: vec![command],
                    clear_draft: true,
                }),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        if ui.button("Clear authored deformation").clicked() {
            match deformation_command(scene, scene_id, art, None) {
                Ok(command) => actions.push(UiAction::Submit {
                    label: "character.clear_skin_deformation",
                    commands: vec![command],
                    clear_draft: true,
                }),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
    }
}

fn frame_time(document: &ProjectDocument, frame: i64) -> Option<Rational> {
    let position = FramePos::new(frame, Rational::zero()).ok()?;
    document.frame_rate.time_of(position).ok()
}

fn float_at(track: &PropertyTrack, time: Rational) -> f64 {
    if let Some(key) = track.keys.iter().rfind(|key| key.time <= time) {
        if let PropertyValue::Float(value) = key.value {
            return value;
        }
    }
    if let Some(value) = track.keys.first().and_then(|key| match key.value {
        PropertyValue::Float(value) => Some(value),
        _ => None,
    }) {
        return value;
    }
    if let Some(PropertyValue::Float(value)) = &track.default {
        return *value;
    }
    0.0
}

fn set_float_at(track: &mut PropertyTrack, time: Rational, value: f64) {
    track.upsert_key(PropertyKey {
        time,
        value: PropertyValue::Float(value),
        easing: anim_project::Easing::Linear,
    });
}

fn unique_name(prefix: &str, index: usize) -> String {
    format!("{prefix}_{}", index + 1)
}

fn short_uuid(id: uuid::Uuid) -> String {
    id.simple().to_string()[..8].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_core::FrameRate;
    use anim_project::{Easing, ProjectId};

    #[test]
    fn deformation_controls_use_exact_playhead_keys() {
        let mut document = ProjectDocument::with_id(
            ProjectId::from_u128(0xED17),
            FrameRate::new(24, 1).unwrap(),
        );
        let scene_id = SceneId::from_u128(1);
        document.scenes.insert(scene_id, anim_project::SceneData::new("ui"));
        let early = frame_time(&document, 2).unwrap();
        let playhead = frame_time(&document, 7).unwrap();
        let mut track = PropertyTrack::new(Some(PropertyValue::Float(1.0)));
        track.upsert_key(PropertyKey {
            time: early,
            value: PropertyValue::Float(2.0),
            easing: Easing::Linear,
        });
        assert_eq!(float_at(&track, Rational::new(1, 24).unwrap()), 2.0);
        assert_eq!(float_at(&track, playhead), 2.0);
        set_float_at(&mut track, playhead, 3.0);
        assert_eq!(float_at(&track, playhead), 3.0);
        assert_eq!(track.keys.len(), 2);
        assert_eq!(track.key_at(&playhead).unwrap().easing, Easing::Linear);
    }
}
