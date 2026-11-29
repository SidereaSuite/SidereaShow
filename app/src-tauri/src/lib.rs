//! The Tauri shell of Siderea Show: thin commands over [`show_session::Session`], which holds all state and logic. A command
//! translates its arguments, calls the session and packs the result. Names, arguments and shapes are the contract with the
//! Vue frontend (`app/src`), documented in `docs/ipc.md`.

mod dto;
mod latest;
mod menu;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dto::{
    DocumentDto, FolderDto, PixelDto, StretchDto, ThumbnailReadyDto, ViewRequestDto, document_dto,
    folder_dto, parse_stretch_mode, stretch_dto, thumbnail_bytes,
};
use latest::Latest;
use serde::{Serialize, Serializer};
use show_session::{Library, LibraryConfig, Loaded, Session, SessionError, Settings};
use tauri::{Emitter, Manager, State, ipc::Response};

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
struct AppState {
    session: Mutex<Session>,
    /// The folder list, the cache of decoded images, the prefetch and the thumbnails. Synchronised inside, never held across a decode.
    library: Library,
    settings: Mutex<Settings>,
    /// Where `settings.json` lives (the app config folder); none when the system gave no such folder.
    config_dir: Option<PathBuf>,
    /// The newest `render_view`; older ones give up before they render.
    renders: Latest,
    /// The newest `open_path` or `select_hdu`; an older one is not installed (and not decoded when it has not started yet).
    loads: Latest,
}

impl AppState {
    fn new(config_dir: Option<PathBuf>) -> Self {
        let settings = config_dir
            .as_deref()
            .map(Settings::load)
            .unwrap_or_default();
        Self {
            session: Mutex::default(),
            library: Library::new(LibraryConfig::default()),
            settings: Mutex::new(settings),
            config_dir,
            renders: Latest::default(),
            loads: Latest::default(),
        }
    }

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

/// Shows the result of a load unless a newer open or select has been requested meanwhile. `arrive` runs under the same lock as the
/// install (so only the newest request moves the folder position) and does in-memory work only. A failed load still arrives: the
/// window shows the error, and browsing goes on from that file.
fn install(
    state: &AppState,
    epoch: u64,
    id: u64,
    loaded: Result<Arc<Loaded>, SessionError>,
    arrive: impl FnOnce(&Library),
) -> CommandResult<DocumentDto> {
    let mut session = state.session();
    // The check and the install happen under the same lock that the newer request would install under.
    if state.loads.is_superseded(epoch, id) {
        return Err(superseded());
    }
    arrive(&state.library);
    session.install_shared(loaded?);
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
        if state.loads.is_superseded(epoch, request_id) {
            return Err(superseded());
        }
        let path = PathBuf::from(path);
        // Both the listing and the decode happen outside the lock.
        let listing = Library::scan(&path);
        let loaded = state.library.load(&path);
        install(&state, epoch, request_id, loaded, |library| {
            library.arrive(&path, listing);
        })
    })
    .await
}

/// Opens the file at a position of the folder list (the arrow keys and the filmstrip of SIDSHOW-14). Superseded like `open_path`; a
/// broken file gives its error, and the folder position moves there all the same.
#[tauri::command]
async fn open_index(
    index: usize,
    epoch: u64,
    request_id: u64,
    state: Shared<'_>,
) -> CommandResult<DocumentDto> {
    let state = Arc::clone(state.inner());
    state.loads.register(epoch, request_id);
    blocking(move || {
        if state.loads.is_superseded(epoch, request_id) {
            return Err(superseded());
        }
        let path = state.library.path_at(index).ok_or_else(|| {
            CommandError("There is no file at that position of the folder.".to_owned())
        })?;
        let loaded = state.library.load(&path);
        install(&state, epoch, request_id, loaded, |library| {
            library.arrive(&path, None);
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
        if state.loads.is_superseded(epoch, request_id) {
            return Err(superseded());
        }
        let base = state.snapshot().ok_or(SessionError::NotOpen)?;
        let loaded = state.library.select(&base, hdu, plane);
        install(&state, epoch, request_id, loaded, |_| {})
    })
    .await
}

/// The files of the folder of the open file in natural order, and the position of the current one.
#[tauri::command]
fn folder(state: Shared<'_>) -> FolderDto {
    folder_dto(&state.library.folder())
}

/// The thumbnail of the file at `index`, as bytes: empty while it is not made (`thumbnail-ready` follows), eight zero bytes when
/// it failed, otherwise width and height (u32, little endian) and `width * height * 4` bytes RGBA.
#[tauri::command]
fn thumbnail(index: usize, state: Shared<'_>) -> Response {
    Response::new(thumbnail_bytes(&state.library.thumbnail_status(index)))
}

/// Asks for the thumbnails of the files `start..end` of the folder; they are made in the background, these first.
#[tauri::command]
fn request_thumbnails(start: usize, end: usize, state: Shared<'_>) {
    state.library.request_thumbnails(start..end);
}

#[tauri::command]
fn get_settings(state: Shared<'_>) -> Settings {
    state
        .settings
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Replaces the settings and writes them to `settings.json` in the app config folder.
#[tauri::command]
fn set_settings(settings: Settings, state: Shared<'_>) -> CommandResult<()> {
    let mut current = state
        .settings
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    *current = settings;
    let dir = state.config_dir.as_deref().ok_or_else(|| {
        CommandError("The settings could not be saved: there is no settings folder.".to_owned())
    })?;
    current
        .save(dir)
        .map_err(|e| CommandError(format!("The settings could not be saved: {e}")))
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
            let state = Arc::new(AppState::new(app.path().app_config_dir().ok()));
            let handle = app.handle().clone();
            state.library.set_thumbnail_listener(move |event| {
                // The window may be gone at shutdown; a lost event only means one thumbnail is asked for again.
                let _ = handle.emit("thumbnail-ready", ThumbnailReadyDto::from(event));
            });
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            open_path,
            open_index,
            select_hdu,
            folder,
            thumbnail,
            request_thumbnails,
            get_settings,
            set_settings,
            render_view,
            pixel_at,
            get_stretch,
            set_stretch_mode,
            take_opened_files,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
