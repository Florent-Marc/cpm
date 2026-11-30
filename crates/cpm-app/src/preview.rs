mod gizmo;
mod picking;
use cpm_core::{ObjMesh, ObjRequest};
use eframe::{egui, egui_glow, glow};
pub use gizmo::Edit as GizmoEdit;
use glow::HasContext as _;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Condvar, Mutex, OnceLock,
};
use std::time::{Duration, Instant};

pub struct Preview {
    detached: bool,
    close_requested: bool,
    #[cfg(test)]
    scene_rect: egui::Rect,
    cancel: Arc<AtomicBool>,
    pub interactive: bool,
    pub live: bool,
    document: cpm_core::Document,
    collision_source: String,
    geometry_document: cpm_core::Document,
    loading_document: cpm_core::Document,
    collision_wires: Vec<cpm_core::CollisionWire>,
    gizmo: gizmo::Gizmo,
    edits: Vec<GizmoEdit>,
    replacement: Option<(String, cpm_core::Document)>,
    pub variant: usize,
    pub reload_requested: bool,
    variant_names: Vec<String>,
    pub selected: Option<usize>,
    selected_part: Option<usize>,
    tree_search: String,
    hidden_sections: std::collections::BTreeSet<usize>,
    selection_changed: Option<Option<usize>>,
    geometry: Option<Arc<ObjMesh>>,
    path: String,
    receiver: Option<mpsc::Receiver<Result<ObjMesh, String>>>,
    mesh: Option<Arc<GpuMesh>>,
    error: Option<String>,
    statistics: String,
    parts: Vec<PartVisibility>,
    warnings: Vec<String>,
    use_textures: bool,
    show_lights: bool,
    has_lights: bool,
    has_animated_lights: bool,
    light_clock: Instant,
    show_collisions: bool,
    collision_names: Vec<String>,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    pan: egui::Vec2,
}
impl Preview {
    pub fn open(request: ObjRequest, ctx: &egui::Context) -> Self {
        let document = request.document().clone();
        let variant_names = request.variant_names();
        let path = request.path.display().to_string();
        let (receiver, cancel) = background(request, ctx);
        Self {
            detached: true,
            close_requested: false,
            #[cfg(test)]
            scene_rect: egui::Rect::NOTHING,
            cancel,
            interactive: true,
            live: true,
            geometry_document: document.clone(),
            loading_document: document.clone(),
            document,
            collision_source: String::new(),
            collision_wires: Vec::new(),
            gizmo: gizmo::Gizmo::default(),
            edits: Vec::new(),
            replacement: None,
            variant: 0,
            reload_requested: false,
            variant_names,
            selected: None,
            selected_part: None,
            tree_search: String::new(),
            hidden_sections: Default::default(),
            selection_changed: None,
            geometry: None,
            path,
            receiver: Some(receiver),
            mesh: None,
            error: None,
            statistics: String::new(),
            parts: Vec::new(),
            warnings: Vec::new(),
            use_textures: true,
            show_lights: true,
            has_lights: false,
            has_animated_lights: false,
            light_clock: Instant::now(),
            show_collisions: false,
            collision_names: Vec::new(),
            yaw: -0.6,
            pitch: 0.25,
            zoom: 0.9,
            pan: egui::Vec2::ZERO,
        }
    }
    pub fn take_replacement(&mut self) -> Option<(String, cpm_core::Document)> {
        self.replacement.take()
    }
    pub fn take_edits(&mut self) -> Vec<GizmoEdit> {
        std::mem::take(&mut self.edits)
    }
    pub fn select_section(&mut self, section: Option<usize>) {
        if self.selected != section {
            self.selected_part = None;
        }
        self.selected = section;
    }
    pub fn take_selection(&mut self) -> Option<Option<usize>> {
        self.selection_changed.take()
    }
    pub fn manipulating(&self) -> bool {
        self.gizmo.active()
    }
    pub fn sync_document(&mut self, document: cpm_core::Document) {
        self.document = document;
    }
    pub fn busy(&self) -> bool {
        self.receiver.is_some()
    }
    pub fn refresh(&mut self, request: ObjRequest, ctx: &egui::Context) {
        self.document = request.document().clone();
        self.loading_document = self.document.clone();
        self.variant_names = request.variant_names();
        if self.variant >= self.variant_names.len() {
            self.variant = 0;
        }
        self.reload_requested = false;
        self.path = request.path.display().to_string();
        self.error = None;
        self.cancel.store(true, Ordering::Relaxed);
        let (receiver, cancel) = background(request, ctx);
        self.receiver = Some(receiver);
        self.cancel = cancel;
    }
    pub fn fail(&mut self, error: String) {
        self.error = Some(error);
        self.mesh = None;
        self.geometry = None;
    }
    pub fn show(&mut self, ctx: &egui::Context, gl: Option<&Arc<glow::Context>>) -> bool {
        if let Some(receiver) = self.receiver.as_ref().filter(|_| !self.gizmo.active()) {
            match receiver.try_recv() {
                Ok(result) => {
                    self.receiver = None;
                    let result = result.and_then(|mesh| {
                        self.statistics = format!(
                            "{} triangles · {} pièces · {} textures",
                            mesh.triangles,
                            mesh.objects,
                            mesh.textures.len()
                        );
                        let previous: std::collections::BTreeMap<_, _> = self
                            .parts
                            .iter()
                            .map(|p| (p.name.clone(), p.visible))
                            .collect();
                        let selected_name = self
                            .selected_part
                            .and_then(|i| self.parts.get(i))
                            .map(|p| p.name.clone());
                        self.parts = mesh
                            .parts
                            .iter()
                            .map(|p| {
                                let materials: std::collections::BTreeSet<_> = p
                                    .batches
                                    .iter()
                                    .filter_map(|b| {
                                        b.material
                                            .and_then(|i| mesh.materials.get(i))
                                            .map(|m| m.name.as_str())
                                    })
                                    .collect();
                                PartVisibility {
                                    section: p.section,
                                    name: p.name.clone(),
                                    visible: previous.get(&p.name).copied().unwrap_or(true),
                                    details: format!(
                                        "{} triangles · Matériaux : {}",
                                        p.batches.iter().map(|b| b.count / 3).sum::<usize>(),
                                        materials.into_iter().collect::<Vec<_>>().join(", ")
                                    ),
                                }
                            })
                            .collect();
                        self.selected_part = selected_name
                            .and_then(|name| self.parts.iter().position(|p| p.name == name));
                        self.collision_names =
                            mesh.collisions.iter().map(|c| c.name.clone()).collect();
                        self.warnings = mesh.warnings.clone();
                        self.has_lights = mesh
                            .parts
                            .iter()
                            .flat_map(|part| &part.batches)
                            .any(|batch| batch.light_materials.iter().any(Option::is_some));
                        self.has_animated_lights = mesh
                            .parts
                            .iter()
                            .flat_map(|part| &part.batches)
                            .any(|batch| batch.blink_ticks.len() > 1);
                        self.light_clock = Instant::now();
                        let gl = gl.ok_or("Le moteur OpenGL de l’aperçu n’est pas disponible")?;
                        let gpu = GpuMesh::new(gl.clone(), &mesh)?;
                        self.collision_source.clear();
                        self.geometry_document = self.loading_document.clone();
                        self.geometry = Some(Arc::new(mesh));
                        Ok(gpu)
                    });
                    match result {
                        Ok(mesh) => self.mesh = Some(Arc::new(mesh)),
                        Err(error) => self.fail(error),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100))
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.receiver = None;
                    self.error = Some("Le chargement du modèle a été interrompu".into());
                }
            }
        }
        let mut open = true;
        if self.detached {
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("cpm-model-preview"),
                egui::ViewportBuilder::default()
                    .with_title(crate::i18n::text("CPM — Aperçu 3D"))
                    .with_inner_size([1100.0, 760.0])
                    .with_min_inner_size([640.0, 400.0]),
                |ui, _class| {
                    if ui.ctx().input(|i| i.viewport().close_requested()) {
                        open = false;
                    }
                    egui::CentralPanel::default().show(ui, |ui| self.contents(ui));
                },
            );
        } else {
            egui::Window::new(crate::i18n::text("Aperçu 3D — modèle"))
                .id(egui::Id::unique("Aperçu 3D — modèle"))
                .open(&mut open)
                .default_size([1000.0, 700.0])
                .min_size([600.0, 400.0])
                .resizable(true)
                .collapsible(false)
                .show(ctx, |ui| self.contents(ui));
        }
        open && !self.close_requested
    }
    fn contents(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let label = if self.detached {
                "Intégrer à CPM"
            } else {
                "Détacher la fenêtre…"
            };
            if ui
                .button(crate::i18n::text(label))
                .on_hover_text(crate::i18n::text(
                    "Une fenêtre séparée peut être déplacée sur un autre écran",
                ))
                .clicked()
            {
                self.detached = !self.detached;
                ui.ctx().request_repaint();
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            }
            if ui.button(crate::i18n::text("Fermer l’aperçu")).clicked() {
                self.close_requested = true;
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
            }
            ui.add(egui::Label::new(&self.path).truncate())
                .on_hover_text(crate::i18n::text(&self.path));
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button(crate::i18n::text("Recentrer")).clicked() {
                self.yaw = -0.6;
                self.pitch = 0.25;
                self.zoom = 0.9;
                self.pan = egui::Vec2::ZERO;
            }
            if ui.button(crate::i18n::text("Face")).clicked() {
                self.yaw = 0.0;
                self.pitch = 0.0;
            }
            if ui.button(crate::i18n::text("Côté")).clicked() {
                self.yaw = std::f32::consts::FRAC_PI_2;
                self.pitch = 0.0;
            }
            if ui.button(crate::i18n::text("Dessus")).clicked() {
                self.yaw = 0.0;
                self.pitch = std::f32::consts::FRAC_PI_2;
            }
            ui.label(crate::i18n::text(&self.statistics));
        });
        ui.add_enabled_ui(self.interactive, |ui| self.gizmo.toolbar(ui));
        if self.show_lights && self.has_animated_lights {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        ui.small("Clic : sélectionner · Glisser hors poignées : tourner · Molette : zoomer · Bouton droit : déplacer");

        egui::Panel::left("preview-options").default_size(260.0).min_size(200.0).max_size((ui.available_width()*0.48).max(200.0)).resizable(true).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("preview-controls").show(ui, |ui| {
            ui.checkbox(&mut self.live,crate::i18n::text("Actualisation automatique"));
            if self.variant_names.len()>1 {
                let before=self.variant;
                egui::ComboBox::from_id_salt("texture-variant").selected_text(&self.variant_names[self.variant]).show_ui(ui,|ui|{
                    for (index,name) in self.variant_names.iter().enumerate(){ui.selectable_value(&mut self.variant,index,name);}
                });
                if before!=self.variant{self.reload_requested=true;ui.ctx().request_repaint();}
            }
            ui.vertical(|ui| {
                ui.checkbox(&mut self.use_textures,crate::i18n::text("Afficher les textures"));
                if self.has_lights {
                    ui.checkbox(
                        &mut self.show_lights,
                        crate::i18n::text("Afficher les textures des lumières allumées"),
                    );
                }
                ui.checkbox(&mut self.show_collisions,crate::i18n::text(format!("Afficher les collisions ({})",self.collision_names.len()))).on_hover_text(crate::i18n::text(format!("Boîtes Shape… en fil de fer, visibles à travers le modèle. Les collisions générées automatiquement ne sont pas affichées.\n{}",self.collision_names.join("\n"))));
            });
            ui.heading(crate::i18n::text("Arbre de scène"));
            ui.add(egui::TextEdit::singleline(&mut self.tree_search).hint_text(crate::i18n::text("Rechercher une pièce ou section…")));
            let search = self.tree_search.to_lowercase();
            ui.horizontal_wrapped(|ui| {
                if ui.button(crate::i18n::text("Tout afficher")).clicked() { for part in &mut self.parts { part.visible = true; } self.hidden_sections.clear(); }
                if ui.button(crate::i18n::text("Tout masquer")).clicked() { for part in &mut self.parts { part.visible = false; } self.hidden_sections.extend(0..self.document.sections().len()); }
            });
            let mut groups: std::collections::BTreeMap<&str, Vec<usize>> = std::collections::BTreeMap::new();
            for (index, part) in self.parts.iter().enumerate() {
                if !part.name.to_lowercase().contains(&search) { continue; }
                let section = part.section.and_then(|i| self.document.sections().get(i)).map(|s| s.name.to_lowercase()).unwrap_or_default();
                let group = if section.starts_with("wheel") { "Roues" } else if section.contains("steering") { "Volant" } else { "Modèle principal" };
                groups.entry(group).or_default().push(index);
            }
            let mut isolate = None;
            for (group, indices) in groups {
                egui::CollapsingHeader::new(crate::i18n::text(group)).id_salt(group).default_open(true).show(ui, |ui| {
                    for index in indices {
                        let part = &mut self.parts[index];
                        ui.push_id(("part", index), |ui| { ui.horizontal(|ui| {
                            ui.checkbox(&mut part.visible, "");
                            if ui.add(egui::Button::selectable(self.selected_part == Some(index), &part.name).truncate()).on_hover_text(crate::i18n::text(&part.details)).clicked() {
                                self.selected_part = Some(index); self.selected = part.section; self.selection_changed = Some(part.section);
                            }
                            if ui.small_button(crate::i18n::text("Isoler")).clicked() { isolate = Some(index); }
                        }); });
                    }
                });
            }
            if let Some(index) = isolate { for (i, part) in self.parts.iter_mut().enumerate() { part.visible = i == index; } }
            for (group, prefix) in [("Sièges", "seat"), ("Collisions", "shape")] {
                let sections: Vec<_> = self.document.sections().iter().enumerate().filter(|(_, s)| s.name.to_lowercase().contains(prefix) && s.name.to_lowercase().contains(&search)).map(|(i, s)| (i, s.name.clone())).collect();
                if sections.is_empty() { continue; }
                egui::CollapsingHeader::new(crate::i18n::text(group)).id_salt(group).default_open(true).show(ui, |ui| {
                    for (index, name) in sections { ui.push_id(("section", index), |ui| { ui.horizontal(|ui| {
                        let mut visible = !self.hidden_sections.contains(&index);
                        if ui.checkbox(&mut visible, "").changed() { if visible { self.hidden_sections.remove(&index); if prefix == "shape" { self.show_collisions = true; } } else { self.hidden_sections.insert(index); } }
                        if ui.selectable_label(self.selected == Some(index), name).clicked() { self.selected_part = None; self.selected = Some(index); self.selection_changed = Some(Some(index)); if prefix == "shape" { self.show_collisions = true; } }
                    }); }); }
                });
            }
            if ui.add_enabled(self.interactive && self.geometry.is_some() && self.receiver.is_none() && !self.gizmo.active() && self.selected_part.is_some(), egui::Button::new(crate::i18n::text("Créer une collision sur la pièce"))).on_hover_text(crate::i18n::text("Ajoute une boîte ajustée aux limites de la pièce sélectionnée. Ctrl+Z pour annuler.")).clicked() {
                if let (Some(geometry), Some(part)) = (&self.geometry, self.selected_part) {
                    match translated_geometry(geometry, &self.geometry_document, &self.document).fitted_collision(&self.document, part) {
                        Ok(document) => { self.show_collisions = true; self.replacement = Some((self.document.source().into(), document)); },
                        Err(error) => self.error = Some(error),
                    }
                }
            }
            if !self.warnings.is_empty(){
                ui.collapsing(crate::i18n::text(format!("Avertissements ({})",self.warnings.len())),|ui|{
                    egui::ScrollArea::vertical().id_salt("obj-warnings").max_height(100.0).show(ui,|ui|{for warning in &self.warnings{ui.colored_label(egui::Color32::YELLOW,crate::i18n::text(warning));}});
                });
            }
            if self.receiver.is_some() { ui.spinner(); ui.label(crate::i18n::text("Chargement du modèle…")); }
            if let Some(error) = &self.error { ui.colored_label(egui::Color32::LIGHT_RED,crate::i18n::text(error)); }

            });
        });
        egui::CentralPanel::default().show(ui, |ui| {
            let size = egui::vec2(
                ui.available_width().max(1.0),
                ui.available_height().max(1.0),
            );
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
            #[cfg(test)]
            {
                self.scene_rect = rect;
            }
            ui.painter()
                .rect_filled(rect, 4.0, egui::Color32::from_rgb(24, 28, 35));
            if !self.gizmo.active() && response.dragged_by(egui::PointerButton::Primary) {
                let delta = response.drag_motion();
                self.yaw += delta.x * 0.01;
                self.pitch = (self.pitch + delta.y * 0.01).clamp(-1.55, 1.55);
            }
            if !self.gizmo.active() && response.dragged_by(egui::PointerButton::Secondary) {
                let delta = response.drag_motion();
                self.pan +=
                    egui::vec2(delta.x * 2.0 / rect.width(), -delta.y * 2.0 / rect.height());
            }
            if !self.gizmo.active() && response.hovered() {
                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                self.zoom = (self.zoom * (scroll * 0.002).exp()).clamp(0.1, 8.0);
            }
            if self.interactive && !self.gizmo.active() && response.clicked() {
                if let (Some(geometry), Some(pos)) =
                    (&self.geometry, response.interact_pointer_pos())
                {
                    let visible: Vec<_> = self.parts.iter().map(|p| p.visible).collect();
                    let view = View {
                        yaw: self.yaw,
                        pitch: self.pitch,
                        zoom: self.zoom,
                        pan: self.pan,
                    };
                    let wires: Vec<_> = self
                        .collision_wires
                        .iter()
                        .filter(|w| !self.hidden_sections.contains(&w.section))
                        .cloned()
                        .collect();
                    let seat = self
                        .document
                        .sections()
                        .iter()
                        .enumerate()
                        .filter(|(i, s)| {
                            s.name.to_ascii_lowercase().contains("seat")
                                && !self.hidden_sections.contains(i)
                        })
                        .filter_map(|(i, _)| {
                            let world = section_position(&self.document, i)?;
                            let distance =
                                picking::project(geometry.normalize_point(world), view, rect)
                                    .0
                                    .distance(pos);
                            (distance < 10.0).then_some((i, distance))
                        })
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(i, _)| i);
                    if let Some(section) = seat {
                        self.selected_part = None;
                        self.selected = Some(section);
                        self.selection_changed = Some(Some(section));
                    } else if let Some(section) = picking::pick_wires(&wires, view, rect, pos)
                        .filter(|_| self.show_collisions)
                    {
                        self.selected_part = None;
                        self.selected = section;
                        self.selection_changed = Some(section);
                    } else if let Some(index) = picking::pick_translated(
                        geometry,
                        &visible,
                        view,
                        rect,
                        pos,
                        &placement_offsets(geometry, &self.geometry_document, &self.document),
                    ) {
                        self.selected_part = Some(index);
                        self.selected = geometry.parts[index].section;
                        self.selection_changed = Some(self.selected);
                    }
                }
            }
            let view = View {
                yaw: self.yaw,
                pitch: self.pitch,
                zoom: self.zoom,
                pan: self.pan,
            };
            if let Some(mesh) = &self.mesh {
                let mesh = mesh.clone();
                let visible: Vec<_> = self.parts.iter().map(|p| p.visible).collect();
                let textures = self.use_textures;
                let show_lights = self.show_lights;
                let light_elapsed_ticks = (self.light_clock.elapsed().as_millis() * 20 / 1000)
                    .min(u64::MAX as u128) as u64;
                let collisions = false;
                let selected = self.selected;
                let selected_part = self.selected_part;
                let draft = self.gizmo.preview_document(&self.document);
                let translations = self
                    .geometry
                    .as_ref()
                    .map(|g| {
                        placement_offsets(
                            g,
                            &self.geometry_document,
                            draft.as_ref().unwrap_or(&self.document),
                        )
                    })
                    .unwrap_or_default();

                let aspect = rect.width() / rect.height();
                let callback = egui_glow::CallbackFn::new(move |_info, painter| {
                    mesh.paint(
                        painter.gl(),
                        view,
                        aspect,
                        &visible,
                        DrawOptions {
                            use_textures: textures,
                            show_lights,
                            light_elapsed_ticks,
                            show_collisions: collisions,
                            selected,
                            selected_part,
                            translations: &translations,
                        },
                    );
                });
                ui.painter().add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(callback),
                });
            }
            if let Some(geometry) = self.geometry.as_ref().filter(|_| self.interactive) {
                if let Some(edit) =
                    self.gizmo
                        .draw(ui, geometry, &self.document, self.selected, view, rect)
                {
                    self.edits.push(edit);
                }
            }
            if let Some(geometry) = &self.geometry {
                let draft = self.gizmo.preview_document(&self.document);
                let document = draft.as_ref().unwrap_or(&self.document);
                for (index, section) in document.sections().iter().enumerate().filter(|(i, s)| {
                    s.name.to_ascii_lowercase().contains("seat")
                        && !self.hidden_sections.contains(i)
                }) {
                    if let Some(position) = section_position(document, index) {
                        let point =
                            picking::project(geometry.normalize_point(position), view, rect).0;
                        let color = if self.selected == Some(index) {
                            egui::Color32::YELLOW
                        } else {
                            egui::Color32::LIGHT_BLUE
                        };
                        let painter = ui.painter().with_clip_rect(rect);
                        painter.circle_stroke(point, 6.0, egui::Stroke::new(2.0, color));
                        painter.text(
                            point + egui::vec2(8.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            &section.name,
                            egui::FontId::proportional(12.0),
                            color,
                        );
                    }
                }
            }
            if self.show_collisions {
                if let Some(geometry) = &self.geometry {
                    let mut draft = self.gizmo.preview_document(&self.document);
                    if let Some(edit) = self.edits.last() {
                        let draft = draft.get_or_insert_with(|| self.document.clone());
                        if let Some(index) = draft
                            .properties()
                            .iter()
                            .position(|p| p.section == Some(edit.section) && p.key == edit.key)
                        {
                            let _ = draft.set_value(index, &edit.value);
                        } else {
                            let _ = draft.add_property(Some(edit.section), &edit.key, &edit.value);
                        }
                    }
                    let document = draft.as_ref().unwrap_or(&self.document);
                    if self.collision_source != document.source() {
                        self.collision_wires = geometry.preview_collisions(document);
                        self.collision_names = self
                            .collision_wires
                            .iter()
                            .map(|w| w.name.clone())
                            .collect();
                        self.collision_source = document.source().into();
                    }
                    for wire in self
                        .collision_wires
                        .iter()
                        .filter(|w| !self.hidden_sections.contains(&w.section))
                    {
                        let color = if self.selected == Some(wire.section) {
                            egui::Color32::from_rgb(255, 166, 26)
                        } else {
                            egui::Color32::from_rgb(64, 255, 89)
                        };
                        for edge in wire.vertices.as_chunks::<2>().0 {
                            ui.painter().with_clip_rect(rect).line_segment(
                                [
                                    picking::project(edge[0], view, rect).0,
                                    picking::project(edge[1], view, rect).0,
                                ],
                                egui::Stroke::new(1.5, color),
                            );
                        }
                    }
                }
            }
        });
    }
}

