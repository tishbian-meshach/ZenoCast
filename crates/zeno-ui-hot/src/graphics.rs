//! Graphic files shown live by Motion Graphics sources: `.arx` packages, After Effects
//! projects (`.aep`), Photoshop documents (`.psd`) and Lottie (`.json`).
//!
//! A file is loaded on a helper thread and watched: when it changes on disk (a save in
//! Photoshop or After Effects) it is loaded again once its size and date have been stable for
//! a moment, and every source showing it updates. A file that cannot be read keeps showing its
//! last good version.
//!
//! Edits made in the Overlay Editor to a file we cannot write (`.aep`, `.psd`, `.json`) are kept
//! in the show ([`GraphicEdit`]). When the file changes, [`rebase`] carries the edits over to the
//! new version layer by layer: layers the operator did not touch take the file's new version,
//! layers deleted in the file go away, new layers in the file come in.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use zeno_core::AssetId;
use zeno_engine::{AssetKind, Composition};

/// How often files are checked for changes.
const POLL: Duration = Duration::from_millis(500);
/// A changed file is read once its size and date have not moved for this long.
const SETTLE: Duration = Duration::from_millis(400);

/// File kinds a Motion Graphics source can show.
pub const GRAPHIC_EXTENSIONS: [&str; 4] = ["arx", "aep", "psd", "json"];

/// Decoded pixels of an image asset (straight alpha RGBA8).
#[derive(Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    /// Changes when the pixels change (the renderer uploads again).
    pub stamp: u64,
}

impl DecodedImage {
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let img = image::load_from_memory(bytes).ok()?.to_rgba8();
        Some(Self { width: img.width(), height: img.height(), stamp: content_stamp(bytes), rgba: Arc::new(img.into_raw()) })
    }
}

fn content_stamp(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// A loaded graphic file.
pub struct GraphicDoc {
    pub path: PathBuf,
    /// Compositions by name; an After Effects project has several.
    pub comps: Vec<(String, Composition)>,
    /// Encoded asset files by their path in the package (`assets/...`).
    pub asset_bytes: HashMap<String, Vec<u8>>,
    pub images: HashMap<AssetId, DecodedImage>,
    /// What the importer could not bring over.
    pub warnings: Vec<String>,
    /// Bumped on every reload.
    pub revision: u64,
    stamp: Option<(SystemTime, u64)>,
}

impl GraphicDoc {
    /// The composition `name`, or the main one for an empty name (the one with the most
    /// layers, usually the main comp of an After Effects project).
    pub fn comp(&self, name: &str) -> Option<&(String, Composition)> {
        if !name.is_empty() {
            return self.comps.iter().find(|(n, _)| n == name);
        }
        self.comps.iter().max_by_key(|(_, c)| c.layers.len())
    }

    /// Resolves an empty name to the main composition's name.
    pub fn comp_name(&self, name: &str) -> String {
        self.comp(name).map(|(n, _)| n.clone()).unwrap_or_else(|| name.to_string())
    }
}

/// Edits made in ZenoCast to a composition of a file we do not write, saved with the show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphicEdit {
    pub path: String,
    pub comp: String,
    pub composition: Composition,
    /// Images added in the editor (not in the file), by their package path.
    #[serde(default)]
    pub assets: HashMap<String, Vec<u8>>,
}

/// What happened to a file during [`GraphicLibrary::poll`].
pub enum LibraryEvent {
    Loaded(PathBuf),
    /// Read again after a change on disk; `previous` is the version before.
    Reloaded { path: PathBuf, previous: Vec<(String, Composition)> },
    Failed { path: PathBuf, error: String },
}

struct Loaded {
    comps: Vec<(String, Composition)>,
    asset_bytes: HashMap<String, Vec<u8>>,
    images: HashMap<AssetId, DecodedImage>,
    warnings: Vec<String>,
    stamp: Option<(SystemTime, u64)>,
}

/// Every graphic file in use, loaded and watched.
#[derive(Default)]
pub struct GraphicLibrary {
    docs: HashMap<PathBuf, GraphicDoc>,
    pending: HashMap<PathBuf, Receiver<Result<Loaded, String>>>,
    /// Last error per file (also stops retrying a broken file until it changes).
    errors: HashMap<PathBuf, (String, Option<(SystemTime, u64)>)>,
    /// A change seen on disk, waiting to settle.
    observed: HashMap<PathBuf, ((SystemTime, u64), Instant)>,
    last_poll: Option<Instant>,
}

