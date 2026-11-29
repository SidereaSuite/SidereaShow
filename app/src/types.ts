// The shapes of the backend commands (src-tauri/src/dto.rs, documented in docs/ipc.md).

export interface HduDto {
  index: number;
  name: string;
  width: number;
  height: number;
  depth: number;
}

export interface ImageDto {
  width: number;
  height: number;
  channels: number;
  bitsPerSample: number;
  floatingPoint: boolean;
  cfa: string | null;
  nonlinear: boolean;
}

export type StretchModeName = "autoStf" | "linear" | "asinh" | "log" | "manual";

export interface StretchDto {
  mode: StretchModeName;
  strength: number | null;
  linked: boolean;
  black: [number, number, number];
  mid: [number, number, number];
  white: [number, number, number];
}

export interface DocumentDto {
  path: string;
  fileName: string;
  format: string;
  hdus: HduDto[];
  hdu: number;
  plane: number;
  planeCount: number;
  image: ImageDto;
  stretch: StretchDto;
}

export interface PixelDto {
  x: number;
  y: number;
  raw: (number | null)[];
  norm: (number | null)[];
}

export interface ViewRequestDto {
  epoch: number;
  requestId: number;
  x0: number;
  y0: number;
  scale: number;
  outW: number;
  outH: number;
  channel?: "rgb" | "red" | "green" | "blue" | "luminance";
}

export interface FolderFileDto {
  path: string;
  fileName: string;
}

/** The files of the folder of the open file in natural order, and the position of the current one. */
export interface FolderDto {
  index: number;
  files: FolderFileDto[];
}

/** Payload of the event `thumbnail-ready`. */
export interface ThumbnailReadyDto {
  index: number;
  failed: boolean;
}

/** The settings in `settings.json` of the app config folder. */
export interface SettingsDto {
  pinned: string[];
  panelOpen: boolean;
  /** CSS pixels; 0 is the default width of the design. */
  panelWidth: number;
  filmstripOpen: boolean;
  infoLine: boolean;
  stretchMode: string;
  theme: string;
}
