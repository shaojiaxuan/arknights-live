import { DRAWER_SCALE, normalizeDrawerPercent } from '../../src/engine/drawer-scale.ts';
import type {
  BoardQuad,
  LiveStatus,
  OverlayPhase,
  OverlayPreferences,
  ThemeOverride,
  ViewState,
  WidgetAnchor,
  WidgetId,
  WidgetLayoutSpec,
  WidgetTheme,
} from './types';
import { resolveOverlayShortcuts } from '../../src/engine/collapse-shortcut.ts';
import { DEFAULT_BOARD_QUAD } from './board-projection.ts';

export const OVERLAY_REF_WIDTH = 1920;
export const OVERLAY_REF_HEIGHT = 1080;
export const MIN_AUTO_SCALE = 0.65;
export const MAX_AUTO_SCALE = 1.25;
export const MIN_WIDGET_SCALE = 0.6;
export const MAX_WIDGET_SCALE = 1.5;

export const DEFAULT_OVERLAY_PREFERENCES: OverlayPreferences = {
  enabled: true,
  railEnabled: true,
  collapsed: false,
  collapseShortcut: 'F7',
  expandShortcut: '`',
  themeOverride: 'hybrid',
  panelOpacity: null,
  drawerPercent: DRAWER_SCALE.default,
  disabledWidgets: {},
  positionOverrides: {},
  scaleOverrides: {},
  boardQuad: DEFAULT_BOARD_QUAD,
  readyBoardQuad: null,
};

export type ScaleOrigin =
  | 'top left'
  | 'top right'
  | 'bottom left'
  | 'bottom right'
  | 'bottom center'
  | 'top center';

export type ResizeHandleCorner = 'br' | 'bl' | 'tr' | 'tl';

/**
 * 统一解析挂件位置/缩放覆写所归属的阶段键（REQ-029）：
 * Boss 伤害条在作战期（boss_combat）、R15 休整滞留（boss_prep）与赛后滞留（idle）三态共用 boss_combat 坐标与缩放。
 */
export function resolveWidgetOverridePhase(phase: OverlayPhase, id: WidgetId): OverlayPhase {
  if (id === 'boss_damage' && (phase === 'boss_prep' || phase === 'idle')) {
    return 'boss_combat';
  }
  return phase;
}

/**
 * 自动适配层缩放倍率：以 1920×1080 为 100% 基准，按当前游戏客户区逻辑尺寸等比适配，
 * 避免小窗口或高 DPI 下固定 px 内容撑高遮挡棋盘与底部操作键。
 */
export function computeAutoScale(viewportWidth: number, viewportHeight: number): number {
  if (!Number.isFinite(viewportWidth) || !Number.isFinite(viewportHeight) || viewportWidth <= 0 || viewportHeight <= 0) {
    return 1;
  }
  const raw = Math.min(viewportWidth / OVERLAY_REF_WIDTH, viewportHeight / OVERLAY_REF_HEIGHT);
  return Number(Math.max(MIN_AUTO_SCALE, Math.min(MAX_AUTO_SCALE, raw)).toFixed(4));
}

/** 根据挂件宽度百分比换算 1920×1080 基准画布下的标准布局像素宽。 */
export function designWidthPx(anchorWidthPct: number): number {
  return Number(((OVERLAY_REF_WIDTH * anchorWidthPct) / 100).toFixed(1));
}

/** 根据挂件锚点自动匹配等比缩放原点，保证向贴边方向收缩而不漂移。 */
export function resolveScaleOrigin(anchor: WidgetAnchor): ScaleOrigin {
  if (anchor.centerX) {
    return anchor.bottom !== undefined ? 'bottom center' : 'top center';
  }
  if (anchor.right !== undefined) {
    return anchor.bottom !== undefined ? 'bottom right' : 'top right';
  }
  if (anchor.bottom !== undefined) {
    return 'bottom left';
  }
  return 'top left';
}

/** 根据缩放原点返回挂件对角的拖拽缩放手柄方位。 */
export function resolveResizeHandleCorner(origin: ScaleOrigin): ResizeHandleCorner {
  switch (origin) {
    case 'top right':
      return 'bl';
    case 'bottom left':
      return 'tr';
    case 'bottom right':
      return 'tl';
    case 'bottom center':
      return 'tr';
    case 'top center':
    case 'top left':
    default:
      return 'br';
  }
}

export type CompanionDotTone = 'idle' | 'starting' | 'waiting' | 'live' | 'error';

