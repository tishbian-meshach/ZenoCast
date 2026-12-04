//! Shape-layer contents of an `.aep` (`ADBE Root Vectors Group`) as [`VectorContent`].
//!
//! The property tree is read with craft-aep (MIT OR Apache-2.0, vendored); the item mapping
//! follows EffectCraft's importer (`crates/aep/src/import/shapes.rs`, MIT OR Apache-2.0):
//! contents keep the file order (first item on top, a paint draws the paths above it in its
//! group), a property without a record has After Effects' default, popups are 1-based.
//!
//! Imported: groups with their transform and eye switch, rectangle, ellipse, polystar, bezier
//! path (with path keyframes), fill, stroke, gradient fill and trim paths, with keyframes.
//! Everything else (repeater, merge / offset paths, round corners, gradient strokes, dashes,
//! gradient colour stops, expressions) is counted in the import warnings.

use std::collections::HashMap;

use craft_aep::{Interpolation, PropGroup, PropNode, Property as AeProp, ShapePath};
use zeno_core::{Color, Easing, Keyframe, Property, Vec2};
use zeno_engine::model::GradientStop;
use zeno_engine::{BezierPath, FillRule, LineCap, LineJoin, ShapeItem, ShapeTransform, VectorContent};

use super::{RawKey, Stream, scalar_mag, to_property, vec_mag};

/// Deeper groups are not imported.
const MAX_DEPTH: usize = 32;
/// Paths with more vertices are not imported.
const MAX_VERTICES: usize = 100_000;

pub(super) struct Cx<'c> {
    /// Keyframe ticks and time base to composition seconds (layer start and stretch applied).
    pub time: &'c dyn Fn(i32, u32) -> f64,
    pub counts: &'c mut HashMap<&'static str, usize>,
}

impl Cx<'_> {
    fn lose(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }
}

/// The contents of a shape layer.
pub(super) fn import(layer: &craft_aep::Layer<'_, '_>, cx: &mut Cx<'_>) -> VectorContent {
    let Some(PropNode::Group(root)) = layer.properties().and_then(|p| p.get("ADBE Root Vectors Group")) else {
        return VectorContent::default();
    };
    VectorContent { items: contents(&root, 0, cx) }
}

fn contents(g: &PropGroup<'_, '_>, depth: usize, cx: &mut Cx<'_>) -> Vec<ShapeItem> {
    let mut out = Vec::new();
    for e in g.entries() {
        let PropNode::Group(sub) = e.node else { continue };
        // The eye switch: bit 0 of the item's group flags.
        let visible = sub.flags().is_none_or(|f| f & 1 != 0);
        let Some(mut item) = item(&e.match_name, &sub, depth, cx) else { continue };
        match &mut item {
            ShapeItem::Group { visible: v, .. } => *v = visible,
            _ if !visible => continue,
            _ => {}
        }
        out.push(item);
    }
    out
}

