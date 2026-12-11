#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod algo_cache;
mod ui_feed;
mod ui_player;
mod ui_settings;
mod youtube;

use algo_cache::AlgoCache;
use alhazen_core::{Player, PlayerConfig, Source};
use eframe::egui;
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use ui_feed::{FeedAction, FeedPreviewState};
use ui_player::{PlayerAction, PlayerSession, PlayerUiState};
use ui_settings::{AppSettings, SettingsAction};
use youtube::{ContinuationTarget, FeedPage, FeedTab, StreamSource, VideoItem};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RustTube")
            .with_inner_size([1120.0, 760.0]),
        ..Default::default()
    };

    eframe::run_native(
        "RustTube",
        options,
        Box::new(|cc| Ok(Box::new(RustTubeApp::new(cc)))),
    )
}

enum BgMessage {
    FeedDone {
        req_id: u64,
        tab: FeedTab,
        result: Result<FeedPage, String>,
    },
    MoreFeedDone {
        req_id: u64,
        result: Result<FeedPage, String>,
    },
    PlayerReady {
        play_id: u64,
        result: Result<PlayerSession, String>,
    },
    RelatedReady {
        play_id: u64,
        videos: Vec<VideoItem>,
    },
    PreviewReady {
        req_id: u64,
        video_id: String,
        result: Result<Player, String>,
    },
}

#[derive(Clone)]
enum ViewMode {
    Feed,
    Watch(VideoItem),
    Settings,
}

struct RustTubeApp {
    query: String,
    search_has_focus: bool,
    sidebar_open: bool,
    nav_anim_t: f32,
    active_tab: FeedTab,

    results: Vec<VideoItem>,
    shorts: Vec<VideoItem>,
    continuation: Option<ContinuationTarget>,
    is_loading_more: bool,

    related_videos: Vec<VideoItem>,
    view: ViewMode,
    paused_from_watch: Option<VideoItem>,

    settings: AppSettings,
    cleared_at: Option<Instant>,
    algo_cache: AlgoCache,
    home_needs_refresh: bool,

    is_fullscreen: bool,
    was_minimized: bool,
    minimized_audio_mode: bool,
    pending_bg_info: Option<(StreamSource, usize, usize, Duration)>,

    is_loading_feed: bool,
    is_opening_video: bool,
    status_msg: String,

    active_feed_id: u64,
    active_play_id: u64,
    active_preview_id: u64,

    session: Option<PlayerSession>,
    player_ui: PlayerUiState,
    preview_ui: FeedPreviewState,

    tx: Sender<BgMessage>,
    rx: Receiver<BgMessage>,
}

