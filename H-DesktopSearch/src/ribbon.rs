//! Ribbon building blocks: the tab strip and the large grouped buttons.
//!
//! The reference layout is a ribbon with a tab per task (Home, Operations, View, Options), each
//! holding named groups of large buttons. This module keeps the drawing in one place so the app
//! describes *what* the controls do, not how a ribbon button is painted.

use crate::theme;
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, Vec2};

/// A ribbon tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    Home,
    Operations,
    View,
    Options,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Home, Tab::Operations, Tab::View, Tab::Options];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Operations => "Operations",
            Tab::View => "View",
            Tab::Options => "Options",
        }
    }

    /// The tab a remembered key names; unknown keys fall back to Home.
    pub fn from_key(key: &str) -> Tab {
        Tab::ALL
            .into_iter()
            .find(|tab| tab.label().eq_ignore_ascii_case(key))
            .unwrap_or_default()
    }
}

/// Height of one large ribbon button.
const BUTTON: Vec2 = Vec2::new(64.0, 54.0);
/// Width of a group's bottom title, drawn only for spacing.
const GROUP_GAP: f32 = 6.0;

/// Draws the tab strip and remembers the picked tab. Returns whether the tab changed.
pub fn tabs(ui: &mut egui::Ui, current: &mut Tab) -> bool {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for tab in Tab::ALL {
            let selected = *current == tab;
            let text = egui::RichText::new(tab.label())
                .size(13.0)
                .color(if selected {
                    theme::accent()
                } else {
                    theme::text()
                });
            let response = ui.add(egui::Button::new(text).frame(false).selected(selected));
            let rect = response.rect;
            if selected {
                ui.painter().line_segment(
                    [rect.left_bottom(), rect.right_bottom()],
                    Stroke::new(2.0, theme::accent()),
                );
            }
            if response.clicked() {
                picked = Some(tab);
            }
        }
    });
    if let Some(tab) = picked
        && *current != tab
    {
        *current = tab;
        return true;
    }
    false
}

/// A large button with a glyph above its label.
pub fn button(ui: &mut egui::Ui, glyph: &str, label: &str, enabled: bool, tip: &str) -> bool {
    let (rect, response) = allocate(ui, enabled);
    paint(ui, rect, &response, enabled, false);
    paint_text(ui, rect, glyph, label, enabled);
    hover(ui, response, tip, enabled).clicked()
}

/// A large button that shows whether it is on, like a ribbon toggle.
pub fn toggle(
    ui: &mut egui::Ui,
    glyph: &str,
    label: &str,
    on: bool,
    enabled: bool,
    tip: &str,
) -> bool {
    let (rect, response) = allocate(ui, enabled);
    paint(ui, rect, &response, enabled, on);
    paint_text(ui, rect, glyph, label, enabled);
    hover(ui, response, tip, enabled).clicked()
}

/// A large button that opens a menu. `add` builds the menu each frame it is open.
pub fn menu_button<R>(
    ui: &mut egui::Ui,
    glyph: &str,
    label: &str,
    tip: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let (rect, response) = allocate(ui, true);
    paint(ui, rect, &response, true, false);
    paint_text(ui, rect, glyph, label, true);
    // A small caret says the button opens a list.
    ui.painter().text(
        rect.right_top() + Vec2::new(-8.0, 7.0),
        Align2::RIGHT_TOP,
        "▾",
        FontId::proportional(9.0),
        theme::muted(),
    );
    let response = hover(ui, response, tip, true);
    egui::Popup::menu(&response)
        .width(200.0)
        .show(|ui| {
            ui.spacing_mut().button_padding = Vec2::new(6.0, 4.0);
            add(ui)
        })
        .map(|inner| inner.inner)
}

/// A button for something this build does not offer. It is drawn dimmed with a PRO badge so the
/// ribbon still matches the reference layout, and says so when hovered.
pub fn pro(ui: &mut egui::Ui, glyph: &str, label: &str, tip: &str) {
    let (rect, response) = allocate(ui, false);
    paint(ui, rect, &response, false, false);
    paint_text(ui, rect, glyph, label, false);
    paint_badge(ui, rect);
    hover(ui, response, tip, false);
}

