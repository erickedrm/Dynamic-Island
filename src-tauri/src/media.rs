use crate::window::SharedState;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageReader, Limits};
use serde::Serialize;
use std::io::Cursor;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};
use windows::core::Ref;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

const FILETIME_UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
const TICKS_PER_MS: i64 = 10_000;
const MAX_TIMELINE_AGE_MS: u64 = 86_400_000;
const TIMELINE_DRIFT_EMIT_MS: u64 = 1_500;

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MediaState {
    pub active: bool,
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    pub thumb: Option<String>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub timeline_updated_ms: u64,
    pub can_seek: bool,
}

pub enum MediaThreadMsg {
    RefreshAll,
    RefreshPlayback,
    Command(String),
    Seek(u64),
}

#[derive(Default)]
struct CachedMediaProps {
    title: String,
    artist: String,
    thumb: Option<String>,
    loaded: bool,
}

fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn ticks_to_ms(ticks: i64) -> u64 {
    if ticks <= 0 {
        0
    } else {
        (ticks as u64) / (TICKS_PER_MS as u64)
    }
}

pub fn filetime_ticks_to_unix_ms(universal_time: i64) -> Option<u64> {
    let diff = universal_time.checked_sub(FILETIME_UNIX_EPOCH_TICKS)?;
    if diff < 0 {
        return None;
    }
    Some((diff as u64) / (TICKS_PER_MS as u64))
}

/// Converts SMTC timeline properties into `(position_ms, duration_ms, updated_unix_ms)`.
pub fn normalize_timeline(
    start_ticks: i64,
    end_ticks: i64,
    pos_ticks: i64,
    updated_filetime: i64,
    now_unix_ms: u64,
) -> (u64, u64, u64) {
    let duration_ms = ticks_to_ms(end_ticks.saturating_sub(start_ticks));
    let raw_pos_ms = ticks_to_ms(pos_ticks.saturating_sub(start_ticks));
    let position_ms = if duration_ms > 0 {
        raw_pos_ms.min(duration_ms)
    } else {
        0
    };
    let updated_ms = filetime_ticks_to_unix_ms(updated_filetime)
        .filter(|&ms| {
            ms >= now_unix_ms.saturating_sub(MAX_TIMELINE_AGE_MS)
                && ms <= now_unix_ms.saturating_add(5_000)
        })
        .unwrap_or(now_unix_ms);
    (position_ms, duration_ms, updated_ms)
}

/// Computes a clamped SMTC seek target in 100-ns ticks, returning `None` for zero-duration media.
pub fn compute_seek_ticks(start_ticks: i64, end_ticks: i64, position_ms: u64) -> Option<i64> {
    let duration_ms = ticks_to_ms(end_ticks.saturating_sub(start_ticks));
    if duration_ms == 0 {
        return None;
    }
    let clamped_ms = position_ms.min(duration_ms);
    let offset_ticks = i64::try_from(clamped_ms)
        .unwrap_or(i64::MAX)
        .saturating_mul(TICKS_PER_MS);
    Some(start_ticks.saturating_add(offset_ticks).min(end_ticks))
}

/// Ignores small periodic playback-position drifts while still emitting seeks and track/state changes.
pub fn media_state_meaningfully_changed(prev: &MediaState, next: &MediaState) -> bool {
    if prev.active != next.active
        || prev.title != next.title
        || prev.artist != next.artist
        || prev.app != next.app
        || prev.playing != next.playing
        || prev.thumb != next.thumb
        || prev.duration_ms != next.duration_ms
        || prev.can_seek != next.can_seek
    {
        return true;
    }
    if !next.playing {
        return prev.position_ms != next.position_ms;
    }
    let elapsed = next
        .timeline_updated_ms
        .saturating_sub(prev.timeline_updated_ms);
    let expected = prev.position_ms.saturating_add(elapsed);
    expected.abs_diff(next.position_ms) >= TIMELINE_DRIFT_EMIT_MS
}

