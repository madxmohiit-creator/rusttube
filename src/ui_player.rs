use crate::youtube::{StreamSource, VideoItem};
use alhazen_core::{Player, PlayerConfig, Source, VideoFrame};
use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

trait OptDuration {
    fn opt(self) -> Option<Duration>;
}
impl OptDuration for Duration {
    fn opt(self) -> Option<Duration> {
        Some(self)
    }
}
impl OptDuration for Option<Duration> {
    fn opt(self) -> Option<Duration> {
        self
    }
}

pub fn player_position(player: &Player) -> Duration {
    player.position().opt().unwrap_or_default()
}

pub struct PlayerSession {
    pub player: Player,
    pub source: StreamSource,
    pub quality_idx: usize,
    pub audio_idx: usize,
    pub audio_only: bool,
    pub stop_proxy: Option<Arc<AtomicBool>>,
}

impl Drop for PlayerSession {
    fn drop(&mut self) {
        if let Some(flag) = &self.stop_proxy {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

pub enum PlayerAction {
    None,
    GoBack,
    ToggleFullscreen,
    PlayVideo(VideoItem),
    ReloadTrack {
        source: StreamSource,
        quality_idx: usize,
        audio_idx: usize,
        resume_at: Duration,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerMenu {
    Quality,
    Audio,
}

pub struct PlayerUiState {
    pub is_playing: bool,
    pub volume: f32,
    pub muted: bool,
    pub video_texture: Option<egui::TextureHandle>,
    pub last_pts_key: String,
    pub rgba_buf: Vec<u8>,
    pub seek_drag_ratio: Option<f32>,
    pub open_menu: Option<PlayerMenu>,
}

impl Default for PlayerUiState {
    fn default() -> Self {
        Self {
            is_playing: false,
            volume: 0.8,
            muted: false,
            video_texture: None,
            last_pts_key: String::new(),
            rgba_buf: Vec::new(),
            seek_drag_ratio: None,
            open_menu: None,
        }
    }
}

pub fn open_player_session(
    source: StreamSource,
    quality_idx: usize,
    audio_idx: usize,
    resume_at: Duration,
    volume: f32,
    audio_only: bool,
) -> Result<PlayerSession, String> {
    let prepared = if audio_only {
        source
            .prepare_audio_only_url(audio_idx)
            .unwrap_or_else(|| source.prepare_url(quality_idx, audio_idx))
    } else {
        source.prepare_url(quality_idx, audio_idx)
    };

    let parsed = Source::parse(&prepared.url).map_err(|e| format!("Invalid stream URL: {e}"))?;
    let player = Player::open(parsed, PlayerConfig::default())
        .map_err(|e| format!("Failed to open stream: {e}"))?;

    if resume_at > Duration::from_secs(1) {
        player.seek(resume_at);
    }
    player.set_volume(volume);
    player.play();

    Ok(PlayerSession {
        player,
        source,
        quality_idx,
        audio_idx,
        audio_only,
        stop_proxy: prepared._stop_proxy,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn draw_player_view(
    ui: &mut egui::Ui,
    video: &VideoItem,
    related: &[VideoItem],
    is_opening: bool,
    session: Option<&mut PlayerSession>,
    state: &mut PlayerUiState,
    search_has_focus: bool,
    is_fullscreen: bool,
) -> PlayerAction {
    if is_fullscreen {
        return draw_fullscreen_player(ui, is_opening, session, state, search_has_focus);
    }

    let mut action = PlayerAction::None;
    let avail = ui.available_size();
    let left_w = (avail.x * 0.28).clamp(220.0, 340.0);
    let gap = 16.0;
    let right_w = (avail.x - left_w - gap).max(360.0);

    ui.horizontal_top(|ui| {
        // Left column: Back, Title, Channel, Shortcuts, and YouTube's official Up Next suggestions
        ui.allocate_ui(egui::vec2(left_w, avail.y), |ui| {
            ui.vertical(|ui| {
                if ui.button("← Back").clicked() {
                    state.open_menu = None;
                    action = PlayerAction::GoBack;
                }
                ui.add_space(10.0);

                ui.add(
                    egui::Label::new(egui::RichText::new(&video.title).strong().size(17.0)).wrap(),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!("Channel: {}", video.channel))
                        .weak()
                        .size(13.0),
                );
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);

                egui::Frame::group(ui.style())
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(egui::RichText::new("Shortcuts").strong().size(12.5));
                        ui.label(
                            egui::RichText::new(
                                "Space/K: Pause  •  ←/→: -/+10s  •  ↑/↓: Vol  •  M: Mute  •  F: Fullscreen",
                            )
                            .weak()
                            .size(11.5),
                        );
                    });

                if !related.is_empty() {
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("Suggested Next").strong().size(14.0));
                    ui.add_space(4.0);

                    egui::ScrollArea::vertical()
                        .id_salt("related_scroll")
                        .show(ui, |ui| {
                            for item in related {
                                ui.horizontal(|ui| {
                                    let thumb = egui::Image::new(&item.thumbnail_url)
                                        .fit_to_exact_size(egui::vec2(96.0, 54.0))
                                        .corner_radius(6.0)
                                        .sense(egui::Sense::click());
                                    if ui.add(thumb).clicked() {
                                        state.open_menu = None;
                                        action = PlayerAction::PlayVideo(item.clone());
                                    }

                                    ui.vertical(|ui| {
                                        let t = ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&item.title).size(12.5).strong(),
                                            )
                                            .wrap()
                                            .sense(egui::Sense::click()),
                                        );
                                        if t.clicked() {
                                            state.open_menu = None;
                                            action = PlayerAction::PlayVideo(item.clone());
                                        }
                                        ui.label(
                                            egui::RichText::new(&item.channel).weak().size(11.0),
                                        );
                                    });
                                });
                                ui.add_space(6.0);
                            }
                        });
                }
            });
        });

        ui.add_space(gap);

        // Right column: Video player + Capsule control bar
        ui.allocate_ui(egui::vec2(right_w, avail.y), |ui| {
            ui.vertical(|ui| {
                if is_opening {
                    ui.add_space(40.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                        ui.label("Loading stream...");
                        ui.spinner();
                    });
                    return;
                }

                let Some(sess) = session else {
                    return;
                };

                let player = &sess.player;
                let pos = player_position(player);
                let dur = player.duration().opt().unwrap_or_default();

                handle_player_keymaps(
                    ui,
                    player,
                    state,
                    pos,
                    dur,
                    search_has_focus,
                    false,
                    &mut action,
                );

                let video_area_h = (avail.y - 66.0).max(180.0);
                let ppp = ui.ctx().pixels_per_point();
                player.set_max_output_size(Some((
                    (right_w * ppp) as u32,
                    (video_area_h * ppp) as u32,
                )));

                update_video_texture(ui, player, state);

                ui.allocate_ui(egui::vec2(right_w, video_area_h), |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(tex) = &state.video_texture {
                            let [tw, th] = tex.size();
                            let aspect = tw as f32 / (th as f32).max(1.0);
                            let draw_w = right_w.min(video_area_h * aspect).max(1.0);
                            let draw_h = (draw_w / aspect).max(1.0);
                            ui.image((tex.id(), egui::vec2(draw_w, draw_h)));
                        } else {
                            ui.spinner();
                        }
                    });
                });

                ui.add_space(8.0);
                draw_capsule_bar(ui, sess, state, pos, dur, right_w, false, &mut action);

                if state.is_playing {
                    ui.ctx().request_repaint();
                }
            });
        });
    });

    action
}

