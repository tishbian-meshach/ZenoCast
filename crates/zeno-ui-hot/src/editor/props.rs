//! Animatable layer properties as the timeline sees them (After Effects' Transform group and
//! Source Text): read a value at a time, set it (creating or updating a keyframe when the
//! property is animated), toggle the stopwatch, and edit keyframes.

use zeno_core::{Easing, Keyframe, Property, Vec3};
use zeno_engine::{Layer, LayerContent};

/// A property row in the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PropKey {
    AnchorPoint,
    Position,
    Scale,
    Rotation,
    Opacity,
    SourceText,
}

impl PropKey {
    pub const TRANSFORM: [PropKey; 5] = [
        PropKey::AnchorPoint,
        PropKey::Position,
        PropKey::Scale,
        PropKey::Rotation,
        PropKey::Opacity,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PropKey::AnchorPoint => "Anchor Point",
            PropKey::Position => "Position",
            PropKey::Scale => "Scale",
            PropKey::Rotation => "Rotation",
            PropKey::Opacity => "Opacity",
            PropKey::SourceText => "Source Text",
        }
    }

    /// Properties a layer has.
    pub fn for_layer(layer: &Layer) -> Vec<PropKey> {
        let mut v = Vec::new();
        if matches!(layer.content, LayerContent::Text(_)) {
            v.push(PropKey::SourceText);
        }
        v.extend(Self::TRANSFORM);
        v
    }
}

/// A property value.
#[derive(Debug, Clone, PartialEq)]
pub enum PropValue {
    Vec(Vec3),
    Num(f32),
    Text(String),
}

/// AE keyframe interpolation presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interp {
    Linear,
    EasyEase,
    Hold,
}

impl Interp {
    pub fn easing(self) -> Easing {
        match self {
            Interp::Linear => Easing::Linear,
            Interp::Hold => Easing::Hold,
            Interp::EasyEase => Easing::CubicBezier {
                control_1_x: 0.333,
                control_1_y: 0.0,
                control_2_x: 0.667,
                control_2_y: 1.0,
            },
        }
    }

    pub fn of(e: &Easing) -> Interp {
        match e {
            Easing::Hold => Interp::Hold,
            Easing::Linear => Interp::Linear,
            _ => Interp::EasyEase,
        }
    }
}

fn text_prop(layer: &Layer) -> Option<&Property<String>> {
    match &layer.content {
        LayerContent::Text(t) => Some(&t.text),
        _ => None,
    }
}

fn text_prop_mut(layer: &mut Layer) -> Option<&mut Property<String>> {
    match &mut layer.content {
        LayerContent::Text(t) => Some(&mut t.text),
        _ => None,
    }
}

fn vec_prop(layer: &Layer, key: PropKey) -> Option<&Property<Vec3>> {
    let t = &layer.transform;
    match key {
        PropKey::AnchorPoint => Some(&t.anchor_point),
        PropKey::Position => Some(&t.position),
        PropKey::Scale => Some(&t.scale_percent),
        PropKey::Rotation => Some(&t.rotation_degrees),
        _ => None,
    }
}

fn vec_prop_mut(layer: &mut Layer, key: PropKey) -> Option<&mut Property<Vec3>> {
    let t = &mut layer.transform;
    match key {
        PropKey::AnchorPoint => Some(&mut t.anchor_point),
        PropKey::Position => Some(&mut t.position),
        PropKey::Scale => Some(&mut t.scale_percent),
        PropKey::Rotation => Some(&mut t.rotation_degrees),
        _ => None,
    }
}

/// Value of `key` at `time`.
pub fn value_at(layer: &Layer, key: PropKey, time: f64) -> PropValue {
    match key {
        PropKey::Opacity => PropValue::Num(layer.transform.opacity_percent.evaluate_at(time)),
        PropKey::SourceText => PropValue::Text(
            text_prop(layer)
                .map(|p| p.evaluate_at(time))
                .unwrap_or_default(),
        ),
        k => PropValue::Vec(
            vec_prop(layer, k)
                .map(|p| p.evaluate_at(time))
                .unwrap_or(Vec3::ZERO),
        ),
    }
}