impl RustTubeApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);

        let algo_cache = AlgoCache::load();
        youtube::set_visitor_data(algo_cache.visitor_data.clone());
        let initial_results = algo_cache.cached_home.clone();

        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            query: String::new(),
            search_has_focus: false,
            sidebar_open: false,
            nav_anim_t: 0.0,
            active_tab: FeedTab::Home,
            results: initial_results,
            shorts: Vec::new(),
            continuation: None,
            is_loading_more: false,
            related_videos: Vec::new(),
            view: ViewMode::Feed,
            paused_from_watch: None,
            settings: AppSettings::default(),
            cleared_at: None,
            algo_cache,
            home_needs_refresh: false,
            is_fullscreen: false,
            was_minimized: false,
            minimized_audio_mode: false,
            pending_bg_info: None,
            is_loading_feed: false,
            is_opening_video: false,
            status_msg: "Loading Home feed...".to_string(),
            active_feed_id: 0,
            active_play_id: 0,
            active_preview_id: 0,
            session: None,
            player_ui: PlayerUiState::default(),
            preview_ui: FeedPreviewState::default(),
            tx,
            rx,
        };

        app.load_tab(FeedTab::Home, cc.egui_ctx.clone());
        app
    }

    fn stop_hover_preview(&mut self) {
        self.active_preview_id += 1;
        self.preview_ui.stop();
        self.preview_ui.hover_id = None;
        self.preview_ui.hover_started = None;
    }

    fn clear_active_player(&mut self) {
        self.active_play_id += 1;
        self.is_opening_video = false;
        self.minimized_audio_mode = false;
        self.pending_bg_info = None;
        self.session = None;
        self.related_videos.clear();
        self.player_ui.video_texture = None;
        self.player_ui.last_pts_key.clear();
        self.player_ui.is_playing = false;
        self.player_ui.open_menu = None;
        self.player_ui.seek_drag_ratio = None;
    }

    fn load_tab(&mut self, tab: FeedTab, ctx: egui::Context) {
        self.set_fullscreen(false, &ctx);
        self.paused_from_watch = None;
        self.clear_active_player();
        self.stop_hover_preview();

        self.active_tab = tab;
        self.view = ViewMode::Feed;
        self.continuation = None;
        self.is_loading_more = false;
        if tab == FeedTab::Home {
            self.home_needs_refresh = false;
        }

        self.active_feed_id += 1;
        let req_id = self.active_feed_id;
        self.is_loading_feed = true;
        self.status_msg = format!("Loading {}...", tab.label());

        let algo_on = self.settings.algo_caching;
        let snapshot = self.algo_cache.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = youtube::fetch_feed(tab, algo_on, &snapshot);
            let _ = tx.send(BgMessage::FeedDone {
                req_id,
                tab,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn load_more_feed(&mut self, ctx: egui::Context) {
        let Some(target) = self.continuation.clone() else {
            return;
        };
        if self.is_loading_more || self.is_loading_feed {
            return;
        }

        self.is_loading_more = true;
        let req_id = self.active_feed_id;
        let algo_on = self.settings.algo_caching;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = youtube::fetch_continuation(target, algo_on);
            let _ = tx.send(BgMessage::MoreFeedDone { req_id, result });
            ctx.request_repaint();
        });
    }

    fn refresh_home_quietly(&mut self, ctx: egui::Context) {
        self.active_tab = FeedTab::Home;
        self.home_needs_refresh = false;
        self.continuation = None;
        self.is_loading_more = false;
        self.active_feed_id += 1;
        let req_id = self.active_feed_id;
        self.is_loading_feed = true;

        let algo_on = self.settings.algo_caching;
        let snapshot = self.algo_cache.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = youtube::fetch_feed(FeedTab::Home, algo_on, &snapshot);
            let _ = tx.send(BgMessage::FeedDone {
                req_id,
                tab: FeedTab::Home,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn start_search(&mut self, ctx: egui::Context) {
        let query = self.query.trim().to_string();
        if query.is_empty() {
            return;
        }

        self.set_fullscreen(false, &ctx);
        self.paused_from_watch = None;
        self.clear_active_player();
        self.stop_hover_preview();

        if self.settings.algo_caching {
            self.algo_cache.record_search(&query);
            self.home_needs_refresh = true;
        }

        self.active_tab = FeedTab::Search;
        self.view = ViewMode::Feed;
        self.continuation = None;
        self.is_loading_more = false;
        self.active_feed_id += 1;
        let req_id = self.active_feed_id;
        self.is_loading_feed = true;
        self.status_msg = format!("Searching for \"{query}\"...");

        let algo_on = self.settings.algo_caching;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = youtube::search_page(&query, algo_on);
            let _ = tx.send(BgMessage::FeedDone {
                req_id,
                tab: FeedTab::Search,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn start_hover_preview(&mut self, video_id: String, ctx: egui::Context) {
        self.active_preview_id += 1;
        let req_id = self.active_preview_id;
        let algo_on = self.settings.algo_caching;
        let tx = self.tx.clone();
        let vid_clone = video_id.clone();

        std::thread::spawn(move || {
            let result = youtube::resolve_stream_source(&vid_clone, algo_on).and_then(|source| {
                let q_idx = source.preview_quality_index();
                let a_idx = source.default_audio_index();
                let prepared = source.prepare_url(q_idx, a_idx);
                let parsed =
                    Source::parse(&prepared.url).map_err(|e| format!("Invalid preview: {e}"))?;
                let player = Player::open(parsed, PlayerConfig::default())
                    .map_err(|e| format!("Preview failed: {e}"))?;
                if let Some(flag) = prepared._stop_proxy {
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(2));
                        flag.store(true, Ordering::Relaxed);
                    });
                }
                player.set_volume(0.0);
                player.play();
                Ok(player)
            });

            let _ = tx.send(BgMessage::PreviewReady {
                req_id,
                video_id: vid_clone,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn open_video(&mut self, video: VideoItem, ctx: egui::Context) {
        self.paused_from_watch = None;
        self.stop_hover_preview();
        self.clear_active_player();

        if self.settings.algo_caching {
            self.algo_cache.record_watch(&video.id);
            self.home_needs_refresh = true;
        }

        let play_id = self.active_play_id;
        self.is_opening_video = true;
        self.status_msg = format!("Loading: {}...", video.title);

        let video_id = video.id.clone();
        let algo_on = self.settings.algo_caching;
        let vol = if self.player_ui.muted {
            0.0
        } else {
            self.player_ui.volume
        };
        self.view = ViewMode::Watch(video);

        let tx = self.tx.clone();
        let ctx_stream = ctx.clone();
        let vid_stream = video_id.clone();
        std::thread::spawn(move || {
            let result = youtube::resolve_stream_source(&vid_stream, algo_on).and_then(|source| {
                let default_quality = source.default_quality_index();
                let default_audio = source.default_audio_index();
                ui_player::open_player_session(
                    source,
                    default_quality,
                    default_audio,
                    Duration::ZERO,
                    vol,
                    false,
                )
            });

            let _ = tx.send(BgMessage::PlayerReady { play_id, result });
            ctx_stream.request_repaint();
        });

        let tx_rel = self.tx.clone();
        std::thread::spawn(move || {
            if let Ok(videos) = youtube::fetch_related_videos(&video_id, algo_on) {
                let _ = tx_rel.send(BgMessage::RelatedReady { play_id, videos });
                ctx.request_repaint();
            }
        });
    }

    fn reload_player_track(
        &mut self,
        source: StreamSource,
        quality_idx: usize,
        audio_idx: usize,
        resume_at: Duration,
        audio_only: bool,
        ctx: egui::Context,
    ) {
        self.session = None;
        self.player_ui.video_texture = None;
        self.player_ui.last_pts_key.clear();
        self.player_ui.is_playing = false;
        self.pending_bg_info = Some((source.clone(), quality_idx, audio_idx, resume_at));

        self.active_play_id += 1;
        let play_id = self.active_play_id;
        self.is_opening_video = true;
        self.status_msg = if audio_only {
            "Background audio mode...".to_string()
        } else {
            "Switching stream...".to_string()
        };

        let vol = if self.player_ui.muted {
            0.0
        } else {
            self.player_ui.volume
        };

        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = ui_player::open_player_session(
                source,
                quality_idx,
                audio_idx,
                resume_at,
                vol,
                audio_only,
            );
            let _ = tx.send(BgMessage::PlayerReady { play_id, result });
            ctx.request_repaint();
        });
    }

    fn open_settings(&mut self, ctx: &egui::Context) {
        self.set_fullscreen(false, ctx);
        self.stop_hover_preview();
        self.sidebar_open = false;

        if let ViewMode::Watch(video) = &self.view {
            if let Some(sess) = &self.session {
                sess.player.pause();
                self.player_ui.is_playing = false;
            }
            self.paused_from_watch = Some(video.clone());
        }
        self.view = ViewMode::Settings;
    }

    fn close_settings(&mut self, ctx: &egui::Context) {
        if let Some(video) = self.paused_from_watch.take() {
            self.view = ViewMode::Watch(video);
        } else {
            self.view = ViewMode::Feed;
            if self.active_tab == FeedTab::Home && self.home_needs_refresh {
                self.load_tab(FeedTab::Home, ctx.clone());
            }
        }
    }

    fn set_fullscreen(&mut self, fullscreen: bool, ctx: &egui::Context) {
        if self.is_fullscreen != fullscreen {
            self.is_fullscreen = fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(fullscreen));
        }
    }

    fn poll_bg(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                BgMessage::FeedDone {
                    req_id,
                    tab,
                    result,
                } => {
                    if req_id != self.active_feed_id {
                        continue;
                    }
                    self.is_loading_feed = false;
                    self.is_loading_more = false;
                    match result {
                        Ok(page) => {
                            if self.settings.algo_caching {
                                self.algo_cache.visitor_data = youtube::current_visitor_data();
                                if tab == FeedTab::Home {
                                    self.algo_cache.set_cached_home(&page.videos);
                                } else {
                                    self.algo_cache.save();
                                }
                            }
                            self.status_msg =
                                format!("{}  •  {} videos", tab.label(), page.videos.len());
                            self.results = page.videos;
                            self.shorts = page.shorts;
                            self.continuation = page.continuation;
                        }
                        Err(err) => self.status_msg = err,
                    }
                }
                BgMessage::MoreFeedDone { req_id, result } => {
                    if req_id != self.active_feed_id {
                        continue;
                    }
                    self.is_loading_more = false;
                    if let Ok(page) = result {
                        let mut existing: HashSet<String> =
                            self.results.iter().map(|v| v.id.clone()).collect();
                        for v in page.videos {
                            if existing.insert(v.id.clone()) {
                                self.results.push(v);
                            }
                        }
                        let mut existing_s: HashSet<String> =
                            self.shorts.iter().map(|v| v.id.clone()).collect();
                        for s in page.shorts {
                            if existing_s.insert(s.id.clone()) {
                                self.shorts.push(s);
                            }
                        }
                        self.continuation = page.continuation;
                        self.status_msg = format!(
                            "{}  •  {} videos",
                            self.active_tab.label(),
                            self.results.len()
                        );
                    }
                }
                BgMessage::PlayerReady { play_id, result } => {
                    if play_id != self.active_play_id {
                        continue;
                    }
                    self.is_opening_video = false;
                    self.pending_bg_info = None;
                    match result {
                        Ok(sess) => {
                            if self.settings.algo_caching {
                                self.algo_cache.visitor_data = youtube::current_visitor_data();
                                self.algo_cache.save();
                            }
                            if sess.audio_only {
                                self.status_msg = "Background audio".to_string();
                            } else {
                                let backend = sess.player.stats().video_backend;
                                self.status_msg = format!("Playing (decoder: {backend:?})");
                            }
                            self.session = Some(sess);
                            self.player_ui.is_playing = true;
                        }
                        Err(err) => self.status_msg = err,
                    }
                }
                BgMessage::RelatedReady { play_id, videos } => {
                    if play_id == self.active_play_id {
                        self.related_videos = videos;
                    }
                }
                BgMessage::PreviewReady {
                    req_id,
                    video_id,
                    result,
                } => {
                    if req_id != self.active_preview_id
                        || !matches!(self.view, ViewMode::Feed)
                        || self.preview_ui.hover_id.as_deref() != Some(&video_id)
                    {
                        continue;
                    }
                    if let Ok(player) = result {
                        self.preview_ui.playing_id = Some(video_id);
                        self.preview_ui.player = Some(player);
                        self.preview_ui.texture = None;
                        self.preview_ui.last_pts_key.clear();
                    }
                }
            }
        }
    }

    fn handle_minimize_transition(&mut self, ctx: &egui::Context) {
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));

        if minimized && !self.was_minimized {
            self.stop_hover_preview();
            if matches!(self.view, ViewMode::Watch(_)) {
                if !self.settings.background_playback {
                    if let Some(sess) = &self.session {
                        sess.player.pause();
                        self.player_ui.is_playing = false;
                    }
                } else if self.player_ui.is_playing && !self.minimized_audio_mode {
                    if let Some(sess) = &self.session {
                        if sess.source.has_audio_only() {
                            let pos = ui_player::player_position(&sess.player);
                            let source = sess.source.clone();
                            let q = sess.quality_idx;
                            let a = sess.audio_idx;
                            self.minimized_audio_mode = true;
                            self.reload_player_track(source, q, a, pos, true, ctx.clone());
                        }
                    }
                }
            }
        } else if !minimized && self.was_minimized && self.minimized_audio_mode {
            self.minimized_audio_mode = false;
            if let Some(sess) = &self.session {
                let pos = ui_player::player_position(&sess.player);
                let source = sess.source.clone();
                let q = sess.quality_idx;
                let a = sess.audio_idx;
                self.reload_player_track(source, q, a, pos, false, ctx.clone());
            } else if let Some((source, q, a, pos)) = self.pending_bg_info.take() {
                self.reload_player_track(source, q, a, pos, false, ctx.clone());
            }
        }

        self.was_minimized = minimized;
    }

    fn update_nav_animation(&mut self, ctx: &egui::Context) -> f32 {
        let target = if self.sidebar_open { 1.0 } else { 0.0 };

        if !self.settings.nav_animation {
            self.nav_anim_t = target;
            return target;
        }

        let dt = ctx.input(|i| i.unstable_dt).min(0.05);
        let duration_secs = 0.32;
        let step = dt / duration_secs;

        if (self.nav_anim_t - target).abs() > 0.0005 {
            if self.nav_anim_t < target {
                self.nav_anim_t = (self.nav_anim_t + step).min(1.0);
            } else {
                self.nav_anim_t = (self.nav_anim_t - step).max(0.0);
            }
            ctx.request_repaint();
        } else {
            self.nav_anim_t = target;
        }

        if self.sidebar_open {
            ease_80_20(self.nav_anim_t)
        } else {
            1.0 - ease_80_20(1.0 - self.nav_anim_t)
        }
    }
}

fn ease_80_20(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.4 {
        3.0 * t - 2.5 * t * t
    } else {
        let u = (t - 0.4) / 0.6;
        0.8 + 0.2 * (1.0 - (1.0 - u).powi(3))
    }
}

fn draw_hamburger_button(ui: &mut egui::Ui, open: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&resp, open);
        ui.painter().rect(
            rect,
            6.0,
            visuals.bg_fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );

        let color = visuals.text_color();
        let center = rect.center();
        for dy in [-5.5_f32, 0.0, 5.5] {
            let bar = egui::Rect::from_center_size(
                egui::pos2(center.x, center.y + dy),
                egui::vec2(18.0, 2.8),
            );
            ui.painter().rect_filled(bar, 1.4, color);
        }
    }
    resp
}

