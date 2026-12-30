import { DRAWER_SCALE, normalizeDrawerPercent } from '../engine/drawer-scale';
import { resolveOverlayShortcuts } from '../engine/collapse-shortcut';
import * as fs from 'node:fs';
import * as path from 'node:path';

export interface OverlayPoint2D {
  x: number;
  y: number;
}

export interface OverlayBoardQuad {
  topLeft: OverlayPoint2D;
  topRight: OverlayPoint2D;
  bottomRight: OverlayPoint2D;
  bottomLeft: OverlayPoint2D;
}

export type OverlayWidgetId = 'enemy' | 'sim' | 'boss_predict' | 'boss_damage' | 'ban_pool';
export type OverlayPhaseKey = 'idle' | 'prematch' | 'decision' | 'prep' | 'combat' | 'boss_prep' | 'boss_combat';
export type OverlayThemeOverride = 'hybrid' | 'tactical' | 'hud';

export interface OverlayPreferences {
  enabled: boolean;
  railEnabled: boolean;
  collapsed: boolean;
  collapseShortcut: string;
  expandShortcut: string;
  themeOverride: OverlayThemeOverride;
  /** 面板底色的不透明度：0 只剩文字与图标，1 完全不透明；null 用各面板的原始设计值。 */
  panelOpacity: number | null;
  drawerPercent: number;
  disabledWidgets: Partial<Record<OverlayWidgetId, boolean>>;
  positionOverrides: Partial<Record<OverlayPhaseKey, Partial<Record<OverlayWidgetId, { x: number; y: number }>>>>;
  scaleOverrides: Partial<Record<OverlayPhaseKey, Partial<Record<OverlayWidgetId, number>>>>;
  boardQuad: OverlayBoardQuad;
  readyBoardQuad?: OverlayBoardQuad | null;
}

export const DEFAULT_OVERLAY_BOARD_QUAD: OverlayBoardQuad = {
  topLeft: { x: 0.292, y: 0.188 },
  topRight: { x: 0.772, y: 0.188 },
  bottomRight: { x: 0.790, y: 0.524 },
  bottomLeft: { x: 0.268, y: 0.524 },
};

function isLegacyDefaultQuad(q: OverlayBoardQuad): boolean {
  const v1 =
    Math.abs(q.topLeft.x - 0.232) < 1e-4 &&
    Math.abs(q.topLeft.y - 0.268) < 1e-4 &&
    Math.abs(q.bottomRight.x - 0.905) < 1e-4 &&
    Math.abs(q.bottomRight.y - 0.688) < 1e-4;
  const v2 =
    Math.abs(q.topLeft.x - 0.285) < 1e-4 &&
    Math.abs(q.topLeft.y - 0.205) < 1e-4 &&
    Math.abs(q.bottomRight.x - 0.862) < 1e-4 &&
    Math.abs(q.bottomRight.y - 0.595) < 1e-4;
  const v3 =
    Math.abs(q.topLeft.x - 0.292) < 1e-4 &&
    Math.abs(q.topLeft.y - 0.204) < 1e-4 &&
    Math.abs(q.bottomRight.x - 0.789) < 1e-4 &&
    Math.abs(q.bottomRight.y - 0.524) < 1e-4;
  return v1 || v2 || v3;
}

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
  boardQuad: DEFAULT_OVERLAY_BOARD_QUAD,
  readyBoardQuad: null,
};

const WIDGET_IDS: OverlayWidgetId[] = ['enemy', 'sim', 'boss_predict', 'boss_damage', 'ban_pool'];

function validPt(p: unknown): p is OverlayPoint2D {
  if (!p || typeof p !== 'object') return false;
  const o = p as Record<string, unknown>;
  return (
    typeof o.x === 'number' &&
    typeof o.y === 'number' &&
    Number.isFinite(o.x) &&
    Number.isFinite(o.y) &&
    o.x >= 0 &&
    o.x <= 1 &&
    o.y >= 0 &&
    o.y <= 1
  );
}

function validQuad(q: unknown): q is OverlayBoardQuad {
  if (!q || typeof q !== 'object') return false;
  const o = q as Record<string, unknown>;
  return validPt(o.topLeft) && validPt(o.topRight) && validPt(o.bottomRight) && validPt(o.bottomLeft);
}

