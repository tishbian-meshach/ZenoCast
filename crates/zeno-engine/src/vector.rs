//! Vector shape contents (After Effects shape layers) and their rasterization.
//!
//! The model follows After Effects' stacking rules, as documented by EffectCraft
//! (`crates/render/src/shapes.rs`, MIT OR Apache-2.0):
//!
//! - items are listed top first; a paint (fill, stroke, gradient) paints every path *above* it in
//!   its group, including the paths of nested groups;
//! - path operators (Trim Paths) change the paths above them, and every paint that uses those
//!   paths sees the change, even a paint listed above the operator;
//! - items higher in the list draw on top.
//!
//! Paths are evaluated in layer space and flattened to polylines; the renderer rasterizes the
//! result with tiny-skia into a texture cached by content.

use std::hash::{Hash, Hasher};

use glam::{Affine2, Vec2};
use serde::{Deserialize, Serialize};
use zeno_core::{Color, Interpolate, Property};

use crate::model::{Fill, GradientStop, ShapeContent, ShapeGeometry};

/// A bezier path as After Effects stores it: vertices with tangents relative to each vertex.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct BezierPath {
    pub vertices: Vec<Vec2>,
    pub in_tangents: Vec<Vec2>,
    pub out_tangents: Vec<Vec2>,
    pub closed: bool,
}

impl Interpolate for BezierPath {
    fn interpolate(&self, target: &Self, t: f32) -> Self {
        if self.vertices.len() != target.vertices.len()
            || self.in_tangents.len() != target.in_tangents.len()
            || self.out_tangents.len() != target.out_tangents.len()
        {
            // After Effects only morphs paths with the same vertex count; otherwise it holds.
            return if t < 1.0 { self.clone() } else { target.clone() };
        }
        let lerp = |a: &[Vec2], b: &[Vec2]| -> Vec<Vec2> {
            a.iter().zip(b).map(|(a, b)| *a + (*b - *a) * t).collect()
        };
        Self {
            vertices: lerp(&self.vertices, &target.vertices),
            in_tangents: lerp(&self.in_tangents, &target.in_tangents),
            out_tangents: lerp(&self.out_tangents, &target.out_tangents),
            closed: self.closed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
pub enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
pub enum LineCap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
pub enum LineJoin {
    #[default]
    Miter,
    Round,
    Bevel,
}

/// Transform of a shape group (After Effects' "Transform: Group").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapeTransform {
    pub anchor: Property<Vec2>,
    pub position: Property<Vec2>,
    /// Percent.
    pub scale: Property<Vec2>,
    /// Degrees.
    pub rotation: Property<f32>,
    /// Percent.
    pub opacity: Property<f32>,
}

impl Default for ShapeTransform {
    fn default() -> Self {
        Self {
            anchor: Property::constant(Vec2::ZERO),
            position: Property::constant(Vec2::ZERO),
            scale: Property::constant(Vec2::splat(100.0)),
            rotation: Property::constant(0.0),
            opacity: Property::constant(100.0),
        }
    }
}

impl ShapeTransform {
    fn matrix(&self, t: f64) -> Affine2 {
        let a = self.anchor.evaluate_at(t);
        let p = self.position.evaluate_at(t);
        let s = self.scale.evaluate_at(t) / 100.0;
        let r = self.rotation.evaluate_at(t).to_radians();
        Affine2::from_translation(p)
            * Affine2::from_angle(r)
            * Affine2::from_scale(s)
            * Affine2::from_translation(-a)
    }
}

/// One item of a shape layer's contents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "item")]
pub enum ShapeItem {
    Group {
        name: String,
        items: Vec<ShapeItem>,
        #[serde(default)]
        transform: ShapeTransform,
        #[serde(default = "yes")]
        visible: bool,
    },
    /// Rectangle centred on `position`.
    Rect {
        size: Property<Vec2>,
        position: Property<Vec2>,
        roundness: Property<f32>,
    },
    /// Ellipse centred on `position`.
    Ellipse {
        size: Property<Vec2>,
        position: Property<Vec2>,
    },
    /// Star or polygon.
    Star {
        polygon: bool,
        points: Property<f32>,
        position: Property<Vec2>,
        rotation: Property<f32>,
        inner_radius: Property<f32>,
        outer_radius: Property<f32>,
    },
    Path {
        path: Property<BezierPath>,
    },
    Fill {
        color: Property<Color>,
        /// Percent.
        opacity: Property<f32>,
        #[serde(default)]
        rule: FillRule,
    },
    Stroke {
        color: Property<Color>,
        opacity: Property<f32>,
        width: Property<f32>,
        #[serde(default)]
        cap: LineCap,
        #[serde(default)]
        join: LineJoin,
        #[serde(default = "miter")]
        miter_limit: f32,
    },
    GradientFill {
        radial: bool,
        start: Property<Vec2>,
        end: Property<Vec2>,
        stops: Vec<GradientStop>,
        opacity: Property<f32>,
        #[serde(default)]
        rule: FillRule,
    },
    /// Trim Paths: start and end in percent, offset in degrees.
    TrimPaths {
        start: Property<f32>,
        end: Property<f32>,
        offset: Property<f32>,
        /// Trim every path on its own instead of all of them as one.
        #[serde(default)]
        individually: bool,
    },
}

fn yes() -> bool {
    true
}

fn miter() -> f32 {
    4.0
}

/// Contents of a shape layer, top item first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct VectorContent {
    pub items: Vec<ShapeItem>,
}

/// A flattened subpath in layer space.
#[derive(Debug, Clone, PartialEq)]
pub struct Polyline {
    pub points: Vec<Vec2>,
    pub closed: bool,
}

/// What a draw paints with.
#[derive(Debug, Clone, PartialEq)]
pub enum VectorPaint {
    Fill {
        color: Color,
        rule: FillRule,
    },
    Stroke {
        color: Color,
        width: f32,
        cap: LineCap,
        join: LineJoin,
        miter_limit: f32,
    },
    Gradient {
        radial: bool,
        start: Vec2,
        end: Vec2,
        stops: Vec<GradientStop>,
        rule: FillRule,
    },
}

/// One paint over a set of paths, in layer space.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorDraw {
    pub paint: VectorPaint,
    pub paths: Vec<Polyline>,
    pub opacity: f32,
}

