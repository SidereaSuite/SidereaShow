//! The Tauri shell of Siderea Show: thin commands over [`show_session::Session`], which holds all state and logic. A command
//! translates its arguments, calls the session and packs the result. Names, arguments and shapes are the contract with the
//! Vue frontend (`app/src`), documented in `docs/ipc.md`.

mod dto;
mod export;
mod focus;
mod header;
mod latest;
mod menu;
mod opening;
mod update_commands;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dto::{
    CompareDto, DocumentDto, FolderDto, HistogramDto, PixelDto, ThumbnailReadyDto, ViewRequestDto,
    ViewStateDto, compare_dto, document_dto, folder_dto, histogram_dto, parse_channel,
    parse_histogram_kind, parse_pattern, thumbnail_bytes, view_dto,
};
use header::{HeaderDto, header_dto};
use latest::Latest;
use serde::{Serialize, Serializer};
use show_session::{
    Library, LibraryConfig, Loaded, Session, SessionError, Settings, Shown, ThumbStatus,
};
use tauri::{Emitter, Manager, State, ipc::Response};

/// The error of a command: the text the window shows. It reaches the frontend as a plain string.
#[derive(Debug)]
pub(crate) struct CommandError(String);

impl From<SessionError> for CommandError {
    fn from(error: SessionError) -> Self {
        match error {
            // A load that gave up because a newer request took over answers like any superseded request.
            SessionError::Cancelled => Self(SUPERSEDED.to_owned()),
            other => Self(other.to_string()),
        }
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

/// What `open_path` rejects with for a folder without an image; the window tells it from a broken file by this text
/// (`app/src/logic/folderDrop.ts`; the test `the_sentence_for_a_folder_without_an_image_is_the_one_the_window_looks_for` fails when
/// the two differ).
const NO_IMAGE_IN_FOLDER: &str = "This folder has no image Siderea Show can open.";

/// Everything the commands share.
///
/// The session keeps the image on screen and the view state behind a lock of its own that is held only for a pointer swap, a pointer
/// clone or a few field writes (`Session::show`, `Session::snapshot`, `Session::update`). Decoding, debayering, rendering, the
/// stretch tables and the pixel read-out all work outside the lock, so no command waits behind another one and none blocks the main
/// thread.
///
/// Panics: the release profile aborts on panic (as in Siderea Planets), so a panic in a reader or in the renderer ends the app. The
/// readers return errors for malformed input, and no command path of this crate unwraps; the poison handling below only matters in
/// debug builds.
struct AppState {
    session: Session,
    /// The folder list, the cache of decoded images, the prefetch and the thumbnails. Synchronised inside, never held across a decode.
    library: Library,
    settings: Mutex<Settings>,
    /// Where `settings.json` lives (the app config folder); none when the system gave no such folder.
    config_dir: Option<PathBuf>,
    /// The newest `render_view`; older ones give up before they render.
    renders: Latest,
    /// The newest `open_path` or `select_hdu`; an older one is not installed (and not decoded when it has not started yet).
    loads: Latest,
    /// The newest `render_view_b` (the second image of a comparison has its own, so the two draws never supersede each other).
    renders_b: Latest,
    /// The newest `compare_open` or `compare_close`; an older open is not installed.
    compares: Latest,
    /// The system clipboard, kept for the life of the app: on Linux the copied image is served by this object, and it is gone from the
    /// clipboard when the object is dropped (SIDSHOW-21).
    clipboard: Mutex<Option<arboard::Clipboard>>,
    /// Page loads so far: each one gets the next number as its epoch (see `register_page`).
    pages: AtomicU64,
}

impl AppState {
    fn new(config_dir: Option<PathBuf>) -> Self {
        let settings = config_dir
            .as_deref()
            .map(Settings::load)
            .unwrap_or_default();
        Self {
            session: Session::with_auto(settings.auto_stretch),
            library: Library::new(LibraryConfig::default()),
            settings: Mutex::new(settings),
            config_dir,
            renders: Latest::default(),
            loads: Latest::default(),
            renders_b: Latest::default(),
            compares: Latest::default(),
            clipboard: Mutex::new(None),
            pages: AtomicU64::new(0),
        }
    }

    /// The epoch of a new page load: 1, 2, 3, ... Unlike the clock it never goes back, so a page that is loaded later always counts as
    /// newer (see `latest.rs`).
    fn next_page(&self) -> u64 {
        self.pages.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn snapshot(&self) -> Option<Arc<Shown>> {
        self.session.snapshot()
    }

    fn settings(&self) -> MutexGuard<'_, Settings> {
        self.settings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes the Auto choice of the view state into the settings when it changed (the choice carries over to the next start). The
    /// settings lock is taken first, so two of these cannot write the older choice last.
    fn remember_auto(&self) -> CommandResult<()> {
        let mut settings = self.settings();
        let auto = self.session.view_state().auto_preference();
        if settings.auto_stretch == auto {
            return Ok(());
        }
        settings.auto_stretch = auto;
        save_settings(&settings, self.config_dir.as_deref())
    }
}

fn save_settings(settings: &Settings, dir: Option<&std::path::Path>) -> CommandResult<()> {
    let dir = dir.ok_or_else(|| {
        CommandError("The settings could not be saved: there is no settings folder.".to_owned())
    })?;
    settings
        .save(dir)
        .map_err(|e| CommandError(format!("The settings could not be saved: {e}")))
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

/// Shows the result of a load unless a newer open or select has been requested meanwhile. The image is shown with the view state of
/// the moment of the install (Auto, Linked and Debayer changed while it was decoding apply to it), made outside the session lock.
/// `arrive` runs under the same lock as the install (so only the newest request moves the folder position) and does in-memory work
/// only. A failed load still arrives: the window shows the error, and browsing goes on from that file.
fn install(
    state: &AppState,
    epoch: u64,
    id: u64,
    loaded: Result<Arc<Loaded>, SessionError>,
    arrive: impl FnOnce(&Library),
) -> CommandResult<DocumentDto> {
    // The check and the install happen under the same lock that the newer request would install under. Only an image that is really
    // installed becomes "the image on screen" of the library (the one the cache never drops).
    let on_screen = loaded.as_ref().ok().map(Arc::clone);
    let check = || {
        let wanted = !state.loads.is_superseded(epoch, id);
        if wanted {
            if let Some(loaded) = &on_screen {
                state.library.mark_shown(loaded);
            }
            arrive(&state.library);
        }
        wanted
    };
    match loaded {
        Ok(loaded) => state
            .session
            .show_if(loaded, || !state.loads.is_superseded(epoch, id), check)
            .map(|shown| document_dto(&shown))
            .ok_or_else(superseded),
        Err(error) => state.session.guarded(|| {
            if check() {
                Err(error.into())
            } else {
                Err(superseded())
            }
        }),
    }
}

/// The epoch of this page load, for the epoch every request carries; each call (each load of the page) answers a larger number.
#[tauri::command]
fn register_page(state: Shared<'_>) -> u64 {
    state.next_page()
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
    blocking(move || open_path_in(&state, PathBuf::from(path), epoch, request_id)).await
}

/// What `open_path` does once it runs on the blocking pool. A folder (dropped on the window, or handed over by the system) opens its
/// first image; a folder without one is an error that leaves the window as it was, so it never becomes an entry of a file list.
fn open_path_in(
    state: &AppState,
    path: PathBuf,
    epoch: u64,
    request_id: u64,
) -> CommandResult<DocumentDto> {
    if state.loads.is_superseded(epoch, request_id) {
        return Err(superseded());
    }
    let path = if path.is_dir() {
        Library::first_in(&path).ok_or_else(|| CommandError::from(NO_IMAGE_IN_FOLDER.to_owned()))?
    } else {
        path
    };
    // Both the listing and the decode happen outside the lock.
    let listing = Library::scan(&path);
    // A newer request makes this one give up at the next safe point of the decode.
    let overtaken = || state.loads.is_superseded(epoch, request_id);
    let loaded = state.library.load_cancellable(&path, false, &overtaken);
    install(state, epoch, request_id, loaded, |library| {
        library.arrive(&path, listing);
    })
}

/// Opens the file at a position of the folder list (the arrow keys and the filmstrip of SIDSHOW-14); `folder_gen` is the generation of
/// the list the index comes from. Superseded like `open_path` (also when the folder is another by now); a broken file gives its
/// error, and the folder position moves there all the same.
#[tauri::command]
async fn open_index(
    index: usize,
    folder_gen: u64,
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
        // Browsing: a file already found broken answers with its error at once instead of being read again. An index belongs to
        // the folder generation it was read with: for another folder it opens nothing (the window reads the folder again).
        let overtaken = || state.loads.is_superseded(epoch, request_id);
        let (path, loaded) = state
            .library
            .browse_load(index, folder_gen, &overtaken)
            .ok_or_else(superseded)?;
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
        let overtaken = || state.loads.is_superseded(epoch, request_id);
        let loaded = state.library.select(base.loaded(), hdu, plane, &overtaken);
        install(&state, epoch, request_id, loaded, |_| {})
    })
    .await
}

/// The files of the folder of the open file in natural order, and the position of the current one.
#[tauri::command]
fn folder(state: Shared<'_>) -> FolderDto {
    folder_dto(&state.library.folder())
}

/// The thumbnail of the file at `index` of the folder with the generation `folder_gen` (from `folder`), as bytes: empty while it is
/// not made (`thumbnail-ready` follows), eight zero bytes when it failed, otherwise width and height (u32, little endian) and
/// `width * height * 4` bytes RGBA. A folder that changed since is `"superseded"`: the caller asks `folder` again.
#[tauri::command]
fn thumbnail(index: usize, folder_gen: u64, state: Shared<'_>) -> CommandResult<Response> {
    match state.library.thumbnail_status(index, folder_gen) {
        ThumbStatus::Stale => Err(superseded()),
        status => Ok(Response::new(thumbnail_bytes(&status))),
    }
}

/// Asks for the thumbnails of the files `start..end` of the folder with the generation `folder_gen`; they are made in the
/// background, these first. A folder that changed since is `"superseded"`.
#[tauri::command]
fn request_thumbnails(
    start: usize,
    end: usize,
    folder_gen: u64,
    state: Shared<'_>,
) -> CommandResult<()> {
    if state.library.request_thumbnails(start..end, folder_gen) {
        Ok(())
    } else {
        Err(superseded())
    }
}

#[tauri::command]
fn get_settings(state: Shared<'_>) -> Settings {
    state.settings().clone()
}

/// Replaces the settings and writes them to `settings.json` in the app config folder; the write (with its fsync) runs off the main
/// thread. The Auto choice is not the window's to set here: it belongs to the view state and is written by `set_auto_stretch`, so a
/// window that holds an older copy cannot undo it.
#[tauri::command]
async fn set_settings(settings: Settings, state: Shared<'_>) -> CommandResult<()> {
    let state = Arc::clone(state.inner());
    blocking(move || {
        let mut current = state.settings();
        let auto_stretch = current.auto_stretch;
        *current = Settings {
            auto_stretch,
            ..settings
        };
        save_settings(&current, state.config_dir.as_deref())
    })
    .await
}

/// The visible part of the image as raw RGBA bytes (`outW * outH * 4`, top row first), no header and no JSON.
#[tauri::command]
async fn render_view(request: ViewRequestDto, state: Shared<'_>) -> CommandResult<Response> {
    let state = Arc::clone(state.inner());
    let (epoch, id) = (request.epoch, request.request_id);
    state.renders.register(epoch, id);
    let view = request.to_request();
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

/// Puts a file into the second slot of a comparison (SIDSHOW-20) and answers with what the window needs to place it. The file is read
/// through the library (so a cached image costs nothing) and protected from eviction while it is the second image. Superseded like
/// `open_path`, by a newer `compare_open` or `compare_close`. A file that cannot be read rejects with its error **and empties the
/// slot**: the window shows the error in the place of B, so the image that was there is released (memory and cache protection)
/// instead of staying behind unseen.
#[tauri::command]
async fn compare_open(
    index: usize,
    folder_gen: u64,
    epoch: u64,
    request_id: u64,
    state: Shared<'_>,
) -> CommandResult<CompareDto> {
    let state = Arc::clone(state.inner());
    state.compares.register(epoch, request_id);
    blocking(move || {
        // The file goes by its position in the folder list, like `open_index`: the window need not send a path back, which loses a file
        // name that is not Unicode on its way through the text. A folder that is another one by now opens nothing.
        let path = state
            .library
            .path_in_generation(index, folder_gen)
            .ok_or_else(superseded)?;
        compare_open_in(&state, &path, epoch, request_id)
    })
    .await
}

fn compare_open_in(
    state: &AppState,
    path: &std::path::Path,
    epoch: u64,
    request_id: u64,
) -> CommandResult<CompareDto> {
    let overtaken = || state.compares.is_superseded(epoch, request_id);
    if overtaken() {
        return Err(superseded());
    }
    let loaded = match state.library.load_cancellable(path, false, &overtaken) {
        Ok(loaded) => loaded,
        Err(error) => {
            // The slot and its protection go, unless a newer request has taken over (it decides what the slot holds).
            state.session.clear_compare_if(|| {
                let wanted = !overtaken();
                if wanted {
                    state.library.clear_compare();
                }
                wanted
            });
            return Err(error.into());
        }
    };
    // Under the session lock, like the install of an image on screen: only the newest request fills the slot and only an image that
    // is really in the slot is protected in the cache.
    state
        .session
        .set_compare(Arc::clone(&loaded), || {
            let wanted = !overtaken();
            if wanted {
                state.library.mark_compare(&loaded);
            }
            wanted
        })
        .ok_or_else(superseded)?;
    // The view of it (debayer, stretch) is made now, so the first `render_view_b` does not wait for it.
    let shown = state.session.compare_snapshot().ok_or_else(superseded)?;
    Ok(compare_dto(&shown))
}

/// Ends the comparison: the second slot is emptied and the image is an ordinary cache entry again. It counts as one request with
/// `compare_open`: an open that is still on its way is not installed afterwards, and a close that a newer open has overtaken
/// changes nothing. Slot and cache protection are released in one step under the session lock.
#[tauri::command]
async fn compare_close(epoch: u64, request_id: u64, state: Shared<'_>) -> CommandResult<()> {
    let state = Arc::clone(state.inner());
    state.compares.register(epoch, request_id);
    // Freeing a large image is not for the main thread.
    blocking(move || {
        compare_close_in(&state, epoch, request_id);
        Ok(())
    })
    .await
}

fn compare_close_in(state: &AppState, epoch: u64, request_id: u64) {
    state.session.clear_compare_if(|| {
        let wanted = !state.compares.is_superseded(epoch, request_id);
        if wanted {
            state.library.clear_compare();
        }
        wanted
    });
}

/// The visible part of the second image, like `render_view` for the image on screen: same request, same view state, but its own
/// statistics and its own "newest request" counter.
#[tauri::command]
async fn render_view_b(request: ViewRequestDto, state: Shared<'_>) -> CommandResult<Response> {
    let state = Arc::clone(state.inner());
    let (epoch, id) = (request.epoch, request.request_id);
    state.renders_b.register(epoch, id);
    let view = request.to_request();
    blocking(move || Ok(Response::new(render_view_b_in(&state, &view, epoch, id)?))).await
}

fn render_view_b_in(
    state: &AppState,
    view: &show_core::ViewRequest,
    epoch: u64,
    id: u64,
) -> CommandResult<Vec<u8>> {
    if state.renders_b.is_superseded(epoch, id) {
        return Err(superseded());
    }
    let shown = state
        .session
        .compare_snapshot()
        .ok_or_else(no_second_image)?;
    // Making the second image after a change of the view can take seconds on a large mosaic, and requests queue up behind it: the
    // ones that were overtaken meanwhile do not draw a tile nobody wants.
    if state.renders_b.is_superseded(epoch, id) {
        return Err(superseded());
    }
    Ok(shown.render(view)?)
}

/// The values of the pixel of the second image at an image position, or `null` outside it.
#[tauri::command]
async fn pixel_at_b(x: f64, y: f64, state: Shared<'_>) -> CommandResult<Option<PixelDto>> {
    let state = Arc::clone(state.inner());
    // The second image may have to be made for the state of the moment first: that is not for the async runtime.
    blocking(move || {
        Ok(state
            .session
            .compare_snapshot()
            .and_then(|shown| shown.pixel_at(x, y))
            .map(PixelDto::from))
    })
    .await
}

fn no_second_image() -> CommandError {
    CommandError("There is no second image to compare with.".to_owned())
}

/// How the image on screen is shown, or `null` without an image.
#[tauri::command]
async fn get_view_state(state: Shared<'_>) -> CommandResult<Option<ViewStateDto>> {
    Ok(state
        .snapshot()
        .map(|shown| view_dto(&shown.view_info(), state.session.compare_channels())))
}

/// The histogram of the image on screen for the plot: `input` (the values of the file) or `display` (after the stretch). The core
/// counts every pixel once per image and stretch, so this runs off the main thread and asking again is cheap.
#[tauri::command]
async fn get_histogram(kind: String, state: Shared<'_>) -> CommandResult<Option<HistogramDto>> {
    let state = Arc::clone(state.inner());
    let kind = parse_histogram_kind(&kind)?;
    blocking(move || {
        Ok(state
            .snapshot()
            .map(|shown| histogram_dto(kind, &shown.histogram(kind))))
    })
    .await
}

/// The cards of the image on screen (its HDU) with the values worked out from them, or `null` without an image. Cheap: a few
/// hundred cards at most, nothing is decoded.
#[tauri::command]
fn get_header(state: Shared<'_>) -> Option<HeaderDto> {
    let shown = state.snapshot()?;
    let hdu = shown.summary().hdu;
    shown
        .document()
        .hdus
        .iter()
        .find(|h| h.index == hdu)
        .map(|h| {
            header_dto(
                &shown.document().path,
                h,
                header::primary_hdu(shown.document()),
            )
        })
}

/// Runs a change of the view state off the main thread and answers with the new state. A change that a newer change or file took
/// over before it was ready is answered with `"superseded"`; the state keeps it all the same (see `Session::update`).
async fn change_view(
    state: Shared<'_>,
    change: impl FnOnce(&Session) -> Result<Option<Arc<Shown>>, SessionError> + Send + 'static,
) -> CommandResult<ViewStateDto> {
    let state = Arc::clone(state.inner());
    blocking(move || {
        let result = change(&state.session);
        // The choice is the user's even if its image was overtaken. It is written in a task of its own after the answer is made, so the
        // disk neither delays the answer nor turns a change that worked into an error; a failure is only logged.
        let saver = Arc::clone(&state);
        drop(tauri::async_runtime::spawn_blocking(move || {
            if let Err(error) = saver.remember_auto() {
                eprintln!("{}", error.0);
            }
        }));
        match result? {
            Some(shown) => Ok(view_dto(
                &shown.view_info(),
                state.session.compare_channels(),
            )),
            None => Err(superseded()),
        }
    })
    .await
}

/// Switches Auto on or off (off is linear over the display range) and returns the new view state.
#[tauri::command]
async fn set_auto_stretch(on: bool, state: Shared<'_>) -> CommandResult<ViewStateDto> {
    change_view(state, move |session| session.set_auto(on)).await
}

/// Switches Linked (one stretch for all channels or one each) and returns the new view state.
#[tauri::command]
async fn set_linked(on: bool, state: Shared<'_>) -> CommandResult<ViewStateDto> {
    change_view(state, move |session| session.set_linked(on)).await
}

/// Picks the channels of a colour image to show (`rgb`, `red`, `green`, `blue`, `luminance`).
#[tauri::command]
async fn set_channel_view(view: String, state: Shared<'_>) -> CommandResult<ViewStateDto> {
    let view = parse_channel(&view)?;
    change_view(state, move |session| session.set_channel_view(view)).await
}

/// Switches Debayer. `pattern` (`RGGB`, `BGGR`, `GRBG`, `GBRG`) is the user's pick for a file without a header pattern; a file with
/// one keeps it.
#[tauri::command]
async fn set_debayer(
    enabled: bool,
    pattern: Option<String>,
    state: Shared<'_>,
) -> CommandResult<ViewStateDto> {
    let pattern = pattern.as_deref().map(parse_pattern).transpose()?;
    let app = Arc::clone(state.inner());
    let result = change_view(state, move |session| session.set_debayer(enabled, pattern)).await;
    // The neighbours are prepared the way the window will show them: by the state as it is now, which keeps a change that was
    // overtaken as well.
    app.library
        .set_prefetch_debayer(app.session.view_state().debayer_enabled());
    result
}

/// Where the save dialog of the export starts: `<name of the open file>-view.png` (or `.jpg`) in the Pictures folder, else the
/// Desktop, else the home folder, but never in the folder of the open file, so a save without thought does not write next to the
/// original (SIDSHOW-21). `null` without an image. Only the name when no such folder exists.
#[tauri::command]
fn export_suggestion(
    format: String,
    app: tauri::AppHandle,
    state: Shared<'_>,
) -> CommandResult<Option<String>> {
    let format = export::Format::parse(&format)?;
    let Some(shown) = state.snapshot() else {
        return Ok(None);
    };
    let paths = app.path();
    let candidates: Vec<PathBuf> = [paths.picture_dir(), paths.desktop_dir(), paths.home_dir()]
        .into_iter()
        .filter_map(Result::ok)
        .collect();
    Ok(Some(
        export::suggested_path(&shown.document().path, format, &candidates)
            .to_string_lossy()
            .into_owned(),
    ))
}

/// Switches the export items of the Mac's File menu on or off with the image on screen. Windows and Linux have no menu bar: nothing to do.
#[tauri::command]
fn set_export_enabled(enabled: bool, app: tauri::AppHandle) -> CommandResult<()> {
    if let Some(items) = app.try_state::<menu::ExportItems>() {
        items
            .set_enabled(enabled)
            .map_err(|e| CommandError(format!("The menu could not be updated: {e}")))?;
    }
    Ok(())
}

/// The body of an export command: the raw bytes `export::parse_body` reads.
fn export_request(request: &tauri::ipc::Request<'_>) -> CommandResult<export::ExportRequest> {
    match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => Ok(export::parse_body(bytes)?),
        tauri::ipc::InvokeBody::Json(_) => {
            Err(CommandError("The export request is malformed.".to_owned()))
        }
    }
}

/// Writes the whole image as drawn (full resolution, the current Auto, Linked, channel view and Debayer) to the file the user picked
/// in the save dialog, as PNG or JPEG; answers with the path written. Rendering and encoding run off the main thread.
#[tauri::command]
async fn export_view(request: tauri::ipc::Request<'_>, state: Shared<'_>) -> CommandResult<String> {
    let request = export_request(&request)?;
    let state = Arc::clone(state.inner());
    blocking(move || {
        let shown = state.snapshot().ok_or(SessionError::NotOpen)?;
        // The second image of a comparison is open too and never a target.
        let second = state.session.compare_path();
        let path = export::export_to_file(&shown, &request, second.as_deref())?;
        Ok(path.to_string_lossy().into_owned())
    })
    .await
}

/// Puts the whole image as drawn on the system clipboard.
#[tauri::command]
async fn copy_view(request: tauri::ipc::Request<'_>, state: Shared<'_>) -> CommandResult<()> {
    let request = export_request(&request)?;
    let state = Arc::clone(state.inner());
    blocking(move || {
        let shown = state.snapshot().ok_or(SessionError::NotOpen)?;
        export::ensure_same_image(&shown, &request)?;
        let mut frame = export::render_frame(&shown)?;
        if let Some(overlay) = &request.overlay {
            frame.burn(overlay);
        }
        let image = arboard::ImageData {
            width: frame.width as usize,
            height: frame.height as usize,
            bytes: std::borrow::Cow::Owned(frame.rgba),
        };
        let clipboard_error =
            |e: arboard::Error| CommandError(format!("The image could not be copied: {e}"));
        let mut slot = state
            .clipboard
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(arboard::Clipboard::new().map_err(clipboard_error)?);
        }
        match slot.as_mut() {
            Some(clipboard) => clipboard.set_image(image).map_err(clipboard_error),
            None => Err(CommandError("The clipboard is not available.".to_owned())),
        }
    })
    .await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // First plugin, as its documentation asks: a second start hands its files to the running app and brings its window to the
    // front instead of opening a second window (SIDSHOW-16). Not on the Mac: Launch Services keeps one instance of a bundle and
    // delivers a second open as `RunEvent::Opened` to it, and the plugin's fixed socket would make every other build of Show
    // (a dev run, another checkout) quit silently while one runs.
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
        let cwd = PathBuf::from(cwd);
        opening::queue(
            app,
            opening::paths_from_args(args.into_iter().skip(1), Some(&cwd)),
        );
        opening::show_window(app);
    }));
    // The updater checks GitHub Releases and installs the new version; the process plugin restarts the app after it (SIDSHOW-19).
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init());
    let app = builder
        .manage(opening::OpenedFiles::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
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
            focus::keep_web_view_focused(app.handle());
            // Windows and Linux start the app with the file as an argument; so does a start from a terminal on the Mac.
            opening::queue(app.handle(), opening::startup_paths());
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
            compare_open,
            compare_close,
            render_view_b,
            pixel_at_b,
            register_page,
            get_view_state,
            get_histogram,
            get_header,
            set_auto_stretch,
            set_linked,
            set_channel_view,
            set_debayer,
            export_suggestion,
            set_export_enabled,
            export_view,
            copy_view,
            opening::take_opened_files,
            update_commands::update_install_supported,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");
    app.run(|handle, event| {
        // Finder passes the files of a double click or "Open with" as an event, not as arguments (cold start and warm).
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Opened { urls } = &event {
            opening::queue(handle, opening::paths_from_urls(urls));
            opening::show_window(handle);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (handle, event);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// A temporary folder that is removed when it goes out of scope.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("show-app-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        /// A `width` x 4 unsigned 16-bit FITS file (BZERO 32768) whose samples are all `value`; the width tells the files apart.
        fn fits(&self, name: &str, width: usize, value: u16) -> PathBuf {
            let mut bytes = Vec::new();
            for card in [
                "SIMPLE  =                    T".to_owned(),
                "BITPIX  =                   16".to_owned(),
                "NAXIS   =                    2".to_owned(),
                format!("NAXIS1  = {width:>20}"),
                "NAXIS2  =                    4".to_owned(),
                "BZERO   =                32768".to_owned(),
                "END".to_owned(),
            ] {
                bytes.extend(format!("{card:<80}").bytes());
            }
            bytes.resize(2880, b' ');
            for _ in 0..width * 4 {
                bytes.extend((i32::from(value) - 32768).to_be_bytes().iter().skip(2));
            }
            bytes.resize(bytes.len().div_ceil(2880) * 2880, 0);
            let path = self.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const EPOCH: u64 = 1;

    fn state() -> AppState {
        AppState::new(None)
    }

    /// `compare_open` as the command runs it: registered first, then worked off.
    fn open_b(state: &AppState, path: &Path, id: u64) -> CommandResult<CompareDto> {
        state.compares.register(EPOCH, id);
        compare_open_in(state, path, EPOCH, id)
    }

    fn close_b(state: &AppState, id: u64) {
        state.compares.register(EPOCH, id);
        compare_close_in(state, EPOCH, id);
    }

    fn view() -> show_core::ViewRequest {
        ViewRequestDto {
            epoch: EPOCH,
            request_id: 1,
            x0: 0.0,
            y0: 0.0,
            scale: 1.0,
            out_w: 4,
            out_h: 4,
        }
        .to_request()
    }

    fn message(result: CommandResult<impl Sized>) -> String {
        match result {
            Ok(_) => String::new(),
            Err(error) => error.0,
        }
    }

    fn open_in(state: &AppState, path: &Path, id: u64) -> CommandResult<DocumentDto> {
        state.loads.register(EPOCH, id);
        open_path_in(state, path.to_path_buf(), EPOCH, id)
    }

    #[test]
    fn every_page_load_gets_a_larger_epoch_than_the_one_before() {
        let state = state();
        let epochs: Vec<u64> = (0..4).map(|_| state.next_page()).collect();
        assert_eq!(epochs, vec![1, 2, 3, 4]);
        // A request of the page that was replaced is superseded by one of the new page, whatever the clock says.
        state.loads.register(epochs[2], 900);
        state.loads.register(epochs[3], 1);
        assert!(state.loads.is_superseded(epochs[2], 900));
        assert!(!state.loads.is_superseded(epochs[3], 1));
    }

    #[test]
    fn a_dropped_folder_opens_its_first_image_and_lists_that_folder() {
        let dir = Dir::new("drop-folder");
        let night = dir.0.join("night");
        std::fs::create_dir_all(night.join("sub")).unwrap();
        let beside = dir.fits("a-beside.fits", 8, 1000);
        let first = dir.fits("night/light-1.fits", 9, 2000);
        let second = dir.fits("night/light-2.fits", 10, 3000);
        let state = state();
        let document = open_in(&state, &night, 1).expect("a folder with images opens");
        assert_eq!(document.file_name, "light-1.fits");
        let folder = state.library.folder();
        assert_eq!(folder.paths, vec![first, second]);
        assert_eq!(folder.index, 0);
        assert!(!folder.paths.contains(&night), "the folder is no entry");
        assert!(!folder.paths.contains(&beside));
    }

    /// The window tells a folder without an image from a broken file by this sentence (`app/src/logic/folderDrop.ts`); if either
    /// side is reworded alone, the window silently falls back to replacing the image with an error.
    #[test]
    fn the_sentence_for_a_folder_without_an_image_is_the_one_the_window_looks_for() {
        let source = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/logic/folderDrop.ts"
        ))
        .unwrap();
        assert!(
            source.contains(&format!("NO_IMAGE_IN_FOLDER = \"{NO_IMAGE_IN_FOLDER}\";")),
            "app/src/logic/folderDrop.ts does not hold {NO_IMAGE_IN_FOLDER:?}"
        );
    }

    #[test]
    fn a_dropped_folder_without_an_image_fails_and_leaves_the_window_as_it_was() {
        let dir = Dir::new("drop-empty");
        let a = dir.fits("a.fits", 8, 1000);
        let b = dir.fits("b.fits", 9, 2000);
        let empty = dir.0.join("empty");
        std::fs::create_dir_all(empty.join("sub")).unwrap();
        std::fs::write(empty.join("notes.txt"), b"x").unwrap();
        let state = state();
        open_in(&state, &b, 1).unwrap();
        let before = state.library.folder();
        assert_eq!(message(open_in(&state, &empty, 2)), NO_IMAGE_IN_FOLDER);
        let after = state.library.folder();
        assert_eq!(after, before, "the folder position moved");
        assert_eq!(after.paths, vec![a, b.clone()]);
        assert_eq!(state.session.snapshot().unwrap().document().path, b);
    }

    #[test]
    fn a_close_that_a_newer_open_has_overtaken_leaves_the_second_image_alone() {
        let dir = Dir::new("close-overtaken");
        let a = dir.fits("a.fits", 8, 1000);
        let b = dir.fits("b.fits", 9, 2000);
        let state = state();
        state.library.open(&a).unwrap();
        // The open (id 5) is installed before the close (id 4) gets to run: quick C, C, C.
        state.compares.register(EPOCH, 4);
        open_b(&state, &b, 5).unwrap();
        compare_close_in(&state, EPOCH, 4);
        assert!(
            state.session.compare_snapshot().is_some(),
            "the old close emptied the new slot"
        );
        assert!(
            render_view_b_in(&state, &view(), EPOCH, 1).is_ok(),
            "the window would show a blank pane"
        );
    }

    #[test]
    fn a_close_empties_the_slot_and_ends_the_protection_in_the_cache() {
        let dir = Dir::new("close");
        let files: Vec<_> = (0..6)
            .map(|i| dir.fits(&format!("f{i}.fits"), 8 + i, 1000))
            .collect();
        let state = state();
        state.library.open(&files[0]).unwrap();
        open_b(&state, &files[5], 1).unwrap();
        close_b(&state, 2);
        assert!(state.session.compare_snapshot().is_none());
        // Browsing on pushes the image out now that nothing protects it.
        for file in &files[1..4] {
            state.library.open(file).unwrap();
            assert!(
                state
                    .library
                    .wait_prefetch_idle(std::time::Duration::from_secs(20))
            );
        }
        assert!(!state.library.is_cached(&files[5]));
    }

    #[test]
    fn an_open_that_a_close_overtook_is_not_installed() {
        let dir = Dir::new("open-overtaken");
        let a = dir.fits("a.fits", 8, 1000);
        let b = dir.fits("b.fits", 9, 2000);
        let state = state();
        state.library.open(&a).unwrap();
        state.compares.register(EPOCH, 1);
        close_b(&state, 2);
        assert_eq!(message(compare_open_in(&state, &b, EPOCH, 1)), SUPERSEDED);
        assert!(state.session.compare_snapshot().is_none());
    }

    #[test]
    fn a_second_image_that_cannot_be_read_releases_the_one_that_was_there() {
        let dir = Dir::new("open-fails");
        let files: Vec<_> = (0..6)
            .map(|i| dir.fits(&format!("f{i}.fits"), 8 + i, 1000))
            .collect();
        let state = state();
        state.library.open(&files[0]).unwrap();
        open_b(&state, &files[5], 1).unwrap();
        let broken = dir.0.join("broken.fits");
        std::fs::write(
            &broken,
            b"SIMPLE  =                    T this is not a fits file",
        )
        .unwrap();
        let error = message(open_b(&state, &broken, 2));
        assert!(!error.is_empty() && error != SUPERSEDED, "{error}");
        assert!(
            state.session.compare_snapshot().is_none(),
            "the old image stays behind unseen"
        );
        assert_eq!(
            message(render_view_b_in(&state, &view(), EPOCH, 1)),
            "There is no second image to compare with."
        );
        for file in &files[1..4] {
            state.library.open(file).unwrap();
            assert!(
                state
                    .library
                    .wait_prefetch_idle(std::time::Duration::from_secs(20))
            );
        }
        assert!(
            !state.library.is_cached(&files[5]),
            "the old image is still protected in the cache"
        );
    }

    #[test]
    fn a_failed_open_that_was_overtaken_leaves_the_slot_to_the_newer_request() {
        let dir = Dir::new("open-fails-overtaken");
        let a = dir.fits("a.fits", 8, 1000);
        let b = dir.fits("b.fits", 9, 2000);
        let state = state();
        state.library.open(&a).unwrap();
        open_b(&state, &b, 1).unwrap();
        // A newer request exists already when the old one fails: it is superseded, and the slot is not touched.
        state.compares.register(EPOCH, 3);
        let missing = dir.0.join("missing.fits");
        assert_eq!(
            message(compare_open_in(&state, &missing, EPOCH, 2)),
            SUPERSEDED
        );
        assert!(state.session.compare_snapshot().is_some());
    }

    #[test]
    fn drawing_the_second_image_after_a_view_change_does_not_decode_it_again() {
        let dir = Dir::new("view-change");
        let a = dir.fits("a.fits", 8, 1000);
        let b = dir.fits("b.fits", 9, 2000);
        let state = state();
        state.library.open(&a).unwrap();
        open_b(&state, &b, 1).unwrap();
        let decodes = state.library.decode_count();
        state.session.open(&a).unwrap();
        state.session.set_auto(false).unwrap();
        let tile = render_view_b_in(&state, &view(), EPOCH, 1).unwrap();
        assert_eq!(tile.len(), 4 * 4 * 4);
        assert_eq!(state.library.decode_count(), decodes);
    }

    #[test]
    fn a_draw_of_the_second_image_that_was_overtaken_gives_up() {
        let dir = Dir::new("draw-overtaken");
        let a = dir.fits("a.fits", 8, 1000);
        let b = dir.fits("b.fits", 9, 2000);
        let state = state();
        state.library.open(&a).unwrap();
        open_b(&state, &b, 1).unwrap();
        state.renders_b.register(EPOCH, 7);
        assert_eq!(
            message(render_view_b_in(&state, &view(), EPOCH, 6)),
            SUPERSEDED
        );
        assert!(render_view_b_in(&state, &view(), EPOCH, 7).is_ok());
    }
}