export type FullscreenTopBarMode = 'tab' | 'drawer' | 'edit_bar' | 'calib_bar';

/**
 * 解析全屏顶隙胶囊当前呈现形态：
 * - 4 角校准中：强制切为贴顶单行校准条（calib_bar），绝不展开长抽屉遮挡棋盘右上角点；
 * - 布局解锁中：切为贴顶单行布局编辑条（edit_bar），收起 Ban/叠层/协防正文，避免遮挡右上挂件拖拽；
 * - 常规穿透态：按悬停/F10 开关在收起拉片（tab）与完整战况抽屉（drawer）间切换。
 */
export function resolveFullscreenTopBarMode(input: {
  drawerOpen: boolean;
  unlocked: boolean;
  calibrating: boolean;
}): FullscreenTopBarMode {
  if (input.calibrating) return 'calib_bar';
  if (input.unlocked) return 'edit_bar';
  return input.drawerOpen ? 'drawer' : 'tab';
}

export interface CompanionStatusBadge {
  dot: CompanionDotTone;
  tabLabel: string;
  drawerTitle: string;
  drawerSub: string;
  railLabel: string;
  railRound: string;
}

/**
 * 统一解析全屏顶隙胶囊与窗口化窄侧栏的状态文案与指示灯：
 * 仅在真正收到赛前 Ban 位或局内对局帧（round > 0 / livePhase === 'playing'）时显示绿灯与「对局中」，
 * 避免抓包尚未就绪（starting）或尚未收到开局包（waiting）时误报「对局中」。
 */
export function resolveCompanionStatus(
  state: Pick<ViewState, 'phase' | 'round'> | null | undefined,
  listening: boolean,
  livePhase?: LiveStatus['phase'] | null,
): CompanionStatusBadge {
  const round = state?.round && state.round > 0 ? state.round : 0;
  const isPrematch = state?.phase === 'prematch' && round === 0;
  if (isPrematch) {
    return {
      dot: listening ? 'live' : 'idle',
      tabLabel: '赛前',
      drawerTitle: '赛前',
      drawerSub: 'Ban位',
      railLabel: '赛前',
      railRound: 'Ban',
    };
  }
  if (!listening) {
    const roundLbl = round ? `R${round}` : '伴侣';
    return {
      dot: 'idle',
      tabLabel: roundLbl,
      drawerTitle: roundLbl,
      drawerSub: '伴侣',
      railLabel: '待机',
      railRound: round ? `R${round}` : '—',
    };
  }
  const phase = livePhase ?? 'starting';
  if (phase === 'error') {
    return {
      dot: 'error',
      tabLabel: '启动异常',
      drawerTitle: '伴侣',
      drawerSub: '启动异常',
      railLabel: '启动异常',
      railRound: '—',
    };
  }
  if (phase === 'finishing') {
    return {
      dot: 'waiting',
      tabLabel: '保存中',
      drawerTitle: round ? `R${round}` : '伴侣',
      drawerSub: '保存中…',
      railLabel: '保存中',
      railRound: round ? `R${round}` : '—',
    };
  }
  if (round > 0 || phase === 'playing') {
    return {
      dot: 'live',
      tabLabel: round ? `R${round}` : '对局中',
      drawerTitle: round ? `R${round}` : '伴侣',
      drawerSub: '对局中',
      railLabel: '对局中',
      railRound: round ? `R${round}` : '—',
    };
  }
  if (phase === 'starting') {
    return {
      dot: 'starting',
      tabLabel: '启动中',
      drawerTitle: '伴侣',
      drawerSub: '启动中…',
      railLabel: '启动中',
      railRound: '—',
    };
  }
  return {
    dot: 'waiting',
    tabLabel: '待开局',
    drawerTitle: '伴侣',
    drawerSub: '等待开局',
    railLabel: '待开局',
    railRound: '—',
  };
}

/**
 * 将实时状态机 ViewState 映射为 6 阶段自动排布枚举：
 *   prematch / decision / prep / combat / boss_prep / boss_combat / idle
 */
