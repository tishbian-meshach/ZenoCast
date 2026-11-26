//! Transient operator notifications ("toasts") shown in the bottom-right corner.

use std::time::{Duration, Instant};

use egui::{Align2, Color32, CornerRadius, Frame, Margin, RichText, Stroke};

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastLevel {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastLevel {
    fn color(self) -> Color32 {
        match self {
            Self::Info => theme::ACCENT,
            Self::Success => theme::GREEN_OK,
            Self::Warning => theme::AMBER_WARN,
            Self::Error => theme::RED_LIVE,
        }
    }

    fn lifetime(self) -> Duration {
        match self {
            Self::Error => Duration::from_secs(10),
            Self::Warning => Duration::from_secs(6),
            _ => Duration::from_secs(4),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub level: ToastLevel,
    pub title: String,
    pub body: Option<String>,
    created: Instant,
}

/// Queue of visible toasts.
#[derive(Debug, Default)]
pub struct Toasts {
    items: Vec<Toast>,
}

impl Toasts {
    pub fn push(&mut self, level: ToastLevel, title: impl Into<String>, body: Option<String>) {
        let title = title.into();
        // Collapse exact repeats instead of stacking them.
        self.items.retain(|t| !(t.title == title && t.body == body));
        self.items.push(Toast {
            level,
            title,
            body,
            created: Instant::now(),
        });
        if self.items.len() > 4 {
            self.items.remove(0);
        }
    }

    pub fn info(&mut self, title: impl Into<String>) {
        self.push(ToastLevel::Info, title, None);
    }

    pub fn success(&mut self, title: impl Into<String>, body: Option<String>) {
        self.push(ToastLevel::Success, title, body);
    }

    pub fn warn(&mut self, title: impl Into<String>, body: Option<String>) {
        self.push(ToastLevel::Warning, title, body);
    }

    pub fn error(&mut self, title: impl Into<String>, body: Option<String>) {
        self.push(ToastLevel::Error, title, body);
    }

    /// Most recent toast still on screen (used by tests and the status bar).
    pub fn latest(&self) -> Option<&Toast> {
        self.items.last()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Draws the toast stack anchored above the status bar.
    pub fn show(&mut self, ctx: &egui::Context) {
        self.items
            .retain(|t| t.created.elapsed() < t.level.lifetime());
        if self.items.is_empty() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(250));

        let mut dismiss: Option<usize> = None;
        egui::Area::new(egui::Id::new("zc_toasts"))
            .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -40.0))
            .order(egui::Order::Foreground)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_max_width(360.0);
                for (i, t) in self.items.iter().enumerate().rev() {
                    let resp = Frame::new()
                        .fill(theme::SURFACE_2)
                        .stroke(Stroke::new(1.0_f32, theme::BORDER))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.set_width(336.0);
                            ui.horizontal(|ui| {
                                let (dot, _) = ui.allocate_exact_size(
                                    egui::vec2(8.0, 16.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter()
                                    .circle_filled(dot.center(), 4.0, t.level.color());
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&t.title).color(theme::TEXT).strong());
                                    if let Some(body) = &t.body {
                                        ui.label(
                                            RichText::new(body).color(theme::TEXT_MUTED).small(),
                                        );
                                    }
                                });
                            });
                        })
                        .response
                        .interact(egui::Sense::click());
                    if resp.clicked() {
                        dismiss = Some(i);
                    }
                    ui.add_space(6.0);
                }
            });
        if let Some(i) = dismiss {
            self.items.remove(i);
        }
    }
}