/// Evaluated shape contents, bottom draw first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ResolvedVector {
    pub draws: Vec<VectorDraw>,
    /// Layer-space bounds including stroke widths: (min, max).
    pub bounds: Option<(Vec2, Vec2)>,
}

impl ResolvedVector {
    /// Content hash for the raster cache.
    pub fn key(&self) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        let f = |h: &mut std::hash::DefaultHasher, v: f32| v.to_bits().hash(h);
        for d in &self.draws {
            f(&mut h, d.opacity);
            match &d.paint {
                VectorPaint::Fill { color, rule } => {
                    0u8.hash(&mut h);
                    color.to_f32_array().iter().for_each(|c| f(&mut h, *c));
                    rule.hash(&mut h);
                }
                VectorPaint::Stroke {
                    color,
                    width,
                    cap,
                    join,
                    miter_limit,
                } => {
                    1u8.hash(&mut h);
                    color.to_f32_array().iter().for_each(|c| f(&mut h, *c));
                    f(&mut h, *width);
                    cap.hash(&mut h);
                    join.hash(&mut h);
                    f(&mut h, *miter_limit);
                }
                VectorPaint::Gradient {
                    radial,
                    start,
                    end,
                    stops,
                    rule,
                } => {
                    2u8.hash(&mut h);
                    radial.hash(&mut h);
                    [start.x, start.y, end.x, end.y].iter().for_each(|v| f(&mut h, *v));
                    for s in stops {
                        f(&mut h, s.offset);
                        s.color.to_f32_array().iter().for_each(|c| f(&mut h, *c));
                    }
                    rule.hash(&mut h);
                }
            }
            for p in &d.paths {
                p.closed.hash(&mut h);
                for v in &p.points {
                    f(&mut h, v.x);
                    f(&mut h, v.y);
                }
            }
        }
        h.finish()
    }
}

// ---------------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------------

/// Circle-to-bezier handle length.
const KAPPA: f32 = 0.552_284_8;

/// Flattens a cubic segment into `out` (excluding its start point).
fn flatten_cubic(out: &mut Vec<Vec2>, p0: Vec2, c1: Vec2, c2: Vec2, p1: Vec2) {
    if (c1 - p0).length_squared() < 1e-6 && (c2 - p1).length_squared() < 1e-6 {
        out.push(p1);
        return;
    }
    let poly = (c1 - p0).length() + (c2 - c1).length() + (p1 - c2).length();
    let n = (poly / 2.0).ceil().clamp(2.0, 96.0) as usize;
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        out.push(p0 * (u * u * u) + c1 * (3.0 * u * u * t) + c2 * (3.0 * u * t * t) + p1 * (t * t * t));
    }
}

