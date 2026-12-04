//! Checks the .aep reader against real After Effects projects and the values After Effects
//! itself reports for them (the py-aep sample corpus, MIT: github.com/forticheprod/py-aep,
//! `samples/**/*.aep` with their `.json` ExtendScript dumps).
//!
//! The corpus is not vendored. Point `ZENOCAST_AEP_SAMPLES` at a folder of `.aep` + `.json`
//! pairs to run it; without it the test is skipped.

use std::path::Path;

use zeno_engine::{LayerContent, ShapeItem};
use zeno_import::aep::import_project;

fn approx(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol.max(b.abs() * 1e-4)
}

fn find<'a>(p: &'a serde_json::Value, match_name: &str) -> Option<&'a serde_json::Value> {
    if p.get("matchName").and_then(|m| m.as_str()) == Some(match_name) {
        return Some(p);
    }
    p.get("properties")?
        .as_array()?
        .iter()
        .find_map(|c| find(c, match_name))
}

#[test]
fn aep_samples_match_after_effects() {
    let Ok(dir) = std::env::var("ZENOCAST_AEP_SAMPLES") else {
        eprintln!("ZENOCAST_AEP_SAMPLES not set; skipping");
        return;
    };
    let mut checked = 0;
    let mut problems = Vec::new();
    for entry in std::fs::read_dir(Path::new(&dir)).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("aep") {
            continue;
        }
        let file = path.file_name().unwrap().to_string_lossy().to_string();
        // Upstream pair out of sync: the .aep holds "Gray Solid 1/2" in a 1920x1080 comp, the
        // .json "Solid 1/2" in a 100x100 one.
        if file == "selection_both_layers.aep" {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let project = match import_project(&bytes) {
            Ok(p) => p,
            Err(e) => {
                problems.push(format!("{file}: {e}"));
                continue;
            }
        };
        let Ok(json) = std::fs::read_to_string(path.with_extension("json")) else { continue };
        let Ok(expected): Result<serde_json::Value, _> = serde_json::from_str(&json) else { continue };
        let comps: Vec<&serde_json::Value> = expected["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["typeName"] == "Composition")
            .collect();
        for ec in comps {
            let name = ec["name"].as_str().unwrap_or("");
            // Names can repeat: prefer the composition of the same size.
            let same_size = |c: &&zeno_import::aep::AepComposition| {
                c.composition.width as f64 == ec["width"].as_f64().unwrap_or(0.0)
                    && c.composition.height as f64 == ec["height"].as_f64().unwrap_or(0.0)
            };
            let named = || project.compositions.iter().filter(|c| c.name == name);
            let Some(c) = named().find(same_size).or_else(|| named().next()) else {
                problems.push(format!("{file}: missing comp '{name}'"));
                continue;
            };
            let comp = &c.composition;
            let w = ec["width"].as_f64().unwrap_or(0.0);
            let h = ec["height"].as_f64().unwrap_or(0.0);
            let fps = ec["frameRate"].as_f64().unwrap_or(0.0);
            let dur = ec["duration"].as_f64().unwrap_or(0.0);
            if comp.width as f64 != w || comp.height as f64 != h {
                problems.push(format!("{file}/{name}: size {}x{} vs {w}x{h}", comp.width, comp.height));
            }
            if !approx(comp.frames_per_second as f64, fps, 0.01) || !approx(comp.duration_seconds, dur, 0.01) {
                problems.push(format!(
                    "{file}/{name}: fps/duration {}/{} vs {fps}/{dur}",
                    comp.frames_per_second, comp.duration_seconds
                ));
            }
            for el in ec["layers"].as_array().into_iter().flatten() {
                let lname = el["name"].as_str().unwrap_or("");
                // Cameras and lights are skipped on purpose.
                if el["matchName"].as_str().is_some_and(|m| m.contains("Camera") || m.contains("Light")) {
                    continue;
                }
                let Some(l) = comp.layers.iter().find(|l| l.name == lname) else {
                    problems.push(format!("{file}/{name}: missing layer '{lname}'"));
                    continue;
                };
                let (ein, eout) = (el["inPoint"].as_f64().unwrap_or(0.0), el["outPoint"].as_f64().unwrap_or(0.0));
                // A negative stretch makes After Effects report the in point after the out point;
                // ours are ordered.
                let (ein, eout) = (ein.min(eout), ein.max(eout));
                if !approx(l.in_point_seconds, ein, 0.01) || !approx(l.out_point_seconds, eout, 0.01) {
                    problems.push(format!(
                        "{file}/{name}/{lname}: in/out {}/{} vs {ein}/{eout}",
                        l.in_point_seconds, l.out_point_seconds
                    ));
                }
                // Values computed by AE expressions cannot be compared (expressions are not
                // evaluated on import), and nulls keep 100% opacity on purpose: in Zenocast
                // children inherit their parent's opacity, which AE does not do.
                let expr = |p: &serde_json::Value| p["expressionEnabled"].as_bool() == Some(true);
                let is_null = el["nullLayer"].as_bool() == Some(true);
                if let Some(op) = find(el, "ADBE Opacity").filter(|p| !expr(p) && !is_null) {
                    let keys = op["keyframes"].as_array().cloned().unwrap_or_default();
                    if keys.is_empty() {
                        let v = op["value"].as_f64().unwrap_or(100.0);
                        let got = *l.transform.opacity_percent.fallback_value() as f64;
                        if !approx(got, v, 0.01) {
                            problems.push(format!("{file}/{name}/{lname}: opacity {got} vs {v}"));
                        }
                    } else {
                        let ours = l.transform.opacity_percent.as_keyframes();
                        if ours.len() != keys.len() {
                            problems.push(format!("{file}/{name}/{lname}: opacity keys {} vs {}", ours.len(), keys.len()));
                        }
                        for (k, e) in ours.iter().zip(&keys) {
                            let (et, ev) = (e["time"].as_f64().unwrap_or(0.0), e["value"].as_f64().unwrap_or(0.0));
                            if !approx(k.time_seconds, et, 0.002) || !approx(k.value as f64, ev, 0.01) {
                                problems.push(format!(
                                    "{file}/{name}/{lname}: opacity key ({}, {}) vs ({et}, {ev})",
                                    k.time_seconds, k.value
                                ));
                            }
                        }
                    }
                }
                // Position (static or keyframes).
                if let Some(pos) = find(el, "ADBE Position").filter(|p| !expr(p)) {
                    if pos["dimensionsSeparated"].as_bool() == Some(true) {
                        continue;
                    }
                    let keys = pos["keyframes"].as_array().cloned().unwrap_or_default();
                    let check = |t: f64, ev: &serde_json::Value, problems: &mut Vec<String>| {
                        let got = l.transform.position.evaluate_at(t);
                        let ex = ev[0].as_f64().unwrap_or(0.0);
                        let ey = ev[1].as_f64().unwrap_or(0.0);
                        if !approx(got.x as f64, ex, 0.05) || !approx(got.y as f64, ey, 0.05) {
                            problems.push(format!("{file}/{name}/{lname}: position at {t} ({}, {}) vs ({ex}, {ey})", got.x, got.y));
                        }
                    };
                    if keys.is_empty() {
                        check(0.0, &pos["value"], &mut problems);
                    } else {
                        for e in &keys {
                            check(e["time"].as_f64().unwrap_or(0.0), &e["value"], &mut problems);
                        }
                    }
                }
                // Scale (fractions stored, percent reported).
                if let Some(sc) = find(el, "ADBE Scale") {
                    if sc["keyframes"].as_array().is_none_or(|k| k.is_empty()) {
                        let v = &sc["value"];
                        let got = *l.transform.scale_percent.fallback_value();
                        if !approx(got.x as f64, v[0].as_f64().unwrap_or(100.0), 0.01) {
                            problems.push(format!("{file}/{name}/{lname}: scale {} vs {}", got.x, v[0]));
                        }
                    }
                }
                // Source text.
                if let Some(st) = find(el, "ADBE Text Document") {
                    let doc = if st["value"].is_object() { &st["value"] } else { &st["textDocument"] };
                    if let Some(text) = doc["text"].as_str() {
                        if let zeno_engine::LayerContent::Text(tc) = &l.content {
                            let ours = tc.text.evaluate_at(0.0);
                            let exp = text.replace('\r', "\n");
                            if st["keyframes"].as_array().is_none_or(|k| k.is_empty()) && ours != exp {
                                problems.push(format!("{file}/{name}/{lname}: text {ours:?} vs {exp:?}"));
                            }
                        } else {
                            problems.push(format!("{file}/{name}/{lname}: not a text layer"));
                        }
                    }
                }
            }
        }
        checked += 1;
    }
    for p in &problems {
        eprintln!("{p}");
    }
    eprintln!("{checked} projects checked, {} problems", problems.len());
    assert!(problems.is_empty(), "{} mismatches", problems.len());
}

/// Fixtures copied from the py-aep corpus (MIT, see tests/fixtures/aep/LICENSE-py-aep), with
/// the values After Effects reports for them.
fn fixture(name: &str) -> zeno_import::aep::AepProject {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/aep")
        .join(name);
    import_project(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn eased_opacity_keyframes() {
    let p = fixture("ease_in_out_opacity.aep");
    let c = p.compositions.iter().find(|c| c.name == "TestComp").unwrap();
    let comp = &c.composition;
    assert_eq!((comp.width, comp.height), (100, 100));
    assert!((comp.frames_per_second - 24.0).abs() < 1e-3);
    assert!((comp.duration_seconds - 10.0).abs() < 1e-6);
    let layer = comp.layers.iter().find(|l| l.name == "TestLayer").unwrap();
    let keys = layer.transform.opacity_percent.as_keyframes();
    assert_eq!(keys.len(), 2);
    assert_eq!((keys[0].time_seconds, keys[0].value), (0.0, 0.0));
    assert_eq!((keys[1].time_seconds, keys[1].value), (5.0, 100.0));
    // 75% influence, zero speed on both sides: AE's ease in / ease out.
    match keys[0].easing_to_next {
        zeno_core::Easing::CubicBezier { control_1_x, control_1_y, control_2_x, control_2_y } => {
            assert!((control_1_x - 0.75).abs() < 1e-4 && control_1_y.abs() < 1e-4);
            assert!((control_2_x - 0.25).abs() < 1e-4 && (control_2_y - 1.0).abs() < 1e-4);
        }
        ref e => panic!("expected bezier, got {e:?}"),
    }
    let mid = layer.transform.opacity_percent.evaluate_at(2.5);
    assert!((mid - 50.0).abs() < 0.5, "symmetric ease passes 50% half way: {mid}");
    let early = layer.transform.opacity_percent.evaluate_at(0.5);
    assert!(early < 5.0, "eased start stays low: {early}");
}

#[test]
fn text_layers_and_their_source_text() {
    let p = fixture("text_layer.aep");
    let c = p.compositions.iter().find(|c| c.name == "engine").unwrap();
    assert_eq!((c.composition.width, c.composition.height), (640, 360));
    for name in ["sa_me", "latin"] {
        let l = c.composition.layers.iter().find(|l| l.name == name).unwrap();
        let zeno_engine::LayerContent::Text(t) = &l.content else {
            panic!("{name} is not a text layer")
        };
        assert_eq!(t.text.evaluate_at(0.0), name);
        assert!((t.font_size.fallback_value() - 36.0).abs() < 1e-3);
        let col = t.color.fallback_value();
        assert!((col.r - 0.9216).abs() < 1e-3 && (col.g - 0.9216).abs() < 1e-3);
    }
}

/// A Photoshop file imported into After Effects as a composition: each PSD layer is footage,
/// read from `assets/8bits.psd` beside the project (the recorded path is a Windows one).
#[test]
fn photoshop_layers_as_footage() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/aep/psd_comp.aep");
    let p = zeno_import::aep::import_project_at(&std::fs::read(&path).unwrap(), Some(&path)).unwrap();
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    let comp = &p.compositions.iter().find(|c| c.name == "8bits").unwrap().composition;
    let names: Vec<&str> = comp.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["black", "white with mask"]);
    for layer in &comp.layers {
        let LayerContent::Image { asset } = layer.content else { panic!("{} is not an image", layer.name) };
        let a = p.assets.iter().find(|a| a.id == asset).unwrap();
        assert_eq!((a.width, a.height), (25, 26));
        assert!(comp.assets.iter().any(|r| r.id == asset));
        let img = image::load_from_memory(&a.bytes).unwrap().to_rgba8();
        // Both layers are soft alpha ramps of one colour.
        let shown: Vec<[u8; 3]> = img.pixels().filter(|px| px.0[3] > 0).map(|px| [px.0[0], px.0[1], px.0[2]]).collect();
        assert!(shown.len() > 100, "{} is empty", layer.name);
        let expected = if layer.name == "black" { [0, 0, 0] } else { [255, 255, 255] };
        assert!(shown.iter().all(|px| *px == expected), "{}: {:?}", layer.name, shown[0]);
    }
    // Without the project's location the footage cannot be found: the layers stay empty.
    let p = import_project(&std::fs::read(&path).unwrap()).unwrap();
    assert!(p.assets.is_empty());
    assert!(p.warnings.iter().any(|w| w.contains("footage")));
}

/// Shape layer contents come over as vector items.
#[test]
fn shape_layer_contents() {
    let p = fixture("mask_shape_and_text_layers.aep");
    let comp = &p.compositions[0].composition;
    let shape = comp.layers.iter().find(|l| l.name == "shape").unwrap();
    let LayerContent::Vector(v) = &shape.content else { panic!("shape layer is {:?}", shape.content) };
    let [ShapeItem::Group { items, visible: true, .. }] = v.items.as_slice() else { panic!("{:?}", v.items) };
    let [ShapeItem::Rect { size, .. }, ..] = items.as_slice() else { panic!("{items:?}") };
    assert_eq!(size.evaluate_at(0.0), zeno_core::Vec2::new(100.0, 100.0));
    assert!(p.warnings.iter().any(|w| w.contains("masks")));
}

/// Ids are derived from the project's path and the layers, so a project read again (a
/// live-linked source after a save in After Effects) keeps them.
#[test]
fn ids_are_stable_across_imports() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/aep/psd_comp.aep");
    let bytes = std::fs::read(&path).unwrap();
    let ids = |p: zeno_import::aep::AepProject| -> Vec<_> {
        p.compositions.iter().flat_map(|c| c.composition.layers.iter().map(|l| l.id)).collect()
    };
    let a = ids(zeno_import::aep::import_project_at(&bytes, Some(&path)).unwrap());
    let b = ids(zeno_import::aep::import_project_at(&bytes, Some(&path)).unwrap());
    assert!(!a.is_empty());
    assert_eq!(a, b);
}