fn normalize_app_name(aumid: &str) -> String {
    let lower = aumid.to_ascii_lowercase();
    if lower.contains("spotify") {
        "Spotify".to_string()
    } else if lower.contains("chrome") {
        "Chrome".to_string()
    } else if lower.contains("msedge") || lower.contains("edge") {
        "Edge".to_string()
    } else if lower.contains("firefox") {
        "Firefox".to_string()
    } else if lower.contains("brave") {
        "Brave".to_string()
    } else if lower.contains("opera") {
        "Opera".to_string()
    } else if lower.contains("vlc") {
        "VLC".to_string()
    } else if lower.contains("applemusic") {
        "Apple Music".to_string()
    } else if lower.contains("zune") || lower.contains("mediaplayer") {
        "Media Player".to_string()
    } else {
        aumid
            .split('!')
            .next()
            .unwrap_or(aumid)
            .split('.')
            .next_back()
            .unwrap_or("Media")
            .trim_end_matches(".exe")
            .to_string()
    }
}

fn read_thumbnail_data_url(
    session_props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<String> {
    let thumb_ref = session_props.Thumbnail().ok()?;
    let stream = thumb_ref.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 10 * 1024 * 1024 {
        return None;
    }

    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.join().ok()?;
    if loaded == 0 {
        return None;
    }

    let mut raw = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut raw).ok()?;

    let mut reader_img = ImageReader::new(Cursor::new(&raw))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader_img.limits(limits);

    let img = reader_img.decode().ok()?;
    let resized = img.thumbnail(96, 96).to_rgb8();

    let mut out = Cursor::new(Vec::with_capacity(4096));
    let mut encoder = JpegEncoder::new_with_quality(&mut out, 82);
    encoder.encode_image(&resized).ok()?;

    let b64 = BASE64.encode(out.into_inner());
    Some(format!("data:image/jpeg;base64,{b64}"))
}

struct ActiveSessionSub {
    session: GlobalSystemMediaTransportControlsSession,
    props_token: i64,
    playback_token: i64,
    timeline_token: i64,
}

impl ActiveSessionSub {
    fn revoke(&self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.props_token);
        let _ = self.session.RemovePlaybackInfoChanged(self.playback_token);
        let _ = self
            .session
            .RemoveTimelinePropertiesChanged(self.timeline_token);
    }
}

fn attach_session_handlers(
    session: &GlobalSystemMediaTransportControlsSession,
    tx: &Sender<MediaThreadMsg>,
) -> Option<ActiveSessionSub> {
    let tx_props = tx.clone();
    let props_token = session
        .MediaPropertiesChanged(&TypedEventHandler::new(
            move |_: Ref<'_, _>, _: Ref<'_, _>| {
                let _ = tx_props.send(MediaThreadMsg::RefreshAll);
                Ok(())
            },
        ))
        .ok()?;

    let tx_play = tx.clone();
    let playback_token = session
        .PlaybackInfoChanged(&TypedEventHandler::new(
            move |_: Ref<'_, _>, _: Ref<'_, _>| {
                let _ = tx_play.send(MediaThreadMsg::RefreshPlayback);
                Ok(())
            },
        ))
        .ok()?;

    let tx_tl = tx.clone();
    let timeline_token = session
        .TimelinePropertiesChanged(&TypedEventHandler::new(
            move |_: Ref<'_, _>, _: Ref<'_, _>| {
                let _ = tx_tl.send(MediaThreadMsg::RefreshPlayback);
                Ok(())
            },
        ))
        .ok()?;

    Some(ActiveSessionSub {
        session: session.clone(),
        props_token,
        playback_token,
        timeline_token,
    })
}

