import type {
  LiveStatus,
  OverlayPreferences,
  OverlayRuntimeStatus,
  PlacementViewState,
  SimViewState,
  ViewState,
} from '@shared/types';
import type { RoundMark, Step } from '../../src/engine/engine';
import type { SimPreferences } from '../../src/main/sim-service';
import type { VideoPreferences } from '../../src/live/video-prefs';

export type StudioMode = 'career' | 'replay';

export interface TerrainTile {
  row: number;
  col: number;
  px: number;
  py: number;
  key?: string;
  passable?: string;
  buildable?: string;
  height?: string;
}

export interface TerrainBundle {
  no: string;
  levelId: string;
  stage: 'initial' | 'boss';
  image: { w: number; h: number; cellPx?: number; cellPy?: number };
  grid: { w: number; h: number; cellPx: number; cellPy: number };
  cells: TerrainTile[];
}

export interface RecordSummary {
  file: string;
  name: string;
  size: number;
  mtimeMs: number;
  createdAt?: string;
}

export interface RecordInfo {
  name: string;
  createdAt: string;
  seat: number | null;
  frames: number;
  duration: number;
  source: string;
}

export interface ProgressPayload {
  t: number;
  duration: number;
  cursor: number;
  total: number;
  packets: number;
}

export interface RecentPacket {
  t: number;
  dir: string;
  msg: number;
  len: number;
}

export type StudioSource = 'live' | 'replay';
export interface LiveMeta {
  captureWarning?: string;
  phase: string;
  round: number;
  frames: number;
}
export interface LiveSummary {
  listening: boolean;
  live: LiveStatus | null;
  liveMeta?: LiveMeta | null;
}

export interface StudioFramePayload extends LiveSummary {
  source: StudioSource;
  activeRecordFile: string | null;
  simTarget: { seat: number | null; futureRound: number | null };
  state: ViewState;
  steps: Step[];
  history: Step[] | null;
  reset: boolean;
  preserveView: boolean;
  progress: ProgressPayload;
  t0: number;
  playing: boolean;
  speed: number;
  skipBattle: boolean;
  recent: RecentPacket[];
  marks: RoundMark[];
  info: RecordInfo | null;
}

export interface WinItem {
  hwnd: string;
  title: string;
  className?: string;
  pid?: number;
}

export type CaptureBackend = 'auto' | 'npcap' | 'etw';

export interface LiveWindowsResult {
  windows: WinItem[];
  autoHwnd?: string;
  canCapture: boolean;
  npcapReady: boolean;
  etwReady?: boolean;
  defaultBackend?: 'npcap' | 'etw' | null;
  capturerReady: boolean;
  capturerKind: string | null;
  encoder: 'ffmpeg' | 'mjpeg-avi';
}

export interface NicItem {
  index: number;
  name: string;
  desc?: string;
  ip?: string;
  virtual?: boolean;
  virtualEgress?: boolean;
  recommended?: boolean;
  backend?: 'npcap' | 'etw';
}

export interface AssetsHealth {
  ok: boolean;
  assetsDir: string;
  exists: boolean;
  enemyIcons: number;
  operatorAvatars: number;
  covenantIcons: number;
  strategyIcons?: number;
  careerBanners?: number;
  missingDirs: string[];
}

export interface AppInfo {
  version: string;
  isPackaged?: boolean;
  devFeatures?: boolean;
  channel?: 'dev' | 'user';
  spSource?: 'builtin' | 'external' | 'none';
  spCommit?: string | null;
  spDate?: string | null;
  spRoot?: string | null;
  recordsDir?: string;
  writableRoot?: string;
  logsDir?: string;
  assetsDir?: string;
  assetsHealth?: AssetsHealth;
}

export interface DataLocation {
  root: string;
  recordsDir: string;
  careerDir: string;
  custom: boolean;
  override: boolean;
  warning?: string;
}

export type DataLocationMode = 'migrate' | 'switch' | 'reset';
export type AppExternalLink = 'source' | 'issues';