/// Whether the stopwatch is on (the property has keyframes).
pub fn is_animated(layer: &Layer, key: PropKey) -> bool {
    match key {
        PropKey::Opacity => layer.transform.opacity_percent.is_animated(),
        PropKey::SourceText => text_prop(layer).is_some_and(|p| p.is_animated()),
        k => vec_prop(layer, k).is_some_and(|p| p.is_animated()),
    }
}

/// Keyframe times of `key`.
pub fn key_times(layer: &Layer, key: PropKey) -> Vec<(f64, Interp)> {
    fn times<T>(p: &Property<T>) -> Vec<(f64, Interp)> {
        p.as_keyframes()
            .iter()
            .map(|k| (k.time_seconds, Interp::of(&k.easing_to_next)))
            .collect()
    }
    match key {
        PropKey::Opacity => times(&layer.transform.opacity_percent),
        PropKey::SourceText => text_prop(layer).map(times).unwrap_or_default(),
        k => vec_prop(layer, k).map(times).unwrap_or_default(),
    }
}

const EPS: f64 = 1e-4;

/// Generic operations on one property.
fn upsert<T: Clone>(p: &mut Property<T>, time: f64, value: T) {
    match p {
        Property::Keyframes(kfs) => {
            if let Some(k) = kfs.iter_mut().find(|k| (k.time_seconds - time).abs() < EPS) {
                k.value = value;
            } else {
                let easing = kfs
                    .iter()
                    .rev()
                    .find(|k| k.time_seconds < time)
                    .map(|k| k.easing_to_next.clone())
                    .unwrap_or(Easing::Linear);
                kfs.push(Keyframe::new(time, value, easing));
                kfs.sort_by(|a, b| a.time_seconds.total_cmp(&b.time_seconds));
            }
        }
        _ => *p = Property::constant(value),
    }
}

fn toggle<T: Clone + zeno_core::Interpolate>(p: &mut Property<T>, time: f64) {
    let current = p.evaluate_at(time);
    *p = if p.is_animated() {
        Property::constant(current)
    } else {
        Property::keyframes(vec![Keyframe::new(time, current, Easing::Linear)])
    };
}

fn remove_key<T: Clone>(p: &mut Property<T>, time: f64) {
    if let Property::Keyframes(kfs) = p {
        if let Some(i) = kfs.iter().position(|k| (k.time_seconds - time).abs() < EPS) {
            let removed = kfs.remove(i);
            if kfs.is_empty() {
                *p = Property::constant(removed.value);
            }
        }
    }
}

fn move_key<T: Clone>(p: &mut Property<T>, from: f64, to: f64) {
    if let Property::Keyframes(kfs) = p {
        if kfs.iter().any(|k| (k.time_seconds - to).abs() < EPS && (from - to).abs() >= EPS) {
            return; // never stack two keys on one time
        }
        if let Some(k) = kfs.iter_mut().find(|k| (k.time_seconds - from).abs() < EPS) {
            k.time_seconds = to;
        }
        kfs.sort_by(|a, b| a.time_seconds.total_cmp(&b.time_seconds));
    }
}

fn set_interp<T>(p: &mut Property<T>, time: f64, interp: Interp) {
    if let Property::Keyframes(kfs) = p {
        if let Some(k) = kfs.iter_mut().find(|k| (k.time_seconds - time).abs() < EPS) {
            k.easing_to_next = interp.easing();
        }
    }
}

macro_rules! each_prop {
    ($layer:expr, $key:expr, |$p:ident| $body:expr) => {
        match $key {
            PropKey::Opacity => {
                let $p = &mut $layer.transform.opacity_percent;
                $body
            }
            PropKey::SourceText => {
                if let Some($p) = text_prop_mut($layer) {
                    $body
                }
            }
            k => {
                if let Some($p) = vec_prop_mut($layer, k) {
                    $body
                }
            }
        }
    };
}

