//! True in-place text editing.
//!
//! There is no text box: the graphic itself is re-rendered with the new text on every change
//! (the caller applies [`Outcome::Changed`]), and this module only draws the caret and the
//! selection on top of the rendered glyphs, using the renderer's own [`CaretMap`] so they line
//! up with what is on screen. Keyboard and mouse input are handled here directly.
//!
//! Keys: typing inserts; Backspace/Delete; Left/Right/Up/Down, Home/End (Shift extends the
//! selection, Ctrl moves by word); Ctrl+A; copy/cut/paste; Enter applies, Shift+Enter inserts a
//! line break, Esc restores the original. Mouse: click places the caret, drag selects,
//! double-click selects a word, clicking outside the text applies.

use egui::{Context, Event, Id, Key, Pos2, Rect, Response, Stroke};
use zeno_engine::render::fonts::CaretMap;

const KEY: &str = "zc_inline_text_session";

/// The text being edited.
#[derive(Clone, Debug)]
pub struct Session {
    /// What is edited (a source id or a layer id); the caller interprets it.
    pub target: String,
    pub text: String,
    pub original: String,
    cursor: usize,
    anchor: usize,
    /// Time of the last edit or caret move (caret blinks from here).
    since: f64,
    /// Pass number of the last frame the owner drew the session.
    seen_pass: u64,
}

/// Result of one frame of editing.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    None,
    /// The text changed: re-render the graphic with it (no undo step yet).
    Changed(String),
    /// Apply as one undo step.
    Commit { text: String, original: String },
    /// Put the original text back.
    Cancel { original: String },
}

fn id() -> Id {
    Id::new(KEY)
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

fn byte_at(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map(|(b, _)| b).unwrap_or(s.len())
}

/// Starts editing `text` of `target`, caret at `caret` (or everything selected when `None`).
pub fn begin(ctx: &Context, target: &str, text: &str, caret: Option<usize>) {
    let len = char_len(text);
    let (cursor, anchor) = match caret {
        Some(c) => {
            let c = c.min(len);
            word_bounds(text, c)
        }
        None => (len, 0),
    };
    let now = ctx.input(|i| i.time);
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        d.insert_temp(
            id(),
            Session {
                target: target.to_string(),
                text: text.to_string(),
                original: text.to_string(),
                cursor,
                anchor,
                since: now,
                seen_pass: pass,
            },
        )
    });
    ctx.memory_mut(|m| m.request_focus(id()));
}

/// The current session, if any.
pub fn session(ctx: &Context) -> Option<Session> {
    ctx.data(|d| d.get_temp::<Session>(id()))
}

/// Whether `target` is being edited.
pub fn is_editing(ctx: &Context, target: &str) -> bool {
    session(ctx).is_some_and(|s| s.target == target)
}

/// Whether any text is being edited (studio shortcuts pause meanwhile).
pub fn active(ctx: &Context) -> bool {
    session(ctx).is_some_and(|s| s.seen_pass + 2 >= ctx.cumulative_pass_nr())
}

/// Ends the session without an outcome (the owner disappeared).
pub fn abandon(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<Session>(id()));
    ctx.memory_mut(|m| m.surrender_focus(id()));
}

fn store(ctx: &Context, s: Session) {
    ctx.data_mut(|d| d.insert_temp(id(), s));
}

fn finish(ctx: &Context) {
    abandon(ctx);
}

/// Word containing `idx` as `(end, start)` (cursor at the end, anchor at the start), or the
/// bare position when it is not inside a word.
fn word_bounds(text: &str, idx: usize) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    if idx >= chars.len() || !is_word(chars[idx]) {
        if idx > 0 && idx <= chars.len() && is_word(chars[idx - 1]) {
            let mut s = idx;
            while s > 0 && is_word(chars[s - 1]) {
                s -= 1;
            }
            return (idx, s);
        }
        return (idx, idx);
    }
    let (mut s, mut e) = (idx, idx);
    while s > 0 && is_word(chars[s - 1]) {
        s -= 1;
    }
    while e < chars.len() && is_word(chars[e]) {
        e += 1;
    }
    (e, s)
}

fn word_step(text: &str, idx: usize, forward: bool) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut i = idx;
    if forward {
        while i < chars.len() && !is_word(chars[i]) {
            i += 1;
        }
        while i < chars.len() && is_word(chars[i]) {
            i += 1;
        }
    } else {
        while i > 0 && !is_word(chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && is_word(chars[i - 1]) {
            i -= 1;
        }
    }
    i
}

impl Session {
    fn selection(&self) -> (usize, usize) {
        (self.cursor.min(self.anchor), self.cursor.max(self.anchor))
    }