fn read_session_state(
    session: &GlobalSystemMediaTransportControlsSession,
    refresh_props: bool,
    cached: &mut CachedMediaProps,
) -> MediaState {
    let app = session
        .SourceAppUserModelId()
        .map(|s| normalize_app_name(&s.to_string_lossy()))
        .unwrap_or_else(|_| "Media".to_string());

    let playback_info = session.GetPlaybackInfo().ok();
    let playing = playback_info
        .as_ref()
        .and_then(|info| info.PlaybackStatus().ok())
        .map(|status| status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let now_ms = current_unix_ms();
    let (position_ms, duration_ms, timeline_updated_ms) =
        if let Ok(tl) = session.GetTimelineProperties() {
            let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
            let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
            let pos = tl.Position().map(|t| t.Duration).unwrap_or(0);
            let updated = tl.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or(0);
            normalize_timeline(start, end, pos, updated, now_ms)
        } else {
            (0, 0, now_ms)
        };

    let can_seek = duration_ms > 0
        && playback_info
            .as_ref()
            .and_then(|info| info.Controls().ok())
            .and_then(|ctrl| ctrl.IsPlaybackPositionEnabled().ok())
            .unwrap_or(false);

    let (title, artist, thumb) = if refresh_props || !cached.loaded {
        let props = session
            .TryGetMediaPropertiesAsync()
            .ok()
            .and_then(|op| op.join().ok());

        if let Some(p) = props {
            let title = p.Title().map(|s| s.to_string_lossy()).unwrap_or_default();
            let artist = p.Artist().map(|s| s.to_string_lossy()).unwrap_or_default();

            let thumb = if cached.loaded && title == cached.title && artist == cached.artist {
                cached.thumb.clone()
            } else if title.is_empty() && artist.is_empty() {
                None
            } else {
                read_thumbnail_data_url(&p)
            };
            cached.title = title.clone();
            cached.artist = artist.clone();
            cached.thumb = thumb.clone();
            cached.loaded = true;
            (title, artist, thumb)
        } else {
            cached.loaded = false;
            (String::new(), String::new(), None)
        }
    } else {
        (
            cached.title.clone(),
            cached.artist.clone(),
            cached.thumb.clone(),
        )
    };

    let active = !title.is_empty() || playing;

    MediaState {
        active,
        title,
        artist,
        app,
        playing,
        thumb,
        position_ms,
        duration_ms,
        timeline_updated_ms,
        can_seek,
    }
}

/// Spawns a dedicated WinRT MTA worker thread driven strictly by SMTC events (0% idle CPU).
pub fn spawn_media_monitor(app: AppHandle, state: Arc<SharedState>) {
    let (tx, rx) = mpsc::channel::<MediaThreadMsg>();
    {
        let mut guard = state.media_tx.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(tx.clone());
    }

    std::thread::Builder::new()
        .name("media-monitor".to_string())
        .spawn(move || {
            let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };

            let Ok(manager_op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            else {
                return;
            };
            let Ok(manager) = manager_op.join() else {
                return;
            };

            let tx_curr = tx.clone();
            let _curr_token = manager.CurrentSessionChanged(&TypedEventHandler::new(
                move |_: Ref<'_, _>, _: Ref<'_, _>| {
                    let _ = tx_curr.send(MediaThreadMsg::RefreshAll);
                    Ok(())
                },
            ));

            let mut current_sub: Option<ActiveSessionSub> = None;
            let mut cached_props = CachedMediaProps::default();
            let mut last_emitted: Option<MediaState> = None;

            let mut refresh = |sub: &mut Option<ActiveSessionSub>, refresh_props: bool| {
                let maybe_session = manager.GetCurrentSession().ok();
                match maybe_session {
                    Some(session) => {
                        let same_session = sub
                            .as_ref()
                            .and_then(|s| {
                                let a = s.session.SourceAppUserModelId().ok()?.to_string_lossy();
                                let b = session.SourceAppUserModelId().ok()?.to_string_lossy();
                                Some(a == b)
                            })
                            .unwrap_or(false);

                        if !same_session {
                            if let Some(old) = sub.take() {
                                old.revoke();
                            }
                            cached_props = CachedMediaProps::default();
                            *sub = attach_session_handlers(&session, &tx);
                        }

                        let next = read_session_state(
                            &session,
                            refresh_props || !same_session,
                            &mut cached_props,
                        );
                        let changed = last_emitted
                            .as_ref()
                            .map(|prev| media_state_meaningfully_changed(prev, &next))
                            .unwrap_or(true);
                        if changed {
                            {
                                let mut guard =
                                    state.media.lock().unwrap_or_else(|e| e.into_inner());
                                *guard = next.clone();
                            }
                            let _ = app.emit("media://update", &next);
                            last_emitted = Some(next);
                        }
                    }
                    None => {
                        if let Some(old) = sub.take() {
                            old.revoke();
                        }
                        cached_props = CachedMediaProps::default();
                        let empty = MediaState::default();
                        if last_emitted.as_ref() != Some(&empty) {
                            {
                                let mut guard =
                                    state.media.lock().unwrap_or_else(|e| e.into_inner());
                                *guard = empty.clone();
                            }
                            let _ = app.emit("media://update", &empty);
                            last_emitted = Some(empty);
                        }
                    }
                }
            };

            refresh(&mut current_sub, true);

            while let Ok(msg) = rx.recv() {
                match msg {
                    MediaThreadMsg::RefreshAll | MediaThreadMsg::RefreshPlayback => {
                        let mut full = matches!(msg, MediaThreadMsg::RefreshAll);
                        // Coalesce bursty SMTC events into a single refresh.
                        while let Ok(extra) = rx.try_recv() {
                            match extra {
                                MediaThreadMsg::Command(cmd) => {
                                    if let Some(s) = current_sub.as_ref() {
                                        run_session_command(&s.session, &cmd);
                                    }
                                }
                                MediaThreadMsg::Seek(pos_ms) => {
                                    if let Some(s) = current_sub.as_ref() {
                                        run_session_seek(&s.session, pos_ms);
                                    }
                                }
                                MediaThreadMsg::RefreshAll => {
                                    full = true;
                                }
                                MediaThreadMsg::RefreshPlayback => {}
                            }
                        }
                        refresh(&mut current_sub, full);
                    }
                    MediaThreadMsg::Command(cmd) => {
                        if let Some(s) = current_sub.as_ref() {
                            run_session_command(&s.session, &cmd);
                        } else if let Ok(s) = manager.GetCurrentSession() {
                            run_session_command(&s, &cmd);
                        }
                    }
                    MediaThreadMsg::Seek(pos_ms) => {
                        if let Some(s) = current_sub.as_ref() {
                            run_session_seek(&s.session, pos_ms);
                        } else if let Ok(s) = manager.GetCurrentSession() {
                            run_session_seek(&s, pos_ms);
                        }
                        refresh(&mut current_sub, false);
                    }
                }
            }
        })
        .expect("failed to spawn media monitor thread");
}

fn run_session_command(session: &GlobalSystemMediaTransportControlsSession, cmd: &str) {
    match cmd {
        "toggle" => {
            if let Ok(op) = session.TryTogglePlayPauseAsync() {
                let _ = op.join();
            }
        }
        "next" => {
            if let Ok(op) = session.TrySkipNextAsync() {
                let _ = op.join();
            }
        }
        "prev" => {
            if let Ok(op) = session.TrySkipPreviousAsync() {
                let _ = op.join();
            }
        }
        _ => {}
    }
}

fn run_session_seek(session: &GlobalSystemMediaTransportControlsSession, position_ms: u64) {
    let Ok(tl) = session.GetTimelineProperties() else {
        return;
    };
    let start_ticks = tl.StartTime().map(|ts| ts.Duration).unwrap_or(0);
    let end_ticks = tl.EndTime().map(|ts| ts.Duration).unwrap_or(0);
    let Some(target_ticks) = compute_seek_ticks(start_ticks, end_ticks, position_ms) else {
        return;
    };
    if let Ok(op) = session.TryChangePlaybackPositionAsync(target_ticks) {
        let _ = op.join();
    }
}

pub fn send_media_command(state: &SharedState, cmd: String) {
    if let Some(tx) = state
        .media_tx
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        let _ = tx.send(MediaThreadMsg::Command(cmd));
    }
}