fn draw_magnifier_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(36.0, 34.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&resp);
        ui.painter().rect(
            rect,
            8.0,
            visuals.bg_fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );

        let color = visuals.text_color();
        let lens_center = rect.center() + egui::vec2(-3.5, 0.0);
        ui.painter()
            .circle_stroke(lens_center, 6.2, egui::Stroke::new(2.2, color));
        ui.painter().line_segment(
            [
                lens_center + egui::vec2(6.2, 0.0),
                lens_center + egui::vec2(13.5, 0.0),
            ],
            egui::Stroke::new(2.2, color),
        );
    }
    resp
}

fn draw_settings_nav_button(ui: &mut egui::Ui, active: bool) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&resp, active);
        if active || resp.hovered() {
            ui.painter().rect_filled(rect, 6.0, visuals.bg_fill);
        }

        let icon_color = visuals.text_color();
        let center = egui::pos2(rect.min.x + 17.0, rect.center().y);

        for i in 0..8 {
            let angle = (i as f32) * std::f32::consts::FRAC_PI_4;
            let (sin, cos) = angle.sin_cos();
            let p1 = egui::pos2(center.x + cos * 5.4, center.y + sin * 5.4);
            let p2 = egui::pos2(center.x + cos * 8.0, center.y + sin * 8.0);
            ui.painter()
                .line_segment([p1, p2], egui::Stroke::new(2.1, icon_color));
        }
        ui.painter()
            .circle_stroke(center, 5.2, egui::Stroke::new(1.8, icon_color));
        ui.painter()
            .circle_stroke(center, 2.0, egui::Stroke::new(1.5, icon_color));

        ui.painter().text(
            egui::pos2(rect.min.x + 34.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Settings",
            egui::FontId::proportional(15.0),
            icon_color,
        );
    }
    resp
}

