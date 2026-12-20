//! JSON-over-C-ABI adapter (DECISION #32 step 2): the binding surface
//! between the frozen Rust facade and any host (Compose/JNA today,
//! Tauri or another stack tomorrow). Exactly five exports:
//!
//! - `infi_g_open(config_json)` → opaque handle (never null; a failed
//!   open yields a handle whose `infi_g_call` reports the error)
//! - `infi_g_call(handle, request_json)` → JSON string (caller frees
//!   with `infi_g_free_string`): request is `{"cmd": "...", "args": {}}`,
//!   response is `{"ok": true, "result": ...}` or
//!   `{"ok": false, "error": "..."}`. Commands mirror `Core` methods;
//!   payloads are `Core`'s own serde forms, so fixture JSON cannot
//!   drift from the Rust types.
//! - `infi_g_poll(handle)` → JSON array of events (same string rule)
//! - `infi_g_free_string(ptr)` → releases a call/poll string
//! - `infi_g_close(handle)` → closes the core and frees the handle
//!
//! Every export catches panics at the ABI boundary. The spike-era
//! `infi_g_version` export is gone (clean break, DECISION #32); the
//! version is the `core_version` command.

use std::any::Any;
use std::ffi::{c_char, CStr, CString};
use std::future::Future;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use serde::Serialize;
use serde_json::{json, Value};

use crate::error::AppError;
use crate::facade::{Core, CoreConfig};
use crate::playback::presets::AudioPreset;

/// Opaque host handle. Constructed only by `infi_g_open`, released
/// only by `infi_g_close`.
#[repr(C)]
pub struct FfiCore {
    core: Option<Arc<Core>>,
    open_error: Option<String>,
}

fn panic_text(payload: Box<dyn Any + Send>) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown panic at ABI boundary".to_owned()
    }
}

fn read_c_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: host guarantees a NUL-terminated string for the call.
    let text = unsafe { CStr::from_ptr(ptr) };
    Some(text.to_string_lossy().into_owned())
}

fn string_to_c(text: String) -> *mut c_char {
    // JSON text never contains a raw interior NUL (escapes only).
    CString::new(text)
        .unwrap_or_else(|_| CString::new("{}").expect("static json"))
        .into_raw()
}

fn error_string(error: String) -> String {
    json!({ "ok": false, "error": error }).to_string()
}

fn arg<'a>(args: &'a Value, key: &str) -> Result<&'a Value, String> {
    args.get(key)
        .ok_or_else(|| format!("missing arg: {key}"))
}

fn arg_string(args: &Value, key: &str) -> Result<String, String> {
    arg(args, key)?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("arg {key} must be a string"))
}

fn arg_typed<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Result<T, String> {
    serde_json::from_value(arg(args, key)?.clone())
        .map_err(|error| format!("arg {key} invalid: {error}"))
}

fn run_async<T: Serialize + Send + 'static>(
    core: &Arc<Core>,
    future: impl Future<Output = Result<T, AppError>> + Send + 'static,
) -> Result<Value, String> {
    let value = core.block_on(future).map_err(|error| error.to_string())?;
    serde_json::to_value(value).map_err(|error| format!("serialize failed: {error}"))
}

