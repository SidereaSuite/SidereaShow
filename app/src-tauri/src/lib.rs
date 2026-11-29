//! The Tauri shell of Siderea Show: thin commands over [`show_session::Session`], which holds all state and logic. A command
//! translates its arguments, calls the session and packs the result. Names, arguments and shapes are the contract with the
//! Vue frontend (`app/src`), documented in `docs/ipc.md`.

mod dto;
mod latest;
mod menu;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dto::{
    DocumentDto, PixelDto, StretchDto, ViewRequestDto, document_dto, parse_stretch_mode,
    stretch_dto,
};
use latest::Latest;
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

/// What a request rejects with when a newer one has arrived meanwhile; the frontend ignores it.
const SUPERSEDED: &str = "superseded";

/// Everything the commands share.
///
/// The session sits behind a mutex that is held only for a pointer swap or a pointer clone (`Session::install`,
/// `Session::snapshot`). Decoding, rendering, the stretch tables and the pixel read-out all work on a snapshot outside the lock, so no
/// command waits behind another one and none blocks the main thread.
///
/// Panics: the release profile aborts on panic (as in Siderea Planets), so a panic in a reader or in the renderer ends the app. The
/// readers return errors for malformed input, and no command path of this crate unwraps; the poison handling below only matters in
/// debug builds.
#[derive(Default)]
struct AppState {
    session: Mutex<Session>,
    /// The newest `render_view`; older ones give up before they render.
    renders: Latest,
    /// The newest `open_path` or `select_hdu`; an older one is not installed (and not decoded when it has not started yet).
    loads: Latest,
}

impl AppState {
    fn session(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn snapshot(&self) -> Option<Arc<Loaded>> {
        self.session().snapshot()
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

fn superseded() -> CommandError {
    CommandError(SUPERSEDED.to_owned())
}

fn document(loaded: &Loaded) -> DocumentDto {
    document_dto(loaded, &loaded.stretch())
}

/// Decodes with `decode` and installs the result unless a newer open or select has been requested meanwhile.
fn load_and_install(
    state: &AppState,
    epoch: u64,
    id: u64,
    decode: impl FnOnce() -> Result<Loaded, SessionError>,
) -> CommandResult<DocumentDto> {
    if state.loads.is_superseded(epoch, id) {
        return Err(superseded());
    }
    let loaded = decode()?;
    let mut session = state.session();
    // The check and the install happen under the same lock that the newer request would install under.
    if state.loads.is_superseded(epoch, id) {
        return Err(superseded());
    }
    session.install(loaded);
    Ok(session
        .snapshot()
        .as_deref()
        .map(document)
        .ok_or(SessionError::NotOpen)?)
}

/// Opens a file and shows its first image. The previous image stays open when this fails or is superseded.
#[tauri::command]
async fn open_path(
    path: String,
    epoch: u64,
    request_id: u64,
    state: Shared<'_>,
) -> CommandResult<DocumentDto> {
    let state = Arc::clone(state.inner());
    state.loads.register(epoch, request_id);
    blocking(move || {
        load_and_install(&state, epoch, request_id, || {
            Loaded::load(&PathBuf::from(path))
        })
    })
    .await
}

/// Switches to another image HDU or to another plane of a cube.
#[tauri::command]
async fn select_hdu(
    hdu: usize,
    plane: usize,
    epoch: u64,
    request_id: u64,
    state: Shared<'_>,
) -> CommandResult<DocumentDto> {
    let state = Arc::clone(state.inner());
    state.loads.register(epoch, request_id);
    blocking(move || {
        let base = state.snapshot().ok_or(SessionError::NotOpen)?;
        load_and_install(&state, epoch, request_id, || base.select(hdu, plane))
    })
    .await
}

/// The visible part of the image as raw RGBA bytes (`outW * outH * 4`, top row first), no header and no JSON.
#[tauri::command]
async fn render_view(request: ViewRequestDto, state: Shared<'_>) -> CommandResult<Response> {
    let state = Arc::clone(state.inner());
    let (epoch, id) = (request.epoch, request.request_id);
    state.renders.register(epoch, id);
    let view = request.to_request()?;
    blocking(move || {
        if state.renders.is_superseded(epoch, id) {
            return Err(superseded());
        }
        let loaded = state.snapshot().ok_or(SessionError::NotOpen)?;
        Ok(Response::new(loaded.render(&view)?))
    })
    .await
}

/// The values of the pixel at an image position, or `null` outside the image.
#[tauri::command]
async fn pixel_at(x: f64, y: f64, state: Shared<'_>) -> CommandResult<Option<PixelDto>> {
    Ok(state
        .snapshot()
        .and_then(|l| l.pixel_at(x, y))
        .map(PixelDto::from))
}

#[tauri::command]
async fn get_stretch(state: Shared<'_>) -> CommandResult<Option<StretchDto>> {
    Ok(state.snapshot().map(|l| stretch_dto(&l.stretch())))
}

/// Switches the stretch mode (`autoStf`, `linear`, `asinh`, `log`) and returns the new parameters. The tables are built from a
/// snapshot outside the lock; if another image was installed meanwhile, the result is dropped.
#[tauri::command]
async fn set_stretch_mode(mode: String, state: Shared<'_>) -> CommandResult<StretchDto> {
    let state = Arc::clone(state.inner());
    let mode = parse_stretch_mode(&mode)?;
    blocking(move || {
        let base = state.snapshot().ok_or(SessionError::NotOpen)?;
        let next = base.with_stretch_mode(mode);
        let params = next.stretch();
        if state.session().replace_if_current(&base, next) {
            Ok(stretch_dto(&params))
        } else {
            Err(superseded())
        }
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