pub fn send_media_seek(state: &SharedState, position_ms: u64) {
    if let Some(tx) = state
        .media_tx
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        let _ = tx.send(MediaThreadMsg::Seek(position_ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_ticks_and_filetime_to_ms() {
        assert_eq!(ticks_to_ms(-50_000), 0);
        assert_eq!(ticks_to_ms(0), 0);
        assert_eq!(ticks_to_ms(12_340_000), 1_234);

        let unix_ms = 1_700_000_000_000u64;
        let filetime = FILETIME_UNIX_EPOCH_TICKS + (unix_ms as i64) * TICKS_PER_MS;
        assert_eq!(filetime_ticks_to_unix_ms(filetime), Some(unix_ms));
        assert_eq!(filetime_ticks_to_unix_ms(0), None);
    }

    #[test]
    fn normalizes_timeline_and_clamps_position() {
        let now = 1_700_000_000_000u64;
        let updated_ft = FILETIME_UNIX_EPOCH_TICKS + ((now - 2_000) as i64) * TICKS_PER_MS;
        let (pos, dur, upd) =
            normalize_timeline(10_000_000, 210_000_000, 250_000_000, updated_ft, now);
        assert_eq!(dur, 20_000);
        assert_eq!(pos, 20_000);
        assert_eq!(upd, now - 2_000);

        let (pos_fallback, dur_fallback, upd_fallback) =
            normalize_timeline(0, 600_000_000, 150_000_000, 0, now);
        assert_eq!(dur_fallback, 60_000);
        assert_eq!(pos_fallback, 15_000);
        assert_eq!(upd_fallback, now);
    }

    #[test]
    fn ignores_minor_playback_drift_but_emits_seeks() {
        let base = MediaState {
            active: true,
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            app: "Spotify".to_string(),
            playing: true,
            thumb: None,
            position_ms: 10_000,
            duration_ms: 180_000,
            timeline_updated_ms: 1_000_000,
            can_seek: true,
        };

        let small_drift = MediaState {
            position_ms: 11_800,
            timeline_updated_ms: 1_002_000,
            ..base.clone()
        };
        assert!(!media_state_meaningfully_changed(&base, &small_drift));

        let seek_jump = MediaState {
            position_ms: 35_000,
            timeline_updated_ms: 1_002_000,
            ..base.clone()
        };
        assert!(media_state_meaningfully_changed(&base, &seek_jump));

        let paused_change = MediaState {
            playing: false,
            ..base.clone()
        };
        let paused_moved = MediaState {
            position_ms: 10_500,
            ..paused_change.clone()
        };
        assert!(media_state_meaningfully_changed(
            &paused_change,
            &paused_moved
        ));
    }

    #[test]
    fn computes_safe_clamped_seek_ticks() {
        assert_eq!(
            compute_seek_ticks(10_000_000, 210_000_000, 5_000),
            Some(60_000_000)
        );
        assert_eq!(
            compute_seek_ticks(10_000_000, 210_000_000, 99_999),
            Some(210_000_000)
        );
        assert_eq!(
            compute_seek_ticks(0, 600_000_000, u64::MAX),
            Some(600_000_000)
        );
        assert_eq!(compute_seek_ticks(10_000_000, 10_000_000, 1_000), None);
        assert_eq!(compute_seek_ticks(20_000_000, 10_000_000, 1_000), None);
    }
}
