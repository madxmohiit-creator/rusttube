use crate::algo_cache::AlgoCache;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

static VISITOR_DATA: Mutex<Option<String>> = Mutex::new(None);

pub fn set_visitor_data(vd: Option<String>) {
    if let Ok(mut guard) = VISITOR_DATA.lock() {
        *guard = vd;
    }
}

pub fn current_visitor_data() -> Option<String> {
    VISITOR_DATA.lock().ok().and_then(|g| g.clone())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedTab {
    Home,
    Music,
    Gaming,
    News,
    Sports,
    Learning,
    Search,
}

impl FeedTab {
    pub fn label(self) -> &'static str {
        match self {
            FeedTab::Home => "Home",
            FeedTab::Music => "Music",
            FeedTab::Gaming => "Gaming",
            FeedTab::News => "News",
            FeedTab::Sports => "Sports",
            FeedTab::Learning => "Learning",
            FeedTab::Search => "Search",
        }
    }

    pub fn nav_items() -> &'static [FeedTab] {
        &[
            FeedTab::Home,
            FeedTab::Music,
            FeedTab::Gaming,
            FeedTab::News,
            FeedTab::Sports,
            FeedTab::Learning,
        ]
    }
}

#[derive(Debug, Clone)]
pub struct VideoItem {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub duration_text: String,
    pub thumbnail_url: String,
}