/// Dispatch one JSON command against an open core. Async `Core`
/// methods run through `Core::block_on` on a cloned `Arc<Core>` so
/// the returned future is `'static`; this function is only called
/// from foreign threads by the ABI entry point.
fn dispatch(core: Arc<Core>, cmd: &str, args: &Value) -> Result<Value, String> {
    match cmd {
        "core_version" => Ok(json!(crate::APP_VERSION)),
        // ---------------------------------------------------------- player (sync)
        "player_load" => {
            core.player_load(&arg_string(args, "track_id")?, &arg_string(args, "url")?);
            Ok(Value::Null)
        }
        "player_load_file" => {
            let track_id = arg_string(args, "track_id")?;
            let path = arg_string(args, "path")?;
            core.player_load_local(&track_id, &path)
                .map_err(|error| error.to_string())?;
            Ok(Value::Null)
        }
        "player_play" => {
            core.player_play();
            Ok(Value::Null)
        }
        "player_pause" => {
            core.player_pause();
            Ok(Value::Null)
        }
        "player_seek" => {
            let position_ms = arg(args, "position_ms")?
                .as_u64()
                .ok_or("arg position_ms must be a non-negative integer")?;
            core.player_seek(position_ms);
            Ok(Value::Null)
        }
        "player_stop" => {
            core.player_stop();
            Ok(Value::Null)
        }
        "player_set_volume" => {
            let volume = arg(args, "volume")?
                .as_f64()
                .ok_or("arg volume must be a number")? as f32;
            core.player_set_volume(volume);
            Ok(Value::Null)
        }
        "player_set_preset" => {
            let preset: AudioPreset = arg_typed(args, "preset")?;
            let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
            Ok(serde_json::to_value(core.player_set_preset(preset, force))
                .map_err(|error| error.to_string())?)
        }
        "player_current_preset" => Ok(serde_json::to_value(core.player_current_preset())
            .map_err(|error| error.to_string())?),
        "player_set_audio" => {
            let settings: crate::playback::presets::AudioSettings = arg_typed(args, "settings")?;
            core.player_set_audio_settings(settings);
            Ok(Value::Null)
        }
        "player_position_ms" => Ok(json!(core.player_position_ms())),
        "player_state" => Ok(serde_json::to_value(core.player_state())
            .map_err(|error| error.to_string())?),
        // ---------------------------------------------------------- resolve (async)
        "resolve_url" => {
            let runner = Arc::clone(&core);
            let track_id = arg_string(args, "track_id")?;
            run_async(&runner, async move { core.resolve_url(&track_id).await })
        }
        "resolve_and_load" => {
            let runner = Arc::clone(&core);
            let track_id = arg_string(args, "track_id")?;
            run_async(&runner, async move { core.resolve_and_load(&track_id).await })
        }
        // ---------------------------------------------------------- queue (async writes)
        "queue_replace" => {
            let runner = Arc::clone(&core);
            let items = arg_typed(args, "items")?;
            let start = arg(args, "start")?
                .as_u64()
                .ok_or("arg start must be a non-negative integer")? as usize;
            run_async(&runner, async move { core.queue_replace(items, start).await })
        }
        "queue_next" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.queue_next().await })
        }
        "queue_previous" => {
            let runner = Arc::clone(&core);
            let position_ms = arg(args, "position_ms")?
                .as_u64()
                .ok_or("arg position_ms must be a non-negative integer")?;
            run_async(&runner, async move { core.queue_previous(position_ms).await })
        }
        "queue_ended" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.queue_ended().await })
        }
        "queue_current" => Ok(serde_json::to_value(core.queue_current())
            .map_err(|error| error.to_string())?),
        "queue_items" => Ok(serde_json::to_value(core.queue_items())
            .map_err(|error| error.to_string())?),
        // ---------------------------------------------------------- search / browse
        "search_songs" => {
            let runner = Arc::clone(&core);
            let query = arg_string(args, "query")?;
            run_async(&runner, async move { core.search_songs(&query).await })
        }
        "search_all" => {
            let runner = Arc::clone(&core);
            let query = arg_string(args, "query")?;
            run_async(&runner, async move { core.search_all(&query).await })
        }
        "search_suggestions" => {
            let runner = Arc::clone(&core);
            let query = arg_string(args, "query")?;
            run_async(&runner, async move { core.search_suggestions(&query).await })
        }
        "search_local" => {
            let runner = Arc::clone(&core);
            let query = arg_string(args, "query")?;
            run_async(&runner, async move { core.search_local(&query).await })
        }
        "browse_feed" => {
            let runner = Arc::clone(&core);
            let kind = arg_typed(args, "kind")?;
            run_async(&runner, async move { core.browse_feed(kind).await })
        }
        "browse_set_region" => {
            let runner = Arc::clone(&core);
            let region = args.get("region").and_then(Value::as_str).map(str::to_owned);
            run_async(&runner, async move { core.browse_set_region(region.as_deref()).await })
        }
        "browse_album" => {
            let runner = Arc::clone(&core);
            let browse_id = arg_string(args, "browse_id")?;
            run_async(&runner, async move { core.browse_album(&browse_id).await })
        }
        "browse_artist" => {
            let runner = Arc::clone(&core);
            let browse_id = arg_string(args, "browse_id")?;
            run_async(&runner, async move { core.browse_artist(&browse_id).await })
        }
        "browse_playlist" => {
            let runner = Arc::clone(&core);
            let browse_id = arg_string(args, "browse_id")?;
            run_async(&runner, async move { core.browse_playlist(&browse_id).await })
        }
        // ---------------------------------------------------------- lyrics / metadata
        "lyrics_get" => {
            let runner = Arc::clone(&core);
            let query = arg_typed(args, "query")?;
            run_async(&runner, async move { core.lyrics_get(query).await })
        }
        "youtube_import_library" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.youtube_import_library().await })
        }
        "banner_video_frames" => {
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "banner_video_frames: arg 'path' must be a string".to_owned())?
                .to_owned();
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.banner_video_frames(path).await })
        }
        "youtube_auth_status" => Ok(serde_json::to_value(core.youtube_auth_status())
            .map_err(|error| error.to_string())?),
        "youtube_auth_cancel" => {
            core.youtube_auth_cancel();
            Ok(Value::Null)
        }
        "youtube_auth_start" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.youtube_auth_start().await })
        }
        "lyrics_save_custom" => {
            let title = arg_string(args, "title")?;
            let artist = arg_string(args, "artist")?;
            let text = arg_string(args, "text")?;
            core.lyrics_save_custom(&title, &artist, &text)
                .map_err(|error| error.to_string())?;
            Ok(Value::Null)
        }
        "metadata_get" => {
            let runner = Arc::clone(&core);
            let query = arg_typed(args, "query")?;
            run_async(&runner, async move { core.metadata_get(query).await })
        }
        // ---------------------------------------------------------- library
        "library_upsert_track" => {
            let runner = Arc::clone(&core);
            let track = arg_typed(args, "track")?;
            run_async(&runner, async move { core.library_upsert_track(&track).await })
        }
        "library_create_playlist" => {
            let runner = Arc::clone(&core);
            let title = arg_string(args, "title")?;
            let description = args
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_owned);
            run_async(&runner, async move {
                core.library_create_playlist(&title, description.as_deref())
                    .await
            })
        }
        "library_list_playlists" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.library_list_playlists().await })
        }
        "library_playlist_tracks" => {
            let runner = Arc::clone(&core);
            let playlist_id = arg(args, "playlist_id")?
                .as_i64()
                .ok_or("arg playlist_id must be an integer")?;
            run_async(&runner, async move { core.library_playlist_tracks(playlist_id).await })
        }
        "library_add_to_playlist" => {
            let runner = Arc::clone(&core);
            let playlist_id = arg(args, "playlist_id")?
                .as_i64()
                .ok_or("arg playlist_id must be an integer")?;
            let track_id = arg_string(args, "track_id")?;
            run_async(&runner, async move {
                core.library_add_to_playlist(playlist_id, &track_id).await
            })
        }
        "library_set_liked" => {
            let runner = Arc::clone(&core);
            let track_id = arg_string(args, "track_id")?;
            let liked = arg(args, "liked")?
                .as_bool()
                .ok_or("arg liked must be a boolean")?;
            run_async(&runner, async move { core.library_set_liked(&track_id, liked).await })
        }
        "library_list_liked" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.library_list_liked().await })
        }
        "library_recent" => {
            let runner = Arc::clone(&core);
            let limit = arg(args, "limit")?
                .as_u64()
                .ok_or("arg limit must be a non-negative integer")? as u32;
            run_async(&runner, async move { core.library_recent(limit).await })
        }
        "library_record_track_ended" => {
            let runner = Arc::clone(&core);
            let track_id = arg_string(args, "track_id")?;
            let duration_ms = arg(args, "duration_ms")?
                .as_i64()
                .ok_or("arg duration_ms must be an integer")?;
            let completed_ms = args.get("completed_ms").and_then(Value::as_i64);
            let skipped = args.get("skipped").and_then(Value::as_bool).unwrap_or(false);
            run_async(&runner, async move {
                core.library_record_track_ended(&track_id, duration_ms, completed_ms, skipped)
                    .await
            })
        }
        "library_record_play" => {
            let runner = Arc::clone(&core);
            let track_id = arg_string(args, "track_id")?;
            let duration_ms = args.get("duration_ms").and_then(Value::as_i64).unwrap_or(0);
            run_async(&runner, async move {
                core.library_record_play(&track_id, duration_ms).await
            })
        }
        "library_clear_history" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.library_clear_history().await })
        }
        "library_local_tracks" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.library_local_tracks().await })
        }
        "local_inspect_file" => {
            let path = arg_string(args, "path")?;
            let info = core.local_inspect_file(&path).map_err(|error| error.to_string())?;
            serde_json::to_value(info).map_err(|error| error.to_string())
        }
        // ---------------------------------------------------------- downloads / imports
        "downloads_list" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.downloads_list().await })
        }
        "downloads_delete" => {
            let runner = Arc::clone(&core);
            let track_id = arg_string(args, "track_id")?;
            run_async(&runner, async move { core.downloads_delete(&track_id).await })
        }
        "downloads_download" => {
            let runner = Arc::clone(&core);
            let request = arg_typed(args, "request")?;
            run_async(&runner, async move { core.downloads_download(request).await })
        }
        "imports_run" => {
            let runner = Arc::clone(&core);
            let kind = arg_typed(args, "kind")?;
            let credentials = arg_typed(args, "credentials")?;
            let target = arg_typed(args, "target")?;
            let playlist_title = args
                .get("playlist_title")
                .and_then(Value::as_str)
                .map(str::to_owned);
            run_async(&runner, async move {
                core.imports_run(kind, credentials, target, playlist_title)
                    .await
            })
        }
        "scrobble_listenbrainz_drain" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.scrobble_listenbrainz_drain().await })
        }
        "search_albums" => {
            let runner = Arc::clone(&core);
            let query = arg_string(args, "query")?;
            run_async(&runner, async move { core.search_albums(&query).await })
        }
        "search_artists" => {
            let runner = Arc::clone(&core);
            let query = arg_string(args, "query")?;
            run_async(&runner, async move { core.search_artists(&query).await })
        }
        "search_playlists" => {
            let runner = Arc::clone(&core);
            let query = arg_string(args, "query")?;
            run_async(&runner, async move { core.search_playlists(&query).await })
        }
        "library_update_playlist" => {
            let runner = Arc::clone(&core);
            let playlist_id = arg(args, "playlist_id")?
                .as_i64()
                .ok_or("arg playlist_id must be an integer")?;
            let title = arg_string(args, "title")?;
            let description = args
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_owned);
            run_async(&runner, async move {
                core.library_update_playlist(playlist_id, &title, description.as_deref())
                    .await
            })
        }
        "library_delete_playlist" => {
            let runner = Arc::clone(&core);
            let playlist_id = arg(args, "playlist_id")?
                .as_i64()
                .ok_or("arg playlist_id must be an integer")?;
            run_async(&runner, async move { core.library_delete_playlist(playlist_id).await })
        }
        "library_remove_from_playlist" => {
            let runner = Arc::clone(&core);
            let playlist_id = arg(args, "playlist_id")?
                .as_i64()
                .ok_or("arg playlist_id must be an integer")?;
            let position = arg(args, "position")?
                .as_i64()
                .ok_or("arg position must be an integer")?;
            run_async(&runner, async move {
                core.library_remove_from_playlist(playlist_id, position).await
            })
        }
        "library_is_liked" => {
            let runner = Arc::clone(&core);
            let track_id = arg_string(args, "track_id")?;
            run_async(&runner, async move { core.library_is_liked(&track_id).await })
        }
        "library_list_accounts" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.library_list_accounts().await })
        }
        "logs_export" => {
            let runner = Arc::clone(&core);
            let dest = arg_string(args, "dest")?;
            run_async(&runner, async move {
                core.logs_export(std::path::Path::new(&dest)).await
            })
        }
        "search_more" => {
            let runner = Arc::clone(&core);
            let query = arg_string(args, "query")?;
            let continuation = arg_string(args, "continuation")?;
            run_async(&runner, async move { core.search_more(&query, &continuation).await })
        }
        "search_more_albums" => {
            let runner = Arc::clone(&core);
            let query = arg_string(args, "query")?;
            let continuation = arg_string(args, "continuation")?;
            run_async(&runner, async move { core.search_more_albums(&query, &continuation).await })
        }
        "search_more_artists" => {
            let runner = Arc::clone(&core);
            let query = arg_string(args, "query")?;
            let continuation = arg_string(args, "continuation")?;
            run_async(&runner, async move { core.search_more_artists(&query, &continuation).await })
        }
        "search_more_playlists" => {
            let runner = Arc::clone(&core);
            let query = arg_string(args, "query")?;
            let continuation = arg_string(args, "continuation")?;
            run_async(&runner, async move { core.search_more_playlists(&query, &continuation).await })
        }
        "queue_set_shuffle" => {
            let runner = Arc::clone(&core);
            let on = arg(args, "on")?
                .as_bool()
                .ok_or("arg on must be a boolean")?;
            run_async(&runner, async move { core.queue_set_shuffle(on).await })
        }
        "queue_set_repeat" => {
            let runner = Arc::clone(&core);
            let mode = arg_typed(args, "mode")?;
            run_async(&runner, async move { core.queue_set_repeat(mode).await })
        }
        "queue_push_back" => {
            let runner = Arc::clone(&core);
            let item = arg_typed(args, "item")?;
            run_async(&runner, async move { core.queue_push_back(item).await })
        }
        "queue_clear" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.queue_clear().await })
        }
        "queue_shuffle" => Ok(json!(core.queue_shuffle())),
        "queue_repeat" => Ok(serde_json::to_value(core.queue_repeat())
            .map_err(|error| error.to_string())?),
        "queue_len" => Ok(json!(core.queue_len())),
        "queue_is_empty" => Ok(json!(core.queue_is_empty())),
        "queue_current_index" => Ok(json!(core.queue_current_index())),
        // ---------------------------------------------------------- settings / health
        "settings_snapshot" => Ok(serde_json::to_value(core.settings_snapshot())
            .map_err(|error| error.to_string())?),
        "settings_save" => {
            let runner = Arc::clone(&core);
            let settings = arg_typed(args, "settings")?;
            run_async(&runner, async move { core.settings_save(settings).await })
        }
        "health_run" => {
            let runner = Arc::clone(&core);
            run_async(&runner, async move { core.health_run().await })
        }
        "health_cached" => Ok(serde_json::to_value(core.health_cached())
            .map_err(|error| error.to_string())?),
        // Test-only: proves a panicking command is caught at the ABI
        // boundary (DECISION #32 failure mode 5). Absent in production.
        #[cfg(test)]
        "__test_panic" => panic!("test-induced panic at ABI boundary"),
        _ => Err(format!("unknown command: {cmd}")),
    }
}