fn bezier_polyline(p: &BezierPath) -> Option<Polyline> {
    let n = p.vertices.len();
    if n == 0 {
        return None;
    }
    let tin = |i: usize| p.in_tangents.get(i).copied().unwrap_or(Vec2::ZERO);
    let tout = |i: usize| p.out_tangents.get(i).copied().unwrap_or(Vec2::ZERO);
    let mut pts = vec![p.vertices[0]];
    let segs = if p.closed { n } else { n - 1 };
    for i in 0..segs {
        let j = (i + 1) % n;
        let (a, b) = (p.vertices[i], p.vertices[j]);
        flatten_cubic(&mut pts, a, a + tout(i), b + tin(j), b);
    }
    if p.closed && pts.len() > 1 {
        pts.pop(); // the last point repeats the first
    }
    Some(Polyline {
        points: pts,
        closed: p.closed,
    })
}

fn rect_path(center: Vec2, size: Vec2, roundness: f32) -> BezierPath {
    let h = size.abs() / 2.0;
    let r = roundness.max(0.0).min(h.x).min(h.y);
    let (l, t, rt, b) = (center.x - h.x, center.y - h.y, center.x + h.x, center.y + h.y);
    if r <= 0.0 {
        return BezierPath {
            vertices: vec![Vec2::new(rt, t), Vec2::new(rt, b), Vec2::new(l, b), Vec2::new(l, t)],
            in_tangents: vec![Vec2::ZERO; 4],
            out_tangents: vec![Vec2::ZERO; 4],
            closed: true,
        };
    }
    let k = r * KAPPA;
    BezierPath {
        vertices: vec![
            Vec2::new(rt - r, t),
            Vec2::new(rt, t + r),
            Vec2::new(rt, b - r),
            Vec2::new(rt - r, b),
            Vec2::new(l + r, b),
            Vec2::new(l, b - r),
            Vec2::new(l, t + r),
            Vec2::new(l + r, t),
        ],
        in_tangents: vec![
            Vec2::ZERO,
            Vec2::new(0.0, -k),
            Vec2::ZERO,
            Vec2::new(k, 0.0),
            Vec2::ZERO,
            Vec2::new(0.0, k),
            Vec2::ZERO,
            Vec2::new(-k, 0.0),
        ],
        out_tangents: vec![
            Vec2::new(k, 0.0),
            Vec2::ZERO,
            Vec2::new(0.0, k),
            Vec2::ZERO,
            Vec2::new(-k, 0.0),
            Vec2::ZERO,
            Vec2::new(0.0, -k),
            Vec2::ZERO,
        ],
        closed: true,
    }
}

fn ellipse_path(center: Vec2, size: Vec2) -> BezierPath {
    let r = size.abs() / 2.0;
    let k = r * KAPPA;
    BezierPath {
        vertices: vec![
            center + Vec2::new(0.0, -r.y),
            center + Vec2::new(r.x, 0.0),
            center + Vec2::new(0.0, r.y),
            center + Vec2::new(-r.x, 0.0),
        ],
        in_tangents: vec![
            Vec2::new(-k.x, 0.0),
            Vec2::new(0.0, -k.y),
            Vec2::new(k.x, 0.0),
            Vec2::new(0.0, k.y),
        ],
        out_tangents: vec![
            Vec2::new(k.x, 0.0),
            Vec2::new(0.0, k.y),
            Vec2::new(-k.x, 0.0),
            Vec2::new(0.0, -k.y),
        ],
        closed: true,
    }
}

fn star_polyline(polygon: bool, points: f32, center: Vec2, rotation: f32, inner: f32, outer: f32) -> Polyline {
    let n = points.round().clamp(3.0, 200.0) as usize;
    let count = if polygon { n } else { n * 2 };
    let step = std::f32::consts::TAU / count as f32;
    let start = (rotation - 90.0).to_radians();
    let pts = (0..count)
        .map(|i| {
            let r = if polygon || i % 2 == 0 { outer } else { inner };
            let a = start + step * i as f32;
            center + Vec2::new(a.cos(), a.sin()) * r
        })
        .collect();
    Polyline {
        points: pts,
        closed: true,
    }
}

fn transformed(p: Polyline, m: &Affine2) -> Polyline {
    Polyline {
        points: p.points.into_iter().map(|v| m.transform_point2(v)).collect(),
        closed: p.closed,
    }
}

fn polyline_len(p: &Polyline) -> f32 {
    let mut l: f32 = p.points.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    if p.closed && p.points.len() > 1 {
        l += (p.points[0] - p.points[p.points.len() - 1]).length();
    }
    l
}