fn draw_fullscreen_player(
    ui: &mut egui::Ui,
    is_opening: bool,
    session: Option<&mut PlayerSession>,
    state: &mut PlayerUiState,
    search_has_focus: bool,
) -> PlayerAction {
    let mut action = PlayerAction::None;
    let full_rect = ui.available_rect_before_wrap();

    if is_opening {
        ui.centered_and_justified(|ui| {
            ui.spinner();
        });
        return action;
    }

    let Some(sess) = session else {
        return action;
    };

    let player = &sess.player;
    let pos = player_position(player);
    let dur = player.duration().opt().unwrap_or_default();

    handle_player_keymaps(
        ui,
        player,
        state,
        pos,
        dur,
        search_has_focus,
        true,
        &mut action,
    );

    let ppp = ui.ctx().pixels_per_point();
    player.set_max_output_size(Some((
        (full_rect.width() * ppp) as u32,
        (full_rect.height() * ppp) as u32,
    )));

    update_video_texture(ui, player, state);

    ui.allocate_ui(full_rect.size(), |ui| {
        ui.centered_and_justified(|ui| {
            if let Some(tex) = &state.video_texture {
                let [tw, th] = tex.size();
                let aspect = tw as f32 / (th as f32).max(1.0);
                let draw_w = full_rect.width().min(full_rect.height() * aspect).max(1.0);
                let draw_h = (draw_w / aspect).max(1.0);
                ui.image((tex.id(), egui::vec2(draw_w, draw_h)));
            } else {
                ui.spinner();
            }
        });
    });

    let hover_bottom = ui.input(|i| {
        i.pointer
            .hover_pos()
            .is_some_and(|p| p.y >= full_rect.bottom() - 160.0)
    });

    if !state.is_playing || hover_bottom || state.open_menu.is_some() {
        let bar_h = 54.0;
        egui::Area::new(egui::Id::new("fs_controls_overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(
                full_rect.left() + 18.0,
                full_rect.bottom() - bar_h - 14.0,
            ))
            .show(ui.ctx(), |ui| {
                let bar_w = (full_rect.width() - 36.0).max(360.0);
                draw_capsule_bar(ui, sess, state, pos, dur, bar_w, true, &mut action);
            });
    }

    if state.is_playing {
        ui.ctx().request_repaint();
    }

    action
}

