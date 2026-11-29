//! Pack reads and device ownership stay on a worker; the UI sends playback commands.
use cpm_core::{Document, Pack};
use eframe::egui;
use rodio::Source;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Cursor,
    path::PathBuf,
    sync::mpsc,
    time::Duration,
};
struct Row {
    label: String,
    resource: Result<PathBuf, String>,
    config: Option<PathBuf>,
    section: Option<usize>,
}
pub enum Action {
    Refresh,
    Locate(PathBuf, Option<usize>),
}
enum Command {
    Play(PathBuf, bool, f32, f32),
    Pause,
    Resume,
    Stop,
    Volume(f32),
    Speed(f32),
}
enum Event {
    Rows(Vec<Row>),
    Error(String),
    Position(f32, bool),
}
pub struct Audio {
    tx: mpsc::Sender<Command>,
    rx: mpsc::Receiver<Event>,
    rows: Vec<Row>,
    search: String,
    volume: f32,
    speed: f32,
    looping: bool,
    paused: bool,
    playing: Option<PathBuf>,
    position: f32,
    error: Option<String>,
    loaded: bool,
}
impl Audio {
    pub fn new(pack: Pack, documents: BTreeMap<PathBuf, Document>, ctx: egui::Context) -> Self {
        let (tx, commands) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        std::thread::spawn(move || worker(pack, documents, commands, events, ctx));
        Self {
            tx,
            rx,
            rows: Vec::new(),
            search: String::new(),
            volume: 0.5,
            speed: 1.0,
            looping: false,
            paused: false,
            playing: None,
            position: 0.0,
            error: None,
            loaded: false,
        }
    }
    pub fn show(&mut self, ctx: &egui::Context) -> (bool, Option<Action>) {
        for event in self.rx.try_iter() {
            match event {
                Event::Rows(rows) => {
                    self.rows = rows;
                    self.loaded = true;
                }
                Event::Error(e) => {
                    self.error = Some(e);
                    self.playing = None;
                }
                Event::Position(seconds, done) => {
                    self.position = seconds;
                    if done {
                        self.playing = None;
                        self.paused = false;
                    }
                }
            }
        }
        let mut open = true;
        let mut action = None;
        egui::Window::new(crate::i18n::text("Sons du pack"))
            .id(egui::Id::unique("pack-audio"))
            .open(&mut open)
            .default_size([750.0, 500.0])
            .show(ctx, |ui| {
                ui.label(crate::i18n::text(
                    "Écoute des fichiers du pack · Les sons DynamX doivent être au format .ogg.",
                ));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text(crate::i18n::text("Rechercher un son…")),
                    );
                    if ui.button(crate::i18n::text("Actualiser")).clicked() {
                        action = Some(Action::Refresh);
                    }
                });
                ui.horizontal(|ui| {
                    ui.checkbox(
                        &mut self.looping,
                        crate::i18n::text("Boucle au prochain lancement"),
                    );
                    if ui
                        .add(
                            egui::Slider::new(&mut self.volume, 0.0..=1.0)
                                .text(crate::i18n::text("Volume")),
                        )
                        .changed()
                    {
                        let _ = self.tx.send(Command::Volume(self.volume));
                    }
                    if ui
                        .add(
                            egui::Slider::new(&mut self.speed, 0.25..=2.0)
                                .text(crate::i18n::text("Hauteur / vitesse")),
                        )
                        .changed()
                    {
                        let _ = self.tx.send(Command::Speed(self.speed));
                    }
                });
                if let Some(path) = &self.playing {
                    ui.label(format!("{} · {:.1} s", path.display(), self.position));
                    ui.horizontal(|ui| {
                        if ui
                            .button(crate::i18n::text(if self.paused {
                                "Reprendre"
                            } else {
                                "Pause"
                            }))
                            .clicked()
                        {
                            let _ = self.tx.send(if self.paused {
                                Command::Resume
                            } else {
                                Command::Pause
                            });
                            self.paused = !self.paused;
                        }
                        if ui.button(crate::i18n::text("Arrêter")).clicked() {
                            let _ = self.tx.send(Command::Stop);
                            self.playing = None;
                        }
                    });
                }
                if let Some(error) = &self.error {
                    ui.colored_label(crate::theme::ERROR, crate::i18n::text(error));
                }
                if !self.loaded {
                    ui.spinner();
                }
                let search = self.search.to_lowercase();
                egui::ScrollArea::vertical()
                    .max_height(400.0)
                    .show(ui, |ui| {
                        for (index, row) in self
                            .rows
                            .iter()
                            .enumerate()
                            .filter(|(_, r)| r.label.to_lowercase().contains(&search))
                        {
                            ui.push_id(index, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    match &row.resource {
                                        Ok(path) => {
                                            if ui.button(crate::i18n::text("Écouter")).clicked() {
                                                let _ = self.tx.send(Command::Play(
                                                    path.clone(),
                                                    self.looping,
                                                    self.volume,
                                                    self.speed,
                                                ));
                                                self.playing = Some(path.clone());
                                                self.paused = false;
                                                self.position = 0.0;
                                                self.error = None;
                                            }
                                            ui.label(&row.label)
                                                .on_hover_text(path.display().to_string());
                                        }
                                        Err(error) => {
                                            ui.colored_label(crate::theme::ERROR, &row.label)
                                                .on_hover_text(crate::i18n::text(error));
                                        }
                                    }
                                    if let Some(config) = &row.config {
                                        if ui
                                            .small_button(crate::i18n::text("Configuration"))
                                            .clicked()
                                        {
                                            action =
                                                Some(Action::Locate(config.clone(), row.section));
                                        }
                                    }
                                });
                                ui.separator();
                            });
                        }
                        if self.loaded && self.rows.is_empty() {
                            ui.label(crate::i18n::text("Aucun son dans ce pack"));
                        }
                    });
            });
        if self.playing.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        (open, action)
    }
}
impl Drop for Audio {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
    }
}
fn rows(pack: &Pack, documents: &BTreeMap<PathBuf, Document>) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut referenced = BTreeSet::new();
    for (index, path) in pack.configs().iter().enumerate() {
        let document = documents
            .get(path)
            .cloned()
            .map(Ok)
            .unwrap_or_else(|| pack.read_config(index));
        if let Ok(doc) = document {
            for property in doc
                .properties()
                .iter()
                .filter(|p| p.key == "Sound" && !p.value.trim().is_empty())
            {
                let resource = pack.resolve_sound(path, &property.value);
                if let Ok(path) = &resource {
                    referenced.insert(path.clone());
                }
                let section = property
                    .section
                    .and_then(|s| doc.sections().get(s))
                    .map(|s| s.name.as_str())
                    .unwrap_or("");
                rows.push(Row {
                    label: format!("{} · {} · {}", path.display(), section, property.value),
                    resource,
                    config: Some(path.clone()),
                    section: property.section,
                });
            }
        }
    }
    for path in pack
        .audio_resources()
        .into_iter()
        .filter(|p| !referenced.contains(p))
    {
        rows.push(Row {
            label: path.display().to_string(),
            resource: Ok(path),
            config: None,
            section: None,
        });
    }
    rows
}
fn worker(
    pack: Pack,
    documents: BTreeMap<PathBuf, Document>,
    commands: mpsc::Receiver<Command>,
    events: mpsc::Sender<Event>,
    ctx: egui::Context,
) {
    if events.send(Event::Rows(rows(&pack, &documents))).is_err() {
        return;
    }
    ctx.request_repaint();
    let mut stream = None;
    let mut sink: Option<rodio::Sink> = None;
    loop {
        let command = match commands.recv_timeout(Duration::from_millis(100)) {
            Ok(command) => command,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(sink) = &sink {
                    if events
                        .send(Event::Position(sink.get_pos().as_secs_f32(), sink.empty()))
                        .is_err()
                    {
                        break;
                    }
                    ctx.request_repaint();
                }
                if sink.as_ref().is_some_and(rodio::Sink::empty) {
                    sink.take();
                }
                continue;
            }
        };
        match command {
            Command::Play(path, looping, volume, speed) => {
                sink.take();
                let result = (|| -> Result<rodio::Sink, String> {
                    let bytes = pack.read_resource(&path, 64 * 1024 * 1024)?;
                    let source = rodio::Decoder::try_from(Cursor::new(bytes))
                        .map_err(|e| format!("Décodage audio : {e}"))?;
                    if stream.is_none() {
                        stream = Some(
                            rodio::OutputStreamBuilder::open_default_stream()
                                .map_err(|e| format!("Sortie audio : {e}"))?,
                        );
                    }
                    let player = rodio::Sink::connect_new(stream.as_ref().unwrap().mixer());
                    player.set_volume(volume);
                    player.set_speed(speed);
                    if looping {
                        player.append(source.repeat_infinite());
                    } else {
                        player.append(source);
                    }
                    Ok(player)
                })();
                match result {
                    Ok(player) => sink = Some(player),
                    Err(e) => {
                        let _ = events.send(Event::Error(e));
                        ctx.request_repaint();
                    }
                }
            }
            Command::Stop => {
                sink.take();
            }
            Command::Pause => {
                if let Some(s) = &sink {
                    s.pause();
                }
            }
            Command::Resume => {
                if let Some(s) = &sink {
                    s.play();
                }
            }
            Command::Volume(volume) => {
                if let Some(s) = &sink {
                    s.set_volume(volume);
                }
            }
            Command::Speed(speed) => {
                if let Some(s) = &sink {
                    s.set_speed(speed);
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_missing_and_unsaved_references_with_namespace_and_extension() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("assets/dynamxmod/sounds")).unwrap();
        std::fs::write(root.path().join("pack_info.dynx"), "PackName: test\n").unwrap();
        std::fs::write(
            root.path().join("sounds_a.dynx"),
            "Starting{\nSound: missing\n}\n",
        )
        .unwrap();
        std::fs::write(root.path().join("assets/dynamxmod/sounds/start.ogg"), []).unwrap();
        let pack = Pack::open(root.path()).unwrap();
        let listed = rows(&pack, &BTreeMap::new());
        assert!(listed.iter().any(|r| r.resource.is_err()));
        let docs = BTreeMap::from([(
            PathBuf::from("sounds_a.dynx"),
            Document::parse("Starting{\nSound: dynamxmod:start\n}\n").unwrap(),
        )]);
        let listed = rows(&pack, &docs);
        assert_eq!(listed.len(), 1);
        assert!(listed[0].resource.is_ok());
        assert!(pack
            .resolve_sound(std::path::Path::new("sounds_a.dynx"), "../../escape")
            .is_err());
    }
    #[test]
    fn decodes_wav_without_opening_a_device_and_rejects_invalid_data() {
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend(38u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(8000u32.to_le_bytes());
        wav.extend(16000u32.to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(2u32.to_le_bytes());
        wav.extend(0i16.to_le_bytes());
        let mut decoder = rodio::Decoder::try_from(Cursor::new(wav)).unwrap();
        assert_eq!(decoder.next(), Some(0.0));
        assert!(rodio::Decoder::try_from(Cursor::new(vec![0; 32])).is_err());
    }
}
