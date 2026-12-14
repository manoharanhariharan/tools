//! Ribbon building blocks: the tab strip and the large grouped buttons.
//!
//! The reference layout is a ribbon with a tab per task (Home, Operations, View, Options), each
//! holding named groups of large buttons. This module keeps the drawing in one place so the app
//! describes *what* the controls do, not how a ribbon button is painted.

use crate::icons::{self, Icon};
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
const BUTTON: Vec2 = Vec2::new(76.0, 58.0);
/// Width of a group's bottom title, drawn only for spacing.
const GROUP_GAP: f32 = 6.0;
/// Space between a ribbon button's edge and its label.
const LABEL_MARGIN: f32 = 6.0;
/// The label font size.
const LABEL_FONT: f32 = 10.0;
/// Top of the first label line, measured from the button's top edge.
const LABEL_TOP: f32 = 30.0;
/// Height of one label line.
const LABEL_LINE: f32 = 11.0;

/// Draws the tab strip and remembers the picked tab. Returns whether the tab changed.
pub fn tabs(ui: &mut egui::Ui, current: &mut Tab) -> bool {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.spacing_mut().button_padding = Vec2::new(12.0, 4.0);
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

/// A large button with an icon above its label.
pub fn button(ui: &mut egui::Ui, icon: Icon, label: &str, enabled: bool, tip: &str) -> bool {
    let (rect, response) = allocate(ui, enabled);
    paint(ui, rect, &response, enabled, false);
    paint_icon(ui, rect, icon, enabled);
    paint_label(ui, rect, label, enabled);
    hover(ui, response, tip, enabled).clicked()
}

/// A large button that shows whether it is on, like a ribbon toggle.
pub fn toggle(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    on: bool,
    enabled: bool,
    tip: &str,
) -> bool {
    let (rect, response) = allocate(ui, enabled);
    paint(ui, rect, &response, enabled, on);
    paint_icon(ui, rect, icon, enabled);
    paint_label(ui, rect, label, enabled);
    hover(ui, response, tip, enabled).clicked()
}

/// A large button that opens a menu. `add` builds the menu each frame it is open.
pub fn menu_button<R>(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    tip: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let (rect, response) = allocate(ui, true);
    paint(ui, rect, &response, true, false);
    paint_icon(ui, rect, icon, true);
    paint_label(ui, rect, label, true);
    // A small triangle says the button opens a list.
    let caret = Rect::from_center_size(
        rect.right_top() + Vec2::new(-10.0, 10.0),
        Vec2::new(8.0, 8.0),
    );
    icons::paint_triangle(ui.painter(), caret, false, theme::muted());
    let response = hover(ui, response, tip, true);
    egui::Popup::menu(&response)
        .width(200.0)
        .show(|ui| {
            ui.spacing_mut().button_padding = Vec2::new(6.0, 4.0);
            add(ui)
        })
        .map(|inner| inner.inner)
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
        Stroke::new(1.0, theme::grid()),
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

fn paint_icon(ui: &egui::Ui, rect: Rect, icon: Icon, enabled: bool) {
    // A disabled control is dimmed but still legible: at a glance the ribbon shows which
    // commands exist, and a vanishing icon reads as a rendering fault.
    let color = if enabled {
        theme::accent()
    } else {
        theme::muted()
    };
    // A 20×20 box centred horizontally, with its top just under the button's top edge.
    let icon_rect = Rect::from_min_size(
        rect.center_top() + Vec2::new(-10.0, 6.0),
        Vec2::new(20.0, 20.0),
    );
    icons::paint(ui.painter(), icon_rect, icon, color);
}

fn paint_label(ui: &egui::Ui, rect: Rect, label: &str, enabled: bool) {
    let color = if enabled {
        theme::text()
    } else {
        theme::muted()
    };
    let font = FontId::proportional(LABEL_FONT);
    // Ribbon labels wrap onto a second line rather than being cut short, so a long command keeps
    // its whole name, as in the ribbon this layout follows.
    for (line, text) in wrapped(ui, label, rect.width() - LABEL_MARGIN, &font, color)
        .iter()
        .enumerate()
    {
        ui.painter().text(
            rect.center_top() + Vec2::new(0.0, LABEL_TOP + line as f32 * LABEL_LINE),
            Align2::CENTER_TOP,
            text,
            font.clone(),
            color,
        );
    }
}

/// `text` split over at most two balanced lines, each elided to `max_width`.
///
/// A label that fits stays on one line. Otherwise it breaks at the space that leaves both lines
/// closest in width, and only a line that is still too wide is shortened with `…`.
fn wrapped(
    ui: &egui::Ui,
    text: &str,
    max_width: f32,
    font: &FontId,
    color: Color32,
) -> Vec<String> {
    let width = |text: &str| {
        ui.ctx()
            .fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), font.clone(), color))
            .size()
            .x
    };
    if max_width <= 0.0 {
        return vec![String::new()];
    }
    if width(text) <= max_width {
        return vec![text.to_owned()];
    }
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    if words.len() < 2 {
        return vec![elided(ui, text, max_width, font.clone(), color)];
    }
    let split = (1..words.len())
        .map(|at| {
            let first = width(&words[..at].join(" "));
            let second = width(&words[at..].join(" "));
            (first.max(second), at)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(1, |(_, at)| at);
    vec![
        elided(
            ui,
            &words[..split].join(" "),
            max_width,
            font.clone(),
            color,
        ),
        elided(
            ui,
            &words[split..].join(" "),
            max_width,
            font.clone(),
            color,
        ),
    ]
}

/// `text`, shortened with a trailing ellipsis until it fits `max_width`.
///
/// Ribbon labels are fixed-width cells, so a long label is cut rather than allowed to bleed into
/// the next button. Short labels are returned untouched.
fn elided(ui: &egui::Ui, text: &str, max_width: f32, font: FontId, color: Color32) -> String {
    if max_width <= 0.0 {
        return String::new();
    }
    let width = |text: &str| {
        ui.ctx()
            .fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), font.clone(), color))
            .size()
            .x
    };
    if width(text) <= max_width {
        return text.to_owned();
    }
    let mut kept = String::new();
    for character in text.chars() {
        let mut candidate = kept.clone();
        candidate.push(character);
        candidate.push('…');
        if width(&candidate) > max_width {
            break;
        }
        kept.push(character);
    }
    if kept.is_empty() && width("…") > max_width {
        return String::new();
    }
    kept.push('…');
    kept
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

    #[test]
    fn labels_are_elided_to_fit() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut observed = None;
        let mut output = ctx.run_ui(input, |ui| {
            let font = FontId::proportional(10.5);
            let color = Color32::WHITE;
            let short = elided(ui, "Open", 80.0, font.clone(), color);
            let limit = 44.0;
            let long = elided(ui, "Open file location", limit, font.clone(), color);
            let measured = ui
                .ctx()
                .fonts_mut(|fonts| fonts.layout_no_wrap(long.clone(), font.clone(), color))
                .size()
                .x;
            observed = Some((short, long, measured, limit));
        });
        // epaint asserts on dropped texture deltas that no renderer consumed.
        output.textures_delta.clear();
        let (short, long, measured, limit) = observed.expect("the frame ran");
        assert_eq!(short, "Open");
        assert!(long.ends_with('…'), "{long}");
        assert!(measured <= limit, "{measured} > {limit}");
    }

    #[test]
    fn short_labels_stay_on_one_line() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(800.0, 600.0),
            )),
            ..Default::default()
        };
        let mut observed = None;
        let mut output = ctx.run_ui(input, |ui| {
            let font = FontId::proportional(LABEL_FONT);
            observed = Some(wrapped(ui, "Open", 60.0, &font, Color32::WHITE));
        });
        output.textures_delta.clear();
        assert_eq!(observed.expect("the frame ran"), vec!["Open".to_owned()]);
    }

    #[test]
    fn long_labels_wrap_onto_two_lines_that_both_fit() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(800.0, 600.0),
            )),
            ..Default::default()
        };
        let font = FontId::proportional(LABEL_FONT);
        let mut observed = None;
        let mut output = ctx.run_ui(input, |ui| {
            let limit = BUTTON.x - LABEL_MARGIN;
            let lines = wrapped(ui, "Open file location", limit, &font, Color32::WHITE);
            let widths: Vec<f32> = lines
                .iter()
                .map(|line| {
                    ui.ctx()
                        .fonts_mut(|fonts| {
                            fonts.layout_no_wrap(line.clone(), font.clone(), Color32::WHITE)
                        })
                        .size()
                        .x
                })
                .collect();
            observed = Some((lines, widths, limit));
        });
        output.textures_delta.clear();
        let (lines, widths, limit) = observed.expect("the frame ran");
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines.join(" "), "Open file location");
        for width in widths {
            assert!(width <= limit, "{width} > {limit}");
        }
        assert!(
            !lines.iter().any(|line| line.ends_with('…')),
            "the whole label is shown: {lines:?}"
        );
    }
}