#[allow(clippy::too_many_arguments)]
fn handle_player_keymaps(
    ui: &egui::Ui,
    player: &Player,
    state: &mut PlayerUiState,
    pos: Duration,
    dur: Duration,
    search_has_focus: bool,
    is_fullscreen: bool,
    action: &mut PlayerAction,
) {
    if search_has_focus {
        return;
    }

    let ctx = ui.ctx();
    let space_pressed = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space));
    let k_pressed = ctx.input(|i| i.key_pressed(egui::Key::K));
    if space_pressed || k_pressed {
        toggle_play(player, state);
    }

    if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::J)) {
        player.seek(pos.saturating_sub(Duration::from_secs(10)));
    }
    if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::L)) {
        let target = (pos + Duration::from_secs(10)).min(dur);
        player.seek(target);
    }
    if ctx.input(|i| i.key_pressed(egui::Key::M)) {
        state.muted = !state.muted;
        player.set_volume(if state.muted { 0.0 } else { state.volume });
    }
    if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
        state.muted = false;
        state.volume = (state.volume + 0.05).min(1.0);
        player.set_volume(state.volume);
    }
    if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
        state.muted = false;
        state.volume = (state.volume - 0.05).max(0.0);
        player.set_volume(state.volume);
    }
    if ctx.input(|i| i.key_pressed(egui::Key::F)) {
        state.open_menu = None;
        *action = PlayerAction::ToggleFullscreen;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        if state.open_menu.is_some() {
            state.open_menu = None;
        } else {
            *action = if is_fullscreen {
                PlayerAction::ToggleFullscreen
            } else {
                PlayerAction::GoBack
            };
        }
    }
}