/// Open a core from a JSON `CoreConfig`. Never returns null: on
/// failure the handle carries the error and every `infi_g_call`
/// answers `{"ok": false, "error": ...}`.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)] // SAFETY documented per export
pub extern "C" fn infi_g_open(config_json: *const c_char) -> *mut FfiCore {
    let opened = catch_unwind(AssertUnwindSafe(|| {
        let text = read_c_string(config_json)
            .ok_or_else(|| "config_json is null".to_owned())?;
        let config: CoreConfig =
            serde_json::from_str(&text).map_err(|error| format!("bad config_json: {error}"))?;
        Core::open(config)
            .map(|core| FfiCore {
                core: Some(Arc::new(core)),
                open_error: None,
            })
            .map_err(|error| error.to_string())
    }));
    let handle = match opened {
        Ok(Ok(handle)) => handle,
        Ok(Err(error)) => FfiCore {
            core: None,
            open_error: Some(error),
        },
        Err(payload) => FfiCore {
            core: None,
            open_error: Some(format!("panic during open: {}", panic_text(payload))),
        },
    };
    Box::into_raw(Box::new(handle))
}

/// Run one JSON command. Returns an owned JSON string; free it with
/// `infi_g_free_string`. A null handle yields an error string.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)] // SAFETY documented per export
pub extern "C" fn infi_g_call(
    handle: *mut FfiCore,
    request_json: *const c_char,
) -> *mut c_char {
    if handle.is_null() {
        return string_to_c(error_string("infi_g_call: null core handle".to_owned()));
    }
    // SAFETY: handle comes from infi_g_open and is owned by the host
    // until infi_g_close; calls are serialized by the host.
    let handle_ref = unsafe { &*handle };
    let Some(core) = &handle_ref.core else {
        let error = handle_ref
            .open_error
            .clone()
            .unwrap_or_else(|| "core failed to open".to_owned());
        return string_to_c(error_string(format!("open failed: {error}")));
    };
    let answered = catch_unwind(AssertUnwindSafe(|| {
        let text = read_c_string(request_json)
            .ok_or_else(|| "request_json is null".to_owned())?;
        let request: Value =
            serde_json::from_str(&text).map_err(|error| format!("bad request_json: {error}"))?;
        let cmd = request
            .get("cmd")
            .and_then(Value::as_str)
            .ok_or_else(|| "request missing string cmd".to_owned())?
            .to_owned();
        let args = request.get("args").cloned().unwrap_or_else(|| json!({}));
        if !args.is_object() {
            return Err("request args must be a JSON object".to_owned());
        }
        dispatch(Arc::clone(core), &cmd, &args)
    }));
    let text = match answered {
        Ok(Ok(value)) => json!({ "ok": true, "result": value }).to_string(),
        Ok(Err(error)) => error_string(error),
        Err(payload) => error_string(format!("panic at ABI boundary: {}", panic_text(payload))),
    };
    string_to_c(text)
}

