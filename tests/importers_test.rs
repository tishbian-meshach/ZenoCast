//! Integration tests for Milestone 12: PSD and Lottie importers,
//! data-binding auto-detection, and import report auditing.

use zeno_core::Vec3;
use zeno_engine::{BlendMode, LayerContent};
use zeno_import::{ImportReport, LottieImporter, PsdImporter};

/// A real Photoshop document written by craft-psd: a background, a group holding a
/// half-transparent multiply layer and a hidden layer, and a `bind:` type layer.
fn create_test_psd_bytes() -> Vec<u8> {
    use craft_psd::descriptor::{UnicodeString, Value};
    use craft_psd::{BlendMode as Pb, Descriptor, GroupSpec, LayerSpec, PixelData, PsdBuilder, TaggedBlock};

    let solid = |w: u32, h: u32, rgba: [u8; 4]| PixelData::Rgba8(rgba.repeat((w * h) as usize));
    let mut b = PsdBuilder::new(1920, 1080);
    b.push_layer(LayerSpec::new("Background", 0, 0, 1920, 1080, solid(1920, 1080, [10, 20, 30, 255])));
    b.begin_group(GroupSpec { opacity: 128, ..GroupSpec::new("Card") });
    let mut card = LayerSpec::new("Card Fill", 200, 100, 400, 60, solid(400, 60, [200, 40, 40, 255]));
    card.blend_mode = Pb::Multiply;
    b.push_layer(card);
    let mut hidden = LayerSpec::new("Hidden", 0, 0, 10, 10, solid(10, 10, [255, 255, 255, 255]));
    hidden.visible = false;
    b.push_layer(hidden);
    b.end_group().unwrap();

    // Type layer: text descriptor with a minimal text engine document.
    let engine = craft_psd::engine_data::minimal("Team A\r", "Inter-Bold", 40.0, [1.0, 1.0, 1.0], 0);
    let d = Descriptor::new("TxLr")
        .with("Txt ", Value::Text(UnicodeString::new_nul("Team A\r")))
        .with("EngineData", Value::RawData(engine));
    let mut tysh = Vec::new();
    tysh.extend_from_slice(&1u16.to_be_bytes());
    for v in [1.0f64, 0.0, 0.0, 1.0, 220.0, 140.0] {
        tysh.extend_from_slice(&v.to_be_bytes());
    }
    tysh.extend_from_slice(&50u16.to_be_bytes());
    tysh.extend_from_slice(&16u32.to_be_bytes());
    tysh.extend_from_slice(&d.to_bytes());
    tysh.extend_from_slice(&1u16.to_be_bytes());
    tysh.extend_from_slice(&16u32.to_be_bytes());
    tysh.extend_from_slice(&Descriptor::new("warp").to_bytes());
    tysh.extend_from_slice(&[0; 32]);
    let mut text = LayerSpec::new("bind:match.team1_name", 220, 110, 160, 40, solid(160, 40, [255, 255, 255, 255]));
    text.extra_blocks.push(TaggedBlock::new(*b"TySh", tysh));
    b.push_layer(text);
    b.to_bytes().unwrap()
}

#[test]
fn test_psd_importer_pixels_groups_and_text() {
    let psd_bytes = create_test_psd_bytes();
    let import = PsdImporter::import(&psd_bytes, "/shows/match.psd").expect("Failed to import test PSD");
    let (comp, report) = (&import.composition, &import.report);

    assert_eq!((comp.width, comp.height), (1920, 1080));
    assert!(report.success);
    let names: Vec<&str> = comp.layers.iter().map(|l| l.name.as_str()).collect();
    // Bottom to top, the group before its children.
    assert_eq!(names, ["Background", "Card", "Card Fill", "Hidden", "bind:match.team1_name"]);

    // Pixel layers carry their real pixels, centred on their rectangle.
    let card = &comp.layers[2];
    let LayerContent::Image { asset } = card.content else { panic!("Card Fill should be an image") };
    let png = import.assets.iter().find(|a| a.id == asset).expect("asset stored");
    assert_eq!((png.width, png.height), (400, 60));
    let decoded = image::load_from_memory(&png.bytes).unwrap().to_rgba8();
    assert_eq!(decoded.get_pixel(10, 10).0, [200, 40, 40, 255]);
    assert_eq!(card.transform.position.evaluate_at(0.0), Vec3::new(400.0, 130.0, 0.0));
    assert_eq!(card.transform.anchor_point.evaluate_at(0.0), Vec3::new(200.0, 30.0, 0.0));
    assert_eq!(card.blend_mode, BlendMode::Multiply);
    assert!(comp.assets.iter().any(|a| a.id == asset));

    // The group is the parent and carries the opacity; a hidden layer stays hidden.
    let group = &comp.layers[1];
    assert_eq!(card.parent, Some(group.id));
    assert!((group.transform.opacity_percent.evaluate_at(0.0) - 50.2).abs() < 0.1);
    assert!(!comp.layers[3].visible);

    // The type layer is live text, bound to the data field.
    let text_layer = &comp.layers[4];
    match &text_layer.content {
        LayerContent::Text(txt) => {
            assert_eq!(txt.text.evaluate_at(0.0), "{match.team1_name}");
            assert_eq!(*txt.font_size.fallback_value(), 40.0);
            assert_eq!(txt.font_family, "Inter Display Bold");
        }
        other => panic!("Expected Text content, got {:?}", other),
    }
    assert_eq!(text_layer.transform.position.evaluate_at(0.0), Vec3::new(220.0, 140.0, 0.0));
    assert_eq!(report.bindings_created, [("bind:match.team1_name".to_string(), "match.team1_name".to_string())]);

    // The same file imported again keeps every id (live-linked sources rely on it).
    let again = PsdImporter::import(&psd_bytes, "/shows/match.psd").unwrap();
    let ids = |c: &zeno_engine::Composition| c.layers.iter().map(|l| l.id).collect::<Vec<_>>();
    assert_eq!(ids(&again.composition), ids(comp));
    assert_eq!(again.assets.iter().map(|a| a.id).collect::<Vec<_>>(), import.assets.iter().map(|a| a.id).collect::<Vec<_>>());
}