fn update_video_texture(ui: &egui::Ui, player: &Player, state: &mut PlayerUiState) {
    if let Some(VideoFrame::Bgra {
        width,
        height,
        bgra,
        pts,
    }) = player.current_frame()
    {
        let pts_key = format!("{pts:?}");
        if pts_key != state.last_pts_key && width > 0 && height > 0 {
            state.last_pts_key = pts_key;
            state.rgba_buf.clear();
            state.rgba_buf.reserve(bgra.len());
            for px in bgra.chunks_exact(4) {
                state
                    .rgba_buf
                    .extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }

            let image = egui::ColorImage::from_rgba_unmultiplied(
                [width as usize, height as usize],
                &state.rgba_buf,
            );

            match &mut state.video_texture {
                Some(tex) => tex.set(image, egui::TextureOptions::LINEAR),
                None => {
                    state.video_texture = Some(ui.ctx().load_texture(
                        "video_frame",
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
        }
    }
}

/// Capsule dock matching `input_file_1.png` & `input_file_2.png`:
/// ( ○ Play/Pause )  ──[▭]──  ──[▭]──  [ Quality ]  [ Audio ]  [ ╭ ╮ F ╰ ╯ ]
#[allow(clippy::too_many_arguments)]
fn draw_capsule_bar(
    ui: &mut egui::Ui,
    sess: &PlayerSession,
    state: &mut PlayerUiState,
    pos: Duration,
    dur: Duration,
    total_width: f32,
    is_fullscreen: bool,
    action: &mut PlayerAction,
) {
    let player = &sess.player;
    let dock_h = 52.0;
    let dock_radius = dock_h * 0.5;
    let pad_x = 8.0;
    let gap = 10.0;

    let (dock_rect, _) =
        ui.allocate_exact_size(egui::vec2(total_width, dock_h), egui::Sense::hover());

    // Outer capsule housing with 3D drop shadow + top lit rim
    let painter = ui.painter();
    painter.rect_filled(
        dock_rect.translate(egui::vec2(0.0, 3.0)),
        dock_radius,
        egui::Color32::from_black_alpha(130),
    );
    painter.rect(
        dock_rect,
        dock_radius,
        egui::Color32::from_rgba_unmultiplied(24, 27, 34, 240),
        egui::Stroke::new(1.0, egui::Color32::from_white_alpha(28)),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        dock_rect.shrink(1.0),
        dock_radius - 1.0,
        egui::Stroke::new(1.0, egui::Color32::from_white_alpha(12)),
        egui::StrokeKind::Inside,
    );

    // Element sizes matching the reference layout
    let play_size = 38.0; // Large true circle on the left
    let vol_w = 108.0;
    let qual_w = 70.0;
    let audio_w = 96.0;
    let fs_size = 38.0; // Rounded square on the right
    let box_h = 30.0;

    let fixed_total = pad_x * 2.0 + play_size + vol_w + qual_w + audio_w + fs_size + gap * 5.0;
    let seek_w = (total_width - fixed_total).max(96.0);

    let cy = dock_rect.center().y;
    let mut x = dock_rect.left() + pad_x;

    // 1) Large circular Play / Pause button
    let play_rect = egui::Rect::from_min_size(
        egui::pos2(x, cy - play_size * 0.5),
        egui::vec2(play_size, play_size),
    );
    let play_resp = ui.interact(play_rect, ui.id().with("cap_play"), egui::Sense::click());
    let play_inner =
        paint_depth_button(ui.painter(), play_rect, play_size * 0.5, &play_resp, false);
    paint_play_pause_icon(ui.painter(), play_inner, state.is_playing);
    if play_resp.clicked() {
        toggle_play(player, state);
    }
    x += play_size + gap;

    // 2) Video skip / seek line slider with vertical rounded-rect fader thumb
    let seek_rect = egui::Rect::from_min_size(egui::pos2(x, cy - 16.0), egui::vec2(seek_w, 32.0));
    let dur_secs = dur.as_secs_f64().max(1.0);
    let live_ratio = (pos.as_secs_f64() / dur_secs).clamp(0.0, 1.0) as f32;
    let mut shown_ratio = state.seek_drag_ratio.unwrap_or(live_ratio);
    let time_text = format!(
        "{}/{}",
        fmt_secs(((shown_ratio as f64) * dur_secs) as u64),
        fmt_secs(dur.as_secs())
    );

    let time_w = 72.0;
    let track_rect = egui::Rect::from_min_max(
        seek_rect.min,
        egui::pos2(
            (seek_rect.right() - time_w).max(seek_rect.left() + 36.0),
            seek_rect.bottom(),
        ),
    );
    let seek_resp = draw_fader_slider(
        ui,
        ui.id().with("cap_seek"),
        track_rect,
        &mut shown_ratio,
        egui::Color32::from_rgb(70, 150, 255),
    );
    ui.painter().text(
        egui::pos2(seek_rect.right(), cy),
        egui::Align2::RIGHT_CENTER,
        time_text,
        egui::FontId::monospace(11.0),
        egui::Color32::from_gray(205),
    );

    if seek_resp.dragged() {
        state.seek_drag_ratio = Some(shown_ratio);
    } else if seek_resp.drag_stopped() || seek_resp.clicked() {
        state.seek_drag_ratio = None;
        player.seek(Duration::from_secs_f64((shown_ratio as f64) * dur_secs));
    }
    x += seek_w + gap;

    // 3) Volume line slider with mute speaker + vertical rounded-rect fader thumb
    let vol_rect = egui::Rect::from_min_size(egui::pos2(x, cy - 16.0), egui::vec2(vol_w, 32.0));
    let mute_w = 24.0;
    let mute_rect = egui::Rect::from_min_size(vol_rect.min, egui::vec2(mute_w, 32.0));
    let mute_resp = ui.interact(mute_rect, ui.id().with("cap_mute"), egui::Sense::click());
    paint_speaker_icon(
        ui.painter(),
        mute_rect.center(),
        state.muted || state.volume <= 0.01,
        mute_resp.hovered(),
    );
    if mute_resp.clicked() {
        state.muted = !state.muted;
        player.set_volume(if state.muted { 0.0 } else { state.volume });
    }

    let vol_track = egui::Rect::from_min_max(
        egui::pos2(vol_rect.left() + mute_w + 2.0, vol_rect.top()),
        vol_rect.max,
    );
    let mut shown_vol = if state.muted { 0.0 } else { state.volume };
    let vol_resp = draw_fader_slider(
        ui,
        ui.id().with("cap_vol"),
        vol_track,
        &mut shown_vol,
        egui::Color32::from_rgb(95, 205, 150),
    );
    if vol_resp.dragged() || vol_resp.clicked() {
        state.muted = false;
        state.volume = shown_vol;
        player.set_volume(state.volume);
    }
    x += vol_w + gap;

    // 4) Quality rounded-rectangle button
    let qualities = sess.source.quality_labels();
    let q_label = qualities
        .get(sess.quality_idx)
        .cloned()
        .unwrap_or_else(|| "Auto".to_string());
    let qual_rect =
        egui::Rect::from_min_size(egui::pos2(x, cy - box_h * 0.5), egui::vec2(qual_w, box_h));
    let qual_resp = ui.interact(qual_rect, ui.id().with("cap_qual"), egui::Sense::click());
    let qual_active = state.open_menu == Some(PlayerMenu::Quality);
    let qual_inner = paint_depth_button(ui.painter(), qual_rect, 7.5, &qual_resp, qual_active);
    ui.painter().text(
        qual_inner.center(),
        egui::Align2::CENTER_CENTER,
        q_label,
        egui::FontId::proportional(12.5),
        egui::Color32::from_gray(238),
    );
    if qual_resp.clicked() {
        state.open_menu = if qual_active {
            None
        } else {
            Some(PlayerMenu::Quality)
        };
    }
    x += qual_w + gap;

    // 5) Audio language rounded-rectangle button
    let langs = sess.source.audio_labels();
    let a_label = langs
        .get(sess.audio_idx)
        .cloned()
        .unwrap_or_else(|| "Default".to_string());
    let a_short = truncate_label(&a_label, 10);
    let audio_rect =
        egui::Rect::from_min_size(egui::pos2(x, cy - box_h * 0.5), egui::vec2(audio_w, box_h));
    let audio_resp = ui.interact(audio_rect, ui.id().with("cap_audio"), egui::Sense::click());
    let audio_active = state.open_menu == Some(PlayerMenu::Audio);
    let audio_inner = paint_depth_button(ui.painter(), audio_rect, 7.5, &audio_resp, audio_active);
    ui.painter().text(
        audio_inner.center(),
        egui::Align2::CENTER_CENTER,
        a_short,
        egui::FontId::proportional(12.5),
        egui::Color32::from_gray(238),
    );
    if audio_resp.clicked() {
        state.open_menu = if audio_active {
            None
        } else {
            Some(PlayerMenu::Audio)
        };
    }
    x += audio_w + gap;

    // 6) Rounded-square Fullscreen button matching `input_file_2.png` (4 curved corner arcs + bold F)
    let fs_rect = egui::Rect::from_min_size(
        egui::pos2(x, cy - fs_size * 0.5),
        egui::vec2(fs_size, fs_size),
    );
    let fs_resp = ui
        .interact(fs_rect, ui.id().with("cap_fs"), egui::Sense::click())
        .on_hover_text("Fullscreen (F)");
    let fs_inner = paint_depth_button(ui.painter(), fs_rect, 9.5, &fs_resp, is_fullscreen);
    paint_fullscreen_f_icon(ui.painter(), fs_inner, is_fullscreen);
    if fs_resp.clicked() {
        state.open_menu = None;
        *action = PlayerAction::ToggleFullscreen;
    }

    // Floating upward selector popups for Quality & Audio
    if let Some(menu) = state.open_menu {
        let (anchor, items, selected_idx) = match menu {
            PlayerMenu::Quality => (qual_rect, &qualities, sess.quality_idx),
            PlayerMenu::Audio => (audio_rect, &langs, sess.audio_idx),
        };

        let item_h = 26.0;
        let menu_w = if menu == PlayerMenu::Quality {
            112.0
        } else {
            190.0
        };
        let menu_h = (items.len() as f32 * item_h + 12.0).min(240.0);
        let menu_pos = egui::pos2(
            (anchor.right() - menu_w).max(dock_rect.left()),
            anchor.top() - menu_h - 8.0,
        );
        let menu_rect = egui::Rect::from_min_size(menu_pos, egui::vec2(menu_w, menu_h));

        let mut picked: Option<usize> = None;
        egui::Area::new(egui::Id::new("player_capsule_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(menu_pos)
            .show(ui.ctx(), |ui| {
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgb(30, 34, 42))
                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_white_alpha(38)))
                    .corner_radius(10.0)
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(menu_w - 12.0);
                        egui::ScrollArea::vertical()
                            .max_height(228.0)
                            .show(ui, |ui| {
                                for (i, text) in items.iter().enumerate() {
                                    let is_sel = i == selected_idx;
                                    if ui
                                        .selectable_label(
                                            is_sel,
                                            egui::RichText::new(text).size(13.0),
                                        )
                                        .clicked()
                                    {
                                        picked = Some(i);
                                    }
                                }
                            });
                    });
            });

        if let Some(idx) = picked {
            state.open_menu = None;
            match menu {
                PlayerMenu::Quality if idx != sess.quality_idx => {
                    *action = PlayerAction::ReloadTrack {
                        source: sess.source.clone(),
                        quality_idx: idx,
                        audio_idx: sess.audio_idx,
                        resume_at: pos,
                    };
                }
                PlayerMenu::Audio if idx != sess.audio_idx => {
                    *action = PlayerAction::ReloadTrack {
                        source: sess.source.clone(),
                        quality_idx: sess.quality_idx,
                        audio_idx: idx,
                        resume_at: pos,
                    };
                }
                _ => {}
            }
        } else {
            let clicked_outside = ui.ctx().input(|i| {
                i.pointer.primary_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| {
                        !menu_rect.contains(p) && !qual_rect.contains(p) && !audio_rect.contains(p)
                    })
            });
            if clicked_outside {
                state.open_menu = None;
            }
        }
    }
}

