//! Motion Graphics Overlay Editor, laid out like After Effects.
//!
//! - `workspace`: tools, Project panel, Composition viewer, Preview / Character / Align
//! - `ae_timeline`: the Timeline (layer switches, property twirl-downs, keyframes, graph)
//! - `canvas`: the Composition viewer, transform gizmo and drawing tools
//! - `props`: animatable properties (values at a time, keyframes, interpolation)
//! - `state` / `command`: the editor document and undo history
//!
//! Opens `.arx` graphics and After Effects projects (`zeno_import::aep`).

pub mod ae_timeline;
pub mod canvas;
pub mod command;
pub mod props;
pub mod state;
pub mod workspace;

pub use canvas::ui_canvas;
pub use command::{
    AddLayerCommand, AddOpacityKeyframeCommand, AddPositionKeyframeCommand,
    AddRotationKeyframeCommand, AddScaleKeyframeCommand, AnimProperty, CommandHistory,
    DeleteKeyframeCommand, DeleteLayerCommand, EditorCommand, ModifyTextCommand,
    MoveKeyframeCommand, ReorderLayerCommand, SetKeyframeEasingCommand, SetTransformCommand,
};
pub use state::{OverlayEditor, TimelineMarker};
