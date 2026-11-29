//! Display-only translations. Pack identifiers and source documents are never rewritten.
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::OnceLock,
};
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "fr")]
    French,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "ru")]
    Russian,
}
impl Language {
    pub const ALL: [Self; 3] = [Self::French, Self::English, Self::Russian];
    pub fn name(self) -> &'static str {
        match self {
            Self::French => "Français",
            Self::English => "English",
            Self::Russian => "Русский",
        }
    }
}
thread_local! {
    static LANGUAGE: Cell<Language> = const { Cell::new(Language::French) };
    static CACHE: RefCell<BTreeMap<(Language,String),String>> = const { RefCell::new(BTreeMap::new()) };
}
pub fn language() -> Language {
    LANGUAGE.get()
}
struct Pattern {
    regex: regex::Regex,
    slots: Vec<String>,
    fr: String,
    en: String,
    ru: String,
    weight: usize,
}
struct Catalog {
    fr: BTreeMap<String, String>,
    en: BTreeMap<String, String>,
    ru: BTreeMap<String, String>,
    patterns: Vec<Pattern>,
}
fn token_key(token: &str, index: &mut usize) -> String {
    let key = token
        .trim_matches(['{', '}'])
        .split(':')
        .next()
        .unwrap_or_default();
    if key.is_empty() {
        let result = format!("#{}", *index);
        *index += 1;
        result
    } else {
        key.into()
    }
}
fn tokens() -> &'static regex::Regex {
    static TOKENS: OnceLock<regex::Regex> = OnceLock::new();
    TOKENS.get_or_init(|| regex::Regex::new(r"\{[^{}]*\}").unwrap())
}
fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let fr: BTreeMap<String, String> =
            serde_json::from_str(include_str!("../locales/fr.json")).expect("French catalogue");
        let en: BTreeMap<String, String> =
            serde_json::from_str(include_str!("../locales/en.json")).expect("English catalogue");
        let ru: BTreeMap<String, String> =
            serde_json::from_str(include_str!("../locales/ru.json")).expect("Russian catalogue");
        let mut patterns = Vec::new();
        for (source, french) in &fr {
            if !tokens().is_match(source) {
                continue;
            }
            let mut pattern = String::from("(?s)^");
            let mut end = 0;
            let mut slots = Vec::new();
            let mut index = 0;
            let mut weight = 0;
            for token in tokens().find_iter(source) {
                let literal = &source[end..token.start()];
                weight += literal.len();
                pattern.push_str(&regex::escape(literal));
                pattern.push_str("(.*?)");
                slots.push(token_key(token.as_str(), &mut index));
                end = token.end();
            }
            pattern.push_str(&regex::escape(&source[end..]));
            pattern.push('$');
            patterns.push(Pattern {
                regex: regex::Regex::new(&pattern).unwrap(),
                slots,
                fr: french.clone(),
                en: en.get(source).unwrap_or(french).clone(),
                ru: ru.get(source).unwrap_or(french).clone(),
                weight: weight + source.len() - end,
            });
        }
        patterns.sort_by_key(|p| std::cmp::Reverse(p.weight));
        Catalog {
            fr,
            en,
            ru,
            patterns,
        }
    })
}
pub fn translate(lang: Language, source: &str) -> String {
    translate_inner(lang, source, 0)
}
fn translate_inner(lang: Language, source: &str, depth: usize) -> String {
    let catalog = catalog();
    let map = match lang {
        Language::French => &catalog.fr,
        Language::English => &catalog.en,
        Language::Russian => &catalog.ru,
    };
    if let Some(text) = map.get(source).or_else(|| catalog.fr.get(source)) {
        return text.clone();
    }
    for pattern in &catalog.patterns {
        if let Some(captures) = pattern.regex.captures(source) {
            let target = match lang {
                Language::French => &pattern.fr,
                Language::English => &pattern.en,
                Language::Russian => &pattern.ru,
            };
            let mut index = 0;
            return tokens()
                .replace_all(target, |token: &regex::Captures<'_>| {
                    let key = token_key(&token[0], &mut index);
                    let value = pattern
                        .slots
                        .iter()
                        .position(|s| s == &key)
                        .and_then(|i| captures.get(i + 1))
                        .map(|m| m.as_str())
                        .unwrap_or("");
                    if depth < 3 && ["error", "e", "problem", "kind"].contains(&key.as_str()) {
                        translate_inner(lang, value, depth + 1)
                    } else {
                        value.to_owned()
                    }
                })
                .into_owned();
        }
    }
    if source.contains('\n') {
        return source
            .split('\n')
            .map(|line| translate(lang, line))
            .collect::<Vec<_>>()
            .join("\n");
    }
    source.into()
}
pub fn text(source: impl AsRef<str>) -> String {
    let source = source.as_ref();
    let lang = language();
    CACHE.with(|cache| {
        let key = (lang, source.to_owned());
        if let Some(value) = cache.borrow().get(&key) {
            return value.clone();
        }
        let translated = translate(lang, source);
        let mut cache = cache.borrow_mut();
        if cache.len() >= 4096 {
            cache.clear();
        }
        cache.insert(key, translated.clone());
        translated
    })
}
#[derive(Default, Serialize, Deserialize)]
struct Preferences {
    #[serde(default)]
    language: Option<Language>,
    #[serde(flatten)]
    other: BTreeMap<String, serde_json::Value>,
}
fn path() -> Result<PathBuf, String> {
    Ok(std::env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .ok_or("Application folder unavailable")?
        .join("settings.json"))
}
fn read(path: &Path) -> Result<Preferences, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Preferences::default()),
        Err(e) => Err(e.to_string()),
    }
}
fn save(path: &Path, language: Language) -> Result<(), String> {
    use std::io::Write;
    let mut settings = read(path)?;
    settings.language = Some(language);
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("Application folder unavailable")?)
            .map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut file, &settings).map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}
