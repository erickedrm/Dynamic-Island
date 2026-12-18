use crate::window::SharedState;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageReader, Limits};
use serde::Serialize;
use std::io::Cursor;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use windows::core::Ref;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MediaState {
    pub active: bool,
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    pub thumb: Option<String>,
}

pub enum MediaThreadMsg {
    Refresh,
    Command(String),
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
}

impl ActiveSessionSub {
    fn revoke(&self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.props_token);
        let _ = self.session.RemovePlaybackInfoChanged(self.playback_token);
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
                let _ = tx_props.send(MediaThreadMsg::Refresh);
                Ok(())
            },
        ))
        .ok()?;

    let tx_play = tx.clone();
    let playback_token = session
        .PlaybackInfoChanged(&TypedEventHandler::new(
            move |_: Ref<'_, _>, _: Ref<'_, _>| {
                let _ = tx_play.send(MediaThreadMsg::Refresh);
                Ok(())
            },
        ))
        .ok()?;

    Some(ActiveSessionSub {
        session: session.clone(),
        props_token,
        playback_token,
    })
}

fn read_session_state(
    session: &GlobalSystemMediaTransportControlsSession,
    cached_key: &mut (String, String),
    cached_thumb: &mut Option<String>,
) -> MediaState {
    let app = session
        .SourceAppUserModelId()
        .map(|s| normalize_app_name(&s.to_string_lossy()))
        .unwrap_or_else(|_| "Media".to_string());

    let playing = session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .map(|status| status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let props = session
        .TryGetMediaPropertiesAsync()
        .ok()
        .and_then(|op| op.join().ok());

    let (title, artist, thumb) = if let Some(p) = props {
        let title = p.Title().map(|s| s.to_string_lossy()).unwrap_or_default();
        let artist = p.Artist().map(|s| s.to_string_lossy()).unwrap_or_default();

        let key = (title.clone(), artist.clone());
        let thumb = if key == *cached_key {
            cached_thumb.clone()
        } else {
            let new_thumb = if title.is_empty() && artist.is_empty() {
                None
            } else {
                read_thumbnail_data_url(&p)
            };
            *cached_key = key;
            *cached_thumb = new_thumb.clone();
            new_thumb
        };
        (title, artist, thumb)
    } else {
        (String::new(), String::new(), None)
    };

    let active = !title.is_empty() || playing;

    MediaState {
        active,
        title,
        artist,
        app,
        playing,
        thumb,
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
                    let _ = tx_curr.send(MediaThreadMsg::Refresh);
                    Ok(())
                },
            ));

            let mut current_sub: Option<ActiveSessionSub> = None;
            let mut cached_key = (String::new(), String::new());
            let mut cached_thumb: Option<String> = None;
            let mut last_emitted: Option<MediaState> = None;

            let mut refresh = |sub: &mut Option<ActiveSessionSub>| {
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
                            *sub = attach_session_handlers(&session, &tx);
                        }

                        let next = read_session_state(&session, &mut cached_key, &mut cached_thumb);
                        if last_emitted.as_ref() != Some(&next) {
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
                        cached_key = (String::new(), String::new());
                        cached_thumb = None;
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

            refresh(&mut current_sub);

            while let Ok(msg) = rx.recv() {
                match msg {
                    MediaThreadMsg::Refresh => {
                        // Coalesce bursty SMTC events into a single refresh.
                        while let Ok(extra) = rx.try_recv() {
                            if let MediaThreadMsg::Command(cmd) = extra {
                                if let Some(s) = current_sub.as_ref() {
                                    run_session_command(&s.session, &cmd);
                                }
                            }
                        }
                        refresh(&mut current_sub);
                    }
                    MediaThreadMsg::Command(cmd) => {
                        if let Some(s) = current_sub.as_ref() {
                            run_session_command(&s.session, &cmd);
                        } else if let Ok(s) = manager.GetCurrentSession() {
                            run_session_command(&s, &cmd);
                        }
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
