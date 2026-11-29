use cpm_core::Document;
use eframe::egui;
use std::path::PathBuf;
struct Point {
    section: Option<usize>,
    name: String,
    rpm: f64,
    power: f64,
}
struct Gear {
    section: usize,
    changed: bool,
    name: String,
    rpm: Option<[f64; 2]>,
    speed: Option<[f64; 2]>,
}
impl Gear {
    fn read(document: &Document) -> Vec<Self> {
        let range = |section, key| -> Option<[f64; 2]> {
            let property = document
                .properties()
                .iter()
                .find(|p| p.section == Some(section) && p.key == key)?;
            let values: Vec<f64> = property
                .value
                .split_whitespace()
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?;
            (values.len() == 2 && values.iter().all(|v| v.is_finite()))
                .then(|| [values[0], values[1]])
        };
        let mut gears: Vec<_> = document
            .sections()
            .iter()
            .enumerate()
            .filter(|(_, s)| s.parent.is_none() && s.name.to_ascii_lowercase().starts_with("gear_"))
            .map(|(index, section)| Self {
                section: index,
                changed: false,
                name: section.name.clone(),
                rpm: range(index, "RPMRange").filter(|r| r[0] >= 0.0 && r[1] >= r[0]),
                speed: range(index, "SpeedRange"),
            })
            .collect();
        gears.sort_by_key(|g| {
            g.name
                .rsplit_once('_')
                .and_then(|(_, n)| n.parse::<u32>().ok())
                .unwrap_or(u32::MAX)
        });
        gears
    }
    fn color(index: usize) -> egui::Color32 {
        [
            egui::Color32::from_rgb(88, 180, 255),
            egui::Color32::from_rgb(245, 185, 75),
            egui::Color32::from_rgb(112, 213, 157),
            egui::Color32::from_rgb(208, 139, 240),
            egui::Color32::from_rgb(245, 130, 145),
            egui::Color32::from_rgb(95, 216, 216),
        ][index % 6]
    }
}
pub struct Curve {
    pub path: PathBuf,
    pub expected: String,
    points: Vec<Point>,
    gears: Vec<Gear>,
    show_gears: bool,
    selected_gear: Option<usize>,
    #[cfg(test)]
    gear_handles: std::collections::BTreeMap<(usize, usize), egui::Rect>,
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
        let gears = Gear::read(document);
        let max_gear_rpm = gears
            .iter()
            .filter_map(|g| g.rpm)
            .map(|r| r[1])
            .fold(0.0, f64::max);
        let max_rpm = points
            .iter()
            .map(|p| p.rpm)
            .fold(declared.max(max_gear_rpm).max(100.0), f64::max)
            * 1.1;
        let max_power = points.iter().map(|p| p.power).fold(1.0, f64::max) * 1.2;
        Ok(Self {
            path,
            expected: document.source().into(),
            points,
            gears,
            show_gears: true,
            selected_gear: None,
            #[cfg(test)]
            gear_handles: Default::default(),
            selected: 0,
            max_rpm,
            max_power,
            required_rpm: declared,
            error: None,
        })
    }
    fn apply(&self) -> Result<Document, String> {
        if self.points.is_empty()
            || self.points.iter().any(|p| {
                !p.rpm.is_finite()
                    || !p.power.is_finite()
                    || p.rpm < 0.0
                    || p.power < 0.0
                    || p.power > 1.0
            })
            || self.points.windows(2).any(|p| p[0].rpm >= p[1].rpm)
        {
            return Err("Les RPM doivent être croissants et RPMPower compris entre 0 et 1".into());
        }
        if self.points.last().is_none_or(|p| p.rpm < self.required_rpm) {
            return Err("Le dernier point doit atteindre MaxRPM".into());
        }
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
        for gear in self.gears.iter().filter(|g| g.changed) {
            let rpm = gear
                .rpm
                .ok_or_else(|| format!("RPMRange invalide : {}", gear.name))?;
            let speed = gear
                .speed
                .ok_or_else(|| format!("SpeedRange invalide : {}", gear.name))?;
            if rpm.iter().any(|v| !v.is_finite() || v.fract() != 0.0)
                || rpm[0] < 0.0
                || rpm[1] <= rpm[0]
            {
                return Err(format!("RPMRange invalide : {}", gear.name));
            }
            if speed.iter().any(|v| !v.is_finite() || v.fract() != 0.0) {
                return Err(format!("SpeedRange invalide : {}", gear.name));
            }
            for (key, values) in [("RPMRange", rpm), ("SpeedRange", speed)] {
                let text = format!("{} {}", values[0], values[1]);
                if let Some(index) = doc
                    .properties()
                    .iter()
                    .position(|p| p.section == Some(gear.section) && p.key == key)
                {
                    doc.set_value(index, &text).map_err(|e| e.to_string())?;
                } else {
                    doc.add_property(Some(gear.section), key, &text)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(doc)
    }
    pub fn show(&mut self, ctx: &egui::Context) -> (bool, Option<Document>) {
        #[cfg(test)]
        self.gear_handles.clear();
        let mut open = true;
        let mut applied = None;
        let mut cancel = false;
        egui::Window::new(crate::i18n::text("Courbe moteur"))
            .id(egui::Id::unique("engine-curve"))
            .open(&mut open)
            .default_size([760.0, 650.0])
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label(self.path.file_name().unwrap_or_default().to_string_lossy());
                ui.label(crate::i18n::text(
                    "Glisser les points ou saisir RPM et RPMPower ci-dessous.",
                ));
                if self.show_gears {
                    if let Some(gear) = self.selected_gear.and_then(|i| self.gears.get(i)) {
                        let rpm = gear.rpm.map(|r| format!("{} → {}",r[0],r[1])).unwrap_or_else(|| crate::i18n::text("Absent ou invalide"));
                        let speed = gear.speed.map(|r| format!("{} → {} km/h",r[0],r[1])).unwrap_or_else(|| crate::i18n::text("Absent ou invalide"));
                        ui.label(format!("{} · RPMRange: {} · SpeedRange: {}",gear.name,rpm,speed));
                    }
                }
                let (outer, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width().max(240.0), 250.0),
                    egui::Sense::hover(),
                );
                let rect = egui::Rect::from_min_max(outer.min + egui::vec2(88.0, 24.0), outer.max - egui::vec2(24.0, 24.0));
                let painter = ui.painter().with_clip_rect(outer);
                painter.rect_filled(rect, 2.0, egui::Color32::from_gray(20));
                if self.show_gears {
                    if let Some(index) = self.selected_gear {
                        if let Some(range) = self.gears.get(index).and_then(|g| g.rpm) {
                            let left = rect.left()+(range[0]/self.max_rpm) as f32*rect.width();
                            let right = rect.left()+(range[1]/self.max_rpm) as f32*rect.width();
                            let color = Gear::color(index);
                            painter.rect_filled(egui::Rect::from_min_max(egui::pos2(left,rect.top()),egui::pos2(right,rect.bottom())),0.0,color.gamma_multiply(0.22));
                            for x in [left,right] { painter.line_segment([egui::pos2(x,rect.top()),egui::pos2(x,rect.bottom())],egui::Stroke::new(1.5,color)); }
                        }
                    }
                }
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
                if !self.gears.is_empty() {
                    ui.checkbox(&mut self.show_gears, crate::i18n::text("Afficher les rapports de boîte"));
                    if self.show_gears {
                        ui.small(crate::i18n::text("Cliquer sur un rapport pour repérer sa plage sur la courbe. Survol : vitesse en km/h."));
                        egui::ScrollArea::vertical().id_salt("curve-gears").max_height(150.0).show(ui, |ui| {
                            for (index, gear) in self.gears.iter_mut().enumerate() {
                                let (lane, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(),24.0), egui::Sense::click());
                                if response.clicked() { self.selected_gear = if self.selected_gear == Some(index) { None } else { Some(index) }; }
                                let painter = ui.painter().with_clip_rect(lane);
                                let color = Gear::color(index);
                                painter.text(egui::pos2(lane.left()+4.0,lane.center().y),egui::Align2::LEFT_CENTER,&gear.name,egui::FontId::proportional(12.0),if self.selected_gear==Some(index) { egui::Color32::WHITE } else { color });
                                // Same RPM axis as the power curve, leaving room for Gear_N labels.
                                let start = rect.left().max(lane.left()+82.0);
                                let width = (rect.right()-start).max(1.0);
                                if let Some(range) = gear.rpm {
                                    let a = egui::pos2(start+(range[0]/self.max_rpm) as f32*width,lane.center().y);
                                    let b = egui::pos2(start+(range[1]/self.max_rpm) as f32*width,lane.center().y);
                                    painter.line_segment([egui::pos2(start,a.y),egui::pos2(start+width,a.y)],egui::Stroke::new(1.0,egui::Color32::from_gray(55)));
                                    painter.line_segment([a,b],egui::Stroke::new(if self.selected_gear==Some(index) { 6.0 } else { 3.0 },color));
                                    painter.circle_filled(a,3.0,color); painter.circle_filled(b,3.0,color);
                                    for (end, point) in [a,b].iter().enumerate() {
                                        let handle = ui.interact(egui::Rect::from_center_size(*point,egui::vec2(14.0,22.0)),ui.scope_id().with(("gear-end",index,end)),egui::Sense::drag());
                                        #[cfg(test)]
                                        self.gear_handles.insert((index,end),handle.rect);
                                        if handle.drag_started() { self.selected_gear=Some(index); }
                                        if handle.dragged() { if let Some(pos)=handle.interact_pointer_pos() {
                                            let value=(((pos.x-start)/width) as f64*self.max_rpm).clamp(0.0,self.max_rpm).round();
                                            let mut edited=gear.rpm.unwrap();
                                            edited[end]=if end==0 { value.min((edited[1]-1.0).max(0.0)) } else { value.max(edited[0]+1.0) };
                                            gear.rpm=Some(edited); gear.changed=true;
                                        }}
                                    }
                                    response.on_hover_text(format!("{}\nRPMRange: {} → {}\nSpeedRange: {}",gear.name,range[0],range[1],gear.speed.map(|r| format!("{} → {} km/h",r[0],r[1])).unwrap_or_else(|| crate::i18n::text("Absent ou invalide"))));
                                } else {
                                    painter.text(egui::pos2(start,lane.center().y),egui::Align2::LEFT_CENTER,crate::i18n::text("RPMRange absent ou invalide"),egui::FontId::proportional(12.0),crate::theme::ERROR);
                                }
                            }
                        });
                    }
                }

                if let Some(gear) = self.selected_gear.and_then(|i| self.gears.get_mut(i)) {
                    ui.group(|ui| {
                        ui.label(&gear.name);
                        ui.small(crate::i18n::text("Glisser les extrémités du rapport ou modifier ses plages ici."));
                        for (key, range) in [("RPMRange", &mut gear.rpm), ("SpeedRange", &mut gear.speed)] {
                            ui.horizontal(|ui| {
                                ui.label(key);
                                if let Some(values) = range {
                                    for value in values { if ui.add(egui::DragValue::new(value).speed(1.0).max_decimals(0)).changed() { gear.changed=true; } }
                                    if key=="SpeedRange" { ui.label("km/h"); }
                                } else if ui.button(crate::i18n::text("Renseigner la plage")).clicked() {
                                    *range = Some(if key=="RPMRange" { [0.0,self.required_rpm.max(1.0)] } else { [0.0,20.0] }); gear.changed=true;
                                }
                            });
                        }
                    });
                }
                egui::ScrollArea::vertical()
                    .id_salt("curve-points")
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
                let largest_rpm = self.points.iter().map(|p| p.rpm).filter(|v| v.is_finite()).fold(0.0, f64::max);
                if !ui.input(|i|i.pointer.primary_down()) { self.max_rpm = self.max_rpm.max(largest_rpm * 1.1).max(self.gears.iter().filter_map(|g|g.rpm).map(|r|r[1]).filter(|v|v.is_finite()).fold(0.0,f64::max)*1.1); }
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
    fn gear_endpoint_drag_updates_range_without_zooming_axis_during_gesture() {
        let doc=Document::parse("MaxRPM: 5000\nGear_2{\nRPMRange: 800 3000\nSpeedRange: 0 20\n}\nPoint_0{\nRPMPower: 0 0\n}\nPoint_1{\nRPMPower: 5000 1\n}\n").unwrap();
        let mut curve = Curve::new("engine_test.dynx".into(), &doc).unwrap();
        let ctx = egui::Context::default();
        let frame = |curve: &mut Curve, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1300.0, 1000.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    curve.show(ui.ctx());
                },
            );
            output.textures_delta.clear();
        };
        for _ in 0..3 {
            frame(&mut curve, vec![]);
        }
        let end = curve.gear_handles[&(0, 1)].center();
        let axis = curve.max_rpm;
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut curve,
            vec![egui::Event::PointerMoved(end), pointer(end, true)],
        );
        let moved = end + egui::vec2(40.0, 0.0);
        frame(&mut curve, vec![egui::Event::PointerMoved(moved)]);
        for _ in 0..3 {
            frame(&mut curve, vec![]);
            assert_eq!(curve.max_rpm, axis);
        }
        frame(&mut curve, vec![pointer(moved, false)]);
        assert!(curve.gears[0].changed);
        assert!(curve.gears[0].rpm.unwrap()[1] > 3000.0);
        assert!(curve.apply().unwrap().source().contains("SpeedRange: 0 20"));
    }
    #[test]
    fn gears_use_rpm_ranges_and_preserve_reverse_speeds_and_configuration() {
        let source = "MaxRPM: 5000\nGear_10{\nRPMRange: 900 5500\nSpeedRange: 90 200\n}\nGear_0{\nRPMRange: 800 5000\nSpeedRange: 0 -30\n}\nGear_2{\nRPMRange: invalid\nSpeedRange: 0 20\n}\nPoint_1{\nRPMPower: 0 0\n}\nPoint_2{\nRPMPower: 5500 1\n}\n";
        let document = Document::parse(source).unwrap();
        let curve = Curve::new("engine_test.dynx".into(), &document).unwrap();
        assert_eq!(
            curve
                .gears
                .iter()
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>(),
            ["Gear_0", "Gear_2", "Gear_10"]
        );
        assert_eq!(curve.gears[0].speed, Some([0.0, -30.0]));
        assert_eq!(curve.gears[0].rpm, Some([800.0, 5000.0]));
        assert!(curve.gears[1].rpm.is_none());
        assert!(curve.max_rpm > 5500.0);
        let applied = curve.apply().unwrap();
        assert!(applied
            .source()
            .contains("RPMRange: invalid\nSpeedRange: 0 20"));
        assert!(applied.source().contains("SpeedRange: 0 -30"));
    }
    #[test]
    fn gear_edits_use_section_identity_preserve_reverse_and_undo_together() {
        let source="// keep\nMaxRPM: 5000\nGear_2{\nRPMRange: 800 3000\nSpeedRange: 0 20\n}\nGear_0{\nRPMRange: 800 5000\nSpeedRange: 0 -30\n}\nPoint_0{\nRPMPower: 0 0\n}\nPoint_1{\nRPMPower: 5000 1\n}\n";
        let doc = Document::parse(source).unwrap();
        let mut curve = Curve::new("engine_test.dynx".into(), &doc).unwrap();
        curve.gears[0].speed = Some([0.0, -45.0]);
        curve.gears[0].changed = true;
        curve.gears[1].rpm = Some([900.0, 3500.0]);
        curve.gears[1].changed = true;
        let edited = curve.apply().unwrap();
        assert!(edited.source().contains("RPMRange: 900 3500"));
        assert!(edited.source().contains("SpeedRange: 0 -45"));
        let mut editor = crate::editor::Editor::from_document(doc, &curve.path);
        editor.replace_document(edited);
        editor.undo();
        assert_eq!(editor.document.source(), source);
        curve.gears[0].rpm = Some([2000.0, 1000.0]);
        assert!(curve.apply().is_err());
    }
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