fn placement_offsets(
    mesh: &ObjMesh,
    base: &cpm_core::Document,
    document: &cpm_core::Document,
) -> std::collections::BTreeMap<usize, [f32; 3]> {
    let mut result = std::collections::BTreeMap::new();
    for section in mesh.parts.iter().filter_map(|p| p.section) {
        if let (Some(old), Some(new)) = (
            section_position(base, section),
            section_position(document, section),
        ) {
            let a = mesh.normalize_point(old);
            let b = mesh.normalize_point(new);
            result.insert(section, std::array::from_fn(|i| b[i] - a[i]));
        }
    }
    result
}
fn translated_geometry(
    mesh: &ObjMesh,
    base: &cpm_core::Document,
    document: &cpm_core::Document,
) -> ObjMesh {
    let translations = placement_offsets(mesh, base, document);
    let mut moved = mesh.clone();
    for part in &mesh.parts {
        if let Some(offset) = part.section.and_then(|s| translations.get(&s)) {
            for batch in &part.batches {
                for vertex in &mut moved.vertices[batch.first..batch.first + batch.count] {
                    for i in 0..3 {
                        vertex[i] += offset[i];
                    }
                }
            }
        }
    }
    moved
}

fn section_position(document: &cpm_core::Document, section: usize) -> Option<[f64; 3]> {
    let vector = |section, key| -> Option<[f64; 3]> {
        let value = &document
            .properties()
            .iter()
            .find(|p| p.section == section && p.key == key)?
            .value;
        let values: Vec<f64> = value
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        (values.len() == 3 && values.iter().all(|x| x.is_finite()))
            .then(|| [values[0], values[1], values[2]])
    };
    let pos = vector(Some(section), "Position")?;
    let scale = vector(None, "ScaleModifier").unwrap_or([1.0; 3]);
    Some([pos[0] * scale[0], pos[2] * scale[1], -pos[1] * scale[2]])
}

