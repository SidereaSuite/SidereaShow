/**
 * What `open_path` answers for a folder that holds no image (src-tauri/src/lib.rs `NO_IMAGE_IN_FOLDER`). It is no failure of a file: the
 * window keeps the image on screen and says it in the status bar. The sentence is the one thing the two sides share: a Rust test reads
 * this file and fails when it differs from the constant there.
 */
export const NO_IMAGE_IN_FOLDER = "This folder has no image Siderea Show can open.";
