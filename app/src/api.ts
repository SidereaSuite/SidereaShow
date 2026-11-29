// The backend commands (src-tauri/src/lib.rs), one function each. Errors arrive as the sentence the window shows.

import { invoke } from "@tauri-apps/api/core";
import type { DocumentDto, PixelDto, StretchDto, StretchModeName, ViewRequestDto } from "./types";

/** What `render_view` rejects with when a newer request has arrived meanwhile. */
export const SUPERSEDED = "superseded";

/** The message of a rejected command as text. */
export const errorText = (error: unknown): string => (typeof error === "string" ? error : error instanceof Error ? error.message : String(error));

export const openPath = (path: string): Promise<DocumentDto> => invoke("open_path", { path });
export const selectHdu = (hdu: number, plane: number): Promise<DocumentDto> => invoke("select_hdu", { hdu, plane });
export const pixelAt = (x: number, y: number): Promise<PixelDto | null> => invoke("pixel_at", { x, y });
export const getStretch = (): Promise<StretchDto | null> => invoke("get_stretch");
export const setStretchMode = (mode: StretchModeName): Promise<StretchDto> => invoke("set_stretch_mode", { mode });
export const takeOpenedFiles = (): Promise<string[]> => invoke("take_opened_files");

/** The visible part of the image: `outW * outH * 4` bytes of RGBA, as the raw body of the response. */
export async function renderView(request: ViewRequestDto): Promise<Uint8ClampedArray<ArrayBuffer>> {
  const bytes = await invoke<ArrayBuffer>("render_view", { request });
  return new Uint8ClampedArray(bytes);
}