struct PartVisibility {
    section: Option<usize>,
    name: String,
    visible: bool,
    details: String,
}
#[derive(Clone, Copy)]
struct View {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    pan: egui::Vec2,
}
#[derive(Clone)]
struct DrawOptions<'a> {
    use_textures: bool,
    show_lights: bool,
    light_elapsed_ticks: u64,
    show_collisions: bool,
    selected: Option<usize>,
    selected_part: Option<usize>,
    translations: &'a std::collections::BTreeMap<usize, [f32; 3]>,
}
#[derive(Clone, Copy)]
struct DrawMaterial {
    color: [f32; 4],
    texture: Option<usize>,
    transparent: bool,
}
struct DrawBatch {
    section: Option<usize>,
    part: usize,
    first: i32,
    count: i32,
    color: [f32; 4],
    texture: Option<usize>,
    transparent: bool,
    light_materials: Vec<Option<DrawMaterial>>,
    blink_ticks: Vec<u64>,
    light_starts_on: bool,
    center: [f32; 3],
}

fn active_light_material(batch: &DrawBatch, elapsed_ticks: u64) -> Option<DrawMaterial> {
    if batch.light_materials.is_empty() {
        return None;
    }
    let Some(&cycle) = batch.blink_ticks.last() else {
        return batch.light_materials[0];
    };
    if cycle == 0 {
        return if batch.light_starts_on {
            batch.light_materials[0]
        } else {
            None
        };
    }
    let phase = elapsed_ticks % cycle;
    let mut on = batch.light_starts_on;
    let mut on_segments: usize = if on { 1 } else { 0 };
    for &tick in &batch.blink_ticks {
        // The final tick closes the cycle; the next cycle begins in its initial state.
        if tick >= cycle {
            continue;
        }
        if tick <= phase {
            on = !on;
            if on {
                on_segments += 1;
            }
        }
    }
    if !on {
        return None;
    }
    let frame = on_segments.saturating_sub(1) % batch.light_materials.len();
    batch.light_materials[frame]
}

