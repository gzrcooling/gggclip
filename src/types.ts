export type Kind = "text" | "link" | "color" | "html" | "image" | "file";

export interface Clip {
  id: number;
  category: number;
  kind: Kind;
  title: string | null;
  preview: string;
  capturedAt: number;
  pinned: boolean;
  source: string | null;
  sourceId?: string | null;
  sharePath?: string | null;
  filePath?: string | null;
  aiCategory: string | null;
  current: boolean;
  caption: string | null;
}

export interface Detail {
  clip: Clip;
  text: string;
  html: string | null;
  rtf: string | null;
  ocr: string | null;
  summary: string | null;
  color: string | null;
}

export interface Category {
  id: number;
  name: string;
  color: string;
  icon: string;
}

export interface ModelSettings {
  enabled: boolean;
  url: string;
  model: string;
  cloudConsent: boolean;
  allowSearch: boolean;
  sendImages: boolean;
}

export interface Settings {
  capture: boolean;
  retentionDays: number;
  autoPaste: boolean;
  desktopDoubleClick: boolean;
  desktopRestoreClipboard: boolean;
  alwaysOnTop: boolean;
  recentUse: boolean;
  shortcut: string;
  mouseShortcut: string;
  placement: string;
  cardSource: boolean;
  cardTime: boolean;
  cardKind: boolean;
  cardPin: boolean;
  cardCurrent: boolean;
  cardAi: boolean;
  cardDetails: boolean;
  ocr: boolean;
  ocrLanguage: string;
  sharing: boolean;
  shareMinutes: number;
  sharePort: number;
  shareQr: boolean;
  shareCopy: boolean;
  shareExternal: boolean;
  model: ModelSettings;
}

export interface Snapshot {
  guidePending?: boolean;
  settings: Settings;
  categories: Category[];
  captureError: string | null;
  appending: boolean;
  appendUntil: number | null;
  accessibility: boolean;
  restartRequired: boolean;
  appendId: number | null;
  shortcutError: string | null;
  mouseShortcutError?: string | null;
  mouseRegistered: boolean;
  desktopPins: number[];
  wayland: boolean;
  hasApiKey: boolean;
  credentialError: string | null;
  smart: {
    ocrDone: number;
    ocrTotal: number;
    modelDone: number;
    modelTotal: number;
    ocr: string;
    model: string;
    retryAt: number | null;
  };
}

export interface Filter {
  category: number;
  kind: string;
  query: string;
  aiCategory?: string;
  sourceIds: string[];
  includeUnknown: boolean;
  from: number | null;
  until: number | null;
  offset: number;
}

export interface Page {
  clips: Clip[];
  more: boolean;
}

export type FilePreview =
  | { kind: "text"; text: string; truncated: boolean }
  | { kind: "markdown"; text: string; stamp: string | null }
  | { kind: "image"; png: string }
  | { kind: "audio" | "video" | "unsupported" };

export interface Share {
  hasShared?: boolean;
  id: string;
  path: string;
  name: string;
  url: string;
  minutes: number;
  created: number;
  expires: number;
  status: string;
  error: string | null;
  downloads: { id: string; peer: string; started: number; status: string; bytes: number }[];
}
