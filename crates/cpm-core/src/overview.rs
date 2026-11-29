use crate::{Document, Pack, PackIssue, ParameterCatalog};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
pub struct ModelWeight {
    pub path: PathBuf,
    pub bytes: u64,
    pub triangles: Option<u64>,
    pub configs: Vec<PathBuf>,
}
pub struct PackOverview {
    pub configs: usize,
    pub categories: BTreeMap<String, Vec<PathBuf>>,
    pub resources: usize,
    pub bytes: u64,
    pub issues: Vec<PackIssue>,
    pub models: Vec<ModelWeight>,
    pub unreferenced: Vec<(PathBuf, u64)>,
    pub notes: Vec<String>,
}
fn extension(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
impl PackOverview {
    pub fn build(
        pack: &Pack,
        documents: &BTreeMap<PathBuf, Document>,
        catalog: &ParameterCatalog,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let mut inventory = pack.resource_inventory()?;
        for (path, doc) in documents {
            if let Some(size) = inventory.get_mut(path) {
                *size = doc.source().len() as u64;
            }
        }
        let mut result = Self {
            configs: pack.configs().len(),
            categories: BTreeMap::new(),
            resources: inventory.len(),
            bytes: inventory.values().copied().fold(0u64, u64::saturating_add),
            issues: Vec::new(),
            models: Vec::new(),
            unreferenced: Vec::new(),
            notes: Vec::new(),
        };
        let mut aliases: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for path in inventory.keys() {
            for alias in [
                path.to_string_lossy().replace('\\', "/"),
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            ] {
                aliases
                    .entry(alias.to_ascii_lowercase())
                    .or_default()
                    .push(path.clone());
            }
        }
        let references = |base: &Path, text: &str| -> BTreeSet<PathBuf> {
            let mut paths = BTreeSet::new();
            for token in std::iter::once(text).chain(text.split_whitespace()) {
                let token =
                    token.trim_matches(|c: char| c == '"' || c == '\'' || c == ',' || c == ';');
                if let Ok(path) = crate::model::related_path(base, token) {
                    if inventory.contains_key(&path) {
                        paths.insert(path);
                    }
                }
                let normalized = token.replace('\\', "/").to_ascii_lowercase();
                for alias in [
                    normalized.as_str(),
                    normalized.rsplit('/').next().unwrap_or(""),
                ] {
                    if let Some(matches) = aliases.get(alias) {
                        paths.extend(matches.iter().cloned());
                    }
                }
            }
            paths
        };
        let mut roots = BTreeSet::new();
        let mut model_users: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
        for (index, path) in pack.configs().iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Analyse annulée".into());
            }
            let category = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .split('_')
                .next()
                .unwrap_or("other")
                .to_owned();
            result
                .categories
                .entry(category)
                .or_default()
                .push(path.clone());
            let doc = documents
                .get(path)
                .cloned()
                .map(Ok)
                .unwrap_or_else(|| pack.read_config(index));
            if let Ok(doc) = doc {
                for property in doc.properties() {
                    roots.extend(references(path, &property.value));
                    if property.key == "Model" {
                        if let Ok(resource) = pack.resolve_asset(path, &property.value) {
                            roots.insert(resource.clone());
                            model_users.entry(resource).or_default().push(path.clone());
                        }
                    }
                    if property.key == "Sound" {
                        if let Ok(resource) = pack.resolve_sound(path, &property.value) {
                            roots.insert(resource);
                        }
                    }
                }
            }
        }
        let mut dependencies: BTreeMap<PathBuf, BTreeSet<PathBuf>> = BTreeMap::new();
        let mut triangles = BTreeMap::new();
        let mut budget = 128 * 1024 * 1024u64;
        let mut limited = false;
        for (path, size) in inventory
            .iter()
            .filter(|(p, _)| ["obj", "mtl", "gltf", "json"].contains(&extension(p).as_str()))
        {
            if cancel.load(Ordering::Relaxed) {
                return Err("Analyse annulée".into());
            }
            if *size > 32 * 1024 * 1024 || *size > budget {
                limited = true;
                continue;
            }
            budget -= size;
            let bytes = match pack.read_resource(path, 32 * 1024 * 1024) {
                Ok(v) => v,
                Err(error) => {
                    result.notes.push(format!("{} : {error}", path.display()));
                    continue;
                }
            };
            let text = match std::str::from_utf8(&bytes) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let mut edges = BTreeSet::new();
            match extension(path).as_str() {
                "obj" => {
                    let mut count = 0u64;
                    for line in text.lines() {
                        let line = line.split('#').next().unwrap_or("").trim();
                        if let Some(face) =
                            line.strip_prefix("f ").or_else(|| line.strip_prefix("f\t"))
                        {
                            count += face.split_whitespace().count().saturating_sub(2) as u64;
                        }
                        if let Some(mtl) = line.strip_prefix("mtllib ") {
                            edges.extend(references(path, mtl));
                        }
                    }
                    triangles.insert(path.clone(), count);
                }
                "mtl" => {
                    for line in text.lines() {
                        let key = line.split_whitespace().next().unwrap_or("");
                        if key.starts_with("map_") || ["bump", "disp", "decal"].contains(&key) {
                            edges.extend(references(path, line.strip_prefix(key).unwrap_or("")));
                        }
                    }
                }
                "gltf" | "json" => {
                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
                        collect_uris(&value, path, &references, &mut edges);
                    }
                }
                _ => {}
            }
            // sounds.json and other runtime definitions may reference assets without a .dynx user.
            if extension(path) == "json" {
                roots.extend(edges.iter().cloned());
            }
            dependencies.insert(path.clone(), edges);
        }
        let mut used = roots.clone();
        let mut queue: VecDeque<_> = roots.into_iter().collect();
        while let Some(path) = queue.pop_front() {
            if let Some(edges) = dependencies.get(&path) {
                for edge in edges {
                    if used.insert(edge.clone()) {
                        queue.push_back(edge.clone());
                    }
                }
            }
        }
        for (path, bytes) in &inventory {
            let ext = extension(path);
            if ["obj", "gltf"].contains(&ext.as_str()) {
                result.models.push(ModelWeight {
                    path: path.clone(),
                    bytes: *bytes,
                    triangles: triangles.get(path).copied(),
                    configs: model_users.remove(path).unwrap_or_default(),
                });
            }
            if [
                "obj", "gltf", "mtl", "png", "jpg", "jpeg", "tga", "bmp", "ogg", "wav", "mp3",
                "flac", "bin",
            ]
            .contains(&ext.as_str())
                && !used.contains(path)
            {
                result.unreferenced.push((path.clone(), *bytes));
            }
        }
        result
            .models
            .sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)));
        result
            .unreferenced
            .sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        if limited {
            result.notes.push(
                "Analyse des dépendances limitée à 128 Mio au total et 32 Mio par fichier".into(),
            );
        }
        result.issues = pack.audit(documents, catalog);
        Ok(result)
    }
}
fn collect_uris(
    value: &serde_json::Value,
    base: &Path,
    references: &impl Fn(&Path, &str) -> BTreeSet<PathBuf>,
    edges: &mut BTreeSet<PathBuf>,
) {
    match value {
        serde_json::Value::String(s) if !s.starts_with("data:") => {
            edges.extend(references(base, s))
        }
        serde_json::Value::Array(a) => {
            for v in a {
                collect_uris(v, base, references, edges);
            }
        }
        serde_json::Value::Object(o) => {
            for v in o.values() {
                collect_uris(v, base, references, edges);
            }
        }
        _ => {}
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zip_inventory_includes_imports_and_ignores_removed_configs() {
        use std::io::Write;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("pack.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for (name, bytes) in [
            ("pack_info.dynx", "PackName: Demo\n"),
            ("vehicle_a.dynx", "Name: old\n"),
            ("car.obj", "model"),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let mut pack = Pack::open(&path).unwrap();
        pack.remove_configuration(Path::new("vehicle_a.dynx"))
            .unwrap();
        pack.add_bundle(
            vec![(
                "engine_new.dynx".into(),
                Document::parse("Power: 42\n").unwrap(),
            )],
            BTreeMap::from([("new.png".into(), vec![1, 2, 3])]),
        )
        .unwrap();
        let sizes = pack.resource_inventory().unwrap();
        assert_eq!(sizes[Path::new("car.obj")], 5);
        assert_eq!(sizes[Path::new("new.png")], 3);
        assert_eq!(sizes[Path::new("engine_new.dynx")], 10);
        assert!(!sizes.contains_key(Path::new("vehicle_a.dynx")));
    }
    #[test]
    fn overview_tracks_dependencies_unsaved_models_and_staged_removal() {
        let root = tempfile::tempdir().unwrap();
        for (path, value) in [
            ("pack_info.dynx", "PackName: Demo\n"),
            ("vehicle_a.dynx", "Model: old.obj\n"),
            ("old.obj", "o old\n"),
            (
                "new.obj",
                "mtllib car.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
            ),
            ("car.mtl", "newmtl paint\nmap_Kd paint.png\n"),
            ("paint.png", "texture"),
            ("unused.png", "unused"),
            ("sounds_a.dynx", "Sound: absent\n"),
        ] {
            std::fs::write(root.path().join(path), value).unwrap();
        }
        let mut pack = Pack::open(root.path()).unwrap();
        pack.remove_configuration(Path::new("sounds_a.dynx"))
            .unwrap();
        let docs = BTreeMap::from([(
            "vehicle_a.dynx".into(),
            Document::parse("Model: new.obj\n").unwrap(),
        )]);
        let report = PackOverview::build(
            &pack,
            &docs,
            &ParameterCatalog::default(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(report.configs, 2);
        assert_eq!(
            report
                .models
                .iter()
                .find(|m| m.path == Path::new("new.obj"))
                .unwrap()
                .triangles,
            Some(1)
        );
        assert!(report
            .unreferenced
            .iter()
            .any(|(p, _)| p == Path::new("old.obj")));
        assert!(report
            .unreferenced
            .iter()
            .any(|(p, _)| p == Path::new("unused.png")));
        assert!(!report
            .unreferenced
            .iter()
            .any(|(p, _)| p == Path::new("paint.png")
                || p == Path::new("car.mtl")
                || p == Path::new("new.obj")));
        assert!(PackOverview::build(
            &pack,
            &docs,
            &ParameterCatalog::default(),
            &AtomicBool::new(true)
        )
        .is_err());
    }
}
