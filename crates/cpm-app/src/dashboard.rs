use cpm_core::{Document, Pack, PackIssue, PackOverview, ParameterCatalog, Severity};
use eframe::egui;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
};
pub enum Action {
    Refresh,
    Config(PathBuf),
    Issue(PackIssue),
    Model(PathBuf),
}
pub struct Dashboard {
    source: PathBuf,
    revision: u64,
    receiver: Option<mpsc::Receiver<Result<PackOverview, String>>>,
    report: Option<PackOverview>,
    error: Option<String>,
    cancel: Arc<AtomicBool>,
    filter: String,
    tab: usize,
}
impl Dashboard {
    pub fn new(
        pack: Pack,
        documents: BTreeMap<PathBuf, Document>,
        catalog: Arc<ParameterCatalog>,
        revision: u64,
        ctx: egui::Context,
    ) -> Self {
        let source = pack.source().to_owned();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        std::thread::spawn(move || {
            let result = PackOverview::build(&pack, &documents, &catalog, &worker_cancel);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        Self {
            source,
            revision,
            receiver: Some(rx),
            report: None,
            error: None,
            cancel,
            filter: String::new(),
            tab: 0,
        }
    }
    pub fn matches(&self, pack: Option<&Pack>) -> bool {
        pack.is_some_and(|p| p.source() == self.source)
    }
    pub fn show(&mut self, ctx: &egui::Context, revision: u64) -> (bool, Option<Action>) {
        if let Some(rx) = &self.receiver {
            match rx.try_recv() {
                Ok(result) => {
                    self.receiver = None;
                    match result {
                        Ok(report) => self.report = Some(report),
                        Err(error) => self.error = Some(error),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.receiver = None;
                    self.error = Some("Analyse interrompue".into());
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let mut open = true;
        let mut action = None;
        egui::Window::new(crate::i18n::text("Tableau de bord du pack")).id(egui::Id::unique("pack-dashboard")).open(&mut open).default_size([850.0,600.0]).vscroll(true).show(ctx,|ui|{
            ui.label(self.source.file_name().unwrap_or_default().to_string_lossy());
            ui.horizontal(|ui|{
                if ui.button(crate::i18n::text("Actualiser")).clicked(){action=Some(Action::Refresh);}
                if revision!=self.revision{ui.colored_label(crate::theme::WARNING,crate::i18n::text("Le pack a changé ; actualiser ce bilan."));}
            });
            if self.receiver.is_some(){ui.spinner();ui.label(crate::i18n::text("Analyse du pack en arrière-plan…"));}
            if let Some(error)=&self.error{ui.colored_label(crate::theme::ERROR,crate::i18n::text(error));}
            if let Some(report)=&self.report{
                let errors=report.issues.iter().filter(|i|i.severity==Severity::Error).count();
                ui.horizontal_wrapped(|ui|{
                    ui.label(crate::i18n::text(format!("{} configurations · {} ressources · {:.2} Mio",report.configs,report.resources,report.bytes as f64/1048576.0)));
                    ui.colored_label(if errors>0{crate::theme::ERROR}else{egui::Color32::LIGHT_GREEN},crate::i18n::text(format!("{errors} erreur(s) · {} avertissement(s)",report.issues.len()-errors)));
                });
                ui.horizontal_wrapped(|ui|{for (index,name) in ["Configurations","Erreurs et avertissements","Modèles les plus lourds","Sans référence détectée"].iter().enumerate(){ui.selectable_value(&mut self.tab,index,crate::i18n::text(name));}});
                ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(crate::i18n::text("Filtrer ce bilan…")));let filter=self.filter.to_lowercase();
                egui::ScrollArea::vertical().id_salt("dashboard-rows").max_height(420.0).show(ui,|ui|{
                    match self.tab{
                        0=>for (kind,paths) in &report.categories{
                            let matches:Vec<_>=paths.iter().filter(|p|p.to_string_lossy().to_lowercase().contains(&filter)).collect();if matches.is_empty(){continue;}
                            egui::CollapsingHeader::new(format!("{kind} ({})",matches.len())).id_salt(kind).show(ui,|ui|{for path in matches{if ui.button(crate::navigation::config_label(path)).on_hover_text(path.display().to_string()).clicked(){action=Some(Action::Config(path.clone()));}}});
                        },
                        1=>{for issue in report.issues.iter().filter(|i|format!("{} {} {}",i.path.display(),i.parameter,i.message).to_lowercase().contains(&filter)){
                            let color=if issue.severity==Severity::Error{crate::theme::ERROR}else{crate::theme::WARNING};
                            if ui.button(egui::RichText::new(format!("{} · {} : {}",issue.path.display(),issue.parameter,crate::i18n::text(&issue.message))).color(color)).clicked(){action=Some(Action::Issue(issue.clone()));}
                        }if report.issues.is_empty(){ui.label(crate::i18n::text("Aucune erreur détectée par ce contrôle"));}},
                        2=>{ui.weak(crate::i18n::text("Tri par taille non compressée · triangles estimés pour les OBJ, sans chargement des textures."));for model in report.models.iter().filter(|m|m.path.to_string_lossy().to_lowercase().contains(&filter)){
                            ui.horizontal_wrapped(|ui|{
                                if ui.button(model.path.file_name().unwrap_or_default().to_string_lossy()).on_hover_text(model.path.display().to_string()).clicked(){action=Some(Action::Model(model.path.clone()));}
                                ui.label(format!("{:.2} Mio",model.bytes as f64/1048576.0));
                                if let Some(triangles)=model.triangles{ui.label(crate::i18n::text(format!("{triangles} triangles estimés")));}
                                for config in &model.configs{if ui.small_button(crate::navigation::config_label(config)).on_hover_text(config.display().to_string()).clicked(){action=Some(Action::Config(config.clone()));}}
                            });
                        }},
                        _=>{ui.colored_label(crate::theme::WARNING,crate::i18n::text("À vérifier : des addons ou références dynamiques peuvent utiliser ces fichiers. Aucune suppression automatique."));
                            for (path,bytes) in report.unreferenced.iter().filter(|(p,_)|p.to_string_lossy().to_lowercase().contains(&filter)){ui.horizontal_wrapped(|ui|{ui.label(path.display().to_string());ui.weak(format!("{:.2} Mio",*bytes as f64/1048576.0));});}
                            if report.unreferenced.is_empty(){ui.label(crate::i18n::text("Aucune ressource sans référence détectée"));}
                        }
                    }
                });
                for note in &report.notes{ui.colored_label(crate::theme::WARNING,crate::i18n::text(note));}
            }
        });
        (open, action)
    }
}
impl Drop for Dashboard {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