export function resolveOverlayPhase(state: ViewState | null | undefined): OverlayPhase {
  if (!state) {
    return 'idle';
  }
  if (!state.round || state.round <= 0) {
    if ((state.phase === 'prematch' || state.phase === 'idle') && state.banPool?.bonds?.length) {
      return 'prematch';
    }
    return 'idle';
  }
  if (state.phase === 'idle') {
    return 'idle';
  }
  const inBattle =
    state.phase === 'battle' ||
    state.phase === 'waiting' ||
    state.phase === 'assist' ||
    state.phase === 'result';

  if (state.round >= 14) {
    return inBattle ? 'boss_combat' : 'boss_prep';
  }

  // 仅回合开局决策（悬赏/装备/机变，单人 3 选 1 / 多人 6 选 1，s2c 302 code=2）切入 decision 将敌情展开到底部居中；
  // 休整期三连三选一（state.options）与指令三选一（state.commandChoices）保持 prep，避免遮挡底部选牌区。
  const hasRoundDecision = Boolean(state.decision && state.decision.round === state.round);
  if (!inBattle && hasRoundDecision) {
    return 'decision';
  }
  return inBattle ? 'combat' : 'prep';
}

function applyTheme(base: WidgetTheme, override: ThemeOverride): WidgetTheme {
  if (override === 'tactical') return 'tactical';
  if (override === 'hud') return 'hud';
  return base;
}

const DEFAULT_BAN_ANCHOR: WidgetAnchor = { left: 5.55, bottom: 1.4, width: 62.1 };

type BaseWidgetSpec = Omit<WidgetLayoutSpec, 'scale'>;