/// Points of `p` between arc lengths `a..b` (0 ≤ a ≤ b ≤ length), as an open polyline.
fn sub_polyline(p: &Polyline, a: f32, b: f32) -> Option<Polyline> {
    let mut pts = p.points.clone();
    if p.closed && !pts.is_empty() {
        pts.push(pts[0]);
    }
    let mut out = Vec::new();
    let mut acc = 0.0;
    for w in pts.windows(2) {
        let seg = (w[1] - w[0]).length();
        let (s0, s1) = (acc, acc + seg);
        if s1 >= a && s0 <= b && seg > 0.0 {
            let t0 = ((a - s0) / seg).clamp(0.0, 1.0);
            let t1 = ((b - s0) / seg).clamp(0.0, 1.0);
            let p0 = w[0] + (w[1] - w[0]) * t0;
            let p1 = w[0] + (w[1] - w[0]) * t1;
            if out.last() != Some(&p0) {
                out.push(p0);
            }
            out.push(p1);
        }
        acc = s1;
    }
    (out.len() >= 2).then_some(Polyline {
        points: out,
        closed: false,
    })
}

/// Trims `paths` to the fraction range `[start, end]` shifted by `offset` (all in 0..1 turns),
/// treating them as one path (After Effects' "Simultaneously").
fn trim(paths: &[Polyline], start: f32, end: f32, offset: f32) -> Vec<Polyline> {
    let (mut s, mut e) = (start.clamp(0.0, 1.0), end.clamp(0.0, 1.0));
    if s > e {
        std::mem::swap(&mut s, &mut e);
    }
    if (e - s) >= 1.0 - 1e-6 {
        return paths.to_vec();
    }
    if e - s <= 1e-6 {
        return Vec::new();
    }
    let lens: Vec<f32> = paths.iter().map(polyline_len).collect();
    let total: f32 = lens.iter().sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let off = offset.rem_euclid(1.0);
    let (s, e) = (s + off, e + off);
    // The window may wrap past the end: split it into at most two ranges in 0..1.
    let ranges: Vec<(f32, f32)> = if e <= 1.0 {
        vec![(s, e)]
    } else if s >= 1.0 {
        vec![(s - 1.0, e - 1.0)]
    } else {
        vec![(s, 1.0), (0.0, e - 1.0)]
    };
    let mut out = Vec::new();
    let mut acc = 0.0;
    for (p, len) in paths.iter().zip(&lens) {
        for (rs, re) in &ranges {
            let (a, b) = (rs * total - acc, re * total - acc);
            if b > 0.0 && a < *len {
                if let Some(sp) = sub_polyline(p, a.max(0.0), b.min(*len)) {
                    out.push(sp);
                }
            }
        }
        acc += len;
    }
    out
}

// ---------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------

struct Ctx {
    slots: Vec<Vec<Polyline>>,
    /// Draws in list order (top first).
    draws: Vec<(VectorPaint, Vec<usize>, f32)>,
}

fn scale_of(m: &Affine2) -> f32 {
    m.matrix2.determinant().abs().sqrt()
}

