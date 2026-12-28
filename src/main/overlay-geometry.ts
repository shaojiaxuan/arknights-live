import type { WinInfo } from '../live/windows';

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

const NON_GAME_CLASS_RE =
  /^(?:Ghost$|Chrome_WidgetWin_|MozillaWindowClass|CabinetWClass|ExploreWClass|CASCADIA_HOSTING_WINDOW_CLASS|ConsoleWindowClass|ApplicationFrameWindow|Notepad|SunAwtFrame|mintty|VirtualConsoleClass|WeChatMainWndForPC|TXGuiFoundation)|QWindowToolSaveBits$/i;
const NON_GAME_TITLE_RE =
  /(?:[a-z]:\\|\/|arknights[-_]|^Arknights\s+Live\b|arknightsgamedata|对局实时记录|复盘与攻略|启动器|\blauncher\b|安装程序|\binstaller\b|更新程序|\bupdater\b|多开器|模拟器管理|\bmulti[- ]?instance\b|\bmanager\b)/i;
const NON_GAME_PROCESS_RE =
  /^(?:arknights-live|MuMuNxMain|MuMuManager|MuMuInstaller|MuMuMultiPlayer|NemuMultiPlayer|Launcher)\.exe$/i;
const GAME_TITLE_RE = /(?:明日方舟|\bArknights\b)/i;
const MUMU_PROCESS_RE = /^(?:MuMuNxDevice|MuMuPlayer|NemuPlayer)\.exe$/i;
const MUMU_DISPLAY_CLASS_RE = /^nemuwin$/i;
const MUMU_TITLE_RE = /(?:MuMu安卓设备|MuMu模拟器|MuMu\s*(?:Player|Android\s*Device))/i;
const UNITY_GAME_CLASS_RE = /^UnityWndClass$/i;
const EXACT_GAME_TITLE_RE = /^(?:明日方舟|Arknights)$/i;

export type AutoGameWindowCandidate = Pick<WinInfo, 'title' | 'className' | 'processName' | 'displayClass'>;

export function normalizeHwndString(hwnd: string | null | undefined): string {
  if (!hwnd) return '';
  const s = hwnd.trim();
  if (/^(?:\d+|0x[0-9a-f]+)$/i.test(s)) {
    try {
      return BigInt(s).toString();
    } catch {
      return s;
    }
  }
  return s;
}

/** 判断是否为真实的 MuMu 安卓模拟器主窗口（兼容 MuMu 12.5/NX/5.0、MuMu 12 与自定义改名实例，排除多开管理器与悬浮工具层）。 */
export function isMuMuEmulatorWindow(w: AutoGameWindowCandidate): boolean {
  if (!w?.title) return false;
  if (NON_GAME_CLASS_RE.test(w.className || '')) return false;
  if (NON_GAME_TITLE_RE.test(w.title)) return false;
  const proc = (w.processName || '').trim();
  if (proc && NON_GAME_PROCESS_RE.test(proc)) return false;
  if (MUMU_DISPLAY_CLASS_RE.test((w.displayClass || '').trim())) return true;
  if (MUMU_TITLE_RE.test(w.title)) {
    return !proc || MUMU_PROCESS_RE.test(proc);
  }
  return false;
}

/** 自动查找游戏窗口时，排除浏览器、资源管理器、终端、IDE、启动器/多开器及含项目路径的窗口，防止误吸附。 */
export function isAutoGameWindow(w: AutoGameWindowCandidate): boolean {
  if (!w?.title) return false;
  if (NON_GAME_CLASS_RE.test(w.className || '')) return false;
  if (NON_GAME_TITLE_RE.test(w.title)) return false;
  const proc = (w.processName || '').trim();
  if (proc && NON_GAME_PROCESS_RE.test(proc)) return false;
  return GAME_TITLE_RE.test(w.title) || isMuMuEmulatorWindow(w);
}

/**
 * 给候选游戏窗口打分（-1 表示非游戏窗口）：
 * - 优先 PC 官服真实渲染窗 `UnityWndClass` (+100)，高于任何非 Unity 过渡窗/辅助窗；
 * - 其次优先精确标题 `明日方舟` / `Arknights` (+20)；
 * - 其次识别带真实内嵌显示子窗 `nemuwin` 的 MuMu 模拟器实例 (+15) 或 MuMu 进程 (+10)；
 * - 同级别存在多个窗口时（如多开模拟器），优先当前前台窗口 (+40)。
 */
