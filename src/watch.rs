use super::*;
use egui::{Align2, FontId, Rect, Sense, Stroke, StrokeKind};
use std::time::{SystemTime, UNIX_EPOCH};

const LINE: C = C::from_rgb(50, 66, 82);

fn search_box(ui: &mut Ui, query: &mut String) -> bool {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(14, 11))
        .fill(PANEL)
        .corner_radius(8)
        .stroke(Stroke::new(1_f32, LINE))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(18., 18.), Sense::hover());
                let center = rect.center() - vec2(2., 2.);
                let stroke = Stroke::new(1.7_f32, MUTED);
                ui.painter().circle_stroke(center, 6., stroke);
                ui.painter()
                    .line_segment([center + vec2(4., 4.), center + vec2(9., 9.)], stroke);
                ui.add(
                    egui::TextEdit::singleline(query)
                        .char_limit(128)
                        .frame(false)
                        .hint_text("Search")
                        .desired_width(f32::INFINITY),
                )
                .changed()
            })
            .inner
        })
        .inner
}

fn tile(
    ui: &mut Ui,
    width: f32,
    title: &str,
    still: Option<&egui::TextureHandle>,
    ready: bool,
) -> bool {
    let size = vec2(width, width * 9. / 16.);
    let (rect, response) = ui.allocate_exact_size(
        size + vec2(0., 34.),
        if ready {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ready, title));
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let frame = Rect::from_min_size(rect.min, size);
    let active = ready && (response.hovered() || response.has_focus());
    if let Some(tex) = still {
        egui::Image::new((tex.id(), size))
            .corner_radius(7.)
            .paint_at(ui, frame);
    } else {
        ui.painter().rect_filled(frame, 7., PANEL);
        egui::Spinner::new()
            .size(18.)
            .color(MUTED)
            .paint_at(ui, Rect::from_center_size(frame.center(), vec2(20., 20.)));
    }
    if active {
        ui.painter()
            .rect_stroke(frame, 7., Stroke::new(2_f32, MINT), StrokeKind::Outside);
    }
    let mut job = egui::text::LayoutJob::simple_singleline(
        title.replace(['\r', '\n'], " "),
        FontId::proportional(16.),
        if active { MINT } else { LIGHT },
    );
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.fonts(|f| f.layout_job(job));
    ui.painter()
        .galley(frame.left_bottom() + vec2(0., 8.), galley, LIGHT);
    ready
        && response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
}

fn relay_switch(ui: &mut Ui, enabled: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(62., 28.), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Checkbox,
            ui.is_enabled(),
            enabled,
            "Relay",
        )
    });
    let fg = if enabled { INK } else { LIGHT };
    let bg = if enabled {
        MINT
    } else {
        C::from_rgb(61, 77, 96)
    };
    let center = rect.center();
    ui.painter().rect_filled(rect, 14., bg);
    if response.has_focus() || response.hovered() {
        ui.painter().rect_stroke(
            rect.expand(2.),
            16.,
            Stroke::new(1_f32, MUTED),
            StrokeKind::Outside,
        );
    }
    let dx = if enabled { 17. } else { -17. };
    ui.painter().circle_filled(center + vec2(dx, 0.), 10., fg);
    ui.painter().text(
        center - vec2(dx * 0.66, 0.),
        Align2::CENTER_CENTER,
        if enabled { "ON" } else { "OFF" },
        FontId::proportional(12.),
        fg,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Forward video for other viewers. When enabled, the node keeps running after you close the window.").clicked()
}