impl GraphicLibrary {
    pub fn get(&self, path: &Path) -> Option<&GraphicDoc> {
        self.docs.get(path)
    }

    pub fn error(&self, path: &Path) -> Option<&str> {
        self.errors.get(path).map(|(e, _)| e.as_str())
    }

    pub fn is_loading(&self, path: &Path) -> bool {
        self.pending.contains_key(path)
    }

    /// Loads a file now, on this thread (used when the operator opens it in the editor).
    pub fn load_now(&mut self, path: &Path) -> Result<&GraphicDoc, String> {
        self.pending.remove(path);
        match load(path) {
            Ok(l) => {
                self.errors.remove(path);
                self.install(path.to_path_buf(), l);
                Ok(&self.docs[path])
            }
            Err(e) => {
                self.errors.insert(path.to_path_buf(), (e.clone(), file_stamp(path)));
                Err(e)
            }
        }
    }

    fn install(&mut self, path: PathBuf, l: Loaded) -> Option<Vec<(String, Composition)>> {
        let revision = self.docs.get(&path).map_or(0, |d| d.revision + 1);
        let doc = GraphicDoc {
            path: path.clone(),
            comps: l.comps,
            asset_bytes: l.asset_bytes,
            images: l.images,
            warnings: l.warnings,
            revision,
            stamp: l.stamp,
        };
        self.docs.insert(path, doc).map(|old| old.comps)
    }

    /// Loads the files in `wanted` that are not loaded yet, checks loaded files for changes
    /// and collects finished loads.
    pub fn poll<'p>(&mut self, wanted: impl IntoIterator<Item = &'p Path>) -> Vec<LibraryEvent> {
        let mut events = Vec::new();
        let now = Instant::now();
        let check_disk = self.last_poll.is_none_or(|t| now.duration_since(t) >= POLL);
        if check_disk {
            self.last_poll = Some(now);
        }
        for path in wanted {
            if self.pending.contains_key(path) {
                continue;
            }
            if !self.docs.contains_key(path) {
                // Not loaded: start, unless it failed and has not changed since.
                let failed_unchanged = self.errors.get(path).is_some_and(|(_, s)| !check_disk || *s == file_stamp(path));
                if !failed_unchanged {
                    self.spawn(path);
                }
                continue;
            }
            if !check_disk {
                continue;
            }
            let current = file_stamp(path);
            let loaded = self.docs.get(path).and_then(|d| d.stamp);
            let Some(current) = current.filter(|c| Some(*c) != loaded) else {
                self.observed.remove(path);
                continue;
            };
            if self.errors.get(path).is_some_and(|(_, s)| *s == Some(current)) {
                continue;
            }
            match self.observed.get(path) {
                Some((seen, since)) if *seen == current && now.duration_since(*since) >= SETTLE => {
                    self.observed.remove(path);
                    self.spawn(path);
                }
                Some((seen, _)) if *seen == current => {}
                _ => {
                    self.observed.insert(path.to_path_buf(), (current, now));
                }
            }
        }
        let finished: Vec<PathBuf> = self.pending.keys().cloned().collect();
        for path in finished {
            let result = match self.pending.get(&path).map(Receiver::try_recv) {
                Some(Ok(r)) => r,
                Some(Err(TryRecvError::Empty)) => continue,
                Some(Err(TryRecvError::Disconnected)) | None => Err("The loader stopped".into()),
            };
            self.pending.remove(&path);
            match result {
                Ok(l) => {
                    self.errors.remove(&path);
                    match self.install(path.clone(), l) {
                        Some(previous) => events.push(LibraryEvent::Reloaded { path, previous }),
                        None => events.push(LibraryEvent::Loaded(path)),
                    }
                }
                Err(error) => {
                    // Keep the stamp of the failed version so it is not read again until it
                    // changes; the doc (if any) keeps its last good version.
                    let stamp = file_stamp(&path);
                    if let Some(doc) = self.docs.get_mut(&path) {
                        doc.stamp = stamp;
                    }
                    self.errors.insert(path.clone(), (error.clone(), stamp));
                    events.push(LibraryEvent::Failed { path, error });
                }
            }
        }
        events
    }

    fn spawn(&mut self, path: &Path) {
        let (tx, rx) = std::sync::mpsc::channel();
        let p = path.to_path_buf();
        let spawned = std::thread::Builder::new().name("graphic-loader".into()).spawn(move || {
            let _ = tx.send(load(&p));
        });
        if spawned.is_ok() {
            self.pending.insert(path.to_path_buf(), rx);
        }
    }
}