    fn selected_text(&self) -> String {
        let (a, b) = self.selection();
        self.text.chars().skip(a).take(b - a).collect()
    }

    /// Replaces the selection with `ins`; returns whether the text changed.
    fn replace(&mut self, ins: &str) -> bool {
        let (a, b) = self.selection();
        if a == b && ins.is_empty() {
            return false;
        }
        let (ba, bb) = (byte_at(&self.text, a), byte_at(&self.text, b));
        self.text.replace_range(ba..bb, ins);
        self.cursor = a + char_len(ins);
        self.anchor = self.cursor;
        true
    }

    fn move_to(&mut self, idx: usize, extend: bool) {
        self.cursor = idx.min(char_len(&self.text));
        if !extend {
            self.anchor = self.cursor;
        }
    }
}

/// Handles keyboard input for the session (call once per frame from the owner, with the caret
/// map of the text as currently rendered).
pub fn handle_keys(ctx: &Context, map: &CaretMap) -> Outcome {
    let Some(mut s) = session(ctx) else {
        return Outcome::None;
    };
    s.seen_pass = ctx.cumulative_pass_nr();
    // Keep keyboard focus (also stops egui from moving focus on Tab/arrows/Esc).
    ctx.memory_mut(|m| {
        m.request_focus(id());
        m.set_focus_lock_filter(
            id(),
            egui::EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            },
        );
    });
    let events = ctx.input(|i| i.events.clone());
    let mut changed = false;
    let mut moved = false;
    let mut outcome = Outcome::None;
    for ev in &events {
        match ev {
            Event::Text(t) => {
                changed |= s.replace(t);
            }
            Event::Paste(t) => {
                changed |= s.replace(&t.replace("\r\n", "\n"));
            }
            Event::Copy => {
                let t = s.selected_text();
                if !t.is_empty() {
                    ctx.copy_text(t);
                }
            }
            Event::Cut => {
                let t = s.selected_text();
                if !t.is_empty() {
                    ctx.copy_text(t);
                    changed |= s.replace("");
                }
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let shift = modifiers.shift;
                let word = modifiers.command || modifiers.ctrl || modifiers.alt;
                let len = char_len(&s.text);
                match key {
                    Key::Escape => {
                        outcome = Outcome::Cancel {
                            original: s.original.clone(),
                        };
                    }
                    Key::Enter if shift => changed |= s.replace("\n"),
                    Key::Enter => {
                        outcome = Outcome::Commit {
                            text: s.text.clone(),
                            original: s.original.clone(),
                        };
                    }
                    Key::Backspace => {
                        if s.cursor == s.anchor && s.cursor > 0 {
                            s.anchor = if word {
                                word_step(&s.text, s.cursor, false)
                            } else {
                                s.cursor - 1
                            };
                        }
                        changed |= s.replace("");
                    }
                    Key::Delete => {
                        if s.cursor == s.anchor && s.cursor < len {
                            s.anchor = if word {
                                word_step(&s.text, s.cursor, true)
                            } else {
                                s.cursor + 1
                            };
                        }
                        changed |= s.replace("");
                    }
                    Key::ArrowLeft => {
                        let (a, _) = s.selection();
                        let to = if word {
                            word_step(&s.text, s.cursor, false)
                        } else if s.cursor != s.anchor && !shift {
                            a
                        } else {
                            s.cursor.saturating_sub(1)
                        };
                        s.move_to(to, shift);
                        moved = true;
                    }
                    Key::ArrowRight => {
                        let (_, b) = s.selection();
                        let to = if word {
                            word_step(&s.text, s.cursor, true)
                        } else if s.cursor != s.anchor && !shift {
                            b
                        } else {
                            (s.cursor + 1).min(len)
                        };
                        s.move_to(to, shift);
                        moved = true;
                    }
                    Key::ArrowUp => {
                        s.move_to(map.vertical(s.cursor, -1), shift);
                        moved = true;
                    }
                    Key::ArrowDown => {
                        s.move_to(map.vertical(s.cursor, 1), shift);
                        moved = true;
                    }
                    Key::Home => {
                        let line = &map.lines[map.line_of(s.cursor).min(map.lines.len().max(1) - 1)];
                        s.move_to(if word { 0 } else { line.start }, shift);
                        moved = true;
                    }
                    Key::End => {
                        let li = map.line_of(s.cursor);
                        let end = map
                            .lines
                            .get(li)
                            .map(|l| l.start + l.xs.len() - 1)
                            .unwrap_or(len);
                        s.move_to(if word { len } else { end }, shift);
                        moved = true;
                    }
                    Key::A if modifiers.command || modifiers.ctrl => {
                        s.anchor = 0;
                        s.cursor = len;
                        moved = true;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    // Consume what we handled so nothing else (shortcuts, gizmo nudges) reacts to it.
    ctx.input_mut(|i| {
        i.events.retain(|e| {
            !matches!(
                e,
                Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut | Event::Key { .. }
            )
        })
    });
    if changed || moved {
        s.since = ctx.input(|i| i.time);
    }
    match outcome {
        Outcome::None => {
            let text = s.text.clone();
            store(ctx, s);
            if changed {
                Outcome::Changed(text)
            } else {
                Outcome::None
            }
        }
        done => {
            finish(ctx);
            done
        }
    }
}

/// Handles the mouse on the edited text. `resp` covers the canvas; `inside(pos)` says whether
/// a point is on the text item; `to_text(pos)` converts a screen point to bitmap pixels.
pub fn handle_pointer(
    ctx: &Context,
    resp: &Response,
    map: &CaretMap,
    inside: impl Fn(Pos2) -> bool,
    to_text: impl Fn(Pos2) -> (f32, f32),
) -> Outcome {
    let Some(mut s) = session(ctx) else {
        return Outcome::None;
    };
    let Some(pos) = resp.interact_pointer_pos() else {
        return Outcome::None;
    };
    if !inside(pos) {
        if resp.clicked() || resp.drag_started() {
            let out = Outcome::Commit {
                text: s.text.clone(),
                original: s.original.clone(),
            };
            finish(ctx);
            return out;
        }
        return Outcome::None;
    }
    if resp.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::Text);
    }
    let (x, y) = to_text(pos);
    let idx = map.hit(x, y);
    let shift = ctx.input(|i| i.modifiers.shift);
    if resp.double_clicked() {
        let (e, st) = word_bounds(&s.text, idx);
        s.cursor = e;
        s.anchor = st;
    } else if resp.drag_started() || (resp.clicked() && !shift) {
        s.move_to(idx, false);
    } else if resp.dragged() || (resp.clicked() && shift) {
        s.move_to(idx, true);
    } else {
        return Outcome::None;
    }
    s.since = ctx.input(|i| i.time);
    store(ctx, s);
    Outcome::None
}

/// Draws the selection and caret. `to_screen` maps bitmap pixels to the screen; `scale` is
/// screen pixels per bitmap pixel.
pub fn paint(
    ui: &egui::Ui,
    map: &CaretMap,
    to_screen: impl Fn(f32, f32) -> Pos2,
    scale: f32,
) {
    let Some(s) = session(ui.ctx()) else {
        return;
    };
    let painter = ui.painter();
    let (a, b) = s.selection();
    if a != b {
        for line in &map.lines {
            let lo = a.max(line.start);
            let hi = b.min(line.start + line.xs.len() - 1);
            if lo >= hi {
                continue;
            }
            let x0 = line.xs[lo - line.start];
            let x1 = line.xs[hi - line.start];
            let r = Rect::from_two_pos(
                to_screen(x0, line.top),
                to_screen(x1, line.top + line.height),
            );
            painter.rect_filled(r, 0.0, crate::theme::with_alpha(crate::theme::ACCENT, 110));
        }
    }
    // Steady while typing, then blinks.
    let t = ui.input(|i| i.time) - s.since;
    let visible = t < 0.6 || (t % 1.0) < 0.6;
    if visible {
        let (x, top, h) = map.caret(s.cursor);
        let p0 = to_screen(x, top);
        let p1 = to_screen(x, top + h);
        let w = (scale * 2.5).clamp(1.5, 3.0);
        // Dark halo then light core: readable on any background.
        painter.line_segment([p0, p1], Stroke::new(w + 2.0, crate::theme::MONITOR_BG));
        painter.line_segment([p0, p1], Stroke::new(w, crate::theme::TEXT));
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(100));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(text: &str, cursor: usize, anchor: usize) -> Session {
        Session {
            target: "t".into(),
            text: text.into(),
            original: text.into(),
            cursor,
            anchor,
            since: 0.0,
            seen_pass: 0,
        }
    }

    #[test]
    fn replace_handles_multibyte_and_selection() {
        let mut s = session("héllo wörld", 6, 11);
        assert!(s.replace("there"));
        assert_eq!(s.text, "héllo there");
        assert_eq!(s.cursor, 11);
        let mut s = session("ab", 1, 1);
        assert!(!s.replace(""));
    }

    #[test]
    fn word_navigation() {
        assert_eq!(word_step("one two  three", 0, true), 3);
        assert_eq!(word_step("one two  three", 14, false), 9);
        assert_eq!(word_bounds("one two", 5), (7, 4));
    }
}