/// Paints a tactile 3D raised button (circle, rounded rect, or rounded square)
/// with drop shadow, top highlight bevel, and physical press-down offset.
fn paint_depth_button(
    painter: &egui::Painter,
    rect: egui::Rect,
    radius: f32,
    resp: &egui::Response,
    active: bool,
) -> egui::Rect {
    let pressed = resp.is_pointer_button_down_on();
    let hovered = resp.hovered();

    let (press_y, shadow_y, shadow_alpha) = if pressed {
        (1.6, 1.0, 70_u8)
    } else if hovered {
        (-0.5, 3.8, 155_u8)
    } else {
        (0.0, 2.6, 125_u8)
    };

    let body_rect = rect.translate(egui::vec2(0.0, press_y));

    // Bottom drop shadow
    painter.rect_filled(
        rect.translate(egui::vec2(0.0, shadow_y)),
        radius,
        egui::Color32::from_black_alpha(shadow_alpha),
    );

    let fill = if active {
        egui::Color32::from_rgb(56, 118, 214)
    } else if pressed {
        egui::Color32::from_rgb(38, 42, 50)
    } else if hovered {
        egui::Color32::from_rgb(64, 70, 84)
    } else {
        egui::Color32::from_rgb(48, 53, 64)
    };

    let border = if hovered || active {
        egui::Color32::from_white_alpha(70)
    } else {
        egui::Color32::from_white_alpha(32)
    };

    painter.rect(
        body_rect,
        radius,
        fill,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );

    // Subtle top highlight rim for physical depth
    if !pressed {
        let inset = (radius * 0.55).min(body_rect.width() * 0.28);
        let top_highlight = egui::Rect::from_min_max(
            egui::pos2(body_rect.left() + inset, body_rect.top() + 1.4),
            egui::pos2(body_rect.right() - inset, body_rect.top() + 2.4),
        );
        painter.rect_filled(top_highlight, 0.5, egui::Color32::from_white_alpha(48));
    }

    body_rect
}