#[derive(Debug, Clone)]
pub struct HlsQuality {
    pub label: String,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub struct HlsAudio {
    pub label: String,
    pub language: String,
    pub name: String,
    pub uri: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DirectFormat {
    pub label: String,
    pub height: u32,
    pub url: String,
}

#[derive(Debug, Clone)]
pub enum StreamSource {
    Hls {
        master_text: String,
        qualities: Vec<HlsQuality>,
        audio_tracks: Vec<HlsAudio>,
    },
    Direct {
        formats: Vec<DirectFormat>,
        audio_only_url: Option<String>,
    },
}

pub struct PreparedStream {
    pub url: String,
    pub _stop_proxy: Option<Arc<AtomicBool>>,
}

impl StreamSource {
    pub fn quality_labels(&self) -> Vec<String> {
        match self {
            StreamSource::Hls { qualities, .. } => {
                qualities.iter().map(|q| q.label.clone()).collect()
            }
            StreamSource::Direct { formats, .. } => {
                formats.iter().map(|f| f.label.clone()).collect()
            }
        }
    }

    pub fn audio_labels(&self) -> Vec<String> {
        match self {
            StreamSource::Hls { audio_tracks, .. } if !audio_tracks.is_empty() => {
                audio_tracks.iter().map(|a| a.label.clone()).collect()
            }
            _ => vec!["Default".to_string()],
        }
    }

    pub fn default_audio_index(&self) -> usize {
        let StreamSource::Hls { audio_tracks, .. } = self else {
            return 0;
        };
        if audio_tracks.is_empty() {
            return 0;
        }
        if let Some(i) = audio_tracks
            .iter()
            .position(|a| a.name.to_lowercase().contains("original"))
        {
            return i;
        }
        if let Some(i) = audio_tracks
            .iter()
            .position(|a| a.language.to_lowercase().starts_with("en"))
        {
            return i;
        }
        0
    }

    pub fn has_audio_only(&self) -> bool {
        match self {
            StreamSource::Hls { audio_tracks, .. } => audio_tracks.iter().any(|a| a.uri.is_some()),
            StreamSource::Direct { audio_only_url, .. } => audio_only_url.is_some(),
        }
    }

    pub fn prepare_audio_only_url(&self, audio_idx: usize) -> Option<PreparedStream> {
        match self {
            StreamSource::Hls { audio_tracks, .. } => {
                let uri = audio_tracks
                    .get(audio_idx)
                    .and_then(|a| a.uri.clone())
                    .or_else(|| audio_tracks.iter().find_map(|a| a.uri.clone()))?;
                Some(PreparedStream {
                    url: uri,
                    _stop_proxy: None,
                })
            }
            StreamSource::Direct { audio_only_url, .. } => {
                audio_only_url.clone().map(|url| PreparedStream {
                    url,
                    _stop_proxy: None,
                })
            }
        }
    }

    pub fn prepare_url(&self, quality_idx: usize, audio_idx: usize) -> PreparedStream {
        match self {
            StreamSource::Direct { formats, .. } => {
                let fmt = formats.get(quality_idx).or_else(|| formats.first());
                PreparedStream {
                    url: fmt.map(|f| f.url.clone()).unwrap_or_default(),
                    _stop_proxy: None,
                }
            }
            StreamSource::Hls {
                master_text,
                qualities,
                audio_tracks,
            } => {
                let target_height = qualities.get(quality_idx).map(|q| q.height).unwrap_or(0);
                let target_audio = audio_tracks.get(audio_idx);
                let filtered = build_filtered_m3u8(master_text, target_height, target_audio);
                let (url, stop) = serve_m3u8_localhost(filtered);
                PreparedStream {
                    url,
                    _stop_proxy: Some(stop),
                }
            }
        }
    }
}

pub fn fetch_feed(
    tab: FeedTab,
    algo_caching: bool,
    cache_snapshot: &AlgoCache,
) -> Result<Vec<VideoItem>, String> {
    if tab == FeedTab::Home {
        return fetch_home_feed(algo_caching, cache_snapshot);
    }

    let browse_id = match tab {
        FeedTab::Home => "FEwhat_to_watch",
        FeedTab::Music => "UC-9-kyTW8ZkZNDHQJ6FgpwQ",
        FeedTab::Gaming => "UCOpNcN46UbXVtpKMrmU4Abg",
        FeedTab::News => "UCYfdidRxbB8Qhf0Nx7ioOYw",
        FeedTab::Sports => "UCEgdi0XIXXZ-qJOFPf4JSKw",
        FeedTab::Learning => "UCtFRv9O2AHqOZjjynzrv-xg",
        FeedTab::Search => return Ok(Vec::new()),
    };

    browse_videos(browse_id, algo_caching)
}

/// Fetches Home feed using YouTube's official Innertube recommendation algorithm:
/// 1) `/youtubei/v1/next` seeded by recently watched videos (if caching is ON)
/// 2) `/youtubei/v1/browse` (`FEwhat_to_watch`) using persistent `visitorData`
fn fetch_home_feed(algo_caching: bool, cache: &AlgoCache) -> Result<Vec<VideoItem>, String> {
    let mut combined = Vec::new();
    let mut seen: HashSet<String> = if algo_caching {
        cache.watched_ids.iter().cloned().collect()
    } else {
        HashSet::new()
    };

    if algo_caching && !cache.watched_ids.is_empty() {
        // Query YouTube's official /next recommendation engine for the top 3 recently watched videos
        let mut lists: Vec<Vec<VideoItem>> = Vec::new();
        for vid in cache.watched_ids.iter().take(3) {
            if let Ok(rel) = fetch_related_videos(vid, true) {
                if !rel.is_empty() {
                    lists.push(rel);
                }
            }
        }

        // Also pull FEwhat_to_watch with the user's persistent visitorData
        if let Ok(home_browse) = browse_videos("FEwhat_to_watch", true) {
            if !home_browse.is_empty() {
                lists.push(home_browse);
            }
        }

        // Round-robin interleave so suggestions span all recent watches cleanly
        let max_len = lists.iter().map(|l| l.len()).max().unwrap_or(0);
        for idx in 0..max_len {
            for list in &lists {
                if let Some(item) = list.get(idx) {
                    if seen.insert(item.id.clone()) {
                        combined.push(item.clone());
                    }
                }
            }
        }

        if !combined.is_empty() {
            return Ok(combined);
        }
    }

    // Also mix recent search query results if no watch history yet while caching is ON
    if algo_caching && !cache.search_queries.is_empty() {
        if let Some(last_q) = cache.search_queries.first() {
            if let Ok(list) = search_videos(last_q, true) {
                for item in list {
                    if seen.insert(item.id.clone()) {
                        combined.push(item);
                    }
                }
                if !combined.is_empty() {
                    return Ok(combined);
                }
            }
        }
    }

    // Neutral fallback when unpersonalized or cleared
    let mut videos = browse_videos("FEwhat_to_watch", algo_caching)?;
    if videos.is_empty() {
        if let Ok(explore) = browse_videos("FEexplore", algo_caching) {
            videos = explore;
        }
    }
    if videos.is_empty() {
        videos = search_videos("popular music gaming tech 2026", algo_caching)?;
    }

    Ok(videos)
}

/// Calls YouTube's official `/youtubei/v1/next` endpoint to get related / suggested videos.
pub fn fetch_related_videos(video_id: &str, use_visitor: bool) -> Result<Vec<VideoItem>, String> {
    let mut client = json!({
        "clientName": "WEB",
        "clientVersion": "2.20260708.00.00",
        "hl": "en",
        "gl": "US"
    });
    if use_visitor {
        if let Some(vd) = current_visitor_data() {
            client["visitorData"] = json!(vd);
        }
    }

    let payload = json!({
        "context": { "client": client },
        "videoId": video_id
    });

    let mut req = ureq::post("https://www.youtube.com/youtubei/v1/next?prettyPrint=false")
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36",
        )
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/");

    if use_visitor {
        if let Some(vd) = current_visitor_data() {
            req = req.header("X-Goog-Visitor-Id", vd);
        }
    }

    let data: Value = req
        .send_json(&payload)
        .map_err(|e| format!("Next API failed: {e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| format!("Failed to parse next JSON: {e}"))?;

    if use_visitor {
        save_visitor_data(&data);
    }

    let mut videos = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(video_id.to_string());

    if let Some(secondary) = data
        .pointer("/contents/twoColumnWatchNextResults/secondaryResults/secondaryResults/results")
    {
        collect_videos(secondary, &mut videos, &mut seen);
    } else {
        collect_videos(&data, &mut videos, &mut seen);
    }

    Ok(videos)
}

fn browse_videos(browse_id: &str, use_visitor: bool) -> Result<Vec<VideoItem>, String> {
    let mut client = json!({
        "clientName": "WEB",
        "clientVersion": "2.20260708.00.00",
        "hl": "en",
        "gl": "US"
    });
    if use_visitor {
        if let Some(vd) = current_visitor_data() {
            client["visitorData"] = json!(vd);
        }
    }

    let payload = json!({
        "context": { "client": client },
        "browseId": browse_id
    });

    let mut req = ureq::post("https://www.youtube.com/youtubei/v1/browse?prettyPrint=false")
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36",
        )
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/");

    if use_visitor {
        if let Some(vd) = current_visitor_data() {
            req = req.header("X-Goog-Visitor-Id", vd);
        }
    }

    let data: Value = req
        .send_json(&payload)
        .map_err(|e| format!("Browse request failed: {e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| format!("Failed to parse browse JSON: {e}"))?;

    if use_visitor {
        save_visitor_data(&data);
    }

    let mut videos = Vec::new();
    let mut seen = HashSet::new();
    collect_videos(&data, &mut videos, &mut seen);
    Ok(videos)
}

pub fn search_videos(query: &str, use_visitor: bool) -> Result<Vec<VideoItem>, String> {
    let mut client = json!({
        "clientName": "WEB",
        "clientVersion": "2.20260708.00.00",
        "hl": "en",
        "gl": "US"
    });
    if use_visitor {
        if let Some(vd) = current_visitor_data() {
            client["visitorData"] = json!(vd);
        }
    }

    let payload = json!({
        "context": { "client": client },
        "query": query
    });

    let data: Value = ureq::post("https://www.youtube.com/youtubei/v1/search?prettyPrint=false")
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36",
        )
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/")
        .send_json(&payload)
        .map_err(|e| format!("Innertube search failed: {e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| format!("Failed to parse search JSON: {e}"))?;

    if use_visitor {
        save_visitor_data(&data);
    }

    let mut videos = Vec::new();
    let mut seen = HashSet::new();
    collect_videos(&data, &mut videos, &mut seen);
    Ok(videos)
}

fn save_visitor_data(data: &Value) {
    if let Some(vd) = data
        .pointer("/responseContext/visitorData")
        .and_then(|v| v.as_str())
    {
        set_visitor_data(Some(vd.to_string()));
    }
}

fn get_or_fetch_visitor_data() -> Option<String> {
    if let Some(vd) = current_visitor_data() {
        return Some(vd);
    }

    let payload = json!({
        "context": {
            "client": {
                "clientName": "WEB",
                "clientVersion": "2.20260708.00.00",
                "hl": "en",
                "gl": "US"
            }
        }
    });

    let resp: Value =
        ureq::post("https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false")
            .send_json(&payload)
            .ok()?
            .body_mut()
            .read_json()
            .ok()?;

    save_visitor_data(&resp);
    current_visitor_data()
}

pub fn resolve_stream_source(video_id: &str, algo_caching: bool) -> Result<StreamSource, String> {
    let visitor_data = get_or_fetch_visitor_data();

    let mut ios_client = json!({
        "clientName": "IOS",
        "clientVersion": "20.10.4",
        "hl": "en",
        "gl": "US"
    });
    if let Some(vd) = &visitor_data {
        ios_client["visitorData"] = json!(vd);
    }

    let ios_payload = json!({
        "context": { "client": ios_client },
        "videoId": video_id,
        "contentCheckOk": true,
        "racyCheckOk": true
    });

    let ios_err = match fetch_player_source(
        &ios_payload,
        "5",
        "20.10.4",
        "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X)",
        visitor_data.as_deref(),
        algo_caching,
    ) {
        Ok(src) => return Ok(src),
        Err(e) => e,
    };

    let mut vision_client = json!({
        "clientName": "VISIONOS",
        "clientVersion": "1.02",
        "deviceMake": "Apple",
        "deviceModel": "RealityDevice17,1",
        "osName": "visionOS",
        "osVersion": "26.5.23O471",
        "hl": "en",
        "gl": "US"
    });
    if let Some(vd) = &visitor_data {
        vision_client["visitorData"] = json!(vd);
    }

    let vision_payload = json!({
        "context": { "client": vision_client },
        "videoId": video_id,
        "contentCheckOk": true,
        "racyCheckOk": true
    });

    fetch_player_source(
        &vision_payload,
        "101",
        "1.02",
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
        visitor_data.as_deref(),
        algo_caching,
    )
    .map_err(|v_err| format!("IOS: {ios_err} | VISIONOS: {v_err}"))
}

fn fetch_player_source(
    payload: &Value,
    client_id: &str,
    client_version: &str,
    user_agent: &str,
    visitor_data: Option<&str>,
    algo_caching: bool,
) -> Result<StreamSource, String> {
    let mut req = ureq::post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header("User-Agent", user_agent)
        .header("X-YouTube-Client-Name", client_id)
        .header("X-YouTube-Client-Version", client_version)
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/");

    if let Some(vd) = visitor_data {
        req = req.header("X-Goog-Visitor-Id", vd);
    }

    let data: Value = req
        .send_json(payload)
        .map_err(|e| format!("Player request failed: {e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| format!("Failed to parse player JSON: {e}"))?;

    let status = data
        .pointer("/playabilityStatus/status")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN");

    if status != "OK" {
        let reason = data
            .pointer("/playabilityStatus/reason")
            .and_then(|v| v.as_str())
            .unwrap_or("Video unavailable");
        return Err(format!("YouTube refused playback ({status}): {reason}"));
    }

    // Register playback with YouTube's visitorData session when Algorithm Caching is ON
    if algo_caching {
        if let Some(base) = data
            .pointer("/playbackTracking/videostatsPlaybackUrl/baseUrl")
            .and_then(|v| v.as_str())
        {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let cpn = format!("{:016x}", nanos);
            let ping_url = format!("{base}&cpn={cpn}&ver=2");
            let ua = user_agent.to_string();
            let vd_owned = visitor_data.map(|s| s.to_string());
            std::thread::spawn(move || {
                let mut r = ureq::get(&ping_url).header("User-Agent", ua);
                if let Some(vd) = vd_owned {
                    r = r.header("X-Goog-Visitor-Id", vd);
                }
                let _ = r.call();
            });
        }
    }

    if let Some(hls_url) = data
        .pointer("/streamingData/hlsManifestUrl")
        .and_then(|v| v.as_str())
    {
        if let Ok(master_text) = ureq::get(hls_url)
            .header("User-Agent", user_agent)
            .call()
            .and_then(|mut r| r.body_mut().read_to_string())
        {
            let (qualities, audio_tracks) = parse_hls_master(&master_text);
            return Ok(StreamSource::Hls {
                master_text,
                qualities,
                audio_tracks,
            });
        }
    }

    let audio_only_url = data
        .pointer("/streamingData/adaptiveFormats")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .filter_map(|f| {
                    let mime = f.get("mimeType")?.as_str()?;
                    if !mime.starts_with("audio/") {
                        return None;
                    }
                    let url = f.get("url")?.as_str()?.to_string();
                    let is_mp4 = mime.starts_with("audio/mp4") as u8;
                    let bitrate = f.get("bitrate").and_then(|b| b.as_u64()).unwrap_or(0);
                    Some((is_mp4, bitrate, url))
                })
                .max_by_key(|(is_mp4, bitrate, _)| (*is_mp4, *bitrate))
                .map(|(_, _, url)| url)
        });

    if let Some(formats) = data
        .pointer("/streamingData/formats")
        .and_then(|v| v.as_array())
    {
        let mut list: Vec<DirectFormat> = formats
            .iter()
            .filter_map(|f| {
                let url = f.get("url")?.as_str()?.to_string();
                let height = f.get("height").and_then(|h| h.as_u64()).unwrap_or(0) as u32;
                let label = f
                    .get("qualityLabel")
                    .and_then(|q| q.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("{height}p"));
                Some(DirectFormat { label, height, url })
            })
            .collect();

        list.sort_by(|a, b| b.height.cmp(&a.height));
        if !list.is_empty() {
            return Ok(StreamSource::Direct {
                formats: list,
                audio_only_url,
            });
        }
    }

    Err("No playable stream URL in player response".to_string())
}

fn parse_hls_master(text: &str) -> (Vec<HlsQuality>, Vec<HlsAudio>) {
    let mut heights = HashSet::new();
    let mut audio_tracks = Vec::new();
    let mut seen_audio = HashSet::new();

    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("#EXT-X-MEDIA:") && line.contains("TYPE=AUDIO") {
            let lang = parse_m3u8_attr(line, "LANGUAGE").unwrap_or_default();
            let name = parse_m3u8_attr(line, "NAME").unwrap_or_else(|| {
                if lang.is_empty() {
                    "Audio".to_string()
                } else {
                    lang.clone()
                }
            });
            let uri = parse_m3u8_attr(line, "URI");
            let key = format!("{lang}|{name}");
            if seen_audio.insert(key) {
                let label = if lang.is_empty() {
                    name.clone()
                } else {
                    format!("{name} [{lang}]")
                };
                audio_tracks.push(HlsAudio {
                    label,
                    language: lang,
                    name,
                    uri,
                });
            }
        } else if line.starts_with("#EXT-X-STREAM-INF:") {
            if let Some(res) = parse_m3u8_attr(line, "RESOLUTION") {
                if let Some((_, h_str)) = res.split_once('x') {
                    if let Ok(h) = h_str.parse::<u32>() {
                        heights.insert(h);
                    }
                }
            }
        }
    }

    let mut sorted_heights: Vec<u32> = heights.into_iter().collect();
    sorted_heights.sort_by(|a, b| b.cmp(a));

    let mut qualities = vec![HlsQuality {
        label: "Auto".to_string(),
        height: 0,
    }];
    for h in sorted_heights {
        qualities.push(HlsQuality {
            label: format!("{h}p"),
            height: h,
        });
    }

    (qualities, audio_tracks)
}

fn build_filtered_m3u8(
    master_text: &str,
    target_height: u32,
    target_audio: Option<&HlsAudio>,
) -> String {
    let lines: Vec<&str> = master_text.lines().collect();
    let mut out = String::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i].trim();

        if line.starts_with("#EXT-X-MEDIA:") && line.contains("TYPE=AUDIO") {
            if let Some(chosen) = target_audio {
                let lang = parse_m3u8_attr(line, "LANGUAGE").unwrap_or_default();
                let name = parse_m3u8_attr(line, "NAME").unwrap_or_default();
                if lang == chosen.language && (name == chosen.name || chosen.name == lang) {
                    let fixed = line
                        .replace("DEFAULT=NO", "DEFAULT=YES")
                        .replace("AUTOSELECT=NO", "AUTOSELECT=YES");
                    out.push_str(&fixed);
                    out.push('\n');
                }
            } else {
                out.push_str(line);
                out.push('\n');
            }
            i += 1;
            continue;
        }

        if line.starts_with("#EXT-X-STREAM-INF:") {
            let next_url = lines.get(i + 1).map(|s| s.trim()).unwrap_or("");
            let matches_quality = if target_height == 0 {
                true
            } else {
                parse_m3u8_attr(line, "RESOLUTION")
                    .and_then(|r| r.split_once('x').and_then(|(_, h)| h.parse::<u32>().ok()))
                    == Some(target_height)
            };

            if matches_quality && !next_url.is_empty() {
                out.push_str(line);
                out.push('\n');
                out.push_str(next_url);
                out.push('\n');
            }
            i += 2;
            continue;
        }

        out.push_str(line);
        out.push('\n');
        i += 1;
    }

    out
}

fn parse_m3u8_attr(line: &str, key: &str) -> Option<String> {
    let quoted = format!("{key}=\"");
    if let Some(start) = line.find(&quoted) {
        let rest = &line[start + quoted.len()..];
        if let Some(end) = rest.find('"') {
            return Some(rest[..end].to_string());
        }
    }
    let unquoted = format!("{key}=");
    if let Some(start) = line.find(&unquoted) {
        let rest = &line[start + unquoted.len()..];
        let val = rest.split(',').next()?.trim();
        return Some(val.to_string());
    }
    None
}

fn serve_m3u8_localhost(body: String) -> (String, Arc<AtomicBool>) {
    let stop = Arc::new(AtomicBool::new(false));
    let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
        return (String::new(), stop);
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let _ = listener.set_nonblocking(true);

    let stop_flag = stop.clone();
    std::thread::spawn(move || {
        while !stop_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let mut buf = [0u8; 1024];
                    let _ = stream.read(&mut buf);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
    });

    (format!("http://127.0.0.1:{port}/master.m3u8"), stop)
}

fn collect_videos(node: &Value, out: &mut Vec<VideoItem>, seen: &mut HashSet<String>) {
    match node {
        Value::Object(map) => {
            for key in ["videoRenderer", "gridVideoRenderer", "compactVideoRenderer"] {
                if let Some(vr) = map.get(key) {
                    if let Some(item) = parse_video_renderer(vr) {
                        if seen.insert(item.id.clone()) {
                            out.push(item);
                        }
                    }
                    return;
                }
            }

            if let Some(lk) = map.get("lockupViewModel") {
                if let Some(item) = parse_lockup_view_model(lk) {
                    if seen.insert(item.id.clone()) {
                        out.push(item);
                    }
                }
                return;
            }

            for (k, v) in map {
                if k == "trackingParams" || k == "responseContext" {
                    continue;
                }
                collect_videos(v, out, seen);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_videos(v, out, seen);
            }
        }
        _ => {}
    }
}

fn parse_video_renderer(vr: &Value) -> Option<VideoItem> {
    let id = vr.get("videoId")?.as_str()?.to_string();
    let title = extract_text(vr.get("title"))?;
    let channel = extract_text(vr.get("ownerText"))
        .or_else(|| extract_text(vr.get("shortBylineText")))
        .or_else(|| extract_text(vr.get("longBylineText")))
        .unwrap_or_else(|| "YouTube".to_string());
    let duration_text = extract_text(vr.get("lengthText")).unwrap_or_else(|| "LIVE".to_string());

    Some(VideoItem {
        thumbnail_url: format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"),
        id,
        title,
        channel,
        duration_text,
    })
}

fn parse_lockup_view_model(lk: &Value) -> Option<VideoItem> {
    if lk.get("contentType").and_then(|v| v.as_str()) != Some("LOCKUP_CONTENT_TYPE_VIDEO") {
        return None;
    }
    let id = lk.get("contentId")?.as_str()?.to_string();
    let title = lk
        .pointer("/metadata/lockupMetadataViewModel/title/content")
        .and_then(|v| v.as_str())?
        .to_string();

    let channel = lk
        .pointer("/metadata/lockupMetadataViewModel/metadata/contentMetadataViewModel/metadataRows/0/metadataParts/0/text/content")
        .and_then(|v| v.as_str())
        .unwrap_or("YouTube")
        .to_string();

    let duration_text = lk
        .pointer("/contentImage/thumbnailViewModel/overlays")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter().find_map(|o| {
                o.pointer("/thumbnailOverlayBadgeViewModel/thumbnailBadges/0/thumbnailBadgeViewModel/text")
                    .and_then(|t| t.as_str())
            })
        })
        .unwrap_or("")
        .to_string();

    Some(VideoItem {
        thumbnail_url: format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"),
        id,
        title,
        channel,
        duration_text,
    })
}

fn extract_text(val: Option<&Value>) -> Option<String> {
    let val = val?;
    if let Some(simple) = val.get("simpleText").and_then(|s| s.as_str()) {
        return Some(simple.to_string());
    }
    if let Some(content) = val.get("content").and_then(|s| s.as_str()) {
        return Some(content.to_string());
    }
    if let Some(runs) = val.get("runs").and_then(|r| r.as_array()) {
        let joined: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
            .collect();
        if !joined.is_empty() {
            return Some(joined);
        }
    }
    None
}