struct UniformLocations {
    angles: Option<glow::UniformLocation>,
    scale: Option<glow::UniformLocation>,
    pan: Option<glow::UniformLocation>,
    texture: Option<glow::UniformLocation>,
    unlit: Option<glow::UniformLocation>,
    translation: Option<glow::UniformLocation>,
    textured: Option<glow::UniformLocation>,
    color: Option<glow::UniformLocation>,
}
struct GpuMesh {
    gl: Arc<glow::Context>,
    program: glow::Program,
    vertex_array: glow::VertexArray,
    buffer: glow::Buffer,
    batches: Vec<DrawBatch>,
    textures: Vec<glow::Texture>,
    collision_batches: Vec<DrawBatch>,
    uniforms: UniformLocations,
}
impl GpuMesh {
    fn new(gl: Arc<glow::Context>, mesh: &ObjMesh) -> Result<Self, String> {
        let version = egui_glow::ShaderVersion::get(&gl);
        if !version.is_new_shader_interface() {
            return Err("L’aperçu nécessite OpenGL 3.1 ou OpenGL ES 3".into());
        }
        // Les ressources OpenGL sont créées, dessinées et détruites sur le thread UI,
        // avec le contexte eframe actif. Le worker ne manipule que la géométrie CPU.
        unsafe {
            let program = gl.create_program()?;
            let mut shaders = Vec::new();
            let result = (|| -> Result<(), String> {
                for (kind, source) in [
                    (glow::VERTEX_SHADER, VERTEX_SHADER),
                    (glow::FRAGMENT_SHADER, FRAGMENT_SHADER),
                ] {
                    let shader = gl.create_shader(kind)?;
                    shaders.push(shader);
                    gl.shader_source(
                        shader,
                        &format!("{}\n{source}", version.version_declaration()),
                    );
                    gl.compile_shader(shader);
                    if !gl.get_shader_compile_status(shader) {
                        return Err(gl.get_shader_info_log(shader));
                    }
                    gl.attach_shader(program, shader);
                }
                gl.bind_attrib_location(program, 0, "a_position");
                gl.bind_attrib_location(program, 1, "a_normal");
                gl.bind_attrib_location(program, 2, "a_uv");
                gl.link_program(program);
                if !gl.get_program_link_status(program) {
                    return Err(gl.get_program_info_log(program));
                }
                Ok(())
            })();
            for shader in shaders {
                gl.delete_shader(shader);
            }
            if let Err(error) = result {
                gl.delete_program(program);
                return Err(format!("Création de l’aperçu : {error}"));
            }
            let uniforms = UniformLocations {
                angles: gl.get_uniform_location(program, "u_angles"),
                scale: gl.get_uniform_location(program, "u_scale"),
                pan: gl.get_uniform_location(program, "u_pan"),
                texture: gl.get_uniform_location(program, "u_texture"),
                unlit: gl.get_uniform_location(program, "u_unlit"),
                translation: gl.get_uniform_location(program, "u_translation"),
                textured: gl.get_uniform_location(program, "u_textured"),
                color: gl.get_uniform_location(program, "u_color"),
            };
            let vertex_array = match gl.create_vertex_array() {
                Ok(value) => value,
                Err(error) => {
                    gl.delete_program(program);
                    return Err(error);
                }
            };
            let buffer = match gl.create_buffer() {
                Ok(value) => value,
                Err(error) => {
                    gl.delete_vertex_array(vertex_array);
                    gl.delete_program(program);
                    return Err(error);
                }
            };
            let mut gpu = Self {
                gl: gl.clone(),
                program,
                vertex_array,
                buffer,
                batches: Vec::new(),
                textures: Vec::new(),
                collision_batches: Vec::new(),
                uniforms,
            };
            let mut bytes: Vec<u8> = mesh
                .vertices
                .iter()
                .flatten()
                .flat_map(|v| v.to_ne_bytes())
                .collect();
            let mut first = mesh.vertices.len();
            for wire in &mesh.collisions {
                for p in &wire.vertices {
                    for v in [p[0], p[1], p[2], 0.0, 0.0, 1.0, 0.0, 0.0] {
                        bytes.extend(v.to_ne_bytes());
                    }
                }
                gpu.collision_batches.push(DrawBatch {
                    section: Some(wire.section),
                    part: 0,
                    first: first as i32,
                    count: wire.vertices.len() as i32,
                    color: [0.25, 1.0, 0.35, 1.0],
                    texture: None,
                    transparent: false,
                    light_materials: Vec::new(),
                    blink_ticks: Vec::new(),
                    light_starts_on: true,
                    center: [0.0; 3],
                });
                first += wire.vertices.len();
            }
            gl.bind_vertex_array(Some(vertex_array));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 32, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, 32, 12);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 2, glow::FLOAT, false, 32, 24);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.active_texture(glow::TEXTURE0);
            let max_size = gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE) as u32;
            for image in &mesh.textures {
                if image.width > max_size || image.height > max_size {
                    return Err(format!(
                        "Texture trop grande pour la carte graphique : {}",
                        image.path.display()
                    ));
                }
                let texture = gl.create_texture()?;
                gpu.textures.push(texture);
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::REPEAT as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::REPEAT as i32);
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    image.width as i32,
                    image.height as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&image.rgba)),
                );
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            for (part_index, part) in mesh.parts.iter().enumerate() {
                for batch in &part.batches {
                    let material = batch.material.and_then(|i| mesh.materials.get(i));
                    let color = material
                        .map(|m| m.diffuse)
                        .unwrap_or([0.56, 0.68, 0.82, 1.0]);
                    let texture = material.and_then(|m| m.texture).filter(|_| batch.has_uv);
                    let transparent =
                        color[3] < 0.999 || texture.is_some_and(|i| mesh.textures[i].has_alpha);
                    let mut center = [0.0; 3];
                    for v in &mesh.vertices[batch.first..batch.first + batch.count] {
                        for axis in 0..3 {
                            center[axis] += v[axis] / batch.count as f32;
                        }
                    }
                    gpu.batches.push(DrawBatch {
                        section: part.section,
                        part: part_index,
                        first: batch.first as i32,
                        count: batch.count as i32,
                        color,
                        texture,
                        transparent,
                        light_materials: batch
                            .light_materials
                            .iter()
                            .map(|index| {
                                index
                                    .and_then(|i| mesh.materials.get(i))
                                    .map(|material| DrawMaterial {
                                        color: material.diffuse,
                                        texture: material.texture.filter(|_| batch.has_uv),
                                        transparent: material.diffuse[3] < 0.999
                                            || batch.has_uv
                                                && material.texture.is_some_and(|i| {
                                                    mesh.textures
                                                        .get(i)
                                                        .is_some_and(|t| t.has_alpha)
                                                }),
                                    })
                            })
                            .collect(),
                        blink_ticks: batch.blink_ticks.clone(),
                        light_starts_on: batch.light_starts_on,
                        center,
                    });
                }
            }
            Ok(gpu)
        }
    }
    fn paint(
        &self,
        gl: &glow::Context,
        view: View,
        aspect: f32,
        visible: &[bool],
        options: DrawOptions<'_>,
    ) {
        let DrawOptions {
            use_textures,
            show_lights,
            light_elapsed_ticks,
            show_collisions,
            selected,
            selected_part,
            translations,
        } = options;
        unsafe {
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LESS);
            gl.depth_mask(true);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
            gl.use_program(Some(self.program));
            gl.uniform_2_f32(self.uniforms.angles.as_ref(), view.yaw, view.pitch);
            gl.uniform_2_f32(
                self.uniforms.scale.as_ref(),
                view.zoom / aspect.max(1.0),
                view.zoom * aspect.min(1.0),
            );
            gl.uniform_2_f32(self.uniforms.pan.as_ref(), view.pan.x, view.pan.y);
            gl.uniform_1_i32(self.uniforms.texture.as_ref(), 0);
            gl.uniform_1_i32(self.uniforms.unlit.as_ref(), 0);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_vertex_array(Some(self.vertex_array));
            let mut transparent = Vec::new();
            for batch in &self.batches {
                if !visible.get(batch.part).copied().unwrap_or(false) {
                    continue;
                }
                let material = if show_lights {
                    active_light_material(batch, light_elapsed_ticks)
                } else {
                    None
                };
                let alpha = material.map(|m| m.color[3]).unwrap_or(batch.color[3]);
                let is_transparent = material.map(|m| m.transparent).unwrap_or(batch.transparent);
                if alpha < 0.999 || (use_textures && is_transparent) {
                    transparent.push(batch);
                } else {
                    self.draw(
                        gl,
                        batch,
                        use_textures,
                        material,
                        (selected.is_some() && batch.section == selected)
                            || selected_part == Some(batch.part),
                        batch
                            .section
                            .and_then(|s| translations.get(&s))
                            .copied()
                            .unwrap_or([0.0; 3]),
                    );
                }
            }
            transparent.sort_by(|a, b| {
                let center = |batch: &DrawBatch| {
                    let delta = batch
                        .section
                        .and_then(|s| translations.get(&s))
                        .copied()
                        .unwrap_or([0.0; 3]);
                    std::array::from_fn(|i| batch.center[i] + delta[i])
                };
                depth(center(a), view).total_cmp(&depth(center(b), view))
            });
            gl.enable(glow::BLEND);
            gl.blend_func_separate(
                glow::SRC_ALPHA,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
            );
            gl.depth_mask(false);
            for batch in transparent {
                let material = if show_lights {
                    active_light_material(batch, light_elapsed_ticks)
                } else {
                    None
                };
                self.draw(
                    gl,
                    batch,
                    use_textures,
                    material,
                    (selected.is_some() && batch.section == selected)
                        || selected_part == Some(batch.part),
                    batch
                        .section
                        .and_then(|s| translations.get(&s))
                        .copied()
                        .unwrap_or([0.0; 3]),
                );
            }
            if show_collisions {
                gl.uniform_3_f32(self.uniforms.translation.as_ref(), 0.0, 0.0, 0.0);
                gl.disable(glow::DEPTH_TEST);
                gl.disable(glow::BLEND);
                gl.uniform_1_i32(self.uniforms.unlit.as_ref(), 1);
                gl.uniform_1_i32(self.uniforms.textured.as_ref(), 0);
                gl.uniform_4_f32(self.uniforms.color.as_ref(), 0.25, 1.0, 0.35, 1.0);
                gl.line_width(1.0);
                for batch in &self.collision_batches {
                    let c = if selected.is_some() && batch.section == selected {
                        [1.0, 0.65, 0.1]
                    } else {
                        [0.25, 1.0, 0.35]
                    };
                    gl.uniform_4_f32(self.uniforms.color.as_ref(), c[0], c[1], c[2], 1.0);
                    gl.draw_arrays(glow::LINES, batch.first, batch.count);
                }
            }
            gl.depth_mask(true);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_vertex_array(None);
            gl.use_program(None);
            gl.disable(glow::DEPTH_TEST);
        }
    }
    fn draw(
        &self,
        gl: &glow::Context,
        batch: &DrawBatch,
        use_textures: bool,
        material: Option<DrawMaterial>,
        selected: bool,
        translation: [f32; 3],
    ) {
        unsafe {
            gl.uniform_3_f32(
                self.uniforms.translation.as_ref(),
                translation[0],
                translation[1],
                translation[2],
            );
            let color = material.map(|m| m.color).unwrap_or(batch.color);
            let texture = material
                .map(|m| m.texture)
                .unwrap_or(batch.texture)
                .filter(|_| use_textures)
                .map(|i| self.textures[i]);
            gl.bind_texture(glow::TEXTURE_2D, texture);
            gl.uniform_1_i32(
                self.uniforms.textured.as_ref(),
                i32::from(texture.is_some()),
            );
            gl.uniform_4_f32(
                self.uniforms.color.as_ref(),
                if selected { 1.0 } else { color[0] },
                if selected { 0.65 } else { color[1] },
                if selected { 0.1 } else { color[2] },
                color[3],
            );
            gl.draw_arrays(glow::TRIANGLES, batch.first, batch.count);
        }
    }
}
fn depth(p: [f32; 3], view: View) -> f32 {
    let z = -view.yaw.sin() * p[0] + view.yaw.cos() * p[2];
    view.pitch.sin() * p[1] + view.pitch.cos() * z
}

