//! The native menu bar on macOS. The window stays the one place where actions live: a menu item only sends its id to the
//! frontend (`menu-action` event; the ids are listed in `app/src/logic/commands.ts`). Windows and Linux keep the window
//! without a menu bar; nothing here runs there.

use tauri::menu::{Menu, MenuItem, SubmenuBuilder};
use tauri::{App, Emitter, Manager, Wry};

/// Zoom In shows as Cmd+plus. The main-keyboard plus is a different key on every layout, so the menu names the plus of the number
/// pad; the window takes the keys of the main keyboard itself (`app/src/logic/keys.ts`).
const ZOOM_IN_ACCELERATOR: &str = "Cmd+NumpadAdd";

/// The File menu items that need an image (export and copy); they are off until an image is on screen (`set_export_enabled`).
pub struct ExportItems(Vec<MenuItem<Wry>>);

impl ExportItems {
    pub fn set_enabled(&self, enabled: bool) -> tauri::Result<()> {
        self.0.iter().try_for_each(|item| item.set_enabled(enabled))
    }
}

/// Builds the menu bar and forwards its clicks to the frontend. Called on macOS only.
pub fn install(app: &App) -> tauri::Result<()> {
    let handle = app.handle();
    let item = |id: &str, text: &str, accelerator: Option<&str>| {
        MenuItem::with_id(handle, id, text, true, accelerator)
    };

    // About is our own item, not the system panel: the dialog of the window also names the licence and the third-party notice.
    let app_menu = SubmenuBuilder::new(handle, "Siderea Show")
        .item(&item("about", "About Siderea Show", None)?)
        // Looks for a new release at once and answers in the window (SIDSHOW-19); the About dialog has the same button.
        .item(&item("checkForUpdates", "Check for Updates…", None)?)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;

    let export_items = vec![
        item("exportPng", "Export as PNG…", None)?,
        item("exportJpeg", "Export as JPEG…", None)?,
        item("copyView", "Copy View", Some("Cmd+Shift+C"))?,
    ];
    for export_item in &export_items {
        export_item.set_enabled(false)?;
    }
    let file_menu = SubmenuBuilder::new(handle, "File")
        .item(&item("open", "Open…", Some("Cmd+O"))?)
        .separator()
        // The view as a file or on the clipboard (SIDSHOW-21). Cmd+Shift+C is no editing shortcut, so a text field keeps its Cmd+C.
        .items(&[&export_items[0], &export_items[1], &export_items[2]])
        .separator()
        .close_window()
        .build()?;

    // The text fields of the window (HDU names, panel fields later on) need the usual editing commands.
    let edit_menu = SubmenuBuilder::new(handle, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;

    // For a frame whose header does not call it Bayer (no Debayer row in the panel): pick the pattern here, and the row appears.
    let patterns = SubmenuBuilder::new(handle, "Debayer Pattern")
        .item(&item("debayerPattern:RGGB", "RGGB", None)?)
        .item(&item("debayerPattern:BGGR", "BGGR", None)?)
        .item(&item("debayerPattern:GRBG", "GRBG", None)?)
        .item(&item("debayerPattern:GBRG", "GBRG", None)?)
        .build()?;
    // The letter keys of the window (A, L, D, I, P, R, F, C, B) are not accelerators here: a plain letter in the menu would take the key from the
    // text fields and lists of the window. The items only make the actions findable and clickable.
    let view_menu = SubmenuBuilder::new(handle, "View")
        .item(&item("zoomFit", "Fit", Some("Cmd+0"))?)
        .item(&item("zoomActual", "Actual Size", Some("Cmd+1"))?)
        .item(&item("zoomIn", "Zoom In", Some(ZOOM_IN_ACCELERATOR))?)
        .item(&item("zoomOut", "Zoom Out", Some("Cmd+-"))?)
        .separator()
        .item(&item("toggleAuto", "Auto Stretch", None)?)
        .item(&item("toggleLinked", "Linked Channels", None)?)
        .item(&item("toggleDebayer", "Debayer", None)?)
        .item(&patterns)
        .separator()
        // Compare shows a second image next to the first (or blinks between them); C and B do the same in the window.
        .item(&item("toggleCompare", "Compare", None)?)
        .item(&item("toggleBlink", "Blink Compare", None)?)
        .separator()
        .item(&item("togglePanel", "Toggle Panel", None)?)
        .item(&item("toggleInfoLine", "Info Line", None)?)
        // Red Light turns the interface red for the night at the telescope; R does the same in the window.
        .item(&item("toggleRedLight", "Red Light", None)?)
        .separator()
        // Present hides the chrome and goes into full screen; Enter Full Screen below only does the latter.
        .item(&item("present", "Present", None)?)
        .fullscreen()
        .build()?;

    let window_menu = SubmenuBuilder::new(handle, "Window")
        .minimize()
        .maximize()
        .build()?;

    let help_menu = SubmenuBuilder::new(handle, "Help")
        .item(&item("help", "Siderea Show Help", None)?)
        .build()?;

    let menu = Menu::with_items(
        handle,
        &[
            &app_menu,
            &file_menu,
            &edit_menu,
            &view_menu,
            &window_menu,
            &help_menu,
        ],
    )?;
    app.set_menu(menu)?;
    app.manage(ExportItems(export_items));
    // These two exist only in the macOS build of Tauri; the module still has to compile on Windows and Linux.
    #[cfg(target_os = "macos")]
    {
        window_menu.set_as_windows_menu_for_nsapp()?;
        help_menu.set_as_help_menu_for_nsapp()?;
    }

    app.on_menu_event(|app, event| {
        let _ = app.emit("menu-action", event.id().as_ref());
    });
    Ok(())
}
