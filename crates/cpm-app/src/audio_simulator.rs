use cpm_core::{Document, EngineSoundTrack, Pack};
use eframe::egui;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Cursor,
    path::PathBuf,
    sync::{mpsc, Arc},
    time::Duration,
};
struct SoundConfig {
    path: PathBuf,
    tracks: Vec<EngineSoundTrack>,
    error: Option<String>,
}
#[derive(Clone, Copy, PartialEq)]
struct State {
    config: usize,
    interior: bool,
    rpm: f64,
    volume: f32,
    running: bool,
    start: u64,
}
impl Default for State {
    fn default() -> Self {
        Self {
            config: 0,
            interior: true,
            rpm: 900.0,
            volume: 0.5,
            running: false,
            start: 0,
        }
    }
}
enum Event {
    Ready(Vec<SoundConfig>),
    Error(String),
}
pub enum Action {
    Refresh,
    Locate(PathBuf, usize),
}
pub struct Simulator {
    source: PathBuf,
    tx: mpsc::SyncSender<State>,
    rx: mpsc::Receiver<Event>,
    configs: Vec<SoundConfig>,
    state: State,
    last: Option<State>,
    preferred: Option<PathBuf>,
    error: Option<String>,
    loading: bool,
}
impl Simulator {
    pub fn new(
        pack: Pack,
        documents: BTreeMap<PathBuf, Document>,
        preferred: Option<PathBuf>,
        ctx: egui::Context,
    ) -> Self {
        let source = pack.source().to_owned();
        let (tx, commands) = mpsc::sync_channel(1);
        let (events, rx) = mpsc::channel();
        std::thread::spawn(move || worker(pack, documents, commands, events, ctx));
        Self {
            source,
            tx,
            rx,
            configs: Vec::new(),
            state: State::default(),
            last: None,
            preferred,
            error: None,
            loading: true,
        }
    }
    pub fn matches(&self, pack: Option<&Pack>) -> bool {
        pack.is_some_and(|p| p.source() == self.source)
    }
    pub fn show(&mut self, ctx: &egui::Context) -> (bool, Option<Action>) {
        for event in self.rx.try_iter() {
            match event {
                Event::Ready(configs) => {
                    self.configs = configs;
                    self.loading = false;
                    if let Some(path) = &self.preferred {
                        if let Some(index) = self.configs.iter().position(|c| &c.path == path) {
                            self.state.config = index;
                        }
                    }
                }
                Event::Error(e) => {
                    self.error = Some(e);
                    self.state.running = false;
                }
            }
        }
        let mut open = true;
        let mut action = None;
        egui::Window::new(crate::i18n::text("Simulation sonore moteur")).id(egui::Id::unique("engine-sound")).open(&mut open).default_size([760.0,530.0]).vscroll(true).show(ctx,|ui|{
            ui.weak(crate::i18n::text("Écoute par RPM avec transition entre plages · approximation sans acoustique Minecraft ni événements d’addon."));
            if self.loading {ui.spinner();}
            if ui.button(crate::i18n::text("Actualiser")).clicked(){action=Some(Action::Refresh);}
            if self.configs.is_empty()&&!self.loading {ui.label(crate::i18n::text("Aucune configuration de sons moteur"));}
            if let Some(config)=self.configs.get(self.state.config){
                let before=self.state.config;
                egui::ComboBox::from_id_salt("engine-sound-config").selected_text(config.path.display().to_string()).show_ui(ui,|ui|{
                    for (index,config) in self.configs.iter().enumerate(){ui.selectable_value(&mut self.state.config,index,config.path.display().to_string());}
                });
                if before!=self.state.config {self.error=None;}
                let config=&self.configs[self.state.config];
                ui.horizontal(|ui|{ui.selectable_value(&mut self.state.interior,true,crate::i18n::text("Intérieur"));ui.selectable_value(&mut self.state.interior,false,crate::i18n::text("Extérieur"));});
                let maximum=config.tracks.iter().filter_map(|t|t.range).map(|r|r[1]).fold(1000.0,f64::max);
                self.state.rpm=self.state.rpm.clamp(0.0,maximum);
                ui.add(egui::Slider::new(&mut self.state.rpm,0.0..=maximum).text("RPM"));
                ui.add(egui::Slider::new(&mut self.state.volume,0.0..=1.0).text(crate::i18n::text("Volume")));
                ui.horizontal(|ui|{
                    if ui.button(crate::i18n::text(if self.state.running {"Arrêter"}else{"Écouter"})).clicked(){self.state.running = !self.state.running;self.error=None;}
                    if ui.add_enabled(self.state.running,egui::Button::new(crate::i18n::text("Jouer le démarrage"))).clicked(){self.state.start=self.state.start.wrapping_add(1);}
                });
                if let Some(error)=&config.error{ui.colored_label(crate::theme::ERROR,crate::i18n::text(error));}
                let mix=EngineSoundTrack::mix(&config.tracks,self.state.interior,self.state.rpm);
                if mix.is_empty(){ui.label(crate::i18n::text("Aucune plage sonore à ce régime"));}
                egui::ScrollArea::vertical().max_height(280.0).show(ui,|ui|{
                    for (index,track) in config.tracks.iter().enumerate().filter(|(_,t)|t.interior==self.state.interior){ui.push_id(index,|ui|{
                        ui.horizontal_wrapped(|ui|{
                            let active=mix.iter().find(|m|m.track==index);
                            ui.label(egui::RichText::new(&track.name).color(if active.is_some(){egui::Color32::LIGHT_GREEN}else{ui.visuals().text_color()}));
                            if let Some(m)=active {ui.label(format!("{:.0}% · Pitch {:.2}",m.gain*100.0,m.pitch));}
                            match &track.resource{Ok(path)=>{ui.weak(path.display().to_string());},Err(e)=>{ui.colored_label(crate::theme::ERROR,crate::i18n::text(e));}}
                            if ui.small_button(crate::i18n::text("Configuration")).clicked(){action=Some(Action::Locate(config.path.clone(),track.section));}
                        });
                    });}
                });
            }
            if let Some(error)=&self.error{ui.colored_label(crate::theme::ERROR,crate::i18n::text(error));}
        });
        if self.last != Some(self.state) {
            match self.tx.try_send(self.state) {
                Ok(()) => self.last = Some(self.state),
                Err(mpsc::TrySendError::Full(_)) => {
                    ctx.request_repaint_after(Duration::from_millis(16))
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    self.error = Some("Simulation sonore interrompue".into());
                    self.state.running = false;
                    self.last = Some(self.state);
                }
            }
        }
        (open, action)
    }
}
fn configurations(pack: &Pack, documents: &BTreeMap<PathBuf, Document>) -> Vec<SoundConfig> {
    pack.configs()
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            p.file_name().is_some_and(|n| {
                n.to_string_lossy()
                    .to_ascii_lowercase()
                    .starts_with("sound")
            })
        })
        .map(|(index, path)| {
            match documents
                .get(path)
                .cloned()
                .map(Ok)
                .unwrap_or_else(|| pack.read_config(index))
            {
                Ok(doc) => SoundConfig {
                    path: path.clone(),
                    tracks: EngineSoundTrack::read(pack, path, &doc),
                    error: None,
                },
                Err(error) => SoundConfig {
                    path: path.clone(),
                    tracks: Vec::new(),
                    error: Some(error),
                },
            }
        })
        .collect()
}
fn worker(
    pack: Pack,
    documents: BTreeMap<PathBuf, Document>,
    commands: mpsc::Receiver<State>,
    events: mpsc::Sender<Event>,
    ctx: egui::Context,
) {
    let configs = configurations(&pack, &documents);
    let tracks: Vec<Vec<EngineSoundTrack>> = configs.iter().map(|c| c.tracks.clone()).collect();
    if events.send(Event::Ready(configs)).is_err() {
        return;
    }
    ctx.request_repaint();
    let mut stream = None;
    let mut voices: BTreeMap<usize, rodio::Sink> = BTreeMap::new();
    let mut startup: Option<rodio::Sink> = None;
    let mut cache: BTreeMap<PathBuf, Arc<[u8]>> = BTreeMap::new();
    let mut previous = State::default();
    let mut failed = BTreeSet::new();
    while let Ok(mut state) = commands.recv() {
        // RPM/volume messages are complete states; keep only the most recent pending state.
        for newer in commands.try_iter() {
            state = newer;
        }
        if state.config != previous.config || state.interior != previous.interior || !state.running
        {
            voices.clear();
            startup = None;
            failed.clear();
        }
        if state.running {
            if let Some(tracks) = tracks.get(state.config) {
                let mut mix = EngineSoundTrack::mix(tracks, state.interior, state.rpm);
                mix.retain(|m| m.gain > 0.001);
                mix.sort_by(|a, b| b.gain.total_cmp(&a.gain));
                mix.truncate(4);
                voices.retain(|index, _| mix.iter().any(|m| m.track == *index));
                let result = (|| -> Result<(), String> {
                    if stream.is_none() {
                        stream = Some(
                            rodio::OutputStreamBuilder::open_default_stream()
                                .map_err(|e| format!("Sortie audio : {e}"))?,
                        );
                    }
                    let stream = stream.as_ref().unwrap();
                    for m in mix {
                        if !voices.contains_key(&m.track) && !failed.contains(&m.track) {
                            let path = tracks[m.track].resource.as_ref().unwrap();
                            let loaded = load_bytes(&pack, path, &mut cache).and_then(|bytes| {
                                let len = bytes.len() as u64;
                                rodio::Decoder::builder()
                                    .with_data(Cursor::new(bytes))
                                    .with_byte_len(len)
                                    .with_seekable(true)
                                    .build_looped()
                                    .map_err(|e| format!("Décodage audio : {e}"))
                            });
                            match loaded {
                                Ok(source) => {
                                    let sink = rodio::Sink::connect_new(stream.mixer());
                                    sink.set_volume(0.0);
                                    sink.append(source);
                                    voices.insert(m.track, sink);
                                }
                                Err(error) => {
                                    failed.insert(m.track);
                                    return Err(error);
                                }
                            }
                        }
                        if let Some(sink) = voices.get(&m.track) {
                            sink.set_volume(state.volume * m.gain);
                            if m.pitch <= 0.0 {
                                sink.pause();
                            } else {
                                sink.set_speed(m.pitch.max(0.01));
                                sink.play();
                            }
                        }
                    }
                    if state.start != previous.start {
                        if let Some(track) = tracks.iter().find(|t| {
                            t.interior == state.interior && t.starting && t.resource.is_ok()
                        }) {
                            let bytes =
                                load_bytes(&pack, track.resource.as_ref().unwrap(), &mut cache)?;
                            let source = rodio::Decoder::try_from(Cursor::new(bytes))
                                .map_err(|e| format!("Décodage audio : {e}"))?;
                            let sink = rodio::Sink::connect_new(stream.mixer());
                            sink.set_volume(state.volume);
                            sink.append(source);
                            startup = Some(sink);
                        }
                    }
                    if let Some(sink) = &startup {
                        sink.set_volume(state.volume);
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    voices.clear();
                    startup = None;
                    let _ = events.send(Event::Error(error));
                    ctx.request_repaint();
                }
            }
        }
        previous = state;
    }
}
fn load_bytes(
    pack: &Pack,
    path: &PathBuf,
    cache: &mut BTreeMap<PathBuf, Arc<[u8]>>,
) -> Result<Arc<[u8]>, String> {
    if let Some(bytes) = cache.get(path) {
        return Ok(bytes.clone());
    }
    let bytes: Arc<[u8]> = pack.read_resource(path, 32 * 1024 * 1024)?.into();
    if cache.values().map(|v| v.len()).sum::<usize>() + bytes.len() > 128 * 1024 * 1024 {
        cache.clear();
    }
    cache.insert(path.clone(), bytes.clone());
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simulation_uses_unsaved_sound_ranges_and_defaults() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("pack_info.dynx"), "PackName: Demo\n").unwrap();
        std::fs::create_dir_all(root.path().join("assets/dynamxmod/sounds")).unwrap();
        std::fs::write(root.path().join("assets/dynamxmod/sounds/test.ogg"), []).unwrap();
        std::fs::write(
            root.path().join("sounds_test.dynx"),
            "Engine{\nInterior{\n0-1000{\nSound: missing\n}\n}\n}\n",
        )
        .unwrap();
        let pack = Pack::open(root.path()).unwrap();
        let doc=Document::parse("Engine{\nInterior{\nStarting{\nSound: test\n}\n100-2000{\nSound: test\nPitchRange: 0 2\n}\n}\nExterior{\nRange{\nSound: test\nRPMRange: 0 4000\n}\n}\n}\n").unwrap();
        let configs = configurations(&pack, &BTreeMap::from([("sounds_test.dynx".into(), doc)]));
        assert_eq!(configs[0].tracks.len(), 3);
        assert!(configs[0].tracks[0].starting);
        assert_eq!(configs[0].tracks[1].pitch, [0.0, 2.0]);
        assert_eq!(configs[0].tracks[2].pitch, [0.5, 2.0]);
        assert_eq!(
            EngineSoundTrack::mix(&configs[0].tracks, true, 1050.0)[0].pitch,
            1.0
        );
    }
}
