// The backend commands (src-tauri/src/lib.rs), one function each. Errors arrive as the sentence the window shows.

import { invoke } from "@tauri-apps/api/core";
import type { DocumentDto, PixelDto, StretchDto, StretchModeName, ViewRequestDto } from "./types";

/** What a request rejects with when a newer one has arrived meanwhile. */
export const SUPERSEDED = "superseded";

/**
 * Unique per page load. Every request carries it next to its counter, so the backend can tell the counter of a reloaded page (which
 * starts at 1 again) from the old page's requests, which it then drops (src-tauri/src/latest.rs).
 */
export const EPOCH = Date.now();

/** The message of a rejected command as text. */
export const errorText = (error: unknown): string => (typeof error === "string" ? error : error instanceof Error ? error.message : String(error));

export const openPath = (path: string, requestId: number): Promise<DocumentDto> => invoke("open_path", { path, epoch: EPOCH, requestId });
export const selectHdu = (hdu: number, plane: number, requestId: number): Promise<DocumentDto> =>
  invoke("select_hdu", { hdu, plane, epoch: EPOCH, requestId });
export const pixelAt = (x: number, y: number): Promise<PixelDto | null> => invoke("pixel_at", { x, y });
export const getStretch = (): Promise<StretchDto | null> => invoke("get_stretch");
export const setStretchMode = (mode: StretchModeName): Promise<StretchDto> => invoke("set_stretch_mode", { mode });
export const takeOpenedFiles = (): Promise<string[]> => invoke("take_opened_files");

/** The visible part of the image: `outW * outH * 4` bytes of RGBA, as the raw body of the response. */
export async function renderView(request: Omit<ViewRequestDto, "epoch">): Promise<Uint8ClampedArray<ArrayBuffer>> {
  const bytes = await invoke<ArrayBuffer>("render_view", { request: { ...request, epoch: EPOCH } });
  return new Uint8ClampedArray(bytes);
}