/// A large button with the PRO badge that still works (for features that are implemented but
/// shown as PRO in the reference).
pub fn pro_live(ui: &mut egui::Ui, glyph: &str, label: &str, enabled: bool, tip: &str) -> bool {
    let (rect, response) = allocate(ui, enabled);
    paint(ui, rect, &response, enabled, false);
    paint_text(ui, rect, glyph, label, enabled);
    paint_badge(ui, rect);
    hover(ui, response, tip, enabled).clicked()
}

/// A named group of controls, with its title underneath like a ribbon group caption.
pub fn group(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(3, 0))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    add(ui);
                });
                ui.add_space(2.0);
                ui.label(egui::RichText::new(title).size(10.0).color(theme::muted()));
            });
        });
}

/// A thin vertical line between groups.
pub fn group_gap(ui: &mut egui::Ui) {
    ui.add_space(GROUP_GAP);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(1.0, 58.0), Sense::hover());
    ui.painter().line_segment(
        [rect.center_top(), rect.center_bottom()],
        Stroke::new(1.0, theme::border()),
    );
    ui.add_space(GROUP_GAP);
}

fn allocate(ui: &mut egui::Ui, enabled: bool) -> (Rect, egui::Response) {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    ui.allocate_exact_size(BUTTON, sense)
}

fn paint(ui: &egui::Ui, rect: Rect, response: &egui::Response, enabled: bool, on: bool) {
    let hovered = enabled && response.hovered();
    let fill = if on {
        theme::accent_dim()
    } else if hovered {
        theme::widget_hover()
    } else if response.is_pointer_button_down_on() {
        theme::widget()
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter().clone();
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect.shrink(1.0), 5.0, fill);
    }
    if on {
        painter.rect_stroke(
            rect.shrink(1.0),
            5.0,
            Stroke::new(1.0, theme::accent()),
            egui::StrokeKind::Inside,
        );
    }
}

fn paint_text(ui: &egui::Ui, rect: Rect, glyph: &str, label: &str, enabled: bool) {
    let color = if enabled {
        theme::text()
    } else {
        theme::faint()
    };
    let glyph_color = if enabled {
        theme::accent()
    } else {
        theme::faint()
    };
    let painter = ui.painter();
    painter.text(
        rect.center_top() + Vec2::new(0.0, 8.0),
        Align2::CENTER_TOP,
        glyph,
        FontId::proportional(17.0),
        glyph_color,
    );
    painter.text(
        rect.center_top() + Vec2::new(0.0, 34.0),
        Align2::CENTER_TOP,
        label,
        FontId::proportional(10.5),
        color,
    );
}

fn paint_badge(ui: &egui::Ui, rect: Rect) {
    let badge = Rect::from_min_size(
        rect.right_top() + Vec2::new(-21.0, 2.0),
        Vec2::new(19.0, 10.0),
    );
    let painter = ui.painter();
    painter.rect_filled(badge, 2.0, theme::accent_dim());
    painter.text(
        badge.center(),
        Align2::CENTER_CENTER,
        "PRO",
        FontId::proportional(7.5),
        theme::accent(),
    );
}

fn hover(ui: &egui::Ui, response: egui::Response, tip: &str, enabled: bool) -> egui::Response {
    if !enabled {
        return response.on_hover_text(tip);
    }
    // `on_hover_text` would draw over the ribbon; a tooltip is still the expected affordance.
    let _ = ui;
    response.on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_round_trip_through_their_keys() {
        for tab in Tab::ALL {
            assert_eq!(Tab::from_key(tab.label()), tab);
            assert_eq!(Tab::from_key(&tab.label().to_lowercase()), tab);
        }
        assert_eq!(Tab::from_key("nonsense"), Tab::Home);
        assert_eq!(Tab::default(), Tab::Home);
    }

    #[test]
    fn tab_order_matches_the_reference() {
        let labels: Vec<_> = Tab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(labels, ["Home", "Operations", "View", "Options"]);
    }
}
