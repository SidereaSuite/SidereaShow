import { SOURCE_URL } from "../app/src/logic/about.ts";

// Where the project lives comes from the app (SOURCE_URL of the About dialog, which a test ties to the updater endpoint), so a move of
// the repository is one change.
export const REPO = SOURCE_URL.replace("https://github.com/", "");
export const SITE_NAME = "Siderea Show";
export const LICENSE = "GPL-3.0-or-later";

export const REPO_URL = `https://github.com/${REPO}`;
export const RELEASES_URL = `${REPO_URL}/releases`;
export const LATEST_RELEASE_URL = `${REPO_URL}/releases/latest`;
export const LICENSE_URL = `${REPO_URL}/blob/main/LICENSE`;
export const ISSUES_URL = `${REPO_URL}/issues`;