/// Clean horizontal line track with a tactile 3D vertical rounded-rectangle fader thumb (`──[▭]──`).
fn draw_fader_slider(
    ui: &mut egui::Ui,
    id: egui::Id,
    area_rect: egui::Rect,
    ratio: &mut f32,
    accent: egui::Color32,
) -> egui::Response {
    let resp = ui.interact(area_rect, id, egui::Sense::click_and_drag());

    let track_h = 3.2;
    let track_rect = egui::Rect::from_center_size(
        area_rect.center(),
        egui::vec2((area_rect.width() - 10.0).max(16.0), track_h),
    );

    if (resp.dragged() || resp.clicked())
        && let Some(pointer) = resp.interact_pointer_pos()
    {
        *ratio = ((pointer.x - track_rect.left()) / track_rect.width()).clamp(0.0, 1.0);
    }

    let t = ratio.clamp(0.0, 1.0);
    let painter = ui.painter();

    // Recessed horizontal track line
    painter.rect_filled(
        track_rect,
        track_h * 0.5,
        egui::Color32::from_rgb(72, 78, 92),
    );

    // Active progress line up to the knob
    if t > 0.005 {
        let fill_rect = egui::Rect::from_min_size(
            track_rect.min,
            egui::vec2((track_rect.width() * t).min(track_rect.width()), track_h),
        );
        painter.rect_filled(fill_rect, track_h * 0.5, accent);
    }

    // Small raised 3D vertical rounded-rectangle thumb knob (`[▭]`)
    let knob_x = track_rect.left() + track_rect.width() * t;
    let knob_size = if resp.hovered() || resp.dragged() {
        egui::vec2(10.0, 19.0)
    } else {
        egui::vec2(8.5, 17.0)
    };
    let knob_rect =
        egui::Rect::from_center_size(egui::pos2(knob_x, track_rect.center().y), knob_size);

    // Knob drop shadow + raised body + top highlight
    painter.rect_filled(
        knob_rect.translate(egui::vec2(0.0, 2.0)),
        3.0,
        egui::Color32::from_black_alpha(145),
    );
    painter.rect(
        knob_rect,
        3.0,
        egui::Color32::from_gray(236),
        egui::Stroke::new(1.0, egui::Color32::from_black_alpha(80)),
        egui::StrokeKind::Inside,
    );
    painter.rect_filled(
        egui::Rect::from_min_size(
            knob_rect.min + egui::vec2(1.5, 1.5),
            egui::vec2(knob_rect.width() - 3.0, 1.5),
        ),
        0.5,
        egui::Color32::WHITE,
    );

    resp
}