fn item(match_name: &str, g: &PropGroup<'_, '_>, depth: usize, cx: &mut Cx<'_>) -> Option<ShapeItem> {
    Some(match match_name {
        "ADBE Vector Group" => {
            if depth >= MAX_DEPTH {
                cx.lose("shape groups nested too deep skipped");
                return None;
            }
            let items = match g.get("ADBE Vectors Group") {
                Some(PropNode::Group(c)) => contents(&c, depth + 1, cx),
                _ => Vec::new(),
            };
            let mut transform = ShapeTransform::default();
            if let Some(PropNode::Group(t)) = g.get("ADBE Vector Transform Group") {
                transform.anchor = vec2(&t, "ADBE Vector Anchor", Vec2::ZERO, cx);
                transform.position = vec2(&t, "ADBE Vector Position", Vec2::ZERO, cx);
                transform.scale = vec2(&t, "ADBE Vector Scale", Vec2::splat(100.0), cx);
                transform.rotation = number(&t, "ADBE Vector Rotation", 0.0, cx);
                transform.opacity = number(&t, "ADBE Vector Group Opacity", 100.0, cx);
                if stored(&t, "ADBE Vector Skew") {
                    cx.lose("shape group skews ignored");
                }
            }
            ShapeItem::Group { name: g.user_name().filter(|n| !n.is_empty()).unwrap_or_else(|| "Group".into()), items, transform, visible: true }
        }
        "ADBE Vector Shape - Rect" => ShapeItem::Rect {
            size: vec2(g, "ADBE Vector Rect Size", Vec2::splat(100.0), cx),
            position: vec2(g, "ADBE Vector Rect Position", Vec2::ZERO, cx),
            roundness: number(g, "ADBE Vector Rect Roundness", 0.0, cx),
        },
        "ADBE Vector Shape - Ellipse" => ShapeItem::Ellipse {
            size: vec2(g, "ADBE Vector Ellipse Size", Vec2::splat(100.0), cx),
            position: vec2(g, "ADBE Vector Ellipse Position", Vec2::ZERO, cx),
        },
        "ADBE Vector Shape - Star" => ShapeItem::Star {
            polygon: popup(g, "ADBE Vector Star Type") == 2,
            points: number(g, "ADBE Vector Star Points", 5.0, cx),
            position: vec2(g, "ADBE Vector Star Position", Vec2::ZERO, cx),
            rotation: number(g, "ADBE Vector Star Rotation", 0.0, cx),
            inner_radius: number(g, "ADBE Vector Star Inner Radius", 50.0, cx),
            outer_radius: number(g, "ADBE Vector Star Outer Radius", 100.0, cx),
        },
        "ADBE Vector Shape - Group" => ShapeItem::Path { path: path(g, cx)? },
        "ADBE Vector Graphic - Fill" => ShapeItem::Fill {
            color: color(g, "ADBE Vector Fill Color", cx),
            opacity: number(g, "ADBE Vector Fill Opacity", 100.0, cx),
            rule: rule(g),
        },
        "ADBE Vector Graphic - Stroke" => {
            if stored_group(g, "ADBE Vector Stroke Dashes") {
                cx.lose("stroke dashes drawn solid");
            }
            ShapeItem::Stroke {
                color: color(g, "ADBE Vector Stroke Color", cx),
                opacity: number(g, "ADBE Vector Stroke Opacity", 100.0, cx),
                width: number(g, "ADBE Vector Stroke Width", 2.0, cx),
                cap: match popup(g, "ADBE Vector Stroke Line Cap") {
                    2 => LineCap::Round,
                    3 => LineCap::Square,
                    _ => LineCap::Butt,
                },
                join: match popup(g, "ADBE Vector Stroke Line Join") {
                    2 => LineJoin::Round,
                    3 => LineJoin::Bevel,
                    _ => LineJoin::Miter,
                },
                miter_limit: static_number(g, "ADBE Vector Stroke Miter Limit").unwrap_or(4.0).clamp(1.0, 100.0) as f32,
            }
        }
        "ADBE Vector Graphic - G-Fill" => {
            if g.get("ADBE Vector Grad Colors").is_some() {
                cx.lose("gradient colour stops not decoded (white to black used)");
            }
            ShapeItem::GradientFill {
                radial: popup(g, "ADBE Vector Grad Type") == 2,
                start: vec2(g, "ADBE Vector Grad Start Pt", Vec2::ZERO, cx),
                end: vec2(g, "ADBE Vector Grad End Pt", Vec2::new(100.0, 0.0), cx),
                stops: vec![
                    GradientStop { offset: 0.0, color: Color::rgba(1.0, 1.0, 1.0, 1.0) },
                    GradientStop { offset: 1.0, color: Color::rgba(0.0, 0.0, 0.0, 1.0) },
                ],
                opacity: number(g, "ADBE Vector Fill Opacity", 100.0, cx),
                rule: rule(g),
            }
        }
        "ADBE Vector Filter - Trim" => ShapeItem::TrimPaths {
            start: number(g, "ADBE Vector Trim Start", 0.0, cx),
            end: number(g, "ADBE Vector Trim End", 100.0, cx),
            offset: number(g, "ADBE Vector Trim Offset", 0.0, cx),
            individually: popup(g, "ADBE Vector Trim Type") == 2,
        },
        "ADBE Vector Graphic - G-Stroke" => {
            cx.lose("gradient strokes skipped");
            return None;
        }
        "ADBE Vector Filter - Repeater" => {
            cx.lose("shape repeaters skipped");
            return None;
        }
        "ADBE Vector Filter - Merge" | "ADBE Vector Filter - Offset" | "ADBE Vector Filter - RC" => {
            cx.lose("merge, offset and round-corner path operators skipped");
            return None;
        }
        _ => {
            cx.lose("other shape operators (wiggle, zig zag, twist, ...) skipped");
            return None;
        }
    })
}