export function scoreAutoGameWindow(
  w: Pick<WinInfo, 'hwnd' | 'title' | 'className' | 'processName' | 'displayClass'>,
  preferredHwnd?: string | null,
): number {
  if (!isAutoGameWindow(w)) return -1;
  let score = 0;
  if (UNITY_GAME_CLASS_RE.test((w.className || '').trim())) score += 100;
  if (EXACT_GAME_TITLE_RE.test((w.title || '').trim())) score += 20;
  if (MUMU_DISPLAY_CLASS_RE.test((w.displayClass || '').trim())) score += 15;
  else if (MUMU_PROCESS_RE.test((w.processName || '').trim())) score += 10;
  if (GAME_TITLE_RE.test(w.title)) score += 5;
  const pref = normalizeHwndString(preferredHwnd);
  if (pref && normalizeHwndString(w.hwnd) === pref) score += 40;
  return score;
}

/** 从可见窗口列表中选出最可信的游戏主窗口（优先 UnityWndClass，其次 MuMu 实例，同级优先前台窗）。 */
export function pickAutoGameWindow<T extends Pick<WinInfo, 'hwnd' | 'title' | 'className' | 'processName' | 'displayClass'>>(
  windows: readonly T[],
  preferredHwnd?: string | null,
): T | null {
  const pref = normalizeHwndString(preferredHwnd);
  let best: T | null = null;
  let bestScore = -1;
  for (const w of windows) {
    const score = scoreAutoGameWindow(w, pref);
    if (score > bestScore) {
      bestScore = score;
      best = w;
    }
  }
  return best;
}

const EMU_DIAG_HINT_RE =
  /(?:明日方舟|\bArknights\b|UnityWndClass|\bmumu\w*|\bnemu\w*|\bdnplayer\w*|\bldplayer\w*|雷电|\bleidian\w*|\bbluestacks\w*|\bhd-player\w*|蓝叠|\bnox(?:player|vm)?\b|夜神|\byeshen\w*|\bmemu\w*|逍遥|\bwsa\w*|\bemulator\b|模拟器)/i;
const SYSTEM_SHELL_CLASS_RE = /^(?:Progman|WorkerW|Shell_TrayWnd|Shell_SecondaryTrayWnd|CEF-OSC-WIDGET)$/i;

export interface WindowDiagCandidate {
  hwnd: string;
  cls: string;
  title: string;
  auto: boolean;
  proc?: string;
  disp?: string;
  childCls?: string;
}

export interface WindowDiagUnmatched {
  cls: string;
  proc?: string;
  disp?: string;
  childCls?: string;
}

/**
 * 生成面向排障日志的窗口摘要（隐私安全）：
 * - candidates：命中游戏/已知常见模拟器特征（含雷电/蓝叠/夜神/逍遥/MuMu 等）的窗口，记录完整识别字段与是否通过自动识别；
 * - unmatched：其余非浏览器/非系统外壳可见窗口，仅记录类名、进程基名与渲染子窗类名（绝不落盘用户个人窗口标题），
 *   方便用户反馈“某小众模拟器不支持”时一眼从日志定位进程名与子窗类名。
 */
export function summarizeWindowDiagnostics(windows: readonly WinInfo[]): {
  candidates: WindowDiagCandidate[];
  unmatched: WindowDiagUnmatched[];
} {
  const candidates: WindowDiagCandidate[] = [];
  const unmatched: WindowDiagUnmatched[] = [];
  const seenUnmatched = new Set<string>();

  for (const w of windows) {
    if (!w) continue;
    const cls = (w.className || '').trim();
    const proc = (w.processName || '').trim();
    const disp = (w.displayClass || '').trim();
    const childCls = (w.childClass || '').trim();
    const auto = isAutoGameWindow(w);
    const looksLikeGameOrEmu =
      auto ||
      (!NON_GAME_CLASS_RE.test(cls) &&
        EMU_DIAG_HINT_RE.test(`${w.title} ${cls} ${proc} ${disp} ${childCls}`));

    if (looksLikeGameOrEmu) {
      if (candidates.length < 8) {
        candidates.push({
          hwnd: w.hwnd,
          cls,
          title: w.title,
          auto,
          ...(proc ? { proc } : {}),
          ...(disp ? { disp } : {}),
          ...(childCls ? { childCls } : {}),
        });
      }
      continue;
    }

    if (NON_GAME_CLASS_RE.test(cls) || SYSTEM_SHELL_CLASS_RE.test(cls)) continue;
    const key = `${proc}|${cls}|${disp}|${childCls}`;
    if (seenUnmatched.has(key)) continue;
    seenUnmatched.add(key);
    if (unmatched.length < 8) {
      unmatched.push({
        cls,
        ...(proc ? { proc } : {}),
        ...(disp ? { disp } : {}),
        ...(childCls ? { childCls } : {}),
      });
    }
  }
  return { candidates, unmatched };
}

