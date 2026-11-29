// What the About dialog shows: version, licence, the way to the source code and the third-party licence notice (SIDSHOW-17).

export const LICENSE_ID = "GPL-3.0-or-later";

export const LICENSE_URL = "https://www.gnu.org/licenses/gpl-3.0.html";

/** Where the source code lives. The only place the address is written down; change it here when the repository moves. */
export const SOURCE_URL = "https://github.com/SidereaSuite/SidereaShow";

/** Where the generated notice is served from (app/public, written by `pnpm gen:licenses`, which `tauri dev` and `tauri build` run first). */
export const NOTICE_URL = "third-party-licenses.html";

/** The line of the dialog, and the one the bug report template asks for ("Help > About"). */
export const versionLabel = (version: string): string => `Version ${version === "" ? "unknown" : version}`;