const DEFAULT_SCRIPT: Record<OverlayPhase, Record<WidgetId, BaseWidgetSpec>> = {
  idle: {
    enemy: { id: 'enemy', visible: false, theme: 'hud', variant: 'prep', anchor: { top: 39.5, right: 1.2, width: 20.0 } },
    sim: { id: 'sim', visible: false, theme: 'tactical', variant: 'normal', anchor: { top: 1.4, left: 0.9, width: 13.5 } },
    boss_predict: { id: 'boss_predict', visible: false, theme: 'tactical', variant: 'boss', anchor: { top: 17.5, left: 8.4, width: 21.5 } },
    boss_damage: { id: 'boss_damage', visible: false, theme: 'tactical', variant: 'boss_live', anchor: { top: 17.5, left: 8.4, width: 21.5 } },
    ban_pool: { id: 'ban_pool', visible: false, theme: 'tactical', variant: 'prematch', anchor: DEFAULT_BAN_ANCHOR },
  },
  prematch: {
    enemy: { id: 'enemy', visible: false, theme: 'hud', variant: 'prep', anchor: { top: 39.5, right: 1.2, width: 20.0 } },
    sim: { id: 'sim', visible: false, theme: 'tactical', variant: 'normal', anchor: { top: 1.4, left: 0.9, width: 13.5 } },
    boss_predict: { id: 'boss_predict', visible: false, theme: 'tactical', variant: 'boss', anchor: { top: 17.5, left: 8.4, width: 21.5 } },
    boss_damage: { id: 'boss_damage', visible: false, theme: 'tactical', variant: 'boss_live', anchor: { top: 17.5, left: 8.4, width: 21.5 } },
    // 赛前贴左下覆盖被动「附加盟约」区：完全让出右侧地图 / 假想敌 / 特训敌人、上方核心盟约选组区与右下「准备就绪」
    ban_pool: { id: 'ban_pool', visible: true, theme: 'tactical', variant: 'prematch', anchor: DEFAULT_BAN_ANCHOR },
  },
  decision: {
    enemy: {
      id: 'enemy',
      visible: true,
      theme: 'tactical',
      variant: 'decision',
      anchor: { bottom: 1.6, left: 50, centerX: true, width: 60 },
    },
    sim: { id: 'sim', visible: false, theme: 'tactical', variant: 'normal', anchor: { top: 1.4, left: 0.9, width: 13.5 } },
    boss_predict: { id: 'boss_predict', visible: false, theme: 'tactical', variant: 'boss', anchor: { top: 17.5, left: 8.4, width: 21.5 } },
    boss_damage: { id: 'boss_damage', visible: false, theme: 'tactical', variant: 'boss_live', anchor: { top: 17.5, left: 8.4, width: 21.5 } },
    ban_pool: { id: 'ban_pool', visible: false, theme: 'tactical', variant: 'prematch', anchor: DEFAULT_BAN_ANCHOR },
  },
  prep: {
    // 右侧技能头像（y: 24%..37%）正下方红门空地，位于游戏画面上方采用高可读极简 HUD（风格 B）
    enemy: {
      id: 'enemy',
      visible: true,
      theme: 'hud',
      variant: 'prep',
      anchor: { top: 39.5, right: 1.2, width: 21.5 },
    },
    // 左上可遮挡退出区（风格 A）：展示「0 漏」/漏怪告警 + 完整预计叠层胶囊（右缘 23.4%，远避 29.5% 首个盟约圆）
    sim: {
      id: 'sim',
      visible: true,
      theme: 'tactical',
      variant: 'normal',
      anchor: { top: 1.4, left: 0.9, width: 22.5 },
    },
    boss_predict: { id: 'boss_predict', visible: false, theme: 'tactical', variant: 'boss', anchor: { top: 17.5, left: 8.4, width: 21.5 } },
    boss_damage: { id: 'boss_damage', visible: false, theme: 'tactical', variant: 'boss_live', anchor: { top: 17.5, left: 8.4, width: 21.5 } },
    ban_pool: { id: 'ban_pool', visible: false, theme: 'tactical', variant: 'prematch', anchor: DEFAULT_BAN_ANCHOR },
  },
  combat: {
    // 作战期仅保留左上退出区紧凑进度胶囊（风格 A）
    enemy: {
      id: 'enemy',
      visible: true,
      theme: 'tactical',
      variant: 'combat',
      anchor: { top: 1.4, left: 0.9, width: 22.5 },
    },
    sim: { id: 'sim', visible: false, theme: 'tactical', variant: 'normal', anchor: { top: 1.4, left: 0.9, width: 13.5 } },
    boss_predict: { id: 'boss_predict', visible: false, theme: 'tactical', variant: 'boss', anchor: { top: 17.5, left: 8.4, width: 21.5 } },
    boss_damage: { id: 'boss_damage', visible: false, theme: 'tactical', variant: 'boss_live', anchor: { top: 17.5, left: 8.4, width: 21.5 } },
    ban_pool: { id: 'ban_pool', visible: false, theme: 'tactical', variant: 'prematch', anchor: DEFAULT_BAN_ANCHOR },
  },
  boss_prep: {
    // Boss 机制提醒落于左侧水域下方（风格 B），避开右侧 Boss 本体与技能头像
    enemy: {
      id: 'enemy',
      visible: true,
      theme: 'hud',
      variant: 'boss_hint',
      anchor: { top: 56, left: 8.4, width: 21.5 },
    },
    sim: { id: 'sim', visible: false, theme: 'tactical', variant: 'normal', anchor: { top: 1.4, left: 0.9, width: 13.5 } },
    // 盟约栏正下方左崖空地（top >= 17.5%），严禁遮挡首个盟约圆与最左 4 人头像
    boss_predict: {
      id: 'boss_predict',
      visible: true,
      theme: 'tactical',
      variant: 'boss',
      anchor: { top: 17.5, left: 8.4, width: 21.5 },
    },
    boss_damage: { id: 'boss_damage', visible: false, theme: 'tactical', variant: 'boss_live', anchor: { top: 17.5, left: 8.4, width: 21.5 } },
    ban_pool: { id: 'ban_pool', visible: false, theme: 'tactical', variant: 'prematch', anchor: DEFAULT_BAN_ANCHOR },
  },
  boss_combat: {
    enemy: { id: 'enemy', visible: false, theme: 'hud', variant: 'boss_hint', anchor: { top: 56, left: 8.4, width: 21.5 } },
    sim: { id: 'sim', visible: false, theme: 'tactical', variant: 'normal', anchor: { top: 1.4, left: 0.9, width: 13.5 } },
    boss_predict: { id: 'boss_predict', visible: false, theme: 'tactical', variant: 'boss', anchor: { top: 17.5, left: 8.4, width: 21.5 } },
    // 盟约栏正下方左崖空地，避开首个盟约圆、最左 4 人头像与右侧原生前三榜
    boss_damage: {
      id: 'boss_damage',
      visible: true,
      theme: 'tactical',
      variant: 'boss_live',
      anchor: { top: 17.5, left: 8.4, width: 21.5 },
    },
    ban_pool: { id: 'ban_pool', visible: false, theme: 'tactical', variant: 'prematch', anchor: DEFAULT_BAN_ANCHOR },
  },
};

