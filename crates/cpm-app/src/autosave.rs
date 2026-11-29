//! Immutable snapshots, published by an atomic directory rename. Partial saves are ignored.
use cpm_core::{Document, Pack};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub original: PathBuf,
    pub pack: bool,
    pub time: u64,
    #[serde(default = "pending_default")]
    pub pending: bool,
    #[serde(skip)]
    pub directory: PathBuf,
}
fn pending_default() -> bool {
    true
}
impl Entry {
    fn acknowledge(&mut self) -> Result<(), String> {
        self.pending = false;
        let mut file =
            tempfile::NamedTempFile::new_in(&self.directory).map_err(|e| e.to_string())?;
        serde_json::to_writer(&mut file, self).map_err(|e| e.to_string())?;
        file.as_file().sync_all().map_err(|e| e.to_string())?;
        file.persist(self.directory.join("manifest.json"))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn content(&self) -> PathBuf {
        self.directory.join(if self.pack {
            "pack"
        } else {
            "configuration.dynx"
        })
    }
}
pub enum Input {
    Pack(Pack, BTreeMap<PathBuf, Document>),
    File(PathBuf, Document),
}
pub struct Autosave {
    directory: PathBuf,
    worker: Option<mpsc::Receiver<Result<Entry, String>>>,
    last: Instant,
    revision: Option<u64>,
    resolved: BTreeSet<PathBuf>,
    pub entries: Vec<Entry>,
    pub open: bool,
    pub error: Option<String>,
}
impl Autosave {
    pub fn new(directory: PathBuf) -> Self {
        let mut entries = Vec::new();
        if let Ok(paths) = std::fs::read_dir(&directory) {
            for path in paths.flatten() {
                if !path.file_name().to_string_lossy().starts_with("draft-") {
                    continue;
                }
                if let Ok(bytes) = std::fs::read(path.path().join("manifest.json")) {
                    if let Ok(mut entry) = serde_json::from_slice::<Entry>(&bytes) {
                        entry.directory = path.path();
                        entries.push(entry);
                    }
                }
            }
        }
        entries.sort_by_key(|e| {
            std::cmp::Reverse((
                e.time,
                std::fs::metadata(e.directory.join("manifest.json"))
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH),
            ))
        });
        let open = entries.iter().any(|e| e.pending);
        Self {
            directory,
            worker: None,
            last: Instant::now() - Duration::from_secs(30),
            revision: None,
            resolved: BTreeSet::new(),
            entries,
            open,
            error: None,
        }
    }
    pub fn due(&self, revision: u64) -> bool {
        self.worker.is_none()
            && self.revision != Some(revision)
            && self.last.elapsed() >= Duration::from_secs(30)
    }
    pub fn start(&mut self, revision: u64, input: Input, ctx: egui::Context) {
        let original = match &input {
            Input::Pack(pack, _) => pack.source(),
            Input::File(path, _) => path.as_path(),
        };
        self.resolved.remove(original);
        self.last = Instant::now();
        self.revision = Some(revision);
        let directory = self.directory.clone();
        let (tx, rx) = mpsc::channel();
        self.worker = Some(rx);
        std::thread::spawn(move || {
            let result = save(directory, input);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    pub fn poll(&mut self) {
        let Some(rx) = &self.worker else {
            return;
        };
        match rx.try_recv() {
            Ok(result) => {
                self.worker = None;
                match result {
                    Ok(mut entry) => {
                        self.error = None;
                        if self.resolved.contains(&entry.original) {
                            if let Err(e) = entry.acknowledge() {
                                self.error = Some(e);
                            }
                        }
                        self.entries.insert(0, entry);
                        self.entries.retain(|e| e.directory.exists());
                    }
                    Err(error) => {
                        self.error = Some(error);
                        self.revision = None;
                    }
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.worker = None;
                self.error = Some("Sauvegarde interrompue".into());
                self.revision = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
    pub fn resolve(&mut self, source: &std::path::Path) {
        self.resolved.insert(source.to_owned());
        for entry in self
            .entries
            .iter_mut()
            .filter(|e| e.original == source && e.pending)
        {
            if let Err(error) = entry.acknowledge() {
                self.error = Some(error);
            }
        }
    }
    pub fn show(&mut self, ctx: &egui::Context, can_restore: bool) -> Option<Entry> {
        if !self.open {
            return None;
        }
        let mut selected = None;
        egui::Window::new(crate::i18n::text("Brouillons récupérables"))
            .id(egui::Id::unique("recovery"))
            .open(&mut self.open)
            .show(ctx, |ui| {
                ui.label(crate::i18n::text(
                    "Récupérer ouvre une copie. Le pack d’origine reste intact.",
                ));
                if let Some(error) = &self.error {
                    ui.colored_label(crate::theme::ERROR, error);
                }
                let mut delete = None;
                egui::ScrollArea::vertical()
                    .max_height(400.0)
                    .show(ui, |ui| {
                        for (index, entry) in self.entries.iter().enumerate() {
                            ui.push_id(index, |ui| {
                                ui.label(entry.original.display().to_string());
                                let seconds = SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_secs()
                                    .saturating_sub(entry.time);
                                let age = if seconds < 60 {
                                    crate::i18n::text("À l’instant")
                                } else if seconds < 3600 {
                                    crate::i18n::text(format!("Il y a {} min", seconds / 60))
                                } else if seconds < 86400 {
                                    crate::i18n::text(format!("Il y a {} h", seconds / 3600))
                                } else {
                                    crate::i18n::text(format!("Il y a {} jour(s)", seconds / 86400))
                                };
                                ui.small(age);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            can_restore,
                                            egui::Button::new(crate::i18n::text(
                                                "Récupérer une copie",
                                            )),
                                        )
                                        .clicked()
                                    {
                                        selected = Some(entry.clone());
                                    }
                                    if ui
                                        .button(crate::i18n::text("Supprimer le brouillon"))
                                        .clicked()
                                    {
                                        delete = Some(index);
                                    }
                                });
                                ui.separator();
                            });
                        }
                    });
                if let Some(index) = delete {
                    match std::fs::remove_dir_all(&self.entries[index].directory) {
                        Ok(()) => {
                            self.entries.remove(index);
                        }
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
            });
        if selected.is_some() {
            self.open = false;
        }
        selected
    }
}
fn save(directory: PathBuf, input: Input) -> Result<Entry, String> {
    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let stage = tempfile::Builder::new()
        .prefix("pending-")
        .tempdir_in(&directory)
        .map_err(|e| e.to_string())?;
    let (original, pack) = match input {
        Input::Pack(pack, docs) => {
            let content = stage.path().join("pack");
            std::fs::create_dir(&content).map_err(|e| e.to_string())?;
            pack.snapshot(&content, &docs)?;
            (pack.source().to_owned(), true)
        }
        Input::File(path, document) => {
            std::fs::write(stage.path().join("configuration.dynx"), document.source())
                .map_err(|e| e.to_string())?;
            (path, false)
        }
    };
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let mut entry = Entry {
        original,
        pack,
        time,
        pending: true,
        directory: PathBuf::new(),
    };
    std::fs::write(
        stage.path().join("manifest.json"),
        serde_json::to_vec(&entry).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let unique = stage
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let target = directory.join(format!("draft-{time}-{unique}"));
    std::fs::rename(stage.path(), &target).map_err(|e| e.to_string())?;
    entry.directory = target;
    // Keep three complete snapshots per source; never delete a snapshot currently used as a source.
    let old = Autosave::new(directory).entries;
    for previous in old.iter().filter(|e| e.original == entry.original).skip(3) {
        if !entry.original.starts_with(&previous.directory) {
            let _ = std::fs::remove_dir_all(&previous.directory);
        }
    }
    Ok(entry)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_preserves_source_and_ignores_partial_saves() {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("file.dynx");
        std::fs::write(&original, "Name: old\n").unwrap();
        let directory = root.path().join("recovery");
        let entry = save(
            directory.clone(),
            Input::File(original.clone(), Document::parse("Name: new\n").unwrap()),
        )
        .unwrap();
        std::fs::create_dir(directory.join("pending-broken")).unwrap();
        assert_eq!(Autosave::new(directory).entries.len(), 1);
        assert_eq!(std::fs::read_to_string(original).unwrap(), "Name: old\n");
        assert_eq!(
            std::fs::read_to_string(entry.content()).unwrap(),
            "Name: new\n"
        );
    }
    #[test]
    fn retains_three_snapshots_and_does_not_prompt_after_export() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("recovery");
        let original = root.path().join("file.dynx");
        for index in 0..5 {
            save(
                directory.clone(),
                Input::File(
                    original.clone(),
                    Document::parse(&format!("Name: {index}\n")).unwrap(),
                ),
            )
            .unwrap();
        }
        let mut autosave = Autosave::new(directory.clone());
        assert_eq!(autosave.entries.len(), 3);
        assert!(autosave.open);
        autosave.resolve(&original);
        let reopened = Autosave::new(directory);
        assert!(!reopened.open);
        assert_eq!(reopened.entries.len(), 3);
    }
    #[test]
    fn snapshot_includes_staged_configs_and_resources_without_rewriting_metadata() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("pack_info.dynx"), "PackName: original\n").unwrap();
        std::fs::write(source.join("vehicle_a.dynx"), "Name: old\n").unwrap();
        std::fs::write(source.join("asset.txt"), "asset").unwrap();
        let mut pack = Pack::open(&source).unwrap();
        pack.add_configuration(
            std::path::Path::new("engine_new.dynx"),
            Document::parse("Power: 12\n").unwrap(),
        )
        .unwrap();
        let docs = BTreeMap::from([(
            PathBuf::from("vehicle_a.dynx"),
            Document::parse("Name: edited\n").unwrap(),
        )]);
        let entry = save(root.path().join("recovery"), Input::Pack(pack, docs)).unwrap();
        assert_eq!(
            std::fs::read_to_string(entry.content().join("vehicle_a.dynx")).unwrap(),
            "Name: edited\n"
        );
        assert!(entry.content().join("engine_new.dynx").is_file());
        assert_eq!(
            std::fs::read_to_string(entry.content().join("asset.txt")).unwrap(),
            "asset"
        );
        assert_eq!(
            std::fs::read_to_string(entry.content().join("pack_info.dynx")).unwrap(),
            "PackName: original\n"
        );
    }
}