/// Drain pending events as a JSON array string (free with
/// `infi_g_free_string`). Null handle yields null.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)] // SAFETY documented per export
pub extern "C" fn infi_g_poll(handle: *mut FfiCore) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: as infi_g_call.
    let handle_ref = unsafe { &*handle };
    let Some(core) = &handle_ref.core else {
        return string_to_c("[]".to_owned());
    };
    let polled = catch_unwind(AssertUnwindSafe(|| core.poll_events()));
    match polled {
        Ok(events) => match serde_json::to_value(&events) {
            Ok(value) => string_to_c(value.to_string()),
            Err(_) => string_to_c("[]".to_owned()),
        },
        Err(_) => string_to_c("[]".to_owned()),
    }
}

/// Free a string returned by `infi_g_call`/`infi_g_poll`. Null-safe.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)] // SAFETY documented per export
pub extern "C" fn infi_g_free_string(ptr: *mut c_char) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: ptr came from string_to_c (CString::into_raw) above.
    drop(unsafe { CString::from_raw(ptr) });
}

/// Close the core and free the handle. Null-safe. The host must not
/// use the handle afterwards.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)] // SAFETY documented per export
pub extern "C" fn infi_g_close(handle: *mut FfiCore) {
    if handle.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: handle came from infi_g_open; ownership returns here.
        let boxed = unsafe { Box::from_raw(handle) };
        if let Some(core) = boxed.core {
            match Arc::try_unwrap(core) {
                Ok(core) => core.close(),
                Err(_) => {
                    // An in-flight call still holds the core; dropping
                    // our reference lets it finish, then the runtime
                    // drops without the graceful flush.
                }
            }
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dirs() -> (std::path::PathBuf, std::path::PathBuf) {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let base = std::env::temp_dir().join(format!(
            "infi-g-ffi-{}-{stamp}-{unique}",
            std::process::id()
        ));
        (base.join("data"), base.join("logs"))
    }

    fn open_handle(data_dir: &std::path::Path, log_dir: &std::path::Path) -> *mut FfiCore {
        let config = json!({
            "data_dir": data_dir.to_string_lossy(),
            "log_dir": log_dir.to_string_lossy(),
        })
        .to_string();
        let c_config = CString::new(config).expect("config cstring");
        infi_g_open(c_config.as_ptr())
    }

    fn call_json(handle: *mut FfiCore, request: &Value) -> Value {
        let c_request = CString::new(request.to_string()).expect("request cstring");
        let ptr = infi_g_call(handle, c_request.as_ptr());
        assert!(!ptr.is_null(), "call returned null");
        let text = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
        infi_g_free_string(ptr);
        serde_json::from_str(&text).expect("response is json")
    }

    #[test]
    fn open_call_poll_close_round_trip() {
        let (data_dir, log_dir) = temp_dirs();
        let handle = open_handle(&data_dir, &log_dir);
        assert!(!handle.is_null());

        let version = call_json(handle, &json!({"cmd": "core_version"}));
        assert_eq!(version["ok"], true);
        assert_eq!(version["result"], json!(crate::APP_VERSION));

        let snapshot = call_json(handle, &json!({"cmd": "settings_snapshot"}));
        assert_eq!(snapshot["ok"], true, "snapshot: {snapshot}");
        assert!(snapshot["result"].is_object());

        // Unknown command is an error envelope, not a panic.
        let unknown = call_json(handle, &json!({"cmd": "definitely_not_a_command"}));
        assert_eq!(unknown["ok"], false);
        assert!(
            unknown["error"].as_str().is_some_and(|e| e.contains("unknown command")),
            "unknown: {unknown}"
        );

        // Missing arg is an error envelope too.
        let missing = call_json(handle, &json!({"cmd": "player_load", "args": {}}));
        assert_eq!(missing["ok"], false);

        // Queue fixture round-trip through JSON only.
        let items = json!([
            {"id": "yt:1", "title": "One", "artist": "A", "duration_ms": 100000},
            {"id": "yt:2", "title": "Two", "artist": "B", "duration_ms": 100000},
        ]);
        let replaced = call_json(
            handle,
            &json!({"cmd": "queue_replace", "args": {"items": items, "start": 0}}),
        );
        assert_eq!(replaced["ok"], true, "queue_replace: {replaced}");
        let current = call_json(handle, &json!({"cmd": "queue_current"}));
        assert_eq!(current["result"]["id"], "yt:1");

        // Poll returns a JSON array (possibly empty).
        let polled_ptr = infi_g_poll(handle);
        assert!(!polled_ptr.is_null());
        let polled_text = unsafe { CStr::from_ptr(polled_ptr) }.to_string_lossy().into_owned();
        infi_g_free_string(polled_ptr);
        let events: Value = serde_json::from_str(&polled_text).expect("poll is json");
        assert!(events.is_array(), "poll not array: {events}");

        infi_g_close(handle);
    }

    #[test]
    fn null_handle_and_free_are_safe() {
        let ptr = infi_g_call(std::ptr::null_mut(), CString::new("{}").unwrap().as_ptr());
        assert!(!ptr.is_null());
        let text = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
        infi_g_free_string(ptr);
        let value: Value = serde_json::from_str(&text).expect("json");
        assert_eq!(value["ok"], false);
        infi_g_free_string(std::ptr::null_mut());
        infi_g_close(std::ptr::null_mut());
        assert!(infi_g_poll(std::ptr::null_mut()).is_null());
    }

    #[test]
    fn failed_open_reports_through_call() {
        let bad = CString::new("{not json").expect("cstring");
        let handle = infi_g_open(bad.as_ptr());
        assert!(!handle.is_null());
        let response = call_json(handle, &json!({"cmd": "core_version"}));
        assert_eq!(response["ok"], false);
        assert!(
            response["error"].as_str().is_some_and(|e| e.contains("open failed")),
            "response: {response}"
        );
        infi_g_close(handle);
    }
    #[test]
    fn panicking_command_returns_error_and_core_survives() {
        let (data_dir, log_dir) = temp_dirs();
        let handle = open_handle(&data_dir, &log_dir);
        assert!(!handle.is_null());
        let panicked = call_json(handle, &json!({"cmd": "__test_panic"}));
        assert_eq!(panicked["ok"], false);
        assert!(
            panicked["error"]
                .as_str()
                .is_some_and(|e| e.contains("panic at ABI boundary")),
            "panicked: {panicked}"
        );
        // The core is still usable after the caught panic.
        let version = call_json(handle, &json!({"cmd": "core_version"}));
        assert_eq!(version["ok"], true);
        infi_g_close(handle);
    }

}