export function computePhaseLayout(
  phase: OverlayPhase,
  prefs: OverlayPreferences = DEFAULT_OVERLAY_PREFERENCES,
): Record<WidgetId, WidgetLayoutSpec> {
  const base = DEFAULT_SCRIPT[phase] || DEFAULT_SCRIPT.idle;
  const out = {} as Record<WidgetId, WidgetLayoutSpec>;

  (Object.keys(base) as WidgetId[]).forEach((id) => {
    const spec = base[id];
    const disabled = Boolean(prefs.disabledWidgets?.[id]);
    const overridePhase = resolveWidgetOverridePhase(phase, id);
    const overridePos =
      prefs.positionOverrides?.[overridePhase]?.[id] ??
      (id === 'boss_damage' ? prefs.positionOverrides?.[phase]?.[id] : undefined);
    const anchor: WidgetAnchor = overridePos
      ? {
          left: Math.max(0, Math.min(95, overridePos.x)),
          top: Math.max(0, Math.min(92, overridePos.y)),
          width: spec.anchor.width,
        }
      : { ...spec.anchor };

    const rawScale =
      prefs.scaleOverrides?.[overridePhase]?.[id] ??
      (id === 'boss_damage' ? prefs.scaleOverrides?.[phase]?.[id] : undefined);
    const scale =
      rawScale !== undefined && Number.isFinite(rawScale)
        ? Number(Math.max(MIN_WIDGET_SCALE, Math.min(MAX_WIDGET_SCALE, rawScale)).toFixed(2))
        : 1;

    out[id] = {
      ...spec,
      visible: spec.visible && !disabled,
      theme: applyTheme(spec.theme, prefs.themeOverride),
      anchor,
      scale,
    };
  });

  return out;
}

export function anchorToStyle(anchor: WidgetAnchor): Record<string, string> {
  const style: Record<string, string> = {
    width: `${anchor.width}%`,
  };
  if (anchor.top !== undefined) style.top = `${anchor.top}%`;
  if (anchor.bottom !== undefined) style.bottom = `${anchor.bottom}%`;
  if (anchor.left !== undefined) style.left = `${anchor.left}%`;
  if (anchor.right !== undefined) style.right = `${anchor.right}%`;
  if (anchor.centerX) style.transform = 'translateX(-50%)';
  return style;
}

/** 仅返回外层定位样式（不含百分比宽度），配合内层 1080p 基准缩放盒使用。 */
export function anchorToPositionStyle(anchor: WidgetAnchor): Record<string, string> {
  const style: Record<string, string> = {};
  if (anchor.top !== undefined) style.top = `${anchor.top}%`;
  if (anchor.bottom !== undefined) style.bottom = `${anchor.bottom}%`;
  if (anchor.left !== undefined) style.left = `${anchor.left}%`;
  if (anchor.right !== undefined) style.right = `${anchor.right}%`;
  if (anchor.centerX) style.transform = 'translateX(-50%)';
  return style;
}