/// Whether the property holds a value record, keys or an expression.
fn stored(g: &PropGroup<'_, '_>, name: &str) -> bool {
    matches!(g.get(name), Some(PropNode::Property(p)) if p.flags() == Some(1) || p.is_animated())
}

fn stored_group(g: &PropGroup<'_, '_>, name: &str) -> bool {
    matches!(g.get(name), Some(PropNode::Group(d)) if !d.entries().is_empty())
}

fn static_number(g: &PropGroup<'_, '_>, name: &str) -> Option<f64> {
    let Some(PropNode::Property(p)) = g.get(name) else { return None };
    p.static_value().or_else(|| p.first_key_value())?.first().copied().filter(|v| v.is_finite())
}

/// A 1-based popup (absent = 1).
fn popup(g: &PropGroup<'_, '_>, name: &str) -> i64 {
    static_number(g, name).map(|v| v.round() as i64).unwrap_or(1)
}

fn rule(g: &PropGroup<'_, '_>) -> FillRule {
    if popup(g, "ADBE Vector Fill Rule") == 2 { FillRule::EvenOdd } else { FillRule::NonZero }
}

/// A property's stored values and keys as a [`Stream`] (shared with the transform reader).
fn stream_of(p: &AeProp<'_, '_>) -> Stream {
    let mut s = Stream { time_base: p.time_scale().filter(|t| *t != 0).unwrap_or(1), ..Stream::default() };
    let code = |i: Option<Interpolation>| match i {
        Some(Interpolation::Bezier) => 2,
        Some(Interpolation::Hold) => 3,
        _ => 1,
    };
    if let Some(list) = p.keys().filter(|_| p.is_animated()) {
        for k in list.keyframes().take(100_000) {
            let (Some(ticks), Some(value)) = (k.time_units(), k.value()) else { continue };
            if value.is_empty() || value.iter().any(|v| !v.is_finite()) {
                continue;
            }
            let e = k.ease_component(0).or_else(|| k.ease());
            s.keys.push(RawKey {
                ticks,
                in_interp: code(k.interpolation_in()),
                out_interp: code(k.interpolation_out()),
                value,
                in_speed: e.map_or(0.0, |e| e.in_speed),
                in_influence: e.map_or(1.0 / 3.0, |e| e.in_influence),
                out_speed: e.map_or(0.0, |e| e.out_speed),
                out_influence: e.map_or(1.0 / 3.0, |e| e.out_influence),
            });
        }
    }
    if s.keys.is_empty() {
        s.value = p.static_value().or_else(|| p.first_key_value());
    }
    s
}

fn read<T: Clone>(
    g: &PropGroup<'_, '_>,
    name: &str,
    default: T,
    map: impl Fn(&[f64]) -> T,
    mag: impl Fn(&[f64], &[f64]) -> f64,
    cx: &mut Cx<'_>,
) -> Property<T> {
    let Some(PropNode::Property(p)) = g.get(name) else { return Property::constant(default) };
    if p.expression_enabled() == Some(true) {
        cx.lose("shape properties driven by expressions (their value without the expression used)");
    }
    to_property(&stream_of(&p), default, map, cx.time, mag)
}

fn number(g: &PropGroup<'_, '_>, name: &str, default: f32, cx: &mut Cx<'_>) -> Property<f32> {
    read(g, name, default, |v| v.first().copied().unwrap_or(default as f64) as f32, scalar_mag, cx)
}

fn vec2(g: &PropGroup<'_, '_>, name: &str, default: Vec2, cx: &mut Cx<'_>) -> Property<Vec2> {
    read(
        g,
        name,
        default,
        |v| Vec2::new(v.first().copied().unwrap_or(0.0) as f32, v.get(1).copied().unwrap_or(0.0) as f32),
        vec_mag,
        cx,
    )
}