fn file_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// Package path of an asset (`assets/name.png`).
pub fn asset_key(path: &str) -> String {
    if path.starts_with("assets/") { path.to_string() } else { format!("assets/{path}") }
}

/// Reads and converts a graphic file.
fn load(path: &Path) -> Result<Loaded, String> {
    let stamp = file_stamp(path);
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read the file: {e}"))?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Graphic".into());
    let key = path.to_string_lossy().into_owned();
    let (comps, asset_bytes, warnings) = match ext.as_str() {
        "arx" => {
            let pkg = zeno_format::ArxPackage::from_bytes(&bytes).map_err(|e| e.to_string())?;
            let name = if pkg.manifest.name.trim().is_empty() { stem } else { pkg.manifest.name.clone() };
            let assets = pkg.assets.into_iter().map(|(k, v)| (asset_key(&k), v)).collect();
            (vec![(name, pkg.scene)], assets, Vec::new())
        }
        "aep" => {
            let p = zeno_import::aep::import_project_at(&bytes, Some(path))?;
            let assets = p.assets.into_iter().map(|a| (a.path, a.bytes)).collect();
            let comps = p.compositions.into_iter().map(|c| (c.name, c.composition)).collect();
            (comps, assets, p.warnings)
        }
        "psd" | "psb" => {
            let p = zeno_import::PsdImporter::import(&bytes, &key).map_err(|e| e.to_string())?;
            let assets = p.assets.into_iter().map(|a| (a.path, a.bytes)).collect();
            let mut warnings = p.report.warnings;
            warnings.extend(p.report.unsupported_features);
            (vec![(stem, p.composition)], assets, warnings)
        }
        "json" => {
            let text = std::str::from_utf8(&bytes).map_err(|_| "Not a text file".to_string())?;
            let (comp, report) = zeno_import::LottieImporter::import_str(text).map_err(|e| e.to_string())?;
            let mut warnings = report.warnings;
            warnings.extend(report.unsupported_features);
            (vec![(stem, comp)], HashMap::new(), warnings)
        }
        _ => return Err("Choose an .arx, .aep, .psd or Lottie .json file".into()),
    };
    if comps.is_empty() {
        return Err("The file has no composition".into());
    }
    let mut images = HashMap::new();
    for (_, comp) in &comps {
        for a in comp.assets.iter().filter(|a| a.kind == AssetKind::Image) {
            if images.contains_key(&a.id) {
                continue;
            }
            if let Some(img) = asset_bytes.get(&asset_key(&a.path)).and_then(|b| DecodedImage::decode(b)) {
                images.insert(a.id, img);
            }
        }
    }
    Ok(Loaded { comps, asset_bytes, images, warnings, stamp })
}

/// Carries the operator's edits (`edited`, made on `old_file`) over to `new_file`.
///
/// Layer by layer: a layer the operator did not change takes the file's new version; a
/// changed layer keeps the operator's version; a layer that came from the file and is gone
/// from it now goes away; a layer new in the file is inserted after the layer it follows in
/// the file; layers the operator added stay. Composition settings follow the same rule.
pub fn rebase(old_file: &Composition, new_file: &Composition, edited: &Composition) -> Composition {
    let old_ids: HashSet<_> = old_file.layers.iter().map(|l| l.id).collect();
    let new_by_id: HashMap<_, _> = new_file.layers.iter().map(|l| (l.id, l)).collect();
    let old_by_id: HashMap<_, _> = old_file.layers.iter().map(|l| (l.id, l)).collect();

    let mut out = if same_settings(old_file, edited) { with_layers(new_file, Vec::new()) } else { with_layers(edited, Vec::new()) };
    for layer in &edited.layers {
        match (old_by_id.get(&layer.id), new_by_id.get(&layer.id)) {
            // From the file, still there: untouched layers follow the file.
            (Some(old), Some(new)) => out.layers.push(if *old == layer { (*new).clone() } else { layer.clone() }),
            // From the file, deleted there.
            (Some(_), None) => {}
            // Added by the operator.
            (None, _) => out.layers.push(layer.clone()),
        }
    }
    for (i, layer) in new_file.layers.iter().enumerate() {
        if old_ids.contains(&layer.id) || out.layers.iter().any(|l| l.id == layer.id) {
            continue;
        }
        let at = i
            .checked_sub(1)
            .and_then(|p| new_file.layers.get(p))
            .and_then(|prev| out.layers.iter().position(|l| l.id == prev.id))
            .map_or(0, |p| p + 1);
        out.layers.insert(at, layer.clone());
    }
    let mut assets = new_file.assets.clone();
    for a in &edited.assets {
        if !assets.iter().any(|b| b.id == a.id) && !old_file.assets.iter().any(|b| b.id == a.id) {
            assets.push(a.clone());
        }
    }
    out.assets = assets;
    out
}