fn group(items: &[ShapeItem], m: Affine2, opacity: f32, t: f64, ctx: &mut Ctx) -> Vec<usize> {
    let mut mine: Vec<usize> = Vec::new();
    let push_path = |ctx: &mut Ctx, mine: &mut Vec<usize>, p: Option<Polyline>| {
        if let Some(p) = p {
            ctx.slots.push(vec![transformed(p, &m)]);
            mine.push(ctx.slots.len() - 1);
        }
    };
    for item in items {
        match item {
            ShapeItem::Group {
                items,
                transform,
                visible,
                ..
            } => {
                if *visible {
                    let gm = m * transform.matrix(t);
                    let op = opacity * (transform.opacity.evaluate_at(t) / 100.0).clamp(0.0, 1.0);
                    let nested = group(items, gm, op, t, ctx);
                    mine.extend(nested);
                }
            }
            ShapeItem::Rect {
                size,
                position,
                roundness,
            } => {
                let p = rect_path(position.evaluate_at(t), size.evaluate_at(t), roundness.evaluate_at(t));
                push_path(ctx, &mut mine, bezier_polyline(&p));
            }
            ShapeItem::Ellipse { size, position } => {
                let p = ellipse_path(position.evaluate_at(t), size.evaluate_at(t));
                push_path(ctx, &mut mine, bezier_polyline(&p));
            }
            ShapeItem::Star {
                polygon,
                points,
                position,
                rotation,
                inner_radius,
                outer_radius,
            } => {
                let p = star_polyline(
                    *polygon,
                    points.evaluate_at(t),
                    position.evaluate_at(t),
                    rotation.evaluate_at(t),
                    inner_radius.evaluate_at(t),
                    outer_radius.evaluate_at(t),
                );
                push_path(ctx, &mut mine, Some(p));
            }
            ShapeItem::Path { path } => {
                push_path(ctx, &mut mine, bezier_polyline(&path.evaluate_at(t)));
            }
            ShapeItem::Fill { color, opacity: o, rule } => {
                let a = (o.evaluate_at(t) / 100.0).clamp(0.0, 1.0);
                ctx.draws.push((
                    VectorPaint::Fill {
                        color: color.evaluate_at(t),
                        rule: *rule,
                    },
                    mine.clone(),
                    opacity * a,
                ));
            }
            ShapeItem::Stroke {
                color,
                opacity: o,
                width,
                cap,
                join,
                miter_limit,
            } => {
                let a = (o.evaluate_at(t) / 100.0).clamp(0.0, 1.0);
                ctx.draws.push((
                    VectorPaint::Stroke {
                        color: color.evaluate_at(t),
                        width: width.evaluate_at(t).max(0.0) * scale_of(&m),
                        cap: *cap,
                        join: *join,
                        miter_limit: *miter_limit,
                    },
                    mine.clone(),
                    opacity * a,
                ));
            }
            ShapeItem::GradientFill {
                radial,
                start,
                end,
                stops,
                opacity: o,
                rule,
            } => {
                let a = (o.evaluate_at(t) / 100.0).clamp(0.0, 1.0);
                ctx.draws.push((
                    VectorPaint::Gradient {
                        radial: *radial,
                        start: m.transform_point2(start.evaluate_at(t)),
                        end: m.transform_point2(end.evaluate_at(t)),
                        stops: stops.clone(),
                        rule: *rule,
                    },
                    mine.clone(),
                    opacity * a,
                ));
            }
            ShapeItem::TrimPaths {
                start,
                end,
                offset,
                individually,
            } => {
                let (s, e, o) = (
                    start.evaluate_at(t) / 100.0,
                    end.evaluate_at(t) / 100.0,
                    offset.evaluate_at(t) / 360.0,
                );
                if *individually {
                    for &i in &mine {
                        let trimmed = trim(&ctx.slots[i], s, e, o);
                        ctx.slots[i] = trimmed;
                    }
                } else {
                    let all: Vec<Polyline> = mine.iter().flat_map(|&i| ctx.slots[i].clone()).collect();
                    let trimmed = trim(&all, s, e, o);
                    // The trimmed result lives in the first slot; the others empty out.
                    for (k, &i) in mine.iter().enumerate() {
                        ctx.slots[i] = if k == 0 { trimmed.clone() } else { Vec::new() };
                    }
                }
            }
        }
    }
    mine
}

fn finish(ctx: Ctx) -> ResolvedVector {
    let mut draws = Vec::new();
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    // Bottom first: the last listed paint draws first.
    for (paint, slots, opacity) in ctx.draws.into_iter().rev() {
        let paths: Vec<Polyline> = slots
            .iter()
            .flat_map(|&i| ctx.slots[i].iter().cloned())
            .filter(|p| p.points.len() >= 2)
            .collect();
        if paths.is_empty() || opacity <= 0.0 {
            continue;
        }
        let pad = match &paint {
            VectorPaint::Stroke { width, miter_limit, join, .. } => {
                let w = width / 2.0;
                if *join == LineJoin::Miter { w * miter_limit.max(1.0) } else { w }
            }
            _ => 0.0,
        };
        if matches!(&paint, VectorPaint::Stroke { width, .. } if *width <= 0.0) {
            continue;
        }
        for p in &paths {
            for v in &p.points {
                min = min.min(*v - Vec2::splat(pad));
                max = max.max(*v + Vec2::splat(pad));
            }
        }
        draws.push(VectorDraw {
            paint,
            paths,
            opacity,
        });
    }
    let bounds = (min.x.is_finite() && max.x > min.x && max.y > min.y).then_some((min, max));
    ResolvedVector { draws, bounds }
}

/// Evaluates shape contents at `t` (seconds, layer time).
pub fn resolve_vector(content: &VectorContent, t: f64) -> ResolvedVector {
    let mut ctx = Ctx {
        slots: Vec::new(),
        draws: Vec::new(),
    };
    group(&content.items, Affine2::IDENTITY, 1.0, t, &mut ctx);
    finish(ctx)
}