export interface StudioBridgeApi {
  assetsBase: string;
  studioSetSource: (source: StudioSource) => Promise<StudioSource>;
  studioSetMode: (mode: StudioMode) => Promise<StudioMode>;
  appInfo: () => Promise<AppInfo>;
  openAppDir?: () => Promise<void>;
  openDataDir: () => Promise<void>;
  dataLocation: () => Promise<DataLocation>;
  changeDataLocation: (mode: DataLocationMode) => Promise<boolean>;
  openLogsDir?: () => Promise<void>;
  openAppLink?: (target: AppExternalLink) => Promise<boolean>;
  minimizeToTray: () => Promise<void>;
  terrainMap: (levelId: string, stage: string) => Promise<unknown>;
  routeData: () => Promise<unknown>;
  listRecords: () => Promise<RecordSummary[]>;
  listFavorites: () => Promise<string[]>;
  setFavorite: (file: string, favorite: boolean) => Promise<boolean>;
  openRecord: (file: string) => Promise<RecordInfo | null>;
  reveal: (file: string) => Promise<void>;
  recordContextMenu: (file: string) => Promise<void>;
  onRecordsChanged: (
    cb: (payload: { deleted?: string; records?: RecordSummary[]; active?: string }) => void,
  ) => () => void;
  play: () => Promise<void>;
  pause: () => Promise<void>;
  step: () => Promise<void>;
  speed: (v: number) => Promise<void>;
  seek: (ms: number) => Promise<void>;
  seekAt: (abs: number) => Promise<void>;
  skipBattle: (on: boolean) => Promise<void>;
  restart: () => Promise<void>;
  liveWindows: () => Promise<LiveWindowsResult>;
  liveInterfaces: (backend?: CaptureBackend, force?: boolean) => Promise<NicItem[]>;
  openNpcapDownload: () => Promise<void>;
  openVideoDir: () => Promise<void>;
  liveStart: (opts: {
    hwnd?: string;
    title?: string;
    ifIndex?: number;
    ifName?: string;
    captureBackend?: CaptureBackend;
    recordVideo?: boolean;
  }) => Promise<boolean>;
  liveStop: () => Promise<LiveStatus | null>;
  videoPreferences: () => Promise<VideoPreferences>;
  setVideoPreferences: (change: Partial<VideoPreferences>) => Promise<VideoPreferences>;
  mark: (note?: string) => Promise<{ index: number; file: string }>;
  analyzeRecord: (file: string) => Promise<import('@engine/review').MatchReview>;
  historyStats: (file: string) => Promise<import('@engine/review').LocalHistorySummary>;
  guideUrl: string;
  studioPrefs: import('../../src/main/studio-prefs').StudioPrefs;
  setStudioPrefs: (
    patch: Partial<import('../../src/main/studio-prefs').StudioPrefs>,
  ) => Promise<import('../../src/main/studio-prefs').StudioPrefs>;
  careerFrame: (file: string, ms: number) => Promise<import('../../src/main/video-frames').ExtractedFrameResult>;
  showResult: (file: string) => Promise<boolean>;
  careerIndex: (reset?: boolean) => Promise<import('@engine/review').LocalHistoryMatchItem[]>;
  onCareerProgress: (
    cb: (p: { rows: import('@engine/review').LocalHistoryMatchItem[]; done: number }) => void,
  ) => () => void;
  overlayStart: (hwnd?: string) => Promise<OverlayRuntimeStatus | null>;
  overlayPreview: () => Promise<OverlayRuntimeStatus | null>;
  overlayPreviewStop: () => Promise<OverlayRuntimeStatus | null>;
  overlayStop: () => Promise<OverlayRuntimeStatus | null>;
  overlayStatus: () => Promise<OverlayRuntimeStatus | null>;
  overlayPrefsGet: () => Promise<OverlayPreferences | null>;
  overlayPrefsSet: (patch: Partial<OverlayPreferences>) => Promise<OverlayPreferences | null>;
  overlayLayoutReset: () => Promise<OverlayPreferences | null>;
  overlayToggleUnlock: () => Promise<boolean>;
  overlaySetCalibrating: (on: boolean) => Promise<void>;
  overlayHotkeysSuspend?: (on: boolean) => Promise<void>;
  onOverlayStatus: (cb: (status: OverlayRuntimeStatus) => void) => () => void;
  onOverlayPrefs: (cb: (prefs: OverlayPreferences) => void) => () => void;
  simGet: () => Promise<SimViewState | null>;
  simRun: (req?: {
    seat?: number;
    targetRound?: number;
    seeds?: number;
    force?: boolean;
  }) => Promise<SimViewState | null>;
  simSetView: (req: {
    seat?: number | null;
    futureRound?: number | null;
    run?: boolean;
  }) => Promise<SimViewState | null>;
  simPreferences: () => Promise<SimPreferences | null>;
  setSimPreferences: (change: Partial<SimPreferences>) => Promise<SimPreferences | null>;
  onSimState: (cb: (state: SimViewState) => void) => () => void;
  placementGet?: () => Promise<PlacementViewState | null>;
  placementSolve?: (req?: { seeds?: number; k?: number }) => Promise<PlacementViewState | null>;
  placementClear?: () => Promise<PlacementViewState | null>;
  onPlacementState?: (cb: (state: PlacementViewState) => void) => () => void;
  updaterState?: () => Promise<import('../../src/main/updater').UpdateState | null>;
  updaterRepair?: () => Promise<import('../../src/main/updater').UpdateState | null>;
  updaterCheck?: () => Promise<import('../../src/main/updater').UpdateState | null>;
  updaterDownload?: () => Promise<import('../../src/main/updater').UpdateState | null>;
  updaterCancel?: () => Promise<import('../../src/main/updater').UpdateState | null>;
  updaterApply?: () => Promise<import('../../src/main/updater').ApplyUpdateResult>;
  updaterOpenUrl?: (url: string) => Promise<boolean>;
  onUpdaterState?: (cb: (state: import('../../src/main/updater').UpdateState) => void) => () => void;
  pluginsState?: () => Promise<import('../../src/main/plugins/types').PluginRuntimeSnapshot>;
  getPluginTheme?: () => Promise<import('../../src/main/plugins/types').ActiveThemePayload | null>;
  pluginsReload?: () => Promise<import('../../src/main/plugins/types').PluginRuntimeSnapshot>;
  pluginsSetTheme?: (pluginId: string | null) => Promise<import('../../src/main/plugins/types').PluginActionResult>;
  pluginsSetVoice?: (pluginId: string | null) => Promise<import('../../src/main/plugins/types').PluginActionResult>;
  pluginsSetCompute?: (kind: import('../../src/main/plugins/types').ComputePluginKind, id: string | null) =>
    Promise<import('../../src/main/plugins/types').PluginActionResult>;
  pluginsSetAudio?: (
    patch: Partial<import('../../src/main/plugins/types').PluginAudioSettings>,
    opts?: { deferSave?: boolean },
  ) => Promise<import('../../src/main/plugins/types').PluginRuntimeSnapshot>;
  pluginsOpenDir?: (pluginKey?: string) => Promise<string>;
  pluginsReadReadme?: (pluginKey: string) => Promise<import('../../src/main/plugins/types').PluginReadmeResult>;
  pluginsImportFolder?: () => Promise<import('../../src/main/plugins/types').PluginImportResult>;
  pluginsImportZip?: () => Promise<import('../../src/main/plugins/types').PluginImportResult>;
  onPluginsState?: (
    cb: (snap: import('../../src/main/plugins/types').PluginRuntimeSnapshot) => void,
  ) => () => void;
  onPluginTheme?: (
    cb: (theme: import('../../src/main/plugins/types').ActiveThemePayload | null) => void,
  ) => () => void;
  onPluginEvent?: (cb: (ev: import('../../src/main/plugins/types').AppEvent) => void) => () => void;
  onLiveStatus: (cb: (payload: LiveSummary) => void) => () => void;
  onLiveSaved: (cb: (payload: { file?: string; name?: string; continuing?: boolean }) => void) => () => void;
  ready: () => Promise<void>;
  onFrame: (cb: (payload: StudioFramePayload) => void) => () => void;
  onProgress: (cb: (payload: ProgressPayload) => void) => () => void;
}