#[test]
fn test_psd_importer_rejects_garbage() {
    assert!(PsdImporter::import(b"8BPS\0\x01garbage", "x.psd").is_err());
    assert!(PsdImporter::import(b"not a psd", "x.psd").is_err());
}

#[test]
fn test_lottie_importer_keyframes_and_transforms() {
    let lottie_json = r#"{
        "v": "5.7.4",
        "fr": 60,
        "ip": 0,
        "op": 180,
        "w": 1920,
        "h": 1080,
        "nm": "Esports Scoreboard Intro",
        "ddd": 0,
        "assets": [],
        "layers": [
            {
                "ddd": 0,
                "ind": 1,
                "ty": 4,
                "nm": "CardShape",
                "sr": 1,
                "ks": {
                    "o": { "a": 0, "k": 100 },
                    "r": { "a": 0, "k": 0 },
                    "p": {
                        "a": 1,
                        "k": [
                            {
                                "t": 0,
                                "s": [100, 200, 0],
                                "i": { "x": [0.25], "y": [1.0] },
                                "o": { "x": [0.25], "y": [0.0] }
                            },
                            {
                                "t": 60,
                                "s": [500, 400, 0],
                                "i": { "x": [0.25], "y": [1.0] },
                                "o": { "x": [0.25], "y": [0.0] }
                            },
                            {
                                "t": 120,
                                "s": [900, 600, 0]
                            }
                        ]
                    },
                    "a": { "a": 0, "k": [0, 0, 0] },
                    "s": { "a": 0, "k": [100, 100, 100] }
                },
                "shapes": [
                    {
                        "ty": "rc",
                        "s": { "k": [400, 250] }
                    },
                    {
                        "ty": "fl",
                        "c": { "k": [0.2, 0.4, 0.8, 1.0] }
                    }
                ],
                "ip": 0,
                "op": 180
            },
            {
                "ddd": 0,
                "ind": 2,
                "ty": 5,
                "nm": "bind:scoreboard.team1_score",
                "sr": 1,
                "ks": {
                    "o": { "a": 0, "k": 100 },
                    "r": { "a": 0, "k": 0 },
                    "p": { "a": 0, "k": [960, 540, 0] },
                    "a": { "a": 0, "k": [0, 0, 0] },
                    "s": { "a": 0, "k": [100, 100, 100] }
                },
                "t": {
                    "d": {
                        "k": [
                            {
                                "s": { "t": "0" }
                            }
                        ]
                    }
                },
                "ip": 0,
                "op": 180
            }
        ]
    }"#;

    let (comp, report) =
        LottieImporter::import_str(lottie_json).expect("Failed to import test Lottie JSON");

    assert_eq!(comp.width, 1920);
    assert_eq!(comp.height, 1080);
    assert_eq!(comp.frames_per_second, 60.0);
    assert_eq!(comp.duration_seconds, 3.0); // 180 frames / 60 fps = 3.0 seconds
    assert_eq!(comp.layers.len(), 2);

    // Verify Shape Layer animated position keyframes
    let shape_layer = &comp.layers[0];
    assert_eq!(shape_layer.name, "CardShape");

    // Evaluate position over time
    let p_0 = shape_layer.transform.position.evaluate_at(0.0);
    assert_eq!(p_0, Vec3::new(100.0, 200.0, 0.0));

    let p_1 = shape_layer.transform.position.evaluate_at(1.0); // frame 60 / 60 = 1.0s
    assert_eq!(p_1, Vec3::new(500.0, 400.0, 0.0));

    let p_2 = shape_layer.transform.position.evaluate_at(2.0); // frame 120 / 60 = 2.0s
    assert_eq!(p_2, Vec3::new(900.0, 600.0, 0.0));

    // Midpoint between 0.0s and 1.0s should evaluate smoothly via cubic bezier
    let p_mid = shape_layer.transform.position.evaluate_at(0.5);
    assert!(p_mid.x > 100.0 && p_mid.x < 500.0);
    assert!(p_mid.y > 200.0 && p_mid.y < 400.0);

    // Verify Text Layer & Auto Binding
    let text_layer = &comp.layers[1];
    assert_eq!(text_layer.name, "bind:scoreboard.team1_score");
    match &text_layer.content {
        LayerContent::Text(txt) => {
            assert_eq!(txt.text.evaluate_at(0.0), "{scoreboard.team1_score}");
        }
        other => panic!("Expected Text content for bound layer, got {:?}", other),
    }

    assert_eq!(report.bindings_created.len(), 1);
    assert_eq!(
        report.bindings_created[0],
        (
            "bind:scoreboard.team1_score".to_string(),
            "scoreboard.team1_score".to_string()
        )
    );
}

#[test]
fn test_import_report_auditing() {
    let mut report = ImportReport::new("complex_banner.psd", "PSD");
    assert!(!report.has_issues());

    report.add_warning("Text kerning table rasterized");
    assert!(report.has_issues());

    report.add_unsupported("3D Extrusion effect replaced with flat shape");
    assert_eq!(report.unsupported_features.len(), 1);

    report.add_binding("bind:match.timer", "match.timer");
    assert_eq!(report.bindings_created.len(), 1);
}
