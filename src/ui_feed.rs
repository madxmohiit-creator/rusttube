use crate::youtube::VideoItem;
use eframe::egui;

pub fn draw_feed_grid(
    ui: &mut egui::Ui,
    results: &[VideoItem],
    edge_blur: bool,
) -> Option<VideoItem> {
    let mut clicked_video: Option<VideoItem> = None;
    let mut card_thumbs: Vec<(egui::Rect, String)> = Vec::new();

    let scroll_out = egui::ScrollArea::vertical().show(ui, |ui| {
        if results.is_empty() {
            ui.add_space(40.0);
            ui.centered_and_justified(|ui| {
                ui.label("No videos loaded yet.");
            });
            return;
        }

        let avail_w = ui.available_width().max(300.0);
        let spacing = 14.0;
        let cols = ((avail_w / 300.0).floor() as usize).clamp(1, 4);
        let card_w = ((avail_w - spacing * (cols as f32 - 1.0)) / cols as f32).max(200.0);
        let thumb_h = card_w * 9.0 / 16.0;

        for row in results.chunks(cols) {
            ui.horizontal_top(|ui| {
                for (i, video) in row.iter().enumerate() {
                    if i > 0 {
                        ui.add_space(spacing);
                    }

                    ui.allocate_ui(egui::vec2(card_w, thumb_h + 74.0), |ui| {
                        ui.vertical(|ui| {
                            let thumb_resp = ui.add(
                                egui::Image::new(&video.thumbnail_url)
                                    .fit_to_exact_size(egui::vec2(card_w, thumb_h))
                                    .corner_radius(10.0)
                                    .sense(egui::Sense::click()),
                            );
                            card_thumbs.push((thumb_resp.rect, video.thumbnail_url.clone()));

                            if thumb_resp.clicked() {
                                clicked_video = Some(video.clone());
                            }

                            ui.add_space(6.0);

                            let title_resp = ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&video.title).strong().size(14.0),
                                )
                                .wrap()
                                .sense(egui::Sense::click()),
                            );
                            if title_resp.clicked() {
                                clicked_video = Some(video.clone());
                            }

                            let meta = if video.duration_text.is_empty() {
                                video.channel.clone()
                            } else {
                                format!("{}  •  {}", video.channel, video.duration_text)
                            };
                            ui.label(egui::RichText::new(meta).weak().size(12.0));
                        });
                    });
                }
            });
            ui.add_space(12.0);
        }
    });

    // Edge & corner effects when videos scroll out of the viewport
    let vp = scroll_out.inner_rect;
    let scroll_y = scroll_out.state.offset().y;
    let content_h = scroll_out.content_size.y;

    let has_above = scroll_y > 2.0;
    let has_below = scroll_y + vp.height() < content_h - 2.0;

    if edge_blur {
        paint_edge_blur(ui, vp, &card_thumbs, has_above, has_below);
    } else {
        paint_edge_shadows(ui.painter(), vp, has_above, has_below);
    }

    clicked_video
}

fn paint_edge_shadows(painter: &egui::Painter, vp: egui::Rect, has_above: bool, has_below: bool) {
    let band_h = 46.0_f32.min(vp.height() * 0.25);
    let corner_size = 84.0_f32.min(vp.width() * 0.25);

    if has_above {
        let top_rect = egui::Rect::from_min_max(vp.min, egui::pos2(vp.max.x, vp.min.y + band_h));
        paint_vertical_gradient(
            painter,
            top_rect,
            egui::Color32::from_black_alpha(210),
            egui::Color32::TRANSPARENT,
        );
        paint_corner_shadow(
            painter,
            vp.left_top(),
            egui::pos2(vp.left() + corner_size, vp.top()),
            egui::pos2(vp.left(), vp.top() + corner_size),
            egui::Color32::from_black_alpha(135),
        );
        paint_corner_shadow(
            painter,
            vp.right_top(),
            egui::pos2(vp.right() - corner_size, vp.top()),
            egui::pos2(vp.right(), vp.top() + corner_size),
            egui::Color32::from_black_alpha(135),
        );
    }

    if has_below {
        let bot_rect = egui::Rect::from_min_max(egui::pos2(vp.min.x, vp.max.y - band_h), vp.max);
        paint_vertical_gradient(
            painter,
            bot_rect,
            egui::Color32::TRANSPARENT,
            egui::Color32::from_black_alpha(215),
        );
        paint_corner_shadow(
            painter,
            vp.left_bottom(),
            egui::pos2(vp.left() + corner_size, vp.bottom()),
            egui::pos2(vp.left(), vp.bottom() - corner_size),
            egui::Color32::from_black_alpha(135),
        );
        paint_corner_shadow(
            painter,
            vp.right_bottom(),
            egui::pos2(vp.right() - corner_size, vp.bottom()),
            egui::pos2(vp.right(), vp.bottom() - corner_size),
            egui::Color32::from_black_alpha(135),
        );
    }
}