export function normalizeOverlayPreferences(
  raw: unknown,
  base: OverlayPreferences = DEFAULT_OVERLAY_PREFERENCES,
): OverlayPreferences {
  const obj = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {};
  // 悬浮窗视觉风格固定为 A/B 混合方案（边缘战术卡片 + 战场高透明 HUD），不再暴露用户切换
  const themeOverride: OverlayThemeOverride = 'hybrid';
  const panelOpacity =
    obj.panelOpacity === null
      ? null
      : typeof obj.panelOpacity === 'number' && Number.isFinite(obj.panelOpacity)
        ? Math.max(0, Math.min(1, obj.panelOpacity))
        : base.panelOpacity;

  const disabledWidgets: Partial<Record<OverlayWidgetId, boolean>> = { ...base.disabledWidgets };
  if (obj.disabledWidgets && typeof obj.disabledWidgets === 'object') {
    for (const id of WIDGET_IDS) {
      const v = (obj.disabledWidgets as Record<string, unknown>)[id];
      if (typeof v === 'boolean') disabledWidgets[id] = v;
    }
  }

  const positionOverrides: OverlayPreferences['positionOverrides'] =
    obj.positionOverrides && typeof obj.positionOverrides === 'object' ? {} : { ...base.positionOverrides };
  if (obj.positionOverrides && typeof obj.positionOverrides === 'object') {
    for (const [ph, map] of Object.entries(obj.positionOverrides as Record<string, unknown>)) {
      if (!map || typeof map !== 'object') continue;
      const clean: Partial<Record<OverlayWidgetId, { x: number; y: number }>> = {};
      for (const id of WIDGET_IDS) {
        const pt = (map as Record<string, unknown>)[id] as { x?: unknown; y?: unknown } | undefined;
        if (pt && Number.isFinite(Number(pt.x)) && Number.isFinite(Number(pt.y))) {
          clean[id] = {
            x: Math.max(0, Math.min(95, Number(pt.x))),
            y: Math.max(0, Math.min(92, Number(pt.y))),
          };
        }
      }
      if (Object.keys(clean).length > 0) {
        positionOverrides[ph as OverlayPhaseKey] = clean;
      }
    }
  }
  migrateBossDamagePhaseMap(positionOverrides);

  const scaleOverrides: OverlayPreferences['scaleOverrides'] =
    obj.scaleOverrides && typeof obj.scaleOverrides === 'object' ? {} : { ...base.scaleOverrides };
  if (obj.scaleOverrides && typeof obj.scaleOverrides === 'object') {
    for (const [ph, map] of Object.entries(obj.scaleOverrides as Record<string, unknown>)) {
      if (!map || typeof map !== 'object') continue;
      const clean: Partial<Record<OverlayWidgetId, number>> = {};
      for (const id of WIDGET_IDS) {
        const rawScale = Number((map as Record<string, unknown>)[id]);
        if (Number.isFinite(rawScale)) {
          const clamped = Number(Math.max(MIN_WIDGET_SCALE, Math.min(MAX_WIDGET_SCALE, rawScale)).toFixed(2));
          if (Math.abs(clamped - 1) >= 0.005) {
            clean[id] = clamped;
          }
        }
      }
      if (Object.keys(clean).length > 0) {
        scaleOverrides[ph as OverlayPhaseKey] = clean;
      }
    }
  }
  migrateBossDamagePhaseMap(scaleOverrides);

  const shortcuts = resolveOverlayShortcuts(
    obj.collapseShortcut,
    obj.expandShortcut,
    base.collapseShortcut,
    base.expandShortcut,
  );
  return {
    enabled: typeof obj.enabled === 'boolean' ? obj.enabled : base.enabled,
    collapsed: typeof obj.collapsed === 'boolean' ? obj.collapsed : base.collapsed,
    collapseShortcut: shortcuts.collapseShortcut,
    expandShortcut: shortcuts.expandShortcut,
    railEnabled: typeof obj.railEnabled === 'boolean' ? obj.railEnabled : base.railEnabled,
    themeOverride,
    panelOpacity,
    drawerPercent: normalizeDrawerPercent(obj.drawerPercent, base.drawerPercent),
    disabledWidgets,
    positionOverrides,
    scaleOverrides,
    boardQuad: validQuad(obj.boardQuad)
      ? (isLegacyDefaultQuad(obj.boardQuad) ? DEFAULT_OVERLAY_BOARD_QUAD : obj.boardQuad)
      : base.boardQuad,
    readyBoardQuad:
      obj.readyBoardQuad === null
        ? null
        : validQuad(obj.readyBoardQuad)
          ? obj.readyBoardQuad
          : (base.readyBoardQuad ?? null),
  };
}

/**
 * 统一 Boss 伤害条覆写归属（REQ-029）：
 * 若历史配置把 boss_damage 写在 boss_prep / idle 而 boss_combat 缺失，则自动迁移至 boss_combat 并清理旧键。
 */
function migrateBossDamagePhaseMap<T>(
  map: Partial<Record<OverlayPhaseKey, Partial<Record<OverlayWidgetId, T>>>>,
): void {
  const legacyPhases: OverlayPhaseKey[] = ['boss_prep', 'idle'];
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

/** 旧版 opacity 是叠在半透明底色上的整体系数；调过的按底色平均约 0.85 换算，没调过的保持原始设计。 */
function migrateOpacity(raw: any): unknown {
  if (!raw || typeof raw !== 'object' || 'panelOpacity' in raw) return raw;
  const old = raw.opacity;
  if (typeof old !== 'number' || !(old < 0.995)) return raw;
  return { ...raw, panelOpacity: Math.round(old * 85) / 100 };
}

export function loadOverlayPreferences(file: string): OverlayPreferences {
  try {
    if (!fs.existsSync(file)) return { ...DEFAULT_OVERLAY_PREFERENCES };
    return normalizeOverlayPreferences(migrateOpacity(JSON.parse(fs.readFileSync(file, 'utf8'))));
  } catch {
    return { ...DEFAULT_OVERLAY_PREFERENCES };
  }
}

export function saveOverlayPreferences(file: string, prefs: OverlayPreferences): OverlayPreferences {
  const clean = normalizeOverlayPreferences(prefs);
  try {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, JSON.stringify(clean, null, 2) + '\n', 'utf8');
  } catch {
    /* ignore disk errors */
  }
  return clean;
}