/// Converts the simple shape content (rectangle, rounded rectangle, ellipse, SVG path with a
/// fill and stroke) into drawable paths. Its layer space has its origin at the shape's top-left.
pub fn resolve_simple_shape(shape: &ShapeContent, t: f64) -> ResolvedVector {
    let (paths, size): (Vec<Polyline>, Vec2) = match &shape.geometry {
        ShapeGeometry::Rectangle { size } => {
            let s = size.evaluate_at(t);
            (bezier_polyline(&rect_path(s / 2.0, s, 0.0)).into_iter().collect(), s)
        }
        ShapeGeometry::RoundedRectangle {
            size,
            corner_radius,
        } => {
            let s = size.evaluate_at(t);
            let p = rect_path(s / 2.0, s, corner_radius.evaluate_at(t));
            (bezier_polyline(&p).into_iter().collect(), s)
        }
        ShapeGeometry::Ellipse { radius } => {
            let r = radius.evaluate_at(t);
            (bezier_polyline(&ellipse_path(r, r * 2.0)).into_iter().collect(), r * 2.0)
        }
        ShapeGeometry::Path { svg_data } => {
            let paths = svg_polylines(svg_data);
            let max = paths
                .iter()
                .flat_map(|p| p.points.iter())
                .fold(Vec2::ZERO, |m, v| m.max(*v));
            (paths, max)
        }
    };
    let mut ctx = Ctx {
        slots: vec![paths],
        draws: Vec::new(),
    };
    // Stroke above fill: listed first.
    if let Some(s) = &shape.stroke {
        ctx.draws.push((
            VectorPaint::Stroke {
                color: s.color.evaluate_at(t),
                width: s.width.evaluate_at(t),
                cap: LineCap::Butt,
                join: LineJoin::Miter,
                miter_limit: 4.0,
            },
            vec![0],
            1.0,
        ));
    }
    match &shape.fill {
        Some(Fill::Solid(c)) => ctx.draws.push((
            VectorPaint::Fill {
                color: c.evaluate_at(t),
                rule: FillRule::NonZero,
            },
            vec![0],
            1.0,
        )),
        Some(Fill::LinearGradient { start, end, stops }) => ctx.draws.push((
            VectorPaint::Gradient {
                radial: false,
                start: *start * size,
                end: *end * size,
                stops: stops.clone(),
                rule: FillRule::NonZero,
            },
            vec![0],
            1.0,
        )),
        Some(Fill::RadialGradient { center, radius, stops }) => ctx.draws.push((
            VectorPaint::Gradient {
                radial: true,
                start: *center * size,
                end: *center * size + Vec2::new(radius * size.x.max(size.y), 0.0),
                stops: stops.clone(),
                rule: FillRule::NonZero,
            },
            vec![0],
            1.0,
        )),
        None => {}
    }
    finish(ctx)
}

/// Whether the simple shape can be drawn as a plain GPU quad (solid rectangle, no stroke).
pub fn is_plain_rect(shape: &ShapeContent) -> bool {
    matches!(shape.geometry, ShapeGeometry::Rectangle { .. })
        && shape.stroke.is_none()
        && matches!(shape.fill, Some(Fill::Solid(_)) | None)
}

/// Parses SVG path data into polylines (absolute coordinates).
pub fn svg_polylines(data: &str) -> Vec<Polyline> {
    use svgtypes::{SimplePathSegment as S, SimplifyingPathParser};
    let mut out = Vec::new();
    let mut cur: Vec<Vec2> = Vec::new();
    let mut last = Vec2::ZERO;
    let mut start = Vec2::ZERO;
    let flush = |out: &mut Vec<Polyline>, cur: &mut Vec<Vec2>, closed: bool| {
        if cur.len() >= 2 {
            out.push(Polyline {
                points: std::mem::take(cur),
                closed,
            });
        } else {
            cur.clear();
        }
    };
    for seg in SimplifyingPathParser::from(data) {
        let Ok(seg) = seg else { break };
        match seg {
            S::MoveTo { x, y } => {
                flush(&mut out, &mut cur, false);
                last = Vec2::new(x as f32, y as f32);
                start = last;
                cur.push(last);
            }
            S::LineTo { x, y } => {
                last = Vec2::new(x as f32, y as f32);
                cur.push(last);
            }
            S::CurveTo { x1, y1, x2, y2, x, y } => {
                let p1 = Vec2::new(x as f32, y as f32);
                flatten_cubic(&mut cur, last, Vec2::new(x1 as f32, y1 as f32), Vec2::new(x2 as f32, y2 as f32), p1);
                last = p1;
            }
            S::Quadratic { x1, y1, x, y } => {
                let q = Vec2::new(x1 as f32, y1 as f32);
                let p1 = Vec2::new(x as f32, y as f32);
                flatten_cubic(&mut cur, last, last + (q - last) * (2.0 / 3.0), p1 + (q - p1) * (2.0 / 3.0), p1);
                last = p1;
            }
            S::ClosePath => {
                flush(&mut out, &mut cur, true);
                last = start;
            }
        }
    }
    flush(&mut out, &mut cur, false);
    out
}