/// Sets `key` to `value` at `time`: a keyframe there when animated, else the static value.
pub fn set_value(layer: &mut Layer, key: PropKey, time: f64, value: PropValue) {
    match (key, value) {
        (PropKey::Opacity, PropValue::Num(v)) => {
            upsert(&mut layer.transform.opacity_percent, time, v.clamp(0.0, 100.0))
        }
        (PropKey::SourceText, PropValue::Text(t)) => {
            if let Some(p) = text_prop_mut(layer) {
                upsert(p, time, t)
            }
        }
        (k, PropValue::Vec(v)) => {
            if let Some(p) = vec_prop_mut(layer, k) {
                upsert(p, time, v)
            }
        }
        _ => {}
    }
}

/// Stopwatch: start animating (one key at `time`) or stop (keep the value at `time`).
pub fn toggle_stopwatch(layer: &mut Layer, key: PropKey, time: f64) {
    each_prop!(layer, key, |p| toggle(p, time));
}

/// Adds a keyframe at `time` holding the current value, or removes the one there.
pub fn toggle_key_at(layer: &mut Layer, key: PropKey, time: f64) {
    if key_times(layer, key)
        .iter()
        .any(|(t, _)| (t - time).abs() < EPS)
    {
        each_prop!(layer, key, |p| remove_key(p, time));
    } else {
        let v = value_at(layer, key, time);
        if !is_animated(layer, key) {
            toggle_stopwatch(layer, key, time);
        } else {
            set_value(layer, key, time, v);
        }
    }
}

pub fn remove_keyframe(layer: &mut Layer, key: PropKey, time: f64) {
    each_prop!(layer, key, |p| remove_key(p, time));
}

pub fn move_keyframe(layer: &mut Layer, key: PropKey, from: f64, to: f64) {
    each_prop!(layer, key, |p| move_key(p, from, to));
}

pub fn set_interpolation(layer: &mut Layer, key: PropKey, time: f64, interp: Interp) {
    each_prop!(layer, key, |p| set_interp(p, time, interp));
}

/// Resets the Transform group to defaults (static), keeping the layer where AE would.
pub fn reset_transform(layer: &mut Layer) {
    layer.transform = zeno_engine::Transform3D::default();
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeno_core::LayerId;

    fn layer() -> Layer {
        Layer::new(LayerId::new(), "L", LayerContent::Null)
    }

    #[test]
    fn stopwatch_set_and_remove_keys() {
        let mut l = layer();
        set_value(&mut l, PropKey::Opacity, 0.0, PropValue::Num(50.0));
        assert!(!is_animated(&l, PropKey::Opacity));
        toggle_stopwatch(&mut l, PropKey::Opacity, 0.0);
        assert!(is_animated(&l, PropKey::Opacity));
        set_value(&mut l, PropKey::Opacity, 1.0, PropValue::Num(100.0));
        assert_eq!(key_times(&l, PropKey::Opacity).len(), 2);
        assert_eq!(value_at(&l, PropKey::Opacity, 0.5), PropValue::Num(75.0));
        move_keyframe(&mut l, PropKey::Opacity, 1.0, 2.0);
        assert_eq!(key_times(&l, PropKey::Opacity)[1].0, 2.0);
        remove_keyframe(&mut l, PropKey::Opacity, 0.0);
        remove_keyframe(&mut l, PropKey::Opacity, 2.0);
        // Removing the last key leaves a static value, never an empty track.
        assert!(!is_animated(&l, PropKey::Opacity));
        assert_eq!(value_at(&l, PropKey::Opacity, 9.0), PropValue::Num(100.0));
    }

    #[test]
    fn toggling_key_at_time_and_interpolation() {
        let mut l = layer();
        toggle_key_at(&mut l, PropKey::Position, 1.0);
        assert!(is_animated(&l, PropKey::Position));
        set_interpolation(&mut l, PropKey::Position, 1.0, Interp::Hold);
        assert_eq!(key_times(&l, PropKey::Position)[0].1, Interp::Hold);
        toggle_key_at(&mut l, PropKey::Position, 1.0);
        assert!(!is_animated(&l, PropKey::Position));
    }
}