/// A colour stored as ARGB 0..255 (the alpha of shape colours is not used by After Effects).
fn color(g: &PropGroup<'_, '_>, name: &str, cx: &mut Cx<'_>) -> Property<Color> {
    let argb = |v: &[f64]| {
        let c = |i: usize| (v.get(i).copied().unwrap_or(255.0) / 255.0).clamp(0.0, 1.0) as f32;
        Color::rgba(c(1), c(2), c(3), 1.0)
    };
    read(g, name, Color::rgba(1.0, 1.0, 1.0, 1.0), argb, vec_mag, cx)
}

fn to_bezier(s: &ShapePath) -> Option<BezierPath> {
    let n = s.vertex_count();
    if n == 0 || n > MAX_VERTICES || !s.points.len().is_multiple_of(3) {
        return None;
    }
    let mut p = BezierPath { closed: !s.open, ..BezierPath::default() };
    let v2 = |a: [f64; 2]| Vec2::new(a[0] as f32, a[1] as f32);
    for v in s.vertices((1.0, 1.0)) {
        let (i, o) = (v.in_tangent(), v.out_tangent());
        if [v.position, i, o].iter().flatten().any(|c| !c.is_finite() || c.abs() > 1.0e7) {
            return None;
        }
        p.vertices.push(v2(v.position));
        p.in_tangents.push(v2(i));
        p.out_tangents.push(v2(o));
    }
    Some(p)
}

/// A bezier path: one `shap` per keyframe under `om-s/omks`, the key times under `om-s/tdbs`.
fn path(g: &PropGroup<'_, '_>, cx: &mut Cx<'_>) -> Option<Property<BezierPath>> {
    let Some(PropNode::Other(oms)) = g.get("ADBE Vector Shape") else {
        cx.lose("shape paths without a path skipped");
        return None;
    };
    let shapes: Vec<Option<BezierPath>> = oms
        .child_list(b"omks")
        .map(|k| k.children().filter(|c| c.is_list(b"shap")).map(|c| ShapePath::from_chunk(c).as_ref().and_then(to_bezier)).collect())
        .unwrap_or_default();
    let Some(Some(first)) = shapes.first().cloned() else {
        cx.lose("shape paths without vertices skipped");
        return None;
    };
    let node = oms.child_list(b"tdbs").and_then(AeProp::from_chunk);
    let Some(node) = node.filter(|n| n.is_animated() && shapes.len() > 1) else {
        return Some(Property::constant(first));
    };
    let stream = stream_of(&node);
    if stream.keys.len() != shapes.len() {
        cx.lose("animated shape paths with unreadable keys (first shape used)");
        return Some(Property::constant(first));
    }
    let mut keys: Vec<Keyframe<BezierPath>> = Vec::new();
    for (i, (k, shape)) in stream.keys.iter().zip(&shapes).enumerate() {
        let Some(shape) = shape.clone() else { continue };
        let easing = match stream.keys.get(i + 1) {
            None => Easing::Linear,
            Some(_) if k.out_interp == 3 => Easing::Hold,
            Some(nk) if k.out_interp == 1 && nk.in_interp == 1 => Easing::Linear,
            // Path keys have no meaningful speed: ease by the influences.
            Some(nk) => {
                let ox = if k.out_interp == 1 { 1.0 / 3.0 } else { k.out_influence.clamp(0.0001, 1.0) };
                let ix = if nk.in_interp == 1 { 1.0 / 3.0 } else { nk.in_influence.clamp(0.0001, 1.0) };
                Easing::CubicBezier {
                    control_1_x: ox as f32,
                    control_1_y: if k.out_interp == 1 { ox as f32 } else { 0.0 },
                    control_2_x: (1.0 - ix) as f32,
                    control_2_y: if nk.in_interp == 1 { (1.0 - ix) as f32 } else { 1.0 },
                }
            }
        };
        keys.push(Keyframe::new((cx.time)(k.ticks, stream.time_base), shape, easing));
    }
    keys.sort_by(|a, b| a.time_seconds.total_cmp(&b.time_seconds));
    keys.dedup_by(|a, b| (a.time_seconds - b.time_seconds).abs() < 1e-9);
    Some(if keys.len() > 1 { Property::keyframes(keys) } else { Property::constant(first) })
}
