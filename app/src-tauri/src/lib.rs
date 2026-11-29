//! The Tauri shell of Siderea Show: thin commands over [`show_session::Session`], which holds all state and logic. A command
//! translates its arguments, calls the session and packs the result. Names, arguments and shapes are the contract with the
//! Vue frontend (`app/src`), documented in `docs/ipc.md`.

mod dto;
mod menu;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dto::{
    DocumentDto, PixelDto, StretchDto, ViewRequestDto, document_dto, parse_stretch_mode,
    stretch_dto,
};
use serde::{Serialize, Serializer};
use show_session::{Loaded, Session, SessionError};
use tauri::{State, ipc::Response};

/// The error of a command: the text the window shows. It reaches the frontend as a plain string.
pub(crate) struct CommandError(String);

impl From<SessionError> for CommandError {
    fn from(error: SessionError) -> Self {
        Self(error.to_string())
    }
}

impl From<String> for CommandError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl Serialize for CommandError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

pub(crate) type CommandResult<T> = Result<T, CommandError>;

/// What `render_view` rejects with when a newer request has arrived meanwhile; the frontend ignores it.
const SUPERSEDED: &str = "superseded";

/// Everything the commands share.
#[derive(Default)]
struct AppState {
    session: Mutex<Session>,
    /// The id of the newest `render_view` request; older ones give up before they render.
    newest_render: AtomicU64,
}

impl AppState {
    /// A panic in one command must not lock the window out of every later one.
    fn session(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

type Shared<'a> = State<'a, Arc<AppState>>;

/// Runs slow work off the async runtime so the window stays responsive.
async fn blocking<T, F>(work: F) -> CommandResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> CommandResult<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| CommandError(format!("The background task failed: {e}")))?
}

fn current_document(session: &Session) -> CommandResult<DocumentDto> {
    let loaded = session.current().ok_or(SessionError::NotOpen)?;
    let stretch = session.stretch().ok_or(SessionError::NotOpen)?;
    Ok(document_dto(loaded, &stretch))
}

/// Opens a file and shows its first image. The previous image stays open when this fails.
#[tauri::command]
async fn open_path(path: String, state: Shared<'_>) -> CommandResult<DocumentDto> {
    let state = Arc::clone(state.inner());
    blocking(move || {
        // Decoding happens off the lock; the lock is held only for the swap.
        let loaded = Loaded::load(&PathBuf::from(path))?;
        let mut session = state.session();
        session.install(loaded);
        current_document(&session)
    })
    .await
}

/// Switches to another image HDU or to another plane of a cube.
#[tauri::command]
async fn select_hdu(hdu: usize, plane: usize, state: Shared<'_>) -> CommandResult<DocumentDto> {
    let state = Arc::clone(state.inner());
    blocking(move || {
        let next = {
            let session = state.session();
            session
                .current()
                .ok_or(SessionError::NotOpen)?
                .select(hdu, plane)
        }?;
        let mut session = state.session();
        session.install(next);
        current_document(&session)
    })
    .await
}

/// The visible part of the image as raw RGBA bytes (`outW * outH * 4`, top row first), no header and no JSON.
#[tauri::command]
async fn render_view(request: ViewRequestDto, state: Shared<'_>) -> CommandResult<Response> {
    let state = Arc::clone(state.inner());
    let id = request.request_id;
    state.newest_render.fetch_max(id, Ordering::SeqCst);
    let view = request.to_request()?;
    blocking(move || {
        if state.newest_render.load(Ordering::SeqCst) > id {
            return Err(SUPERSEDED.to_owned().into());
        }
        let session = state.session();
        // Waiting for the lock may have taken a while (an open swaps images under it).
        if state.newest_render.load(Ordering::SeqCst) > id {
            return Err(SUPERSEDED.to_owned().into());
        }
        Ok(Response::new(session.render(&view)?))
    })
    .await
}

/// The values of the pixel at an image position, or `null` outside the image.
#[tauri::command]
fn pixel_at(x: f64, y: f64, state: Shared<'_>) -> Option<PixelDto> {
    state.session().pixel_at(x, y).map(PixelDto::from)
}

#[tauri::command]
fn get_stretch(state: Shared<'_>) -> Option<StretchDto> {
    state.session().stretch().map(|p| stretch_dto(&p))
}

/// Switches the stretch mode (`autoStf`, `linear`, `asinh`, `log`) and returns the new parameters.
#[tauri::command]
async fn set_stretch_mode(mode: String, state: Shared<'_>) -> CommandResult<StretchDto> {
    let state = Arc::clone(state.inner());
    let mode = parse_stretch_mode(&mode)?;
    blocking(move || {
        let mut session = state.session();
        session.set_stretch_mode(mode)?;
        let params = session.stretch().ok_or(SessionError::NotOpen)?;
        Ok(stretch_dto(&params))
    })
    .await
}

/// Files the system asked the app to open. Always empty until SIDSHOW-16 (Open With) fills the queue.
#[tauri::command]
fn take_opened_files() -> Vec<String> {
    Vec::new()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // The Mac has a menu bar; Windows and Linux keep the window without one.
            if cfg!(target_os = "macos") {
                menu::install(app)?;
            }
            Ok(())
        })
        .manage(Arc::new(AppState::default()))
        .invoke_handler(tauri::generate_handler![
            open_path,
            select_hdu,
            render_view,
            pixel_at,
            get_stretch,
            set_stretch_mode,
            take_opened_files,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
