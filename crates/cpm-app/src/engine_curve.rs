use cpm_core::Document;
use eframe::egui;
use std::path::PathBuf;
struct Point {
    section: Option<usize>,
    name: String,
    rpm: f64,
    power: f64,
}
pub struct Curve {
    pub path: PathBuf,
    pub expected: String,
    points: Vec<Point>,
    selected: usize,
    max_rpm: f64,
    max_power: f64,
    required_rpm: f64,
    error: Option<String>,
}
impl Curve {
    pub fn new(path: PathBuf, document: &Document) -> Result<Self, String> {
        let mut points = Vec::new();
        for (index, section) in document.sections().iter().enumerate().filter(|(_, s)| {
            s.parent.is_none() && s.name.to_ascii_lowercase().starts_with("point_")
        }) {
            let value = document
                .properties()
                .iter()
                .find(|p| p.section == Some(index) && p.key == "RPMPower");
            let values = value
                .map(|p| {
                    p.value
                        .split_whitespace()
                        .map(str::parse::<f64>)
                        .collect::<Result<Vec<_>, _>>()
                })
                .transpose()
                .map_err(|_| format!("RPMPower invalide : {}", section.name))?
                .unwrap_or(vec![0.0, 0.0]);
            if values.len() != 2 || values.iter().any(|v| !v.is_finite()) {
                return Err(format!("RPMPower invalide : {}", section.name));
            }
            points.push(Point {
                section: Some(index),
                name: section.name.clone(),
                rpm: values[0],
                power: values[1],
            });
        }
        let declared = document
            .properties()
            .iter()
            .find(|p| p.section.is_none() && p.key == "MaxRPM")
            .and_then(|p| p.value.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(6000.0);
        let max_rpm = points
            .iter()
            .map(|p| p.rpm)
            .fold(declared.max(100.0), f64::max)
            * 1.1;
        let max_power = points.iter().map(|p| p.power).fold(1.0, f64::max) * 1.2;
        Ok(Self {
            path,
            expected: document.source().into(),
            points,
            selected: 0,
            max_rpm,
            max_power,
            required_rpm: declared,
            error: None,
        })
    }
    fn apply(&self) -> Result<Document, String> {
        if self.points.is_empty()
            || self
                .points
                .iter()
                .any(|p| !p.rpm.is_finite() || !p.power.is_finite() || p.rpm < 0.0 || p.power < 0.0 || p.power > 1.0)
            || self.points.windows(2).any(|p| p[0].rpm >= p[1].rpm)
        {
            return Err(
                "Les RPM doivent être croissants et RPMPower compris entre 0 et 1".into(),
            );
        }
        if self.points.last().is_none_or(|p| p.rpm < self.required_rpm) { return Err("Le dernier point doit atteindre MaxRPM".into()); }
        let mut doc = Document::parse(&self.expected).map_err(|e| e.to_string())?;
        for point in &self.points {
            let value = format!("{} {}", point.rpm, point.power);
            if let Some(section) = point.section {
                if let Some(index) = doc
                    .properties()
                    .iter()
                    .position(|p| p.section == Some(section) && p.key == "RPMPower")
                {
                    doc.set_value(index, &value).map_err(|e| e.to_string())?;
                } else {
                    doc.add_property(Some(section), "RPMPower", &value)
                        .map_err(|e| e.to_string())?;
                }
            } else {
                doc = Document::parse(&format!(
                    "{}\n{}{{\n    RPMPower: {value}\n}}\n",
                    doc.source(),
                    point.name
                ))
                .map_err(|e| e.to_string())?;
            }
        }
        Ok(doc)
    }
    pub fn show(&mut self, ctx: &egui::Context) -> (bool, Option<Document>) {
        let mut open = true;
        let mut applied = None;
        let mut cancel = false;
        egui::Window::new(crate::i18n::text("Courbe moteur"))
            .id(egui::Id::unique("engine-curve"))
            .open(&mut open)
            .default_size([700.0, 550.0])
            .show(ctx, |ui| {
                ui.label(self.path.file_name().unwrap_or_default().to_string_lossy());
                ui.label(crate::i18n::text(
                    "Glisser les points ou saisir RPM et RPMPower ci-dessous.",
                ));
                let (outer, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width().max(240.0), 250.0),
                    egui::Sense::hover(),
                );
                let rect = outer.shrink2(egui::vec2(40.0, 24.0));
                let painter = ui.painter().with_clip_rect(outer);
                painter.rect_filled(rect, 2.0, egui::Color32::from_gray(20));
                let position = |p: &Point| {
                    egui::pos2(
                        rect.left() + (p.rpm / self.max_rpm) as f32 * rect.width(),
                        rect.bottom() - (p.power / self.max_power) as f32 * rect.height(),
                    )
                };
                for i in 0..=4 {
                    let t = i as f32 / 4.0;
                    let x = rect.left() + rect.width() * t;
                    let y = rect.bottom() - rect.height() * t;
                    painter.line_segment(
                        [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                        egui::Stroke::new(1.0, egui::Color32::from_gray(50)),
                    );
                    painter.line_segment(
                        [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
                        egui::Stroke::new(1.0, egui::Color32::from_gray(50)),
                    );
                    painter.text(
                        egui::pos2(x, rect.bottom() + 4.0),
                        egui::Align2::CENTER_TOP,
                        format!("{:.0}", self.max_rpm * t as f64),
                        egui::FontId::proportional(11.0),
                        egui::Color32::GRAY,
                    );
                    painter.text(
                        egui::pos2(rect.left() - 4.0, y),
                        egui::Align2::RIGHT_CENTER,
                        format!("{:.2}", self.max_power * t as f64),
                        egui::FontId::proportional(11.0),
                        egui::Color32::GRAY,
                    );
                }
                for pair in self.points.windows(2) {
                    painter.line_segment(
                        [position(&pair[0]), position(&pair[1])],
                        egui::Stroke::new(2.0, egui::Color32::LIGHT_BLUE),
                    );
                }
                for index in 0..self.points.len() {
                    let pos = position(&self.points[index]);
                    let response = ui.interact(
                        egui::Rect::from_center_size(pos, egui::vec2(18.0, 18.0)),
                        ui.scope_id().with(("point", index)),
                        egui::Sense::click_and_drag(),
                    );
                    painter.circle_filled(
                        pos,
                        5.0,
                        if self.selected == index {
                            egui::Color32::YELLOW
                        } else {
                            egui::Color32::LIGHT_BLUE
                        },
                    );
                    if response.clicked() || response.drag_started() {
                        self.selected = index;
                    }
                    if response.dragged() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let lower = if index == 0 {
                                0.0
                            } else {
                                self.points[index - 1].rpm + 0.01
                            };
                            let upper = self
                                .points
                                .get(index + 1)
                                .map(|p| p.rpm - 0.01)
                                .unwrap_or(self.max_rpm);
                            if upper >= lower {
                                self.points[index].rpm =
                                    (((pos.x - rect.left()) / rect.width()) as f64 * self.max_rpm)
                                        .clamp(lower, upper);
                            }
                            self.points[index].power =
                                (((rect.bottom() - pos.y) / rect.height()) as f64 * self.max_power)
                                    .clamp(0.0, 1.0);
                        }
                    }
                }
                ui.label("RPM → · RPMPower ↑");
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for (index, point) in self.points.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.selectable_value(&mut self.selected, index, &point.name);
                                ui.label("RPM");
                                ui.add(
                                    egui::DragValue::new(&mut point.rpm)
                                        .speed(10.0)
                                        .range(0.0..=1_000_000.0),
                                );
                                ui.label("RPMPower");
                                ui.add(
                                    egui::DragValue::new(&mut point.power)
                                        .speed(0.01)
                                        .range(0.0..=1.0),
                                );
                            });
                        }
                    });
                if ui.button(crate::i18n::text("Ajouter un point")).clicked() {
                    let mut number = self.points.len() + 1;
                    while self
                        .points
                        .iter()
                        .any(|p| p.name == format!("Point_{number}"))
                    {
                        number += 1;
                    }
                    let rpm = self.points.last().map(|p| p.rpm + 500.0).unwrap_or(0.0);
                    self.points.push(Point {
                        section: None,
                        name: format!("Point_{number}"),
                        rpm,
                        power: 1.0,
                    });
                    self.max_rpm = self.max_rpm.max(rpm * 1.1);
                }
                if let Some(error) = &self.error {
                    ui.colored_label(crate::theme::ERROR, crate::i18n::text(error));
                }
                ui.horizontal(|ui| {
                    if ui.button(crate::i18n::text("Appliquer")).clicked() {
                        match self.apply() {
                            Ok(doc) => applied = Some(doc),
                            Err(e) => self.error = Some(e),
                        }
                    }
                    if ui.button(crate::i18n::text("Annuler")).clicked() {
                        cancel = true;
                    }
                });
            });
        (open && !cancel && applied.is_none(), applied)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_preserve_unrelated_properties_and_reject_duplicate_rpm() {
        let doc=Document::parse("// keep\nPower: 100\nMaxRPM: 1000\nPoint_1{\nRPMPower: 0 0\n}\nPoint_2{\nRPMPower: 1000 1\n}\n").unwrap();
        let mut curve = Curve::new("engine_a.dynx".into(), &doc).unwrap();
        curve.points[1].power = 0.75;
        let edited = curve.apply().unwrap();
        assert!(edited.source().starts_with("// keep\nPower: 100\n"));
        assert!(edited.source().contains("RPMPower: 1000 0.75"));
        let mut editor = crate::editor::Editor::from_document(doc.clone(), &curve.path);
        editor.replace_document(edited);
        assert!(editor.undo());
        assert_eq!(editor.document.source(), doc.source());
        curve.points[1].rpm = 0.0;
        assert!(curve.apply().is_err());
        curve.points[1].rpm = f64::NAN;
        assert!(curve.apply().is_err());
    }
}
