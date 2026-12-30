import type {
  BanBondView,
  BanPoolOptionView,
  BanPoolView,
  BanSurvivorView,
  BountyView,
  ExtraEnemyView,
  ViewState,
  WaveView,
} from '../../src/engine/engine';
export type { SimBountyItem, SimBountySummary, SimCapBondEntry, SimCapBoostSource, SimDiagnosis, SimUnitLayerStat } from '../../src/main/sim-service';
export type { LiveBattleUnitStack } from '../../src/engine/attribution';
export type { BanPagerComboView, BanPhoneComboView } from '../../src/engine/engine';
import type { SimViewState } from '../../src/main/sim-service';
import type { LiveStatus } from '../../src/live/session';

export type {
  BanBondView,
  BanPoolOptionView,
  BanPoolView,
  BanSurvivorView,
  BountyView,
  ExtraEnemyView,
  LiveStatus,
  SimViewState,
  ViewState,
  WaveView,
};

export type OverlayPhase = 'idle' | 'prematch' | 'decision' | 'prep' | 'combat' | 'boss_prep' | 'boss_combat';
export type WidgetId = 'enemy' | 'sim' | 'boss_predict' | 'boss_damage' | 'ban_pool';
export type WidgetTheme = 'tactical' | 'hud';
export type ThemeOverride = 'hybrid' | 'tactical' | 'hud';

export interface WidgetAnchor {
  top?: number;
  bottom?: number;
  left?: number;
  right?: number;
  width: number;
  centerX?: boolean;
}

export interface WidgetLayoutSpec {
  id: WidgetId;
  visible: boolean;
  theme: WidgetTheme;
  variant: 'decision' | 'prep' | 'combat' | 'boss_hint' | 'normal' | 'boss' | 'boss_live' | 'prematch';
  anchor: WidgetAnchor;
  /** 单挂件手动等比缩放系数（默认 1，范围 0.6..1.5），在自动适配层上叠乘。 */
  scale: number;
}

export interface Point2D {
  /** Normalized viewport X in [0, 1] */
  x: number;
  /** Normalized viewport Y in [0, 1] */
  y: number;
}

/** Four corners of the 5x9 chessboard in normalized game-client coordinates (0..1). */
export interface BoardQuad {
  topLeft: Point2D;
  topRight: Point2D;
  bottomRight: Point2D;
  bottomLeft: Point2D;
}

export interface OverlayPreferences {
  enabled: boolean;
  railEnabled: boolean;
  collapsed: boolean;
  collapseShortcut: string;
  expandShortcut: string;
  themeOverride: ThemeOverride;
  /** 面板底色的不透明度（0~1）；null 用各面板的原始设计值。 */
  panelOpacity: number | null;
  drawerPercent: number;
  disabledWidgets: Partial<Record<WidgetId, boolean>>;
  positionOverrides: Partial<Record<OverlayPhase, Partial<Record<WidgetId, { x: number; y: number }>>>>;
  scaleOverrides: Partial<Record<OverlayPhase, Partial<Record<WidgetId, number>>>>;
  boardQuad: BoardQuad;
  /** 准备就绪 / 查看队友（商店收起）时的可选手动校准四角；为 null/缺省时按常规 boardQuad 透视自动推导。 */
  readyBoardQuad?: BoardQuad | null;
}

export interface OverlayRuntimeStatus {
  attached: boolean;
  /** 1080p 预览（仅开发者模式） */
  preview: boolean;
  mode: 'idle' | 'fullscreen' | 'windowed';
  railVisible: boolean;
  unlocked: boolean;
  unlockReason: 'none' | 'hotkey';
  widgetsHidden: boolean;
  targetTitle: string;
  calibrating: boolean;
}

/** Pre-wired contract for Stage 4 Auto-Formation. */
export interface FormationAction {
  type: 'move' | 'rotate' | 'swap_bench' | 'equip';
  uid: number;
  name: string;
  from?: { x: number; y: number };
  to?: { x: number; y: number };
  dir?: number;
  itemName?: string;
  label: string;
}

/** 站位求解（主进程 placement-service 的状态，见 src/main/placement-service.ts） */
export interface PlacementMoveView {
  type: 'move' | 'rotate' | 'swap_bench';
  uid: number;
  name: string;
  from?: { x: number; y: number };
  to?: { x: number; y: number };
  dir?: number;
  label: string;
}

export interface PlacementCandidateView {
  rank?: number;
  source: string;
  isBaseline: boolean;
  value: number | null;
  sim: { lpLost?: number | null; leaks?: number | null; battleLayers?: number | null; kills?: number | null };
}

export interface PlacementTileView {
  uid: number;
  name: string;
  chessId: string | null;
  x: number;
  y: number;
  dir: number;
  change: 'stay' | 'move' | 'rotate' | 'enter';
  from?: { x: number; y: number };
}

export interface PlacementViewState {
  status: 'idle' | 'unavailable' | 'running' | 'ready' | 'error';
  message: string;
  round: number | null;
  mapId: string | null;
  seat: number | null;
  requestedAt: number | null;
  result: {
    ok: boolean;
    error?: string;
    notes?: string[];
    enemyList?: Array<{ id: string; name: string; count: number; extra: boolean }>;
    seeds?: number;
    seconds?: number;
    baselineRank?: number | null;
    baseline?: PlacementCandidateView | null;
    candidates?: PlacementCandidateView[];
  } | null;
  moves: PlacementMoveView[];
  layout?: PlacementTileView[];
  benched?: Array<{ uid: number; name: string }>;
  options?: Array<{
    rank: number;
    isBaseline: boolean;
    value: number | null;
    lpLost: number | null;
    leaks: number | null;
    layout: PlacementTileView[];
    benched: Array<{ uid: number; name: string }>;
  }>;
}