fn paint_edge_blur(
    ui: &mut egui::Ui,
    vp: egui::Rect,
    card_thumbs: &[(egui::Rect, String)],
    has_above: bool,
    has_below: bool,
) {
    // Half length (27px) with a gradual 5-stop ease-out fade
    let band_h = 27.0_f32.min(vp.height() * 0.15);
    let bg = ui.visuals().panel_fill;
    let frost = |alpha: u8| egui::Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), alpha);

    let offsets = [
        egui::vec2(-3.0, -2.0),
        egui::vec2(3.0, -2.0),
        egui::vec2(-3.0, 2.0),
        egui::vec2(3.0, 2.0),
    ];

    let curve: &[(f32, u8)] = &[(0.00, 210), (0.22, 148), (0.48, 82), (0.75, 28), (1.00, 0)];

    if has_above {
        let top_band = egui::Rect::from_min_max(vp.min, egui::pos2(vp.max.x, vp.min.y + band_h));
        ui.scope_builder(egui::UiBuilder::new().max_rect(top_band), |sub_ui| {
            sub_ui.set_clip_rect(top_band);
            for (rect, url) in card_thumbs {
                if rect.intersects(top_band) {
                    for off in offsets {
                        egui::Image::new(url)
                            .corner_radius(10.0)
                            .tint(egui::Color32::from_white_alpha(26))
                            .paint_at(sub_ui, rect.translate(off));
                    }
                }
            }
        });

        for w in curve.windows(2) {
            let (t0, a0) = w[0];
            let (t1, a1) = w[1];
            let seg = egui::Rect::from_min_max(
                egui::pos2(vp.min.x, vp.min.y + band_h * t0),
                egui::pos2(vp.max.x, vp.min.y + band_h * t1),
            );
            paint_vertical_gradient(ui.painter(), seg, frost(a0), frost(a1));
        }
    }

    if has_below {
        let bot_band = egui::Rect::from_min_max(egui::pos2(vp.min.x, vp.max.y - band_h), vp.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(bot_band), |sub_ui| {
            sub_ui.set_clip_rect(bot_band);
            for (rect, url) in card_thumbs {
                if rect.intersects(bot_band) {
                    for off in offsets {
                        egui::Image::new(url)
                            .corner_radius(10.0)
                            .tint(egui::Color32::from_white_alpha(26))
                            .paint_at(sub_ui, rect.translate(off));
                    }
                }
            }
        });

        for w in curve.windows(2) {
            let (t0, a0) = w[0];
            let (t1, a1) = w[1];
            let seg = egui::Rect::from_min_max(
                egui::pos2(vp.min.x, vp.max.y - band_h * t1),
                egui::pos2(vp.max.x, vp.max.y - band_h * t0),
            );
            paint_vertical_gradient(ui.painter(), seg, frost(a1), frost(a0));
        }
    }
}

fn paint_vertical_gradient(
    painter: &egui::Painter,
    rect: egui::Rect,
    top: egui::Color32,
    bottom: egui::Color32,
) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);
}

fn paint_corner_shadow(
    painter: &egui::Painter,
    corner: egui::Pos2,
    edge_x: egui::Pos2,
    edge_y: egui::Pos2,
    color: egui::Color32,
) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(corner, color);
    mesh.colored_vertex(edge_x, egui::Color32::TRANSPARENT);
    mesh.colored_vertex(edge_y, egui::Color32::TRANSPARENT);
    mesh.add_triangle(0, 1, 2);
    painter.add(mesh);
}