// ---------------------------------------------------------------------------
// Rasterization
// ---------------------------------------------------------------------------

/// Pixels of a rasterized vector: straight (not premultiplied) RGBA8 in sRGB, covering
/// `bounds` in layer space at `scale` pixels per layer unit.
pub struct VectorRaster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Layer-space top-left of the raster.
    pub origin: Vec2,
    /// Layer-space size covered by the raster.
    pub size: Vec2,
}

fn sk_color(c: Color, opacity: f32) -> tiny_skia::Color {
    let [r, g, b, a] = c.to_f32_array();
    tiny_skia::Color::from_rgba(r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), (a * opacity).clamp(0.0, 1.0))
        .unwrap_or(tiny_skia::Color::TRANSPARENT)
}

fn sk_path(paths: &[Polyline], close_all: bool) -> Option<tiny_skia::Path> {
    let mut pb = tiny_skia::PathBuilder::new();
    for p in paths {
        let mut it = p.points.iter();
        let Some(first) = it.next() else { continue };
        pb.move_to(first.x, first.y);
        for v in it {
            pb.line_to(v.x, v.y);
        }
        if p.closed || close_all {
            pb.close();
        }
    }
    pb.finish()
}

/// Rasterizes at `scale` raster pixels per layer unit (the raster never exceeds `max_px`).
pub fn rasterize(v: &ResolvedVector, scale: f32, max_px: u32) -> Option<VectorRaster> {
    let (min, max) = v.bounds?;
    let origin = min.floor() - Vec2::ONE;
    let size = (max.ceil() + Vec2::ONE) - origin;
    let mut s = scale.max(0.05);
    let longest = size.x.max(size.y) * s;
    if longest > max_px as f32 {
        s *= max_px as f32 / longest;
    }
    let (w, h) = ((size.x * s).ceil().max(1.0) as u32, (size.y * s).ceil().max(1.0) as u32);
    let mut pm = tiny_skia::Pixmap::new(w, h)?;
    let xf = tiny_skia::Transform::from_row(s, 0.0, 0.0, s, -origin.x * s, -origin.y * s);
    for d in &v.draws {
        match &d.paint {
            VectorPaint::Fill { color, rule } => {
                let Some(path) = sk_path(&d.paths, true) else { continue };
                let mut paint = tiny_skia::Paint::default();
                paint.set_color(sk_color(*color, d.opacity));
                paint.anti_alias = true;
                pm.fill_path(&path, &paint, sk_rule(*rule), xf, None);
            }
            VectorPaint::Stroke {
                color,
                width,
                cap,
                join,
                miter_limit,
            } => {
                let Some(path) = sk_path(&d.paths, false) else { continue };
                let mut paint = tiny_skia::Paint::default();
                paint.set_color(sk_color(*color, d.opacity));
                paint.anti_alias = true;
                let stroke = tiny_skia::Stroke {
                    width: *width,
                    miter_limit: *miter_limit,
                    line_cap: match cap {
                        LineCap::Butt => tiny_skia::LineCap::Butt,
                        LineCap::Round => tiny_skia::LineCap::Round,
                        LineCap::Square => tiny_skia::LineCap::Square,
                    },
                    line_join: match join {
                        LineJoin::Miter => tiny_skia::LineJoin::Miter,
                        LineJoin::Round => tiny_skia::LineJoin::Round,
                        LineJoin::Bevel => tiny_skia::LineJoin::Bevel,
                    },
                    dash: None,
                };
                pm.stroke_path(&path, &paint, &stroke, xf, None);
            }
            VectorPaint::Gradient {
                radial,
                start,
                end,
                stops,
                rule,
            } => {
                let Some(path) = sk_path(&d.paths, true) else { continue };
                let sk_stops: Vec<tiny_skia::GradientStop> = stops
                    .iter()
                    .map(|g| tiny_skia::GradientStop::new(g.offset.clamp(0.0, 1.0), sk_color(g.color, d.opacity)))
                    .collect();
                let (a, b) = (tiny_skia::Point::from_xy(start.x, start.y), tiny_skia::Point::from_xy(end.x, end.y));
                let shader = if *radial {
                    tiny_skia::RadialGradient::new(a, a, (*end - *start).length(), sk_stops, tiny_skia::SpreadMode::Pad, tiny_skia::Transform::identity())
                } else {
                    tiny_skia::LinearGradient::new(a, b, sk_stops, tiny_skia::SpreadMode::Pad, tiny_skia::Transform::identity())
                };
                let mut paint = tiny_skia::Paint::default();
                match shader {
                    Some(sh) => paint.shader = sh,
                    None => paint.set_color(sk_color(stops.first().map(|s| s.color).unwrap_or(Color::WHITE), d.opacity)),
                }
                paint.anti_alias = true;
                pm.fill_path(&path, &paint, sk_rule(*rule), xf, None);
            }
        }
    }
    let rgba = pm
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Some(VectorRaster {
        width: w,
        height: h,
        rgba,
        origin,
        size: Vec2::new(w as f32 / s, h as f32 / s),
    })
}