impl App {
    pub(super) fn discover(&mut self, ui: &mut Ui) {
        let online = self.data.status.is_object();
        let compatible = self.data.status["credit_bytes"].is_u64();
        let credit = self.data.status["credit_bytes"]
            .as_u64()
            .unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(Text::new("Live Broadcast").strong().size(26.));
            if compatible {
                let layout = egui::Layout::right_to_left(egui::Align::Center);
                ui.with_layout(layout, |ui| {
                    let balance = Text::new(human(credit)).color(MINT).size(18.).strong();
                    ui.label(balance).on_hover_text(
                        "Start with 1 GB. Spend earnings with the publisher you helped. LAN is free.",
                    );
                    hint(ui, "Credit");
                });
            }
        });
        ui.add_space(8.);
        if online && !compatible {
            ui.label("An older node is running. It cannot verify free LAN playback.");
            hint(
                ui,
                "Open Network → More options → Disconnect, then reconnect to update. This ends active streams.",
            );
            return;
        }
        if search_box(ui, &mut self.query) {
            self.last = Instant::now() - Duration::from_millis(1780);
            ui.ctx().request_repaint_after(Duration::from_millis(225));
        }
        ui.add_space(10.);
        if let Some(reason) = self.playback_error {
            ui.colored_label(LIVE, reason);
        }
        if !online || self.data.rows.is_empty() {
            ui.add_space(ui.available_height() * 0.28);
            ui.vertical_centered(|ui| {
                if !online {
                    if self.booting {
                        ui.spinner();
                        hint(ui, "Connecting…");
                    } else if action(ui, "Reconnect", MINT) {
                        self.booting = true;
                        self.send(Task::Boot);
                    }
                } else if self.query.trim().is_empty() {
                    ui.label(Text::new("No live broadcasts").size(19.));
                    hint(ui, "Streams will appear here when someone goes live.");
                } else {
                    ui.label(Text::new("No matches").size(19.));
                    hint(ui, "Try a different title, nickname or tag.");
                }
            });
            return;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut clicked = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            let gap = 16.;
            let columns = (((ui.available_width() + gap) / 236.).floor() as usize).clamp(1, 6);
            let width =
                ((ui.available_width() - gap * (columns as f32 - 1.)) / columns as f32).floor();
            for group in self.data.rows.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for row in group {
                        let Some(id) = row["id"].as_str() else {
                            continue;
                        };
                        let title = row["title"].as_str().unwrap_or("Untitled");
                        let still = self
                            .data
                            .stills
                            .get(id)
                            .filter(|(t, _)| now.saturating_sub(*t) < 300)
                            .map(|(_, t)| t);
                        let ready = row["segments"].as_u64().unwrap_or_default() > 0;
                        if tile(ui, width, title, still, ready) {
                            clicked = Some((id.to_owned(), row["lan"] == true));
                        }
                    }
                });
            }
        });
        if let Some((id, free)) = clicked {
            self.opening = true;
            self.playback_error = None;
            if !free && credit == 0 {
                self.opening = false;
                self.playback_error = Some("Out of credit. LAN broadcasts are still free.");
                return;
            }
            // Pin free selections even if discovery changes during the click.
            let limit = if free {
                0
            } else {
                credit.min(1_000_000_000_000_000)
            };
            self.send(Task::watch(&id, limit));
        }
    }

    fn amount(&self, key: &str) -> String {
        human(self.data.status[key].as_u64().unwrap_or_default())
    }

    pub(super) fn relay_bar(&mut self, ui: &mut Ui) {
        let s = &self.data.status;
        let on = s["relay"] == true;

        if let Some(error) = s["capture_error"]
            .as_str()
            .or_else(|| (!self.data.notice.is_empty()).then_some(self.data.notice.as_str()))
        {
            egui::ScrollArea::vertical()
                .id_salt("notice")
                .max_height(64.)
                .show(ui, |ui| {
                    ui.label(error);
                });
        }
        ui.add_enabled_ui(s.is_object(), |ui| {
            let size = vec2(ui.available_width(), 34.);
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            let show_cache = size.x >= 880.;
            ui.allocate_ui_with_layout(size, layout, |ui| {
                self.transfer_rates(ui);
                hint(ui, "Relayed");
                ui.label(self.amount("relayed"));
                if show_cache {
                    ui.separator();
                    hint(ui, "Cached");
                    ui.label(self.amount("cached"));
                }
                let right = egui::Layout::right_to_left(egui::Align::Center);
                ui.with_layout(right, |ui| {
                    if relay_switch(ui, on) {
                        self.command(&["relay", if on { "pause" } else { "resume" }]);
                    }
                    ui.strong("Relay");
                    ui.add_space(6.);
                    let text = if self.relay_open {
                        "Hide details"
                    } else {
                        "Details"
                    };
                    if ui.selectable_label(self.relay_open, text).clicked() {
                        self.relay_open = !self.relay_open;
                    }
                });
            });
            if self.relay_open {
                self.relay_details(ui, show_cache);
            }
        });
    }

    fn transfer_rates(&self, ui: &mut Ui) {
        for (i, label) in ["Up", "Down"].iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(vec2(12., 16.), Sense::hover());
            let center = rect.center();
            let dir = if i == 0 { -1. } else { 1. };
            let tip = center + vec2(0., 6. * dir);
            let stroke = Stroke::new(1.6_f32, MINT);
            ui.painter()
                .line_segment([tip, center - vec2(0., 6. * dir)], stroke);
            for dx in [-5., 5.] {
                ui.painter()
                    .line_segment([tip, center + vec2(dx, dir)], stroke);
            }
            hint(ui, label);
            ui.label(format!("{:.2} Mbps", self.data.speed[i]));
            ui.separator();
        }
    }

    fn relay_details(&mut self, ui: &mut Ui, cache_shown: bool) {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            hint(ui, "Internet this month");
            let up = self.amount("uploaded");
            let down = self.amount("downloaded");
            ui.label(format!("{up} up   {down} down"));
            ui.separator();
            hint(ui, "LAN this session");
            let up = self.amount("lan_uploaded");
            let down = self.amount("lan_downloaded");
            ui.label(format!("{up} up   {down} down"));
            if !cache_shown {
                ui.separator();
                ui.label(format!("{} in cache", self.amount("cached")));
            }
        });
        ui.horizontal(|ui| {
            hint(ui, "Upload limit");
            let rate = egui::DragValue::new(&mut self.up)
                .range(1..=10000)
                .suffix(" Mbps");
            self.limits_dirty |= ui.add(rate).changed();
            hint(ui, "Monthly internet limit");
            let cap = egui::DragValue::new(&mut self.monthly)
                .range(1..=100000)
                .suffix(" GB");
            self.limits_dirty |= ui.add(cap).changed();
            if ui.button("Apply limits").clicked() {
                let rate = format!("{}Mbps", self.up);
                let cap = format!("{}GB", self.monthly);
                self.command(&["relay", "limits", "--upload", &rate, "--monthly", &cap]);
                self.limits_dirty = false;
            }
        });
        hint(
            ui,
            "Limits apply until restart. LAN transfers are free and excluded from monthly usage.",
        );
        hint(
            ui,
            "Relay keeps the node running when you close the window.",
        );
        hint(
            ui,
            "Only internet delivery earns credit. Idle time earns none.",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(pos: egui::Pos2, mut show: impl FnMut(&mut Ui) -> bool) -> usize {
        let context = egui::Context::default();
        let mut clicks = 0;
        for press in [None, Some(true), Some(false)] {
            let mut input = egui::RawInput::default();
            input.events.push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = press {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let _ = context.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if show(ui) {
                        clicks += 1
                    }
                });
            });
        }
        clicks
    }

    #[test]
    fn title_and_preview_open_a_ready_feed_once() {
        for pos in [egui::pos2(40., 50.), egui::pos2(40., 136.)] {
            assert_eq!(click(pos, |ui| tile(ui, 200., "Studio", None, true)), 1);
            assert_eq!(click(pos, |ui| tile(ui, 200., "Studio", None, false)), 0);
        }
    }

    #[test]
    fn footer_switch_accepts_one_click_in_either_state() {
        for on in [true, false] {
            assert_eq!(click(egui::pos2(30., 20.), |ui| relay_switch(ui, on)), 1);
        }
    }
}