fn paint_play_pause_icon(painter: &egui::Painter, rect: egui::Rect, is_playing: bool) {
    let c = rect.center();
    let color = egui::Color32::from_gray(244);

    if is_playing {
        for dx in [-4.0_f32, 4.0] {
            let bar = egui::Rect::from_center_size(c + egui::vec2(dx, 0.0), egui::vec2(3.8, 14.0));
            painter.rect_filled(bar, 1.6, color);
        }
    } else {
        let pts = vec![
            c + egui::vec2(-4.2, -7.0),
            c + egui::vec2(7.0, 0.0),
            c + egui::vec2(-4.2, 7.0),
        ];
        painter.add(egui::Shape::convex_polygon(pts, color, egui::Stroke::NONE));
    }
}

fn paint_speaker_icon(painter: &egui::Painter, center: egui::Pos2, muted: bool, hovered: bool) {
    let color = if hovered {
        egui::Color32::WHITE
    } else {
        egui::Color32::from_gray(215)
    };
    let box_rect =
        egui::Rect::from_center_size(center + egui::vec2(-4.0, 0.0), egui::vec2(4.0, 5.5));
    painter.rect_filled(box_rect, 1.0, color);

    let cone = vec![
        center + egui::vec2(-2.2, -2.8),
        center + egui::vec2(2.6, -5.5),
        center + egui::vec2(2.6, 5.5),
        center + egui::vec2(-2.2, 2.8),
    ];
    painter.add(egui::Shape::convex_polygon(cone, color, egui::Stroke::NONE));

    if muted {
        let s = egui::Stroke::new(1.7, egui::Color32::from_rgb(235, 95, 95));
        painter.line_segment(
            [
                center + egui::vec2(4.5, -3.2),
                center + egui::vec2(9.0, 3.2),
            ],
            s,
        );
        painter.line_segment(
            [
                center + egui::vec2(9.0, -3.2),
                center + egui::vec2(4.5, 3.2),
            ],
            s,
        );
    } else {
        let s = egui::Stroke::new(1.4, color);
        painter.line_segment(
            [
                center + egui::vec2(4.8, -2.2),
                center + egui::vec2(6.0, 0.0),
            ],
            s,
        );
        painter.line_segment(
            [center + egui::vec2(6.0, 0.0), center + egui::vec2(4.8, 2.2)],
            s,
        );
    }
}