export const RAIL_MIN_WIDTH = 112;
export const RAIL_DEFAULT_WIDTH = 156;
export const RAIL_MAX_WIDTH = 220;
export const RAIL_MIN_HEIGHT = 420;
export const RAIL_GAP_PX = 4;

/** 判断目标游戏客户区是否覆盖了整个屏幕（无边框全屏或独占全屏）。 */
export function isFullscreenClient(client: Rect, displayBounds: Rect, tolerance = 16): boolean {
  if (client.width <= 0 || client.height <= 0 || displayBounds.width <= 0 || displayBounds.height <= 0) {
    return false;
  }
  const coverW = client.width >= displayBounds.width - tolerance;
  const coverH = client.height >= displayBounds.height - tolerance;
  return coverW && coverH;
}

/**
 * 计算窗口化模式下的外侧窄侧栏位置（112–220px）；
 * - 若游戏为全屏或左右两侧空隙均不足 RAIL_MIN_WIDTH，返回 null（自动隐藏窄侧栏，仅保留游戏内悬浮层）。
 */
export function computeRailPlacement(
  gameOuter: Rect,
  workArea: Rect,
  displayBounds: Rect,
  preferredSide: 'auto' | 'left' | 'right' = 'right',
  desiredWidth = RAIL_DEFAULT_WIDTH,
): { bounds: Rect; side: 'left' | 'right' } | null {
  if (isFullscreenClient(gameOuter, displayBounds)) return null;
  if (workArea.height < RAIL_MIN_HEIGHT || gameOuter.width <= 0 || gameOuter.height <= 0) return null;

  const leftSpace = Math.max(0, gameOuter.x - workArea.x - RAIL_GAP_PX);
  const rightSpace = Math.max(0, workArea.x + workArea.width - (gameOuter.x + gameOuter.width) - RAIL_GAP_PX);

  const first: 'left' | 'right' =
    preferredSide === 'auto' ? (rightSpace >= leftSpace ? 'right' : 'left') : preferredSide;
  const second: 'left' | 'right' = first === 'left' ? 'right' : 'left';
  const space = { left: leftSpace, right: rightSpace };
  const side = space[first] >= RAIL_MIN_WIDTH ? first : space[second] >= RAIL_MIN_WIDTH ? second : null;
  if (!side) return null;

  const clampedDesired = Math.max(RAIL_MIN_WIDTH, Math.min(RAIL_MAX_WIDTH, desiredWidth));
  const width = Math.floor(Math.min(clampedDesired, space[side]));
  const height = Math.round(Math.min(workArea.height, Math.max(RAIL_MIN_HEIGHT, gameOuter.height)));
  const y = Math.round(Math.max(workArea.y, Math.min(gameOuter.y, workArea.y + workArea.height - height)));
  const x = Math.round(side === 'right' ? gameOuter.x + gameOuter.width + RAIL_GAP_PX : gameOuter.x - width - RAIL_GAP_PX);

  return { side, bounds: { x, y, width, height } };
}

/** 说明窗口化外侧栏显示或隐藏的具体原因（供运行日志定位“为何没侧栏”）。 */
export function describeRailHideReason(
  railEnabled: boolean,
  gameOuter: Rect,
  workArea: Rect,
  displayBounds: Rect,
): string {
  if (!railEnabled) return 'disabled';
  if (isFullscreenClient(gameOuter, displayBounds)) return 'fullscreen';
  if (workArea.height < RAIL_MIN_HEIGHT) return `workarea-short(${workArea.height}<${RAIL_MIN_HEIGHT})`;
  if (gameOuter.width <= 0 || gameOuter.height <= 0) return 'invalid-outer';
  const leftSpace = Math.max(0, gameOuter.x - workArea.x - RAIL_GAP_PX);
  const rightSpace = Math.max(0, workArea.x + workArea.width - (gameOuter.x + gameOuter.width) - RAIL_GAP_PX);
  if (leftSpace < RAIL_MIN_WIDTH && rightSpace < RAIL_MIN_WIDTH) {
    return `no-space(L=${Math.round(leftSpace)},R=${Math.round(rightSpace)}<${RAIL_MIN_WIDTH})`;
  }
  return 'hidden';
}
