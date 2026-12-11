use eframe::egui;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct AppSettings {
    pub edge_blur: bool,
    pub nav_animation: bool,
    pub background_playback: bool,
    pub algo_caching: bool,
    pub redesigned_home: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            edge_blur: false,
            nav_animation: true,
            background_playback: true,
            algo_caching: true,
            redesigned_home: false,
        }
    }
}

pub enum SettingsAction {
    None,
    GoBack,
    ClearAlgorithm,
}

pub fn draw_settings_view(
    ui: &mut egui::Ui,
    settings: &mut AppSettings,
    cleared_at: &mut Option<Instant>,
) -> SettingsAction {
    let mut action = SettingsAction::None;

    ui.horizontal(|ui| {
        if ui.button("← Back").clicked() {
            action = SettingsAction::GoBack;
        }
        ui.add_space(8.0);
        ui.heading("Settings");
    });

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(12.0);

    egui::Frame::group(ui.style())
        .corner_radius(10.0)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width((ui.available_width()).min(640.0));
            ui.label(egui::RichText::new("General").strong().size(16.0));
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("New Redesigned Home")
                        .strong()
                        .size(14.5),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    toggle_switch(ui, &mut settings.redesigned_home);
                });
            });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Scroll Edge Blur").strong().size(14.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    toggle_switch(ui, &mut settings.edge_blur);
                });
            });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Navigation Bar Animation")
                        .strong()
                        .size(14.5),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    toggle_switch(ui, &mut settings.nav_animation);
                });
            });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Background Playback")
                        .strong()
                        .size(14.5),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    toggle_switch(ui, &mut settings.background_playback);
                });
            });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Algorithm Caching").strong().size(14.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    toggle_switch(ui, &mut settings.algo_caching);
                });
            });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Clear Algorithm Suggestions")
                        .strong()
                        .size(14.5),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let recently_cleared =
                        cleared_at.is_some_and(|t| t.elapsed() < Duration::from_secs(2));
                    let label = if recently_cleared {
                        "Cleared ✓"
                    } else {
                        "Clear"
                    };
                    if ui
                        .add_sized([82.0, 24.0], egui::Button::new(label))
                        .clicked()
                    {
                        *cleared_at = Some(Instant::now());
                        action = SettingsAction::ClearAlgorithm;
                    }
                    if recently_cleared {
                        ui.ctx().request_repaint_after(Duration::from_millis(250));
                    }
                });
            });
        });

    action
}

fn toggle_switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let desired_size = egui::vec2(44.0, 24.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
        let visuals = ui.style().interact_selectable(&response, *on);
        let radius = 0.5 * rect.height();

        let bg_color = if *on {
            egui::Color32::from_rgb(56, 132, 244)
        } else {
            visuals.bg_fill
        };

        ui.painter().rect(
            rect,
            radius,
            bg_color,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );

        let circle_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let center = egui::pos2(circle_x, rect.center().y);
        ui.painter().circle(
            center,
            0.72 * radius,
            visuals.fg_stroke.color,
            visuals.fg_stroke,
        );
    }

    response
}