export interface FormationPlan {
  mode: 'minimal' | 'full';
  objective: 'leak' | 'boss_damage';
  status: 'idle' | 'searching' | 'ready' | 'error';
  summary: string;
  deltaLabel: string;
  actions: FormationAction[];
}

/** Pre-wired contract for Stage 4 Boss Damage Calculation. */
export interface BossPredictUnit {
  uid: number;
  name: string;
  elite: boolean;
  damage: number;
  share: number;
  deathRisk: number;
}

export interface BossPredictState {
  status: 'pending_research' | 'idle' | 'running' | 'ready' | 'error';
  mode: 'solo_benchmark' | 'team_shared';
  round: number | null;
  bossName: string;
  totalDamage: number;
  poolSharePct: number | null;
  estimatedKillSec: number | null;
  units: BossPredictUnit[];
  capWarnings: string[];
  assumptions: string[];
}

export interface OverlayFramePayload {
  moduleReminder?: import('../../src/main/module-reminder').ModuleReminder;
  state: ViewState;
  listening: boolean;
  live: LiveStatus | null;
}

export interface OverlayBridgeApi {
  assetsBase: string;
  ready: () => Promise<void>;
  getPreferences: () => Promise<OverlayPreferences>;
  setPreferences: (patch: Partial<OverlayPreferences>, opts?: { deferSave?: boolean }) => Promise<OverlayPreferences>;
  resetLayout: () => Promise<OverlayPreferences>;
  setCalibrating: (on: boolean) => Promise<void>;
  toggleUnlock: () => Promise<boolean>;
  toggleWidgetsHidden?: () => Promise<boolean>;
  setHoverInteractive?: (on: boolean) => Promise<void>;
  setDrawerOpen?: (on: boolean) => Promise<void>;
  openStudio: () => Promise<void>;
  openModal?: (tab: 'sim' | 'team' | 'attr' | null) => Promise<void>;
  addMark: (note?: string) => Promise<unknown>;
  routeData: () => Promise<unknown>;
  terrainMap: (levelId: string, stage: string) => Promise<unknown>;
  simRun: (req?: { seat?: number; targetRound?: number; seeds?: number; force?: boolean }) => Promise<SimViewState>;
  placementGet?: () => Promise<PlacementViewState | null>;
  placementSolve?: (req?: { seeds?: number; k?: number }) => Promise<PlacementViewState | null>;
  placementClear?: () => Promise<PlacementViewState | null>;
  onPlacementState?: (cb: (state: PlacementViewState) => void) => () => void;
  onFrame: (cb: (payload: OverlayFramePayload) => void) => () => void;
  onSimState: (cb: (sim: SimViewState) => void) => () => void;
  onStatus: (cb: (status: OverlayRuntimeStatus) => void) => () => void;
  onPreferences: (cb: (prefs: OverlayPreferences) => void) => () => void;
  onCursor?: (cb: (pos: { x: number; y: number; inside: boolean }) => void) => () => void;
  onModal?: (cb: (payload: { tab: 'sim' | 'team' | 'attr' | null }) => void) => () => void;
  onWavePlanToggle?: (cb: () => void) => () => void;
  onDrawerToggle?: (cb: () => void) => () => void;
  onEscape?: (cb: () => void) => () => void;
  getPluginTheme?: () => Promise<import('../../src/main/plugins/types').ActiveThemePayload | null>;
  onPluginTheme?: (cb: (theme: import('../../src/main/plugins/types').ActiveThemePayload | null) => void) => () => void;
}

export interface RailBridgeApi {
  assetsBase: string;
  ready: () => Promise<void>;
  getPreferences: () => Promise<OverlayPreferences>;
  setPreferences: (patch: Partial<OverlayPreferences>, opts?: { deferSave?: boolean }) => Promise<OverlayPreferences>;
  toggleUnlock: () => Promise<boolean>;
  setCalibrating?: (on: boolean) => Promise<void>;
  resetLayout?: () => Promise<OverlayPreferences>;
  simRun: (req?: { force?: boolean }) => Promise<SimViewState>;
  onFrame: (cb: (payload: OverlayFramePayload) => void) => () => void;
  onSimState: (cb: (sim: SimViewState) => void) => () => void;
  onStatus: (cb: (status: OverlayRuntimeStatus) => void) => () => void;
  onPreferences: (cb: (prefs: OverlayPreferences) => void) => () => void;
  getPluginTheme?: () => Promise<import('../../src/main/plugins/types').ActiveThemePayload | null>;
  onPluginTheme?: (cb: (theme: import('../../src/main/plugins/types').ActiveThemePayload | null) => void) => () => void;
}

/** 求解用到的敌人，一行文字：宿主士兵×20、步兵×5；追加 粉碎攻坚手×1 */
export function placementEnemyText(list: Array<{ name: string; count: number; extra: boolean }> | undefined): string {
  if (!list || !list.length) return '';
  const fmt = (xs: typeof list) => xs.map((e) => `${e.name}×${e.count}`).join('、');
  const base = list.filter((e) => !e.extra);
  const extra = list.filter((e) => e.extra);
  return `${fmt(base) || '无'}${extra.length ? `；追加 ${fmt(extra)}` : ''}`;
}
