use crate::youtube::VideoItem;
use alhazen_core::{Player, VideoFrame};
use eframe::egui;
use std::time::Instant;

pub struct FeedPreviewState {
    pub hover_id: Option<String>,
    pub hover_started: Option<Instant>,
    pub requested_id: Option<String>,
    pub playing_id: Option<String>,
    pub player: Option<Player>,
    pub texture: Option<egui::TextureHandle>,
    pub last_pts_key: String,
    pub rgba_buf: Vec<u8>,
}

impl Default for FeedPreviewState {
    fn default() -> Self {
        Self {
            hover_id: None,
            hover_started: None,
            requested_id: None,
            playing_id: None,
            player: None,
            texture: None,
            last_pts_key: String::new(),
            rgba_buf: Vec::new(),
        }
    }
}

impl FeedPreviewState {
    pub fn stop(&mut self) {
        self.requested_id = None;
        self.playing_id = None;
        self.player = None;
        self.texture = None;
        self.last_pts_key.clear();
    }

    pub fn pump_frame(&mut self, ctx: &egui::Context) {
        let Some(player) = &self.player else {
            return;
        };
        player.set_max_output_size(Some((384, 216)));

        if let Some(VideoFrame::Bgra {
            width,
            height,
            bgra,
            pts,
        }) = player.current_frame()
        {
            let pts_key = format!("{pts:?}");
            if pts_key != self.last_pts_key && width > 0 && height > 0 {
                self.last_pts_key = pts_key;
                self.rgba_buf.clear();
                self.rgba_buf.reserve(bgra.len());
                for px in bgra.chunks_exact(4) {
                    self.rgba_buf
                        .extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }

                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [width as usize, height as usize],
                    &self.rgba_buf,
                );
                match &mut self.texture {
                    Some(tex) => tex.set(image, egui::TextureOptions::LINEAR),
                    None => {
                        self.texture = Some(ctx.load_texture(
                            "feed_hover_preview",
                            image,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
            }
        }
        ctx.request_repaint();
    }
}

pub enum FeedAction {
    None,
    OpenVideo(VideoItem),
    StartPreview(String),
    LoadMore,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_feed_grid(
    ui: &mut egui::Ui,
    results: &[VideoItem],
    shorts: &[VideoItem],
    redesigned_home: bool,
    is_home_tab: bool,
    edge_blur: bool,
    is_loading_more: bool,
    has_more: bool,
    preview: &mut FeedPreviewState,
) -> FeedAction {
    preview.pump_frame(ui.ctx());

    let mut clicked_video: Option<VideoItem> = None;
    let mut request_preview: Option<String> = None;
    let mut any_hovered = false;
    let mut card_thumbs: Vec<(egui::Rect, String)> = Vec::new();

    let scroll_out = egui::ScrollArea::vertical().show(ui, |ui| {
        if results.is_empty() && shorts.is_empty() {
            ui.add_space(40.0);
            ui.centered_and_justified(|ui| {
                ui.label("No videos loaded yet.");
            });
            return;
        }

        let avail_w = ui.available_width().max(300.0);

        if redesigned_home && is_home_tab && !results.is_empty() {
            let top_count = results.len().min(2);
            let spacing = 18.0;
            let card_w = ((avail_w - spacing) * 0.5).max(200.0);
            let thumb_h = card_w * 9.0 / 16.0;

            ui.horizontal_top(|ui| {
                for (i, video) in results[..top_count].iter().enumerate() {
                    if i > 0 {
                        ui.add_space(spacing);
                    }
                    draw_video_card(
                        ui,
                        video,
                        egui::vec2(card_w, thumb_h),
                        12.0,
                        preview,
                        &mut card_thumbs,
                        &mut clicked_video,
                        &mut request_preview,
                        &mut any_hovered,
                    );
                }
            });

            if !shorts.is_empty() {
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Shorts").strong().size(16.0));
                ui.add_space(8.0);

                let s_cols = 4usize;
                let s_gap = 14.0;
                let s_w = ((avail_w - s_gap * (s_cols as f32 - 1.0)) / s_cols as f32).max(110.0);
                let s_h = (s_w * 1.45).min(290.0);

                ui.horizontal_top(|ui| {
                    for (i, short) in shorts.iter().take(4).enumerate() {
                        if i > 0 {
                            ui.add_space(s_gap);
                        }
                        draw_video_card(
                            ui,
                            short,
                            egui::vec2(s_w, s_h),
                            12.0,
                            preview,
                            &mut card_thumbs,
                            &mut clicked_video,
                            &mut request_preview,
                            &mut any_hovered,
                        );
                    }
                });
            }

            if results.len() > top_count {
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(10.0);

                let rest_cols = ((avail_w / 320.0).floor() as usize).clamp(2, 3);
                let rest_gap = 16.0;
                let r_w =
                    ((avail_w - rest_gap * (rest_cols as f32 - 1.0)) / rest_cols as f32).max(200.0);
                let r_h = r_w * 9.0 / 16.0;

                for row in results[top_count..].chunks(rest_cols) {
                    ui.horizontal_top(|ui| {
                        for (i, video) in row.iter().enumerate() {
                            if i > 0 {
                                ui.add_space(rest_gap);
                            }
                            draw_video_card(
                                ui,
                                video,
                                egui::vec2(r_w, r_h),
                                10.0,
                                preview,
                                &mut card_thumbs,
                                &mut clicked_video,
                                &mut request_preview,
                                &mut any_hovered,
                            );
                        }
                    });
                    ui.add_space(12.0);
                }
            }
        } else {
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
                        draw_video_card(
                            ui,
                            video,
                            egui::vec2(card_w, thumb_h),
                            10.0,
                            preview,
                            &mut card_thumbs,
                            &mut clicked_video,
                            &mut request_preview,
                            &mut any_hovered,
                        );
                    }
                });
                ui.add_space(12.0);
            }
        }

        if is_loading_more {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading more videos...");
            });
            ui.add_space(16.0);
        }
    });

    if !any_hovered && preview.hover_id.is_some() {
        preview.hover_id = None;
        preview.hover_started = None;
        preview.stop();
    }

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

    if let Some(video) = clicked_video {
        preview.stop();
        return FeedAction::OpenVideo(video);
    }
    if let Some(vid) = request_preview {
        return FeedAction::StartPreview(vid);
    }

    if has_more
        && !is_loading_more
        && content_h > vp.height()
        && scroll_y + vp.height() >= content_h - 280.0
    {
        return FeedAction::LoadMore;
    }

    FeedAction::None
}