impl Drop for GpuMesh {
    fn drop(&mut self) {
        unsafe {
            for texture in &self.textures {
                self.gl.delete_texture(*texture);
            }
            self.gl.delete_buffer(self.buffer);
            self.gl.delete_vertex_array(self.vertex_array);
            self.gl.delete_program(self.program);
        }
    }
}
const VERTEX_SHADER: &str = r#"
precision highp float;
in vec3 a_position;
in vec3 a_normal;
in vec2 a_uv;
out vec2 v_uv;
uniform vec2 u_angles;
uniform vec2 u_scale;
uniform vec2 u_pan;
uniform vec3 u_translation;
out vec3 v_normal;
vec3 rotate(vec3 p) {
    float c=cos(u_angles.x), s=sin(u_angles.x);
    p=vec3(c*p.x+s*p.z,p.y,-s*p.x+c*p.z);
    c=cos(u_angles.y);s=sin(u_angles.y);
    return vec3(p.x,c*p.y-s*p.z,s*p.y+c*p.z);
}
void main() {
    vec3 p=rotate(a_position+u_translation);
    gl_Position=vec4(p.xy*u_scale+u_pan,-p.z*0.5,1.0);
    v_normal=rotate(a_normal);
    v_uv=a_uv;
}
"#;
const FRAGMENT_SHADER: &str = r#"
precision mediump float;
in vec3 v_normal;
in vec2 v_uv;
uniform sampler2D u_texture;
uniform bool u_textured;
uniform bool u_unlit;
uniform vec4 u_color;
out vec4 out_color;
void main() {
    vec3 n=normalize(v_normal)*(gl_FrontFacing?1.0:-1.0);
    float light=0.3+0.7*max(0.0,dot(n,normalize(vec3(-0.4,0.7,1.0))));
    vec4 color=u_color;
    if(u_textured){color*=texture(u_texture,v_uv);}
    if(color.a<0.01){discard;}
    out_color=vec4(color.rgb*(u_unlit?1.0:light),color.a);
}
"#;

impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
struct LoadTask {
    request: ObjRequest,
    sender: mpsc::Sender<Result<ObjMesh, String>>,
    cancel: Arc<AtomicBool>,
    ctx: egui::Context,
}
type Pending = Arc<(Mutex<Option<LoadTask>>, Condvar)>;
fn background(
    request: ObjRequest,
    ctx: &egui::Context,
) -> (mpsc::Receiver<Result<ObjMesh, String>>, Arc<AtomicBool>) {
    static LOADER: OnceLock<Pending> = OnceLock::new();
    let pending = LOADER.get_or_init(|| {
        let shared: Pending = Arc::new((Mutex::new(None), Condvar::new()));
        let worker = shared.clone();
        std::thread::spawn(move || loop {
            let task = {
                let (lock, ready) = &*worker;
                let mut pending = lock.lock().unwrap_or_else(|e| e.into_inner());
                while pending.is_none() {
                    pending = ready.wait(pending).unwrap_or_else(|e| e.into_inner());
                }
                pending.take().unwrap()
            };
            if task.cancel.load(Ordering::Relaxed) {
                continue;
            }
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task.request.load()))
                    .unwrap_or_else(|_| Err("Chargement du modèle interrompu".into()));
            if !task.cancel.load(Ordering::Relaxed) {
                let _ = task.sender.send(result);
                task.ctx.request_repaint();
            }
        });
        shared
    });
    let (sender, receiver) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let (lock, ready) = &**pending;
    *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some(LoadTask {
        request,
        sender,
        cancel: cancel.clone(),
        ctx: ctx.clone(),
    });
    ready.notify_one();
    (receiver, cancel)
}