/// Fullscreen rounded-square icon matching `input_file_2.png`:
/// 4 sweeping curved corner arcs + bold centered `F`.
fn paint_fullscreen_f_icon(painter: &egui::Painter, rect: egui::Rect, is_fullscreen: bool) {
    let area = rect.shrink(5.5);
    let r = (area.width().min(area.height()) * 0.34).max(6.0);
    let color = egui::Color32::from_gray(244);
    let arc_color = if is_fullscreen {
        egui::Color32::from_rgb(215, 232, 255)
    } else {
        egui::Color32::from_gray(225)
    };

    // 4 corner arc centers & sweep angles (in degrees, +y downward)
    let corners = [
        (
            egui::pos2(area.left() + r, area.top() + r),
            155.0_f32,
            295.0_f32,
        ),
        (egui::pos2(area.right() - r, area.top() + r), 245.0, 385.0),
        (
            egui::pos2(area.right() - r, area.bottom() - r),
            -25.0,
            115.0,
        ),
        (egui::pos2(area.left() + r, area.bottom() - r), 65.0, 205.0),
    ];

    let steps = 14usize;
    for (center, start_deg, end_deg) in corners {
        for s in 0..steps {
            let t0 = s as f32 / steps as f32;
            let t1 = (s + 1) as f32 / steps as f32;
            let a0 = (start_deg + (end_deg - start_deg) * t0).to_radians();
            let a1 = (start_deg + (end_deg - start_deg) * t1).to_radians();
            let p0 = center + egui::vec2(a0.cos() * r, a0.sin() * r);
            let p1 = center + egui::vec2(a1.cos() * r, a1.sin() * r);

            // Tapering thickness at the tips like the brush arcs in `input_file_2.png`
            let mid = ((t0 + t1) * 0.5 - 0.5).abs() * 2.0;
            let width = 1.8 - mid * 0.9;
            painter.line_segment([p0, p1], egui::Stroke::new(width, arc_color));
        }
    }

    // Bold centered `F`
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "F",
        egui::FontId::proportional(15.5),
        color,
    );
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

fn toggle_play(player: &Player, state: &mut PlayerUiState) {
    if state.is_playing {
        player.pause();
        state.is_playing = false;
    } else {
        player.play();
        state.is_playing = true;
    }
}

fn fmt_secs(total: u64) -> String {
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}