export function normalizeOverlayPreferences(
  raw: unknown,
  fallback: OverlayPreferences = DEFAULT_OVERLAY_PREFERENCES,
): OverlayPreferences {
  const obj = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {};
  const themeOverride: ThemeOverride = 'hybrid';
  const panelOpacity =
    obj.panelOpacity === null
      ? null
      : typeof obj.panelOpacity === 'number' && Number.isFinite(obj.panelOpacity)
        ? Math.max(0, Math.min(1, obj.panelOpacity))
        : fallback.panelOpacity;

  const disabledWidgets: Partial<Record<WidgetId, boolean>> = { ...fallback.disabledWidgets };
  if (obj.disabledWidgets && typeof obj.disabledWidgets === 'object') {
    for (const id of ['enemy', 'sim', 'boss_predict', 'boss_damage', 'ban_pool'] as WidgetId[]) {
      const v = (obj.disabledWidgets as Record<string, unknown>)[id];
      if (typeof v === 'boolean') disabledWidgets[id] = v;
    }
  }

  const positionOverrides: OverlayPreferences['positionOverrides'] =
    obj.positionOverrides && typeof obj.positionOverrides === 'object' ? {} : { ...fallback.positionOverrides };
  if (obj.positionOverrides && typeof obj.positionOverrides === 'object') {
    for (const [ph, map] of Object.entries(obj.positionOverrides as Record<string, unknown>)) {
      if (!map || typeof map !== 'object') continue;
      const cleanPhase: Partial<Record<WidgetId, { x: number; y: number }>> = {};
      for (const id of ['enemy', 'sim', 'boss_predict', 'boss_damage', 'ban_pool'] as WidgetId[]) {
        const pt = (map as Record<string, unknown>)[id] as { x?: unknown; y?: unknown } | undefined;
        if (pt && Number.isFinite(Number(pt.x)) && Number.isFinite(Number(pt.y))) {
          cleanPhase[id] = {
            x: Math.max(0, Math.min(95, Number(pt.x))),
            y: Math.max(0, Math.min(92, Number(pt.y))),
          };
        }
      }
      if (Object.keys(cleanPhase).length > 0) {
        positionOverrides[ph as OverlayPhase] = cleanPhase;
      }
    }
  }
  migrateBossDamagePhaseMap(positionOverrides);

  const scaleOverrides: OverlayPreferences['scaleOverrides'] =
    obj.scaleOverrides && typeof obj.scaleOverrides === 'object' ? {} : { ...fallback.scaleOverrides };
  if (obj.scaleOverrides && typeof obj.scaleOverrides === 'object') {
    for (const [ph, map] of Object.entries(obj.scaleOverrides as Record<string, unknown>)) {
      if (!map || typeof map !== 'object') continue;
      const cleanPhase: Partial<Record<WidgetId, number>> = {};
      for (const id of ['enemy', 'sim', 'boss_predict', 'boss_damage', 'ban_pool'] as WidgetId[]) {
        const rawScale = Number((map as Record<string, unknown>)[id]);
        if (Number.isFinite(rawScale)) {
          const clamped = Number(Math.max(MIN_WIDGET_SCALE, Math.min(MAX_WIDGET_SCALE, rawScale)).toFixed(2));
          if (Math.abs(clamped - 1) >= 0.005) {
            cleanPhase[id] = clamped;
          }
        }
      }
      if (Object.keys(cleanPhase).length > 0) {
        scaleOverrides[ph as OverlayPhase] = cleanPhase;
      }
    }
  }
  migrateBossDamagePhaseMap(scaleOverrides);

  const boardQuad = isValidBoardQuad(obj.boardQuad) ? obj.boardQuad : fallback.boardQuad;
  const readyBoardQuad =
    obj.readyBoardQuad === null
      ? null
      : isValidBoardQuad(obj.readyBoardQuad)
        ? obj.readyBoardQuad
        : (fallback.readyBoardQuad ?? null);

  const shortcuts = resolveOverlayShortcuts(
    obj.collapseShortcut,
    obj.expandShortcut,
    fallback.collapseShortcut,
    fallback.expandShortcut,
  );
  return {
    enabled: typeof obj.enabled === 'boolean' ? obj.enabled : fallback.enabled,
    railEnabled: typeof obj.railEnabled === 'boolean' ? obj.railEnabled : fallback.railEnabled,
    collapsed: typeof obj.collapsed === 'boolean' ? obj.collapsed : fallback.collapsed,
    collapseShortcut: shortcuts.collapseShortcut,
    expandShortcut: shortcuts.expandShortcut,
    themeOverride,
    panelOpacity,
    drawerPercent: normalizeDrawerPercent(obj.drawerPercent, fallback.drawerPercent),
    disabledWidgets,
    positionOverrides,
    scaleOverrides,
    boardQuad,
    readyBoardQuad,
  };
}

function migrateBossDamagePhaseMap<T>(
  map: Partial<Record<OverlayPhase, Partial<Record<WidgetId, T>>>>,
): void {
  const legacyPhases: OverlayPhase[] = ['boss_prep', 'idle'];
  for (const ph of legacyPhases) {
    const entry = map[ph];
    if (!entry || entry.boss_damage === undefined) continue;
    if (map.boss_combat?.boss_damage === undefined) {
      map.boss_combat = { ...(map.boss_combat || {}), boss_damage: entry.boss_damage };
    }
    const { boss_damage: _drop, ...rest } = entry;
    if (Object.keys(rest).length > 0) {
      map[ph] = rest;
    } else {
      delete map[ph];
    }
  }
}

function isValidPoint(p: unknown): p is { x: number; y: number } {
  if (!p || typeof p !== 'object') return false;
  const obj = p as Record<string, unknown>;
  return (
    typeof obj.x === 'number' &&
    typeof obj.y === 'number' &&
    Number.isFinite(obj.x) &&
    Number.isFinite(obj.y) &&
    obj.x >= 0 &&
    obj.x <= 1 &&
    obj.y >= 0 &&
    obj.y <= 1
  );
}

export function isValidBoardQuad(q: unknown): q is BoardQuad {
  if (!q || typeof q !== 'object') return false;
  const obj = q as Record<string, unknown>;
  return (
    isValidPoint(obj.topLeft) &&
    isValidPoint(obj.topRight) &&
    isValidPoint(obj.bottomRight) &&
    isValidPoint(obj.bottomLeft)
  );
}