fn with_layers(c: &Composition, layers: Vec<zeno_engine::Layer>) -> Composition {
    let mut out = c.clone();
    out.layers = layers;
    out
}

/// Everything but the layers and assets is equal.
fn same_settings(a: &Composition, b: &Composition) -> bool {
    with_layers(a, Vec::new()).without_assets() == with_layers(b, Vec::new()).without_assets()
}

trait WithoutAssets {
    fn without_assets(self) -> Self;
}

impl WithoutAssets for Composition {
    fn without_assets(mut self) -> Self {
        self.assets.clear();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeno_core::{LayerId, Property, Vec3};
    use zeno_engine::{Layer, LayerContent};

    fn layer(id: LayerId, name: &str, x: f32) -> Layer {
        let mut l = Layer::new(id, name, LayerContent::Null);
        l.transform.position = Property::constant(Vec3::new(x, 0.0, 0.0));
        l
    }

    #[test]
    fn rebase_keeps_edits_and_takes_file_changes() {
        let (a, b, c, d, mine) = (LayerId::new(), LayerId::new(), LayerId::new(), LayerId::new(), LayerId::new());
        let mut old = Composition::new(100, 100, 30.0, 5.0);
        old.layers = vec![layer(a, "A", 0.0), layer(b, "B", 0.0), layer(c, "C", 0.0)];
        // The operator moved B and added a layer of their own.
        let mut edited = old.clone();
        edited.layers[1] = layer(b, "B", 50.0);
        edited.layers.push(layer(mine, "Mine", 7.0));
        // The file moved A and B, deleted C and gained D after A.
        let mut new = old.clone();
        new.layers = vec![layer(a, "A", 10.0), layer(d, "D", 0.0), layer(b, "B", 20.0)];
        new.duration_seconds = 8.0;

        let out = rebase(&old, &new, &edited);
        let got: Vec<(&str, f32)> = out.layers.iter().map(|l| (l.name.as_str(), l.transform.position.evaluate_at(0.0).x)).collect();
        assert_eq!(got, [("A", 10.0), ("D", 0.0), ("B", 50.0), ("Mine", 7.0)]);
        // Settings the operator did not touch follow the file.
        assert_eq!(out.duration_seconds, 8.0);
    }

    #[test]
    fn rebase_without_edits_is_the_new_file() {
        let mut old = Composition::new(100, 100, 30.0, 5.0);
        old.layers = vec![layer(LayerId::new(), "A", 0.0)];
        let mut new = old.clone();
        new.layers[0].transform.position = Property::constant(Vec3::new(3.0, 0.0, 0.0));
        assert_eq!(rebase(&old, &new, &old), new);
    }

    #[test]
    fn library_reloads_a_changed_file_and_keeps_the_last_good_version() {
        let dir = std::env::temp_dir().join(format!("zeno-graphics-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("card.json");
        let lottie = |w: u32| format!(r#"{{"v":"5.7.4","fr":30,"ip":0,"op":60,"w":{w},"h":100,"nm":"Card","ddd":0,"assets":[],"layers":[]}}"#);
        std::fs::write(&path, lottie(200)).unwrap();

        let mut lib = GraphicLibrary::default();
        let wait = |lib: &mut GraphicLibrary| -> Vec<LibraryEvent> {
            for _ in 0..400 {
                let ev = lib.poll([path.as_path()]);
                if !ev.is_empty() {
                    return ev;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("no event");
        };
        assert!(matches!(wait(&mut lib).as_slice(), [LibraryEvent::Loaded(_)]));
        assert_eq!(lib.get(&path).unwrap().comps[0].1.width, 200);

        // Saved again (different size so the stamp changes even on coarse clocks).
        std::fs::write(&path, lottie(3000)).unwrap();
        assert!(matches!(wait(&mut lib).as_slice(), [LibraryEvent::Reloaded { .. }]));
        let doc = lib.get(&path).unwrap();
        assert_eq!((doc.comps[0].1.width, doc.revision), (3000, 1));

        // A broken save keeps the last good version.
        std::fs::write(&path, "{ not json").unwrap();
        assert!(matches!(wait(&mut lib).as_slice(), [LibraryEvent::Failed { .. }]));
        assert_eq!(lib.get(&path).unwrap().comps[0].1.width, 3000);
        assert!(lib.error(&path).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
