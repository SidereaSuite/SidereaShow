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

export type ChannelName = "rgb" | "red" | "green" | "blue" | "luminance";
export type PatternName = "RGGB" | "BGGR" | "GRBG" | "GBRG";

export interface DebayerDto {
  /** The header calls the frame a colour-camera mosaic (or a pattern was picked): the Debayer controls show. */
  available: boolean;
  /** Shown debayered right now. */
  enabled: boolean;
  /** From the header or picked; null when there is none. */
  pattern: PatternName | null;
  fromHeader: boolean;
  /** Debayer is on, but the colour image of this frame is too large or does not fit in memory: the mosaic is shown. */
  failed: boolean;
}

/** How the image is shown: the state of Auto, Linked, the channel view and Debayer. */
export interface ViewStateDto {
  /** Identifies the image on screen; it changes with every file, HDU or plane shown and stays through view changes. */
  imageId: number;
  auto: boolean;
  linked: boolean;
  channel: ChannelName;
  /** Planes of the image on screen: 1, or 3 for colour and for a debayered frame. */
  channels: number;
  debayer: DebayerDto;
  /** Planes of the second image of a comparison with this view state (3 once debayered); null without a comparison. */
  compareChannels: number | null;
  /** Black and white point of the stretch on the display range, one per channel; 0 and 1 without Auto. */
  black: [number, number, number];
  white: [number, number, number];
}

/** The histogram of `get_histogram`: 256 bins per curve, R, G, B and luminance for colour, luminance alone for mono. */
export interface HistogramDto {
  kind: "input" | "display";
  colour: boolean;
  bins: number[][];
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
  view: ViewStateDto;
}

/** The second image of a comparison, as `compare_open` answers. */
export interface CompareDto {
  path: string;
  fileName: string;
  /** Size and format of the image as shown. */
  image: ImageDto;
  /** Identifies the image in the second slot; changes with every `compare_open` that is installed. */
  imageId: number;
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
}

export interface FolderFileDto {
  path: string;
  fileName: string;
}

/** The files of the folder of the open file in natural order, and the position of the current one. */
export interface FolderDto {
  index: number;
  /** Changes whenever the list changes; `thumbnail` and `requestThumbnails` take it, `thumbnail-ready` carries it. */
  folderGen: number;
  files: FolderFileDto[];
}

/** Payload of the event `thumbnail-ready`. */
export interface ThumbnailReadyDto {
  index: number;
  failed: boolean;
  /** The folder generation `index` belongs to; ignore an event of another generation than `FolderDto.folderGen`. */
  folderGen: number;
}

/** The settings in `settings.json` of the app config folder. */
export interface SettingsDto {
  pinned: string[];
  panelOpen: boolean;
  /** CSS pixels; 0 is the default width of the design. */
  panelWidth: number;
  filmstripOpen: boolean;
  infoLine: boolean;
  /** Auto-stretch on or off. Owned by the backend: `set_auto_stretch` writes it, `set_settings` leaves it alone. */
  autoStretch: boolean;
  /** `"system"` or `"redlight"`; any other text behaves as `"system"` (logic/theme.ts). */
  theme: string;
}

/** One header card as `get_header` sends it: the value is text, `kind` tells how to draw and copy it. */
export interface CardDto {
  key: string;
  value: string;
  kind: "text" | "int" | "float" | "bool" | "empty";
  comment: string | null;
  source: "fits" | "fitsCompression" | "xisfProperty" | "exif" | "file";
}

/** A value worked out from the cards (pixel scale, field of view, ...). `utc` values are ISO times the window shows in local time. */
export interface DerivedDto {
  key: string;
  value: string;
  kind: "text" | "utc";
  formula: string;
  sources: string[];
}

/** The header of the image on screen: the HDU, all its cards in file order and the derived values. */
export interface HeaderDto {
  /** The file and HDU the header is of: an answer that is not for the image on screen is dropped. */
  path: string;
  hdu: { index: number; name: string };
  cards: CardDto[];
  derived: DerivedDto[];
}
