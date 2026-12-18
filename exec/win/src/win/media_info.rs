//! What is playing, through the System Media Transport Controls.

use serde_json::{json, Value};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

pub fn now_playing() -> Option<Value> {
    let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok()?.join().ok()?;
    let session = mgr.GetCurrentSession().ok()?;
    let status = session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()?;
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let state = match status {
        Status::Playing => "playing",
        Status::Paused => "paused",
        Status::Stopped => "stopped",
        Status::Opened => "opened",
        Status::Changing => "changing",
        _ => "unknown",
    };
    Some(json!({
        "app": session.SourceAppUserModelId().map(|s| s.to_string()).unwrap_or_default(),
        "title": props.Title().map(|s| s.to_string()).unwrap_or_default(),
        "artist": props.Artist().map(|s| s.to_string()).unwrap_or_default(),
        "state": state,
    }))
}