#[allow(clippy::too_many_arguments)]
fn draw_video_card(
    ui: &mut egui::Ui,
    video: &VideoItem,
    thumb_size: egui::Vec2,
    radius: f32,
    preview: &mut FeedPreviewState,
    card_thumbs: &mut Vec<(egui::Rect, String)>,
    clicked_video: &mut Option<VideoItem>,
    request_preview: &mut Option<String>,
    any_hovered: &mut bool,
) {
    ui.allocate_ui(egui::vec2(thumb_size.x, thumb_size.y + 72.0), |ui| {
        ui.vertical(|ui| {
            let is_playing_here =
                preview.playing_id.as_deref() == Some(&video.id) && preview.texture.is_some();

            let thumb_resp = if is_playing_here {
                if let Some(tex) = &preview.texture {
                    ui.add(
                        egui::Image::new((tex.id(), thumb_size))
                            .corner_radius(radius)
                            .sense(egui::Sense::click()),
                    )
                } else {
                    ui.add(
                        egui::Image::new(&video.thumbnail_url)
                            .fit_to_exact_size(thumb_size)
                            .corner_radius(radius)
                            .sense(egui::Sense::click()),
                    )
                }
            } else {
                ui.add(
                    egui::Image::new(&video.thumbnail_url)
                        .fit_to_exact_size(thumb_size)
                        .corner_radius(radius)
                        .sense(egui::Sense::click()),
                )
            };

            card_thumbs.push((thumb_resp.rect, video.thumbnail_url.clone()));

            if thumb_resp.hovered() {
                *any_hovered = true;

                if preview.hover_id.as_deref() != Some(&video.id) {
                    preview.stop();
                    preview.hover_id = Some(video.id.clone());
                    preview.hover_started = Some(Instant::now());
                }

                let elapsed = preview
                    .hover_started
                    .map(|t| t.elapsed().as_secs_f32())
                    .unwrap_or(0.0);

                if !is_playing_here {
                    if elapsed < 3.0 {
                        let pct = (elapsed / 3.0).clamp(0.0, 1.0);
                        let rect = thumb_resp.rect;
                        let bar_bg = egui::Rect::from_min_max(
                            egui::pos2(rect.left() + 8.0, rect.bottom() - 8.0),
                            egui::pos2(rect.right() - 8.0, rect.bottom() - 4.0),
                        );
                        ui.painter()
                            .rect_filled(bar_bg, 2.0, egui::Color32::from_black_alpha(160));
                        let fill_w = bar_bg.width() * pct;
                        let bar_fg = egui::Rect::from_min_size(bar_bg.min, egui::vec2(fill_w, 4.0));
                        ui.painter().rect_filled(
                            bar_fg,
                            2.0,
                            egui::Color32::from_rgb(70, 155, 255),
                        );
                        ui.ctx().request_repaint();
                    } else if preview.requested_id.as_deref() != Some(&video.id) {
                        preview.requested_id = Some(video.id.clone());
                        *request_preview = Some(video.id.clone());
                    }
                } else {
                    let badge = egui::Rect::from_min_size(
                        thumb_resp.rect.min + egui::vec2(8.0, 8.0),
                        egui::vec2(52.0, 18.0),
                    );
                    ui.painter()
                        .rect_filled(badge, 4.0, egui::Color32::from_black_alpha(175));
                    ui.painter().text(
                        badge.center(),
                        egui::Align2::CENTER_CENTER,
                        "MUTED",
                        egui::FontId::proportional(10.5),
                        egui::Color32::WHITE,
                    );
                }
            }

            if thumb_resp.clicked() {
                *clicked_video = Some(video.clone());
            }

            ui.add_space(6.0);

            let title_resp = ui.add(
                egui::Label::new(egui::RichText::new(&video.title).strong().size(14.0))
                    .wrap()
                    .sense(egui::Sense::click()),
            );
            if title_resp.clicked() {
                *clicked_video = Some(video.clone());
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