#[cfg(test)]
mod window_tests {
    use super::*;
    fn fixture(ctx: &egui::Context) -> Preview {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("pack_info.dynx"), "PackName: Test\n").unwrap();
        std::fs::write(
            root.path().join("car.obj"),
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        let pack = cpm_core::Pack::open(root.path()).unwrap();
        let doc = cpm_core::Document::parse("Model: car.obj\n").unwrap();
        let request =
            ObjRequest::resolve(Some(&pack), std::path::Path::new("vehicle_test.dynx"), &doc)
                .unwrap();
        let mut preview = Preview::open(request, ctx);
        preview.cancel.store(true, Ordering::Relaxed);
        preview.receiver = None;
        preview.parts = (0..100)
            .map(|i| PartVisibility {
                section: Some(i),
                name: format!("Piece_{i}"),
                visible: true,
                details: String::new(),
            })
            .collect();
        preview
    }
    fn frame(
        preview: &mut Preview,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1500.0, 1000.0),
                )),
                events,
                ..Default::default()
            },
            |_| {
                assert!(preview.show(ctx, None));
            },
        );
        output.textures_delta.clear();
        output.shapes
    }
    fn find(shape: &egui::epaint::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::epaint::Shape::Text(t) if t.galley.job.text == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            egui::epaint::Shape::Vec(v) => v.iter().find_map(|s| find(s, label)),
            _ => None,
        }
    }
    #[test]
    fn placement_offsets_move_render_picking_and_fitted_collisions_together() {
        let mut mesh = ObjMesh::parse(b"v -1 -1 0\nv 1 -1 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        mesh.parts[0].section = Some(0);
        let base = cpm_core::Document::parse(
            "ScaleModifier: 2 3 4\nWheelFrontLeft{\nPosition: 0 0 0\n}\n",
        )
        .unwrap();
        let moved = cpm_core::Document::parse(
            "ScaleModifier: 2 3 4\nWheelFrontLeft{\nPosition: 2 0 0\n}\n",
        )
        .unwrap();
        let offsets = placement_offsets(&mesh, &base, &moved);
        let expected = mesh.normalize_point([4.0, 0.0, 0.0])[0] - mesh.normalize_point([0.0; 3])[0];
        assert!((offsets[&0][0] - expected).abs() < 1e-6);
        let translated = translated_geometry(&mesh, &base, &moved);
        assert!((translated.vertices[0][0] - mesh.vertices[0][0] - expected).abs() < 1e-6);
        let view = View {
            yaw: 0.0,
            pitch: 0.0,
            zoom: 0.1,
            pan: egui::Vec2::ZERO,
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let center = picking::project([offsets[&0][0], 0.0, 0.0], view, rect).0;
        assert_eq!(
            picking::pick_translated(&mesh, &[true], view, rect, center, &offsets),
            Some(0)
        );
        let collision = translated.fitted_collision(&moved, 0).unwrap();
        assert_eq!(collision.sections().len(), 2);
        assert_eq!(mesh.vertices[0][0], -1.0 / 2.0f32.sqrt());
    }
    #[test]
    fn scene_search_retains_only_matching_parts_and_selects_main_geometry() {
        let ctx = egui::Context::default();
        let mut preview = fixture(&ctx);
        preview.parts[42].section = None;
        preview.tree_search = "Piece_42".into();
        frame(&mut preview, &ctx, vec![]);
        let shapes = frame(&mut preview, &ctx, vec![]);
        assert!(shapes.iter().all(|s| find(&s.shape, "Piece_41").is_none()));
        let pos = shapes
            .iter()
            .rev()
            .find_map(|s| find(&s.shape, "Piece_42"))
            .unwrap();
        frame(&mut preview, &ctx, vec![egui::Event::PointerMoved(pos)]);
        frame(&mut preview, &ctx, vec![pointer(pos, true)]);
        frame(&mut preview, &ctx, vec![pointer(pos, false)]);
        assert_eq!(preview.selected_part, Some(42));
        assert_eq!(preview.take_selection(), Some(None));
        preview.tree_search.clear();
        assert!(preview.parts[42].visible);
    }
    #[test]
    fn reattachment_preserves_camera_visibility_and_full_height_canvas() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut preview = fixture(&ctx);
        assert!(preview.detached);
        preview.yaw = 1.1;
        preview.zoom = 1.7;
        preview.live = false;
        preview.parts[0].visible = false;
        frame(&mut preview, &ctx, vec![]);
        let shapes = frame(&mut preview, &ctx, vec![]);
        let options = shapes
            .iter()
            .find_map(|s| find(&s.shape, "Actualisation automatique"))
            .unwrap();
        assert!(preview.scene_rect.left() > options.x);
        assert!(preview.scene_rect.height() > 300.0);
        let pos = shapes
            .iter()
            .find_map(|s| find(&s.shape, "Intégrer à CPM"))
            .unwrap();
        frame(&mut preview, &ctx, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                &mut preview,
                &ctx,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert!(!preview.detached);
        frame(&mut preview, &ctx, vec![]);
        let shapes = frame(&mut preview, &ctx, vec![]);
        assert!(shapes
            .iter()
            .any(|s| find(&s.shape, "Détacher la fenêtre…").is_some()));
        assert_eq!(preview.yaw, 1.1);
        assert_eq!(preview.zoom, 1.7);
        assert!(!preview.live);
        assert!(!preview.parts[0].visible);
        assert!(preview.scene_rect.height() > 300.0);
    }
    fn pointer(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }
    #[test]
    fn move_and_resize_allow_camera_selection_and_exclusive_handle_drag() {
        for tool in [gizmo::Tool::Move, gizmo::Tool::Resize] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx);
            let mut preview = fixture(&ctx);
            preview.parts.clear();
            preview.geometry = Some(Arc::new(
                ObjMesh::parse(b"v -10 -10 0\nv 10 -10 0\nv 0 10 0\nf 1 2 3\n").unwrap(),
            ));
            preview.document = cpm_core::Document::parse("Shape_a{\nPosition: 0 0 0\nScale: 1 1 1\n}\nShape_b{\nPosition: 4 2 0\nScale: 1 1 1\n}\n").unwrap();
            let original = preview.document.source().to_owned();
            preview.selected = Some(0);
            preview.show_collisions = true;
            preview.gizmo.tool = tool;
            frame(&mut preview, &ctx, vec![]);
            frame(&mut preview, &ctx, vec![]);
            let start = preview.scene_rect.left_top() + egui::vec2(25.0, 25.0);
            let yaw = preview.yaw;
            frame(&mut preview, &ctx, vec![egui::Event::PointerMoved(start)]);
            frame(&mut preview, &ctx, vec![pointer(start, true)]);
            frame(
                &mut preview,
                &ctx,
                vec![egui::Event::PointerMoved(start + egui::vec2(45.0, 20.0))],
            );
            assert_ne!(
                preview.yaw, yaw,
                "orbit must remain available in both edit tools"
            );
            frame(
                &mut preview,
                &ctx,
                vec![pointer(start + egui::vec2(45.0, 20.0), false)],
            );
            assert!(preview.take_edits().is_empty());
            let view = View {
                yaw: preview.yaw,
                pitch: preview.pitch,
                zoom: preview.zoom,
                pan: preview.pan,
            };
            let point = preview.collision_wires[1]
                .vertices
                .iter()
                .map(|p| picking::project(*p, view, preview.scene_rect).0)
                .find(|p| {
                    preview.scene_rect.contains(*p)
                        && picking::pick_wires(
                            &preview.collision_wires,
                            view,
                            preview.scene_rect,
                            *p,
                        ) == Some(Some(1))
                })
                .unwrap();
            frame(&mut preview, &ctx, vec![egui::Event::PointerMoved(point)]);
            frame(&mut preview, &ctx, vec![pointer(point, true)]);
            frame(&mut preview, &ctx, vec![pointer(point, false)]);
            assert_eq!(
                preview.selected,
                Some(1),
                "click selects another box without changing tools"
            );
            frame(&mut preview, &ctx, vec![]);
            let mesh = preview.geometry.as_ref().unwrap();
            let origin = picking::project(
                mesh.normalize_point(gizmo::config_world([4.0, 2.0, 0.0], [1.0; 3])),
                view,
                preview.scene_rect,
            )
            .0;
            let unit = picking::project(
                mesh.normalize_point(gizmo::config_world([5.0, 2.0, 0.0], [1.0; 3])),
                view,
                preview.scene_rect,
            )
            .0 - origin;
            let endpoint = origin + unit.normalized() * 75.0;
            let yaw = preview.yaw;
            frame(
                &mut preview,
                &ctx,
                vec![egui::Event::PointerMoved(endpoint)],
            );
            frame(&mut preview, &ctx, vec![pointer(endpoint, true)]);
            frame(
                &mut preview,
                &ctx,
                vec![egui::Event::PointerMoved(
                    endpoint + unit.normalized() * 25.0,
                )],
            );
            assert!(preview.manipulating());
            assert_eq!(preview.yaw, yaw, "handle drag must not rotate the camera");
            frame(
                &mut preview,
                &ctx,
                vec![pointer(endpoint + unit.normalized() * 25.0, false)],
            );
            let edits = preview.take_edits();
            assert_eq!(edits.len(), 1);
            assert_eq!(edits[0].section, 1);
            assert_eq!(preview.document.source(), original);
            assert!(preview.gizmo.tool == tool);
        }
    }
}