fn paint_drawer_shadow(painter: &egui::Painter, cp_rect: egui::Rect, edge_x: f32, strength: f32) {
    let shadow_w = 24.0_f32.min((cp_rect.right() - edge_x).max(0.0));
    if shadow_w <= 0.5 {
        return;
    }

    let stops = [(0.0_f32, 175.0_f32), (0.35, 70.0), (0.70, 18.0), (1.0, 0.0)];

    for w in stops.windows(2) {
        let (t0, a0) = w[0];
        let (t1, a1) = w[1];
        let r = egui::Rect::from_min_max(
            egui::pos2(edge_x + shadow_w * t0, cp_rect.top()),
            egui::pos2(edge_x + shadow_w * t1, cp_rect.bottom()),
        );
        let c0 = egui::Color32::from_black_alpha((a0 * strength) as u8);
        let c1 = egui::Color32::from_black_alpha((a1 * strength) as u8);
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(r.left_top(), c0);
        mesh.colored_vertex(r.right_top(), c1);
        mesh.colored_vertex(r.right_bottom(), c1);
        mesh.colored_vertex(r.left_bottom(), c0);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(mesh);
    }
}

impl eframe::App for RustTubeApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_bg();
        self.handle_minimize_transition(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let in_watch_fullscreen = self.is_fullscreen && matches!(self.view, ViewMode::Watch(_));

        let mut hamburger_rect = egui::Rect::NOTHING;

        if !in_watch_fullscreen {
            egui::Panel::top("top_bar").show(ui, |ui| {
                ui.add_space(7.0);
                ui.horizontal(|ui| {
                    let ham_resp = draw_hamburger_button(ui, self.sidebar_open)
                        .on_hover_text("Toggle navigation menu");
                    hamburger_rect = ham_resp.rect;
                    if ham_resp.clicked() {
                        self.sidebar_open = !self.sidebar_open;
                    }

                    ui.add_space(10.0);

                    let search_w = (ui.available_width() - 250.0).clamp(240.0, 560.0);
                    let border_stroke = if self.search_has_focus {
                        ui.visuals().selection.stroke
                    } else {
                        ui.visuals().widgets.inactive.bg_stroke
                    };

                    let mut enter_pressed = false;
                    egui::Frame::NONE
                        .fill(ui.visuals().extreme_bg_color)
                        .stroke(border_stroke)
                        .corner_radius(16.0)
                        .inner_margin(egui::Margin::symmetric(14, 7))
                        .show(ui, |ui| {
                            let input = ui.add_sized(
                                [search_w, 20.0],
                                egui::TextEdit::singleline(&mut self.query)
                                    .frame(egui::Frame::NONE)
                                    .font(egui::FontId::proportional(15.5))
                                    .hint_text(
                                        egui::RichText::new("Find...")
                                            .size(15.0)
                                            .family(egui::FontFamily::Monospace),
                                    ),
                            );
                            self.search_has_focus = input.has_focus();
                            enter_pressed =
                                input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        });

                    ui.add_space(6.0);
                    let search_clicked = if self.settings.redesigned_home {
                        draw_magnifier_button(ui).on_hover_text("Find").clicked()
                    } else {
                        ui.add_sized(
                            [64.0, 34.0],
                            egui::Button::new(egui::RichText::new("Find").size(14.5)),
                        )
                        .clicked()
                    };

                    if (search_clicked || enter_pressed) && !self.is_loading_feed {
                        self.start_search(ui.ctx().clone());
                    }

                    if self.is_loading_feed {
                        ui.spinner();
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.settings.redesigned_home {
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new(self.active_tab.label())
                                    .strong()
                                    .size(17.0),
                            );
                        } else {
                            ui.label(egui::RichText::new(&self.status_msg).weak().size(12.0));
                        }
                    });
                });
                ui.add_space(7.0);
            });
        }

        let nav_progress = if in_watch_fullscreen {
            0.0
        } else {
            self.update_nav_animation(ui.ctx())
        };

        let panel = if in_watch_fullscreen {
            egui::CentralPanel::default().frame(
                egui::Frame::NONE
                    .fill(egui::Color32::BLACK)
                    .inner_margin(egui::Margin::ZERO),
            )
        } else {
            egui::CentralPanel::default()
        };

        let cp_resp = panel.show(ui, |ui| {
            let watch_video = match &self.view {
                ViewMode::Feed | ViewMode::Settings => None,
                ViewMode::Watch(v) => Some(v.clone()),
            };

            if matches!(self.view, ViewMode::Settings) {
                match ui_settings::draw_settings_view(ui, &mut self.settings, &mut self.cleared_at)
                {
                    SettingsAction::None => {}
                    SettingsAction::GoBack => {
                        self.close_settings(ui.ctx());
                    }
                    SettingsAction::ClearAlgorithm => {
                        self.algo_cache.clear();
                        youtube::set_visitor_data(None);
                        self.related_videos.clear();
                        self.status_msg = "Algorithm suggestions cleared.".to_string();
                        self.refresh_home_quietly(ui.ctx().clone());
                    }
                }
            } else if let Some(video) = watch_video {
                let action = ui_player::draw_player_view(
                    ui,
                    &video,
                    &self.related_videos,
                    self.is_opening_video,
                    self.session.as_mut(),
                    &mut self.player_ui,
                    self.search_has_focus,
                    self.is_fullscreen,
                );

                match action {
                    PlayerAction::None => {}
                    PlayerAction::ToggleFullscreen => {
                        let next = !self.is_fullscreen;
                        self.set_fullscreen(next, ui.ctx());
                    }
                    PlayerAction::PlayVideo(next_vid) => {
                        self.open_video(next_vid, ui.ctx().clone());
                    }
                    PlayerAction::GoBack => {
                        self.set_fullscreen(false, ui.ctx());
                        self.clear_active_player();
                        self.view = ViewMode::Feed;
                        if self.active_tab == FeedTab::Home && self.home_needs_refresh {
                            self.load_tab(FeedTab::Home, ui.ctx().clone());
                        }
                    }
                    PlayerAction::ReloadTrack {
                        source,
                        quality_idx,
                        audio_idx,
                        resume_at,
                    } => {
                        self.reload_player_track(
                            source,
                            quality_idx,
                            audio_idx,
                            resume_at,
                            false,
                            ui.ctx().clone(),
                        );
                    }
                }
            } else {
                let is_home = self.active_tab == FeedTab::Home;
                let has_more = self.continuation.is_some();
                match ui_feed::draw_feed_grid(
                    ui,
                    &self.results,
                    &self.shorts,
                    self.settings.redesigned_home,
                    is_home,
                    self.settings.edge_blur,
                    self.is_loading_more,
                    has_more,
                    &mut self.preview_ui,
                ) {
                    FeedAction::None => {}
                    FeedAction::OpenVideo(video) => {
                        self.open_video(video, ui.ctx().clone());
                    }
                    FeedAction::StartPreview(vid) => {
                        self.start_hover_preview(vid, ui.ctx().clone());
                    }
                    FeedAction::LoadMore => {
                        self.load_more_feed(ui.ctx().clone());
                    }
                }
            }
        });

        if nav_progress > 0.001 && !in_watch_fullscreen {
            let cp_rect = cp_resp.response.rect;
            let drawer_w = 178.0;
            let slide_x = cp_rect.left() - drawer_w * (1.0 - nav_progress);
            let visible_right = cp_rect.left() + drawer_w * nav_progress;
            let drawer_rect = egui::Rect::from_min_max(
                cp_rect.left_top(),
                egui::pos2(visible_right, cp_rect.bottom()),
            );

            if self.sidebar_open && visible_right < cp_rect.right() {
                let backdrop_rect = egui::Rect::from_min_max(
                    egui::pos2(visible_right, cp_rect.top()),
                    cp_rect.right_bottom(),
                );
                egui::Area::new(egui::Id::new("nav_backdrop"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(backdrop_rect.min)
                    .show(ui.ctx(), |ui| {
                        let (_, resp) =
                            ui.allocate_exact_size(backdrop_rect.size(), egui::Sense::click());
                        ui.painter().rect_filled(
                            backdrop_rect,
                            0.0,
                            egui::Color32::from_black_alpha((75.0 * nav_progress) as u8),
                        );
                        if resp.clicked() {
                            self.sidebar_open = false;
                        }
                    });
            }

            if self.sidebar_open && nav_progress > 0.1 {
                let outside_top_click = ui.ctx().input(|i| {
                    i.pointer.primary_pressed()
                        && i.pointer.interact_pos().is_some_and(|pos| {
                            !drawer_rect.contains(pos) && !hamburger_rect.contains(pos)
                        })
                });
                if outside_top_click {
                    self.sidebar_open = false;
                }
            }

            let mut chosen_tab = None;
            let mut toggle_settings = false;

            egui::Area::new(egui::Id::new("nav_drawer"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(slide_x, cp_rect.top()))
                .show(ui.ctx(), |ui| {
                    ui.set_clip_rect(drawer_rect);
                    egui::Frame::NONE
                        .fill(ui.visuals().panel_fill)
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.allocate_ui(
                                egui::vec2(drawer_w - 20.0, (cp_rect.height() - 20.0).max(100.0)),
                                |ui| {
                                    ui.heading("RustTube");
                                    ui.separator();
                                    ui.add_space(2.0);

                                    for (idx, &tab) in FeedTab::nav_items().iter().enumerate() {
                                        if idx > 0 {
                                            ui.separator();
                                        }
                                        ui.add_space(2.0);
                                        let selected = matches!(self.view, ViewMode::Feed)
                                            && self.active_tab == tab;
                                        if ui
                                            .selectable_label(
                                                selected,
                                                egui::RichText::new(tab.label()).size(15.0),
                                            )
                                            .clicked()
                                        {
                                            chosen_tab = Some(tab);
                                        }
                                        ui.add_space(2.0);
                                    }

                                    ui.with_layout(
                                        egui::Layout::bottom_up(egui::Align::LEFT),
                                        |ui| {
                                            ui.add_space(4.0);
                                            let is_settings =
                                                matches!(self.view, ViewMode::Settings);
                                            if draw_settings_nav_button(ui, is_settings).clicked() {
                                                toggle_settings = true;
                                            }
                                            ui.separator();
                                        },
                                    );
                                },
                            );
                        });

                    ui.painter().line_segment(
                        [
                            egui::pos2(visible_right, cp_rect.top()),
                            egui::pos2(visible_right, cp_rect.bottom()),
                        ],
                        ui.visuals().widgets.noninteractive.bg_stroke,
                    );
                });

            let shadow_painter = ui
                .ctx()
                .layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("nav_drawer_shadow"),
                ))
                .with_clip_rect(cp_rect);
            paint_drawer_shadow(&shadow_painter, cp_rect, visible_right, nav_progress);

            if let Some(tab) = chosen_tab {
                self.sidebar_open = false;
                self.load_tab(tab, ui.ctx().clone());
            }
            if toggle_settings {
                if matches!(self.view, ViewMode::Settings) {
                    self.sidebar_open = false;
                    self.close_settings(ui.ctx());
                } else {
                    self.open_settings(ui.ctx());
                }
            }
        }
    }
}