fn sk_rule(r: FillRule) -> tiny_skia::FillRule {
    match r {
        FillRule::NonZero => tiny_skia::FillRule::Winding,
        FillRule::EvenOdd => tiny_skia::FillRule::EvenOdd,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(c: Color) -> ShapeItem {
        ShapeItem::Fill {
            color: Property::constant(c),
            opacity: Property::constant(100.0),
            rule: FillRule::NonZero,
        }
    }

    #[test]
    fn ellipse_is_round_and_rect_is_square() {
        let v = resolve_vector(
            &VectorContent {
                items: vec![
                    ShapeItem::Ellipse {
                        size: Property::constant(Vec2::splat(100.0)),
                        position: Property::constant(Vec2::ZERO),
                    },
                    fill(Color::rgba(1.0, 0.0, 0.0, 1.0)),
                ],
            },
            0.0,
        );
        let r = rasterize(&v, 1.0, 4096).unwrap();
        let px = |x: u32, y: u32| r.rgba[((y * r.width + x) * 4 + 3) as usize];
        // Centre filled, bounding-box corner empty: an ellipse, not a quad.
        assert_eq!(px(r.width / 2, r.height / 2), 255);
        assert_eq!(px(3, 3), 0);
        assert!((r.origin.x + 51.0).abs() < 1.5);
    }

    #[test]
    fn paints_apply_to_paths_above_and_top_draws_last() {
        let v = resolve_vector(
            &VectorContent {
                items: vec![
                    ShapeItem::Rect {
                        size: Property::constant(Vec2::splat(10.0)),
                        position: Property::constant(Vec2::ZERO),
                        roundness: Property::constant(0.0),
                    },
                    fill(Color::rgba(1.0, 0.0, 0.0, 1.0)),
                    ShapeItem::Ellipse {
                        size: Property::constant(Vec2::splat(10.0)),
                        position: Property::constant(Vec2::new(50.0, 0.0)),
                    },
                    fill(Color::rgba(0.0, 0.0, 1.0, 1.0)),
                ],
            },
            0.0,
        );
        // Blue paints both paths and draws first; red (listed above) paints only the rect.
        assert_eq!(v.draws.len(), 2);
        assert_eq!(v.draws[0].paths.len(), 2);
        assert_eq!(v.draws[1].paths.len(), 1);
    }

    #[test]
    fn trim_paths_keeps_the_requested_fraction() {
        let line = Polyline {
            points: vec![Vec2::ZERO, Vec2::new(100.0, 0.0)],
            closed: false,
        };
        let t = trim(&[line.clone()], 0.25, 0.5, 0.0);
        assert_eq!(t.len(), 1);
        assert!((polyline_len(&t[0]) - 25.0).abs() < 0.01);
        assert!(trim(&[line.clone()], 0.3, 0.3, 0.0).is_empty());
        // Wrapping offset splits the window.
        assert_eq!(trim(&[line], 0.0, 0.5, 0.75).len(), 2);
    }

    #[test]
    fn path_morphs_with_same_vertex_count() {
        let a = BezierPath {
            vertices: vec![Vec2::ZERO, Vec2::new(10.0, 0.0)],
            in_tangents: vec![Vec2::ZERO; 2],
            out_tangents: vec![Vec2::ZERO; 2],
            closed: false,
        };
        let mut b = a.clone();
        b.vertices[1] = Vec2::new(20.0, 0.0);
        assert_eq!(a.interpolate(&b, 0.5).vertices[1], Vec2::new(15.0, 0.0));
    }

    #[test]
    fn svg_path_parses() {
        let p = svg_polylines("M 0 0 L 10 0 L 10 10 Z M 20 20 C 25 20 30 25 30 30");
        assert_eq!(p.len(), 2);
        assert!(p[0].closed);
        assert!(!p[1].closed);
    }
}