fn load_at(path: &Path) -> Result<bool, String> {
    let selected = read(path)?.language;
    LANGUAGE.set(selected.unwrap_or_default());
    Ok(selected.is_none())
}
pub fn load() -> Result<bool, String> {
    load_at(&path()?)
}
fn activate(ctx: &egui::Context, language: Language) {
    LANGUAGE.set(language);
    CACHE.with(|c| c.borrow_mut().clear());
    ctx.request_repaint_of(egui::ViewportId::ROOT);
    ctx.request_repaint();
    ctx.send_viewport_cmd_to(
        egui::ViewportId::ROOT,
        egui::ViewportCommand::Title(text("CPM — Éditeur de configuration")),
    );
}
#[derive(Default)]
pub struct LanguagePicker {
    selected: Option<Language>,
    error: Option<String>,
}
impl LanguagePicker {
    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        match path() {
            Ok(path) => self.show_at(ctx, &path),
            Err(error) => {
                self.error = Some(error);
                self.show_at(ctx, Path::new(""))
            }
        }
    }
    fn show_at(&mut self, ctx: &egui::Context, path: &Path) -> bool {
        let mut done = false;
        egui::Window::new("Langue / Language / Язык")
            .id(egui::Id::unique("first-language-choice"))
            .anchor(egui::Align2::CENTER_CENTER,egui::Vec2::ZERO)
            .collapsible(false).resizable(false).default_width(540.0)
            .show(ctx,|ui| {
                ui.label("Choisissez votre langue / Choose your language / Выберите язык");
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui|{for lang in Language::ALL { ui.selectable_value(&mut self.selected,Some(lang),lang.name()); }});
                ui.add_space(12.0);
                if ui.add_enabled(self.selected.is_some(),crate::theme::primary("Continuer / Continue / Продолжить")).clicked() {
                    if let Some(language)=self.selected {
                        match save(path,language) { Ok(())=>{ activate(ctx,language);done=true; }, Err(error)=>self.error=Some(error) }
                    }
                }
                if let Some(error)=&self.error {
                    ui.colored_label(crate::theme::ERROR,error);
                    if ui.add_enabled(self.selected.is_some(),egui::Button::new("Continuer sans mémoriser / Continue without saving / Продолжить без сохранения")).clicked() {
                        if let Some(language)=self.selected {activate(ctx,language);done=true;}
                    }
                }
            });
        done
    }
}
pub fn menu(ui: &mut egui::Ui) -> Result<(), String> {
    let before = language();
    let mut selected = before;
    ui.menu_button(crate::i18n::text("Langue / Language / Язык"), |ui| {
        for lang in Language::ALL {
            if ui
                .selectable_value(&mut selected, lang, lang.name())
                .clicked()
            {
                ui.close();
            }
        }
    });
    if before != selected {
        activate(ui.ctx(), selected);
        save(&path()?, selected)?;
    }
    Ok(())
}
#[cfg(test)]
pub fn with_language<T>(language: Language, run: impl FnOnce() -> T) -> T {
    struct Guard(Language);
    impl Drop for Guard {
        fn drop(&mut self) {
            LANGUAGE.set(self.0);
        }
    }
    let _guard = Guard(LANGUAGE.replace(language));
    run()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn translations_keep_interpolated_pack_data_verbatim() {
        assert_eq!(translate(Language::Russian, "Fichier"), "Файл");
        assert_eq!(
            translate(Language::English, "Pack : MyPack · version : 1.2"),
            "Pack: MyPack · version: 1.2"
        );
        assert_eq!(
            translate(Language::Russian, "Pack : Position · version : английский"),
            "Пак: Position · версия: английский"
        );
        for key in [
            "Position",
            "Mass",
            "Shape_body",
            "AttachedWheel",
            "MyPack.engine_v8",
            "1 2 3",
        ] {
            assert_eq!(translate(Language::Russian, key), key);
        }
    }
    #[test]
    fn catalogues_have_identical_keys_and_format_parameters() {
        let fr: BTreeMap<String, String> =
            serde_json::from_str(include_str!("../locales/fr.json")).unwrap();
        let catalog = catalog();
        assert!(fr.keys().eq(catalog.en.keys()));
        assert!(fr.keys().eq(catalog.ru.keys()));
        for (key, value) in &fr {
            for map in [&catalog.en, &catalog.ru] {
                let mut a = 0;
                let mut b = 0;
                let mut source = tokens()
                    .find_iter(value)
                    .map(|m| token_key(m.as_str(), &mut a))
                    .collect::<Vec<_>>();
                let mut target = tokens()
                    .find_iter(&map[key])
                    .map(|m| token_key(m.as_str(), &mut b))
                    .collect::<Vec<_>>();
                source.sort();
                target.sort();
                assert_eq!(source, target, "{key}");
                assert!(!map[key].is_empty());
            }
        }
    }
    #[test]
    fn language_preference_preserves_other_settings_and_never_touches_packs() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        std::fs::write(&path, r#"{"language":"fr","theme":"dark"}"#).unwrap();
        let pack = root.path().join("vehicle_test.dynx");
        let source = "Mass: 2000\nShape_body{\nPosition: 0 0 0\n}\n";
        std::fs::write(&pack, source).unwrap();
        save(&path, Language::Russian).unwrap();
        assert!(read(&path).unwrap().language == Some(Language::Russian));
        assert_eq!(read(&path).unwrap().other["theme"], "dark");
        assert_eq!(std::fs::read_to_string(pack).unwrap(), source);
    }
    #[test]
    fn nested_diagnostics_translate_explanation_but_keep_parameter_names() {
        assert_eq!(
            translate(
                Language::English,
                "Power : valeur invalide, type attendu : Entier"
            ),
            "Power: invalid value, expected type: Integer"
        );
        assert_eq!(
            translate(
                Language::Russian,
                "Description : paramètre obligatoire absent"
            ),
            "Description: обязательный параметр отсутствует"
        );
    }
    #[test]
    fn bundled_font_supports_russian_and_language_changes_without_restart() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        for lang in Language::ALL {
            with_language(lang, || {
                let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    ui.heading(text("Bienvenue dans CPM"));
                    assert!(ui.fonts_mut(|fonts| fonts
                        .has_glyphs(&egui::FontId::proportional(14.0), "Русский Язык Ёё")));
                });
                output.textures_delta.clear();
            });
        }
    }
    #[test]
    fn first_launch_prompts_only_until_an_explicit_choice_is_saved() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        with_language(Language::French, || {
            assert!(load_at(&path).unwrap());
            std::fs::write(&path, r#"{"theme":"dark"}"#).unwrap();
            assert!(load_at(&path).unwrap());
            save(&path, Language::French).unwrap();
            assert!(!load_at(&path).unwrap());
            assert_eq!(read(&path).unwrap().other["theme"], "dark");
            for selected in Language::ALL {
                save(&path, selected).unwrap();
                assert!(!load_at(&path).unwrap());
                assert!(language() == selected);
            }
        });
    }
    #[test]
    fn corrupt_preferences_are_not_silently_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        std::fs::write(&path, "broken json").unwrap();
        assert!(load_at(&path).is_err());
        assert!(save(&path, Language::English).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "broken json");
    }
    #[test]
    fn first_language_dialog_requires_a_choice_then_saves_it() {
        fn locate(shape: &egui::epaint::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::epaint::Shape::Text(t) if t.galley.job.text == label => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                egui::epaint::Shape::Vec(v) => v.iter().find_map(|s| locate(s, label)),
                _ => None,
            }
        }
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        with_language(Language::French, || {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx);
            let mut picker = LanguagePicker::default();
            let mut draw = |events| {
                let mut done = false;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1200.0, 800.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |_| {
                        done = picker.show_at(&ctx, &path);
                    },
                );
                output.textures_delta.clear();
                (done, output.shapes)
            };
            draw(vec![]);
            let (_, shapes) = draw(vec![]);
            for label in ["Français", "English", "Русский"] {
                assert!(shapes.iter().any(|s| locate(&s.shape, label).is_some()));
            }
            assert!(!path.exists());
            let pos = shapes
                .iter()
                .find_map(|s| locate(&s.shape, "Русский"))
                .unwrap();
            draw(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                assert!(
                    !draw(vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE
                    }])
                    .0
                );
            }
            let (_, shapes) = draw(vec![]);
            let pos = shapes
                .iter()
                .find_map(|s| locate(&s.shape, "Continuer / Continue / Продолжить"))
                .unwrap();
            draw(vec![egui::Event::PointerMoved(pos)]);
            draw(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }]);
            assert!(
                draw(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE
                }])
                .0
            );
            assert!(language() == Language::Russian);
            assert!(!load_at(&path).unwrap());
        });
    }
}
