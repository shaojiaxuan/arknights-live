import type { BrowserWindow, BrowserWindowConstructorOptions, Screen } from 'electron';
import {
  computeRailPlacement,
  describeRailHideReason,
  isFullscreenClient,
  normalizeHwndString,
  pickAutoGameWindow,
  scoreAutoGameWindow,
  summarizeWindowDiagnostics,
  type Rect,
} from './overlay-geometry';
import {
  DEFAULT_OVERLAY_PREFERENCES,
  loadOverlayPreferences,
  normalizeOverlayPreferences,
  OverlayPreferences,
  saveOverlayPreferences,
} from './overlay-prefs';
import type { WatchWindow, WindowSample } from '../live/window-watch';
import type { WinInfo } from '../live/windows';

export interface OverlayRuntimeStatus {
  attached: boolean;
  mode: 'idle' | 'fullscreen' | 'windowed';
  /** 当前外侧窄侧栏是否可见（全屏或侧边空隙不足/关闭时为 false，全屏顶隙下拉栏自动接管）。 */
  railVisible: boolean;
  /** 仅表示「布局编辑态（F9 / 解锁拖拽 / 4角校准）」，不再与临时悬停/弹窗耦合。 */
  unlocked: boolean;
  unlockReason: 'none' | 'hotkey';
  /** 一键隐屏态：隐藏战场数据挂件，仅保留顶隙轻量恢复拉片或 F10 唤回。 */
  widgetsHidden: boolean;
  preview: boolean;
  targetTitle: string;
  calibrating: boolean;
}

type OverlayDisplays = Pick<Screen, 'screenToDipRect' | 'getDisplayMatching' | 'getPrimaryDisplay'>;

export interface OverlayControllerOptions {
  createWindow: (opts: BrowserWindowConstructorOptions) => BrowserWindow;
  displays: OverlayDisplays;
  watch: WatchWindow;
  findWindows?: () => Promise<WinInfo[]>;
  overlayHtml: string;
  overlayPreload: string;
  railHtml: string;
  railPreload: string;
  preferencesFile: string;
  onStatusChanged?: (status: OverlayRuntimeStatus) => void;
  onPreferencesChanged?: (prefs: OverlayPreferences) => void;
  onForegroundChange?: (active: boolean) => void;
  onEscapeCaptureChange?: (active: boolean) => void;
  onF8Mark?: () => void;
  onLog?: (level: 'info' | 'warn' | 'error', msg: string, meta?: Record<string, unknown>) => void;
}

function nativeHandleString(win: BrowserWindow | null): string | null {
  if (!win || win.isDestroyed() || typeof win.getNativeWindowHandle !== 'function') return null;
  try {
    const h = win.getNativeWindowHandle();
    return h.length >= 8 ? h.readBigUInt64LE().toString() : String(h.readUInt32LE());
  } catch {
    return null;
  }
}

function sameRect(a: Rect | null, b: Rect | null): boolean {
  return Boolean(a && b && a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height);
}

/**
 * 统一调度 v2 实战双窗：
 * - GameOverlayWindow：透明无边框置顶画布，精准贴合目标游戏客户区（全屏/窗口一套布局）；
 *   默认 setIgnoreMouseEvents(true, { forward: true })（点击 100% 穿透游戏，悬停可查敌情路径）；
 *   光标落在直点按钮 / 方案 B 顶隙下拉栏 / 弹窗卡片时临时放行点击，移出立刻恢复穿透；
 *   仅按 F9 / 点「解锁」/ 进「4角校准」时进入布局编辑态。
 * - SideRailWindow：窗口化且两侧留空 >= 112px 时自动贴靠在游戏外侧的不抢焦点窄侧栏，全屏时自动隐藏并由顶隙下拉栏接管。
 */
export class OverlayController {
  private prefs: OverlayPreferences;
  private overlayWin: BrowserWindow | null = null;
  private railWin: BrowserWindow | null = null;
  private overlayReady = false;
  private railReady = false;

  private active = false;
  private previewMode = false;
  /** 开始预览前正在跟随的目标；退出预览时恢复，hwnd 为 null 表示自动查找 */
  private followBeforePreview: { hwnd: string | null } | null = null;
  private autoDiscover = false;
  private targetHwnd: string | null = null;
  private targetTitle = '';
  private stopWatch: (() => void) | null = null;
  private retryTimer: NodeJS.Timeout | null = null;
  private generation = 0;
  private reprobeInflight = false;
  private lastReprobeAt = 0;
  private lastReprobeFg = '';

  private hotkeyUnlocked = false;
  private hoverInteractive = false;
  private drawerOpen = false;
  private lastCollapseToggleAt = 0;
  private railVisible = false;
  private lastF8At = 0;
  private lastHotkeyToggleAt = 0;
  private lastDrawerToggleAt = 0;
  private lastWaveToggleAt = 0;
  private lastEscAt = 0;
  private calibrating = false;
  private modalTab: 'sim' | 'team' | 'attr' | null = null;
  private lastAppliedInteractive: boolean | null = null;
  private lastEscCaptureActive = false;

  private lastOverlayBounds: Rect | null = null;
  private lastRailBounds: Rect | null = null;
  /** 当前可停靠位置。收起期间仍跟随窗口变化，恢复时不能沿用收起前的坐标。 */
  private availableRailBounds: Rect | null = null;
  private lastMode: OverlayRuntimeStatus['mode'] = 'idle';

  private lastFramePayload: unknown = null;
  private lastSimPayload: unknown = null;
  private lastThemePayload: unknown = null;
  private lastStatusSig = '';
  private lastCursorSig = '';
  private lastFgActive = false;
  private loggedVisible = false;
  private lastHideLogKey = '';
  private lastDiscoverEmptyLogged = false;
  private lastModeLogSig = '';
  private prefsSaveTimer: NodeJS.Timeout | null = null;
  private prefsDirty = false;

  constructor(private readonly opts: OverlayControllerOptions) {
    this.prefs = loadOverlayPreferences(opts.preferencesFile);
  }

  private log(level: 'info' | 'warn' | 'error', msg: string, meta?: Record<string, unknown>): void {
    this.opts.onLog?.(level, msg, meta);
  }

  private schedulePreferencesSave(): void {
    this.prefsDirty = true;
    if (this.prefsSaveTimer) clearTimeout(this.prefsSaveTimer);
    this.prefsSaveTimer = setTimeout(() => {
      this.prefsSaveTimer = null;
      this.flushPreferencesSave();
    }, 250);
    this.prefsSaveTimer.unref?.();
  }

  flushPreferencesSave(): void {
    if (this.prefsSaveTimer) {
      clearTimeout(this.prefsSaveTimer);
      this.prefsSaveTimer = null;
    }
    if (!this.prefsDirty) return;
    this.prefsDirty = false;
    this.prefs = saveOverlayPreferences(this.opts.preferencesFile, this.prefs);
  }

  getPreferences(): OverlayPreferences {
    return { ...this.prefs };
  }

  setPreferences(patch: unknown, opts?: { deferSave?: boolean }): OverlayPreferences {
    const previous = this.prefs;
    const merged = patch && typeof patch === 'object' ? { ...this.prefs, ...(patch as Record<string, unknown>) } : this.prefs;
    const normalized = normalizeOverlayPreferences(merged, this.prefs);
    if (opts?.deferSave) {
      this.prefs = normalized;
      this.schedulePreferencesSave();
    } else {
      if (this.prefsSaveTimer) {
        clearTimeout(this.prefsSaveTimer);
        this.prefsSaveTimer = null;
      }
      this.prefsDirty = false;
      this.prefs = saveOverlayPreferences(this.opts.preferencesFile, normalized);
    }
    const collapseChanged = previous.collapsed !== this.prefs.collapsed;
    const railChanged = previous.railEnabled !== this.prefs.railEnabled;
    if (collapseChanged || railChanged) this.syncRail();
    if (collapseChanged) {
      // 移除旧热区后先交还鼠标。收起时关闭所有编辑态和弹窗，避免空白画布继续拦截游戏输入。
      this.hoverInteractive = false;
      this.lastCursorSig = '';
      if (this.prefs.collapsed) this.handleEscape('ui');
      else this.syncClickThrough();
    }
    if (collapseChanged || railChanged) this.emitStatus();
    this.pushPreferences();
    return this.getPreferences();
  }

  resetLayout(): OverlayPreferences {
    if (this.prefsSaveTimer) {
      clearTimeout(this.prefsSaveTimer);
      this.prefsSaveTimer = null;
    }
    this.prefsDirty = false;
    this.prefs = saveOverlayPreferences(this.opts.preferencesFile, {
      ...this.prefs,
      disabledWidgets: {},
      positionOverrides: {},
      scaleOverrides: {},
      drawerPercent: DEFAULT_OVERLAY_PREFERENCES.drawerPercent,
      boardQuad: DEFAULT_OVERLAY_PREFERENCES.boardQuad,
      readyBoardQuad: DEFAULT_OVERLAY_PREFERENCES.readyBoardQuad,
    });
    this.pushPreferences();
    return this.getPreferences();
  }

  isActive(): boolean {
    return this.active;
  }

  isAttached(): boolean {
    return this.active && (this.previewMode || this.targetHwnd !== null);
  }

  isPreviewMode(): boolean {
    return this.previewMode;
  }

  isForegroundActive(): boolean {
    return this.lastFgActive;
  }

  isEscapeCaptureActive(): boolean {
    return this.lastEscCaptureActive;
  }

  /**
   * 消费来自提权抓包脚本（live-capture.ps1）的热键事件，解决提权游戏全屏前台时 UIPI 阻断问题。
   * 校验前台窗口为目标游戏或自身悬浮/侧栏后，经现有去重入口分发，与普通态 globalShortcut/watch-window 共存不重复触发。
   */
  handleElevatedHotkey(key: string, foreground?: string): boolean {
    if (!this.active || this.previewMode) return false;
    const fg = (foreground ?? '').trim();
    const ownOverlay = nativeHandleString(this.overlayWin);
    const ownRail = nativeHandleString(this.railWin);
    const fgMatches =
      (fg !== '' &&
        (fg === this.targetHwnd ||
          (ownOverlay !== null && fg === ownOverlay) ||
          (ownRail !== null && fg === ownRail))) ||
      (fg === '' && this.lastFgActive);
    if (!fgMatches) return false;
    switch (key) {
      case 'F8':
        this.triggerF8Mark('probe');
        return true;
      case 'F9':
        this.toggleHotkeyUnlock('probe');
        return true;
      case 'Collapse':
        if (!this.prefs.collapseShortcut) return false;
        this.toggleCollapsed('probe');
        return true;
      case 'F10':
        this.toggleDrawer('probe');
        return true;
      case '`':
        if (!this.prefs.expandShortcut) return false;
        this.toggleWavePlanExpand('probe');
        return true;
      case 'Escape':
        if (!this.lastEscCaptureActive) return false;
        this.handleEscape('probe');
        return true;
      default:
        return false;
    }
  }

  /** 返回当前已吸附的真实游戏窗口句柄与标题（预览模式或未吸附时返回 null）。 */
  getTargetWindow(): { hwnd: string; title: string } | null {
    if (!this.active || this.previewMode || !this.targetHwnd) return null;
    return { hwnd: this.targetHwnd, title: this.targetTitle || '明日方舟' };
  }

  getStatus(): OverlayRuntimeStatus {
    const unlocked = this.isUnlocked();
    return {
      attached: this.isAttached(),
      preview: this.previewMode,
      mode: this.lastMode,
      railVisible: this.railVisible,
      unlocked,
      unlockReason: unlocked ? 'hotkey' : 'none',
      widgetsHidden: this.prefs.collapsed,
      targetTitle: this.targetTitle,
      calibrating: this.calibrating,
    };
  }

  /** 启动跟随目标游戏窗口（hwnd 可选，缺省则自动查找明日方舟 / MuMu 模拟器窗口）。 */
  start(hwnd?: string | null, title?: string | null): OverlayRuntimeStatus {
    this.stop();
    this.active = true;
    this.previewMode = false;
    this.lastDiscoverEmptyLogged = false;
    this.lastHideLogKey = '';
    this.loggedVisible = false;
    this.lastModeLogSig = '';
    this.ensureWindows();
    if (hwnd && /^(?:\d+|0x[0-9a-f]+)$/i.test(hwnd)) {
      this.autoDiscover = false;
      const cleanTitle = (title ?? '').trim() || '目标游戏窗口';
      this.log('info', 'start manual hwnd', { hwnd: BigInt(hwnd).toString(), title: cleanTitle });
      this.attachHwnd(BigInt(hwnd).toString(), cleanTitle);
    } else {
      this.autoDiscover = true;
      this.log('info', 'start auto-discover');
      void this.discoverTarget();
    }
    this.emitStatus();
    return this.getStatus();
  }

  /** 预览模式（仅开发态）：按物理 1920×1080（自动换算 DPI 缩放并限幅在工作区内）预览悬浮层与窄侧栏。 */
  startPreview(): OverlayRuntimeStatus {
    const follow = this.previewMode
      ? this.followBeforePreview
      : this.active
        ? { hwnd: this.autoDiscover ? null : this.targetHwnd }
        : null;
    this.stop();
    this.followBeforePreview = follow;
    this.active = true;
    this.previewMode = true;
    this.targetTitle = '预览模式（1920×1080）';
    this.lastMode = 'windowed';
    this.ensureWindows();
    const display = this.opts.displays.getPrimaryDisplay();
    const work = display.workArea;
    const physDip = this.opts.displays.screenToDipRect(null, { x: 0, y: 0, width: 1920, height: 1080 });
    const fitW = Math.min(work.width, physDip.width);
    const fitH = Math.min(work.height, physDip.height);
    const width = Math.min(fitW, Math.round((fitH * 16) / 9));
    const height = Math.round((width * 9) / 16);
    const x = work.x + Math.max(0, Math.round((work.width - width) / 2));
    const y = work.y + Math.max(0, Math.round((work.height - height) / 2));
    const bounds: Rect = { x, y, width, height };

    this.applyOverlayBounds(bounds);
    this.overlayWin?.setAlwaysOnTop(true, 'screen-saver');
    this.overlayWin?.showInactive();
    this.syncClickThrough(true);
    this.setFgActive(true);

    const railY = Math.max(work.y, y);
    this.availableRailBounds = {
      x: Math.min(work.x + work.width - 156, x + width + 6),
      y: railY,
      width: 156,
      height: Math.max(240, Math.min(height, work.y + work.height - railY)),
    };
    this.syncRail();
    if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed()) {
      if (this.lastFramePayload) this.overlayWin.webContents.send('overlay:frame', this.lastFramePayload);
      if (this.lastSimPayload) this.overlayWin.webContents.send('overlay:sim', this.lastSimPayload);
    }
    if (this.railReady && this.railWin && !this.railWin.isDestroyed()) {
      if (this.lastFramePayload) this.railWin.webContents.send('rail:frame', this.lastFramePayload);
      if (this.lastSimPayload) this.railWin.webContents.send('rail:sim', this.lastSimPayload);
    }
    this.emitStatus(true);
    return this.getStatus();
  }

  /** 退出预览；预览前正在跟随游戏时恢复跟随。 */
  stopPreview(): OverlayRuntimeStatus {
    if (!this.previewMode) return this.getStatus();
    const follow = this.followBeforePreview;
    this.stop();
    return follow ? this.start(follow.hwnd) : this.getStatus();
  }

  stop(): void {
    this.followBeforePreview = null;
    const wasActive = this.active;
    const prevHwnd = this.targetHwnd;
    this.generation++;
    this.active = false;
    this.previewMode = false;
    this.autoDiscover = false;
    this.targetHwnd = null;
    this.targetTitle = '';
    this.lastMode = 'idle';
    this.reprobeInflight = false;
    this.lastReprobeAt = 0;
    this.lastReprobeFg = '';
    this.hotkeyUnlocked = false;
    this.hoverInteractive = false;
    this.drawerOpen = false;
    this.railVisible = false;
    this.calibrating = false;
    this.modalTab = null;
    this.clearRetry();
    this.stopWatch?.();
    this.stopWatch = null;
    this.hideBoth(wasActive ? 'stop' : undefined, wasActive ? { prevHwnd } : undefined);
    this.syncEscapeCapture();
    this.emitStatus();
  }

  triggerF8Mark(source: 'hotkey' | 'probe' = 'hotkey'): void {
    const now = Date.now();
    if (now - this.lastF8At < 280) return;
    this.lastF8At = now;
    this.opts.onF8Mark?.();
  }

  toggleHotkeyUnlock(source: 'hotkey' | 'probe' | 'ui' = 'ui'): boolean {
    const now = Date.now();
    if (source !== 'ui') {
      if (now - this.lastHotkeyToggleAt < 280) return this.isUnlocked();
      this.lastHotkeyToggleAt = now;
    }
    this.hotkeyUnlocked = !this.hotkeyUnlocked;
    if (this.hotkeyUnlocked && this.prefs.collapsed) this.setPreferences({ collapsed: false });
    if (!this.hotkeyUnlocked) {
      this.calibrating = false;
    }
    this.syncClickThrough();
    this.syncEscapeCapture();
    this.emitStatus();
    return this.isUnlocked();
  }

  setDrawerOpen(open: boolean): void {
    const next = Boolean(open) && !this.prefs.collapsed;
    if (next === this.drawerOpen) return;
    this.drawerOpen = next;
    if (!next && !this.isUnlocked() && this.hoverInteractive) {
      this.hoverInteractive = false;
      this.syncClickThrough();
    }
    this.syncEscapeCapture();
  }

  toggleDrawer(source: 'hotkey' | 'probe' | 'ui' = 'ui'): void {
    const now = Date.now();
    if (source !== 'ui') {
      if (now - this.lastDrawerToggleAt < 280) return;
      this.lastDrawerToggleAt = now;
    }
    if (this.prefs.collapsed) {
      this.setPreferences({ collapsed: false });
      if (this.railVisible) return;
    }
    this.drawerOpen = !this.drawerOpen;
    if (!this.drawerOpen && !this.isUnlocked() && this.hoverInteractive) {
      this.hoverInteractive = false;
      this.syncClickThrough();
    }
    this.syncEscapeCapture();
    if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:drawer:toggle');
    }
  }

  toggleWidgetsHidden(): boolean {
    return this.toggleCollapsed('ui');
  }

  toggleCollapsed(source: 'hotkey' | 'probe' | 'ui' = 'hotkey'): boolean {
    if (source !== 'ui') {
      const now = Date.now();
      if (now - this.lastCollapseToggleAt < 280) return this.prefs.collapsed;
      this.lastCollapseToggleAt = now;
    }
    return this.setPreferences({ collapsed: !this.prefs.collapsed }).collapsed;
  }

  toggleWavePlanExpand(source: 'hotkey' | 'probe' | 'ui' = 'ui'): void {
    if (this.prefs.collapsed) return;
    const now = Date.now();
    if (source !== 'ui') {
      if (now - this.lastWaveToggleAt < 280) return;
      this.lastWaveToggleAt = now;
    }
    if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:wave-plan:toggle');
    }
  }

  /**
   * 响应 Esc（动态 globalShortcut 主通道 + watch-window.ps1 提权兜底双通道去重）：
   * 依次收起弹窗 / 退出布局解锁与校准 / 收起全屏下拉栏，并立即恢复游戏点击穿透。
   */
  handleEscape(source: 'hotkey' | 'probe' | 'ui' = 'probe'): void {
    const now = Date.now();
    if (source !== 'ui') {
      if (now - this.lastEscAt < 220) return;
      this.lastEscAt = now;
    }
    let changed = false;
    if (this.modalTab !== null) {
      this.modalTab = null;
      changed = true;
      if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed()) {
        this.overlayWin.webContents.send('overlay:modal', { tab: null });
      }
    }
    if (this.calibrating || this.hotkeyUnlocked) {
      this.calibrating = false;
      this.hotkeyUnlocked = false;
      changed = true;
    }
    if (this.drawerOpen) {
      this.drawerOpen = false;
      changed = true;
    }
    if (this.hoverInteractive) {
      this.hoverInteractive = false;
      changed = true;
    }
    if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:escape');
    }
    this.syncClickThrough();
    this.syncEscapeCapture();
    if (changed) {
      this.emitStatus();
    }
  }

  /**
   * 光标落在直点按钮 / 方案 B 顶隙下拉栏 / 弹窗卡片时临时放行鼠标点击，
   * 移开立即恢复 100% 游戏穿透；绝不触发布局编辑解锁态。
   */
  setHoverInteractive(on: boolean): void {
    const next = Boolean(on);
    if (next === this.hoverInteractive) return;
    this.hoverInteractive = next;
    this.syncClickThrough();
  }

  openModal(tab: unknown): void {
    const clean: 'sim' | 'team' | 'attr' | null =
      tab === 'sim' || tab === 'team' || tab === 'attr' ? tab : null;
    if (clean && this.prefs.collapsed) this.setPreferences({ collapsed: false });
    this.modalTab = clean;
    this.syncClickThrough();
    this.syncEscapeCapture();
    if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:modal', { tab: clean });
    }
    this.emitStatus();
  }

  setCalibrating(on: boolean): void {
    this.calibrating = Boolean(on);
    if (this.calibrating) {
      this.hotkeyUnlocked = true;
      if (this.prefs.collapsed) this.setPreferences({ collapsed: false });
    }
    this.syncClickThrough();
    this.syncEscapeCapture();
    this.emitStatus();
  }

  overlayRendererReady(): void {
    this.overlayReady = true;
    this.pushPreferences();
    this.emitStatus(true);
    if (this.lastFramePayload && this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:frame', this.lastFramePayload);
    }
    if (this.lastSimPayload && this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:sim', this.lastSimPayload);
    }
    if (this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:plugin-theme', this.lastThemePayload);
    }
  }

  railRendererReady(): void {
    this.railReady = true;
    this.pushPreferences();
    this.emitStatus(true);
    if (this.lastFramePayload && this.railWin && !this.railWin.isDestroyed()) {
      this.railWin.webContents.send('rail:frame', this.lastFramePayload);
    }
    if (this.lastSimPayload && this.railWin && !this.railWin.isDestroyed()) {
      this.railWin.webContents.send('rail:sim', this.lastSimPayload);
    }
    if (this.railWin && !this.railWin.isDestroyed()) {
      this.railWin.webContents.send('rail:plugin-theme', this.lastThemePayload);
    }
  }

  updateFrame(payload: unknown): void {
    this.lastFramePayload = payload;
    if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:frame', payload);
    }
    if (this.railReady && this.railWin && !this.railWin.isDestroyed()) {
      this.railWin.webContents.send('rail:frame', payload);
    }
  }

  updatePlacement(state: unknown): void {
    if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:placement', state);
    }
  }

  updateSim(simState: unknown): void {
    this.lastSimPayload = simState;
    if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:sim', simState);
    }
    if (this.railReady && this.railWin && !this.railWin.isDestroyed()) {
      this.railWin.webContents.send('rail:sim', simState);
    }
  }

  updatePluginTheme(theme: unknown): void {
    this.lastThemePayload = theme ?? null;
    if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:plugin-theme', this.lastThemePayload);
    }
    if (this.railReady && this.railWin && !this.railWin.isDestroyed()) {
      this.railWin.webContents.send('rail:plugin-theme', this.lastThemePayload);
    }
  }

  dispose(): void {
    this.flushPreferencesSave();
    this.stop();
    if (this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.removeAllListeners('close');
      this.overlayWin.destroy();
    }
    if (this.railWin && !this.railWin.isDestroyed()) {
      this.railWin.removeAllListeners('close');
      this.railWin.destroy();
    }
    this.overlayWin = null;
    this.railWin = null;
    this.overlayReady = false;
    this.railReady = false;
  }

  /** @internal 供单测直接喂入窗口采样样本。 */
  handleSample(sample: WindowSample): void {
    if (!this.active || this.previewMode) return;
    if (!sample.exists) {
      const closedHwnd = this.targetHwnd;
      this.targetHwnd = null;
      this.lastMode = 'idle';
      this.railVisible = false;
      this.stopWatch?.();
      this.stopWatch = null;
      this.hideBoth('not-exists', { targetHwnd: closedHwnd });
      this.emitStatus();
      this.scheduleDiscover();
      return;
    }

    if (sample.minimized || !sample.visible) {
      this.hideBoth(sample.minimized ? 'minimized' : 'invisible', {
        targetHwnd: this.targetHwnd,
        fg: sample.foreground,
      });
      this.maybeReprobeTarget(sample.foreground, sample.visible ? 'foreground' : 'hidden');
      return;
    }

    const ownOverlay = nativeHandleString(this.overlayWin);
    const ownRail = nativeHandleString(this.railWin);
    const fgIsActive =
      sample.foreground === this.targetHwnd ||
      (ownOverlay !== null && sample.foreground === ownOverlay) ||
      (ownRail !== null && sample.foreground === ownRail);

    if (!fgIsActive) {
      this.hideBoth('fg-changed', {
        targetHwnd: this.targetHwnd,
        fg: sample.foreground,
        ...(sample.fgClass ? { fgClass: sample.fgClass } : {}),
        ...(sample.fgProc ? { fgProc: sample.fgProc } : {}),
      });
      this.maybeReprobeTarget(sample.foreground, 'foreground');
      return;
    }

    const rawClient = sample.client && sample.client.width > 0 && sample.client.height > 0 ? sample.client : sample;
    if (rawClient.width < 160 || rawClient.height < 90) {
      this.hideBoth('small-client', {
        targetHwnd: this.targetHwnd,
        w: rawClient.width,
        h: rawClient.height,
      });
      this.maybeReprobeTarget(sample.foreground, 'hidden');
      return;
    }

    this.lastReprobeFg = '';
    this.lastHideLogKey = '';
    this.setFgActive(true);

    const clientDip = this.opts.displays.screenToDipRect(null, rawClient);
    const outerDip = this.opts.displays.screenToDipRect(null, sample);
    const display = this.opts.displays.getDisplayMatching(clientDip);
    const fullscreen = isFullscreenClient(clientDip, display.bounds);
    this.lastMode = fullscreen ? 'fullscreen' : 'windowed';

    this.ensureWindows();
    this.applyOverlayBounds(clientDip);
    const wasHidden = !this.loggedVisible;
    if (this.overlayWin && !this.overlayWin.isDestroyed() && !this.overlayWin.isVisible()) {
      this.overlayWin.showInactive();
    }
    this.overlayWin?.setAlwaysOnTop(true, 'screen-saver');
    this.syncClickThrough();

    const railPlacement = fullscreen ? null : computeRailPlacement(outerDip, display.workArea, display.bounds, 'right');
    this.availableRailBounds = railPlacement?.bounds ?? null;
    if (sample.f8Pressed) this.triggerF8Mark('probe');
    if (sample.f9Pressed) this.toggleHotkeyUnlock('probe');
    if (sample.f10Pressed) this.toggleDrawer('probe');
    if (sample.waveTogglePressed && this.prefs.expandShortcut === '`') this.toggleWavePlanExpand('probe');
    if (sample.escPressed) this.handleEscape('probe');

    this.syncRail();
    const railReason = this.prefs.collapsed ? 'collapsed'
      : this.railVisible && railPlacement ? `shown:${railPlacement.side}`
      : describeRailHideReason(this.prefs.railEnabled, outerDip, display.workArea, display.bounds);
    const modeSig = `${this.targetHwnd}:${this.lastMode}:${this.railVisible}:${railReason}:${sample.clientSource ?? ''}:${clientDip.width}x${clientDip.height}`;
    if (wasHidden || modeSig !== this.lastModeLogSig) {
      this.loggedVisible = true;
      this.lastModeLogSig = modeSig;
      this.log('info', wasHidden ? 'show' : 'layout-change', {
        targetHwnd: this.targetHwnd,
        title: this.targetTitle,
        mode: this.lastMode,
        railVisible: this.railVisible,
        railReason,
        ...(sample.clientSource ? { clientSource: sample.clientSource } : {}),
        client: `${clientDip.x},${clientDip.y} ${clientDip.width}x${clientDip.height}`,
        rawClient: `${rawClient.x},${rawClient.y} ${rawClient.width}x${rawClient.height}`,
        outer: `${outerDip.x},${outerDip.y} ${outerDip.width}x${outerDip.height}`,
        workArea: `${display.workArea.x},${display.workArea.y} ${display.workArea.width}x${display.workArea.height}`,
      });
    }

    if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed() && sample.cursor && rawClient.width > 0 && rawClient.height > 0) {
      const nx = (sample.cursor.x - rawClient.x) / rawClient.width;
      const ny = (sample.cursor.y - rawClient.y) / rawClient.height;
      const inside = nx >= 0 && nx <= 1 && ny >= 0 && ny <= 1;
      const curSig = inside ? `${Math.round(nx * 1000)}:${Math.round(ny * 1000)}` : 'out';
      if (curSig !== this.lastCursorSig) {
        this.lastCursorSig = curSig;
        if (!inside && this.hoverInteractive) {
          this.hoverInteractive = false;
          this.syncClickThrough();
        }
        this.overlayWin.webContents.send('overlay:cursor', { x: nx, y: ny, inside });
      }
    }

    this.emitStatus();
  }

  private isUnlocked(): boolean {
    return this.hotkeyUnlocked || this.calibrating;
  }

  private syncClickThrough(force = false): void {
    if (!this.overlayWin || this.overlayWin.isDestroyed()) return;
    const interactive = this.isUnlocked() || this.hoverInteractive;
    if (!force && this.lastAppliedInteractive === interactive) return;
    this.lastAppliedInteractive = interactive;
    if (interactive) {
      this.overlayWin.setIgnoreMouseEvents(false);
    } else {
      // 点击/滚轮 100% 穿透游戏，同时转发 mousemove 供敌情/悬赏行悬停高亮出怪路线
      this.overlayWin.setIgnoreMouseEvents(true, { forward: true });
    }
  }

  private ensureWindows(): void {
    if (!this.overlayWin || this.overlayWin.isDestroyed()) {
      const win = this.opts.createWindow({
        width: 1280,
        height: 720,
        frame: false,
        transparent: true,
        backgroundColor: '#00000000',
        hasShadow: false,
        resizable: false,
        movable: false,
        focusable: false,
        show: false,
        alwaysOnTop: true,
        skipTaskbar: true,
        autoHideMenuBar: true,
        title: 'Arknights Live Overlay',
        webPreferences: {
          preload: this.opts.overlayPreload,
          contextIsolation: true,
          nodeIntegration: false,
        },
      });
      this.overlayWin = win;
      this.overlayReady = false;
      this.lastAppliedInteractive = null;
      this.lastOverlayBounds = null;
      win.setMenu?.(null);
      win.on('close', (e) => {
        e.preventDefault();
        win.hide();
      });
      win.on('closed', () => {
        this.overlayWin = null;
        this.overlayReady = false;
      });
      void win.loadFile(this.opts.overlayHtml);
    }

    if (!this.railWin || this.railWin.isDestroyed()) {
      const rail = this.opts.createWindow({
        width: 164,
        height: 640,
        minWidth: 112,
        maxWidth: 220,
        frame: false,
        transparent: false,
        backgroundColor: '#0f1319',
        resizable: false,
        movable: false,
        // 不抢占游戏前台焦点：点击「解锁/重算」后可直接继续操作游戏，无需二次激活
        focusable: false,
        show: false,
        alwaysOnTop: true,
        skipTaskbar: true,
        autoHideMenuBar: true,
        title: 'Arknights Live Side Rail',
        webPreferences: {
          preload: this.opts.railPreload,
          contextIsolation: true,
          nodeIntegration: false,
        },
      });
      this.railWin = rail;
      this.railReady = false;
      this.lastRailBounds = null;
      rail.setMenu?.(null);
      rail.on('close', (e) => {
        e.preventDefault();
        rail.hide();
      });
      rail.on('closed', () => {
        this.railWin = null;
        this.railReady = false;
      });
      void rail.loadFile(this.opts.railHtml);
    }
  }

  private applyOverlayBounds(bounds: Rect): void {
    if (!this.overlayWin || this.overlayWin.isDestroyed()) return;
    if (sameRect(this.lastOverlayBounds, bounds)) return;
    this.lastOverlayBounds = { ...bounds };
    this.overlayWin.setBounds(bounds, false);
  }

  private syncRail(): void {
    const rail = this.railWin;
    this.railVisible = false;
    if (!rail || rail.isDestroyed()) return;
    if (!this.lastFgActive || !this.availableRailBounds || !this.prefs.railEnabled || this.prefs.collapsed) {
      if (rail.isVisible()) rail.hide();
      return;
    }
    this.applyRailBounds(this.availableRailBounds);
    rail.setAlwaysOnTop(true, 'floating');
    if (!rail.isVisible()) rail.showInactive();
    this.railVisible = true;
  }

  private applyRailBounds(bounds: Rect): void {
    if (!this.railWin || this.railWin.isDestroyed()) return;
    if (sameRect(this.lastRailBounds, bounds)) return;
    this.lastRailBounds = { ...bounds };
    this.railWin.setBounds(bounds, false);
  }

  private setFgActive(active: boolean): void {
    if (active === this.lastFgActive) return;
    this.lastFgActive = active;
    this.opts.onForegroundChange?.(active);
    this.syncEscapeCapture();
  }

  /**
   * 仅在游戏/悬浮前台且存在可被 Esc 关闭的覆盖层状态（下拉栏 / 弹窗 / 布局解锁 / 校准）时
   * 才临时捕获全局 Escape；常态立即释放，绝不干扰游戏自身的 Esc 菜单。
   */
  private syncEscapeCapture(): void {
    const need =
      this.lastFgActive &&
      (this.drawerOpen || this.modalTab !== null || this.hotkeyUnlocked || this.calibrating);
    if (need === this.lastEscCaptureActive) return;
    this.lastEscCaptureActive = need;
    this.opts.onEscapeCaptureChange?.(need);
  }

  private hideBoth(reason?: string, meta?: Record<string, unknown>): void {
    const wasVisible = this.loggedVisible;
    this.loggedVisible = false;
    this.availableRailBounds = null;
    this.setFgActive(false);
    this.railVisible = false;
    this.drawerOpen = false;
    this.syncEscapeCapture();
    if (this.hoverInteractive) {
      this.hoverInteractive = false;
      this.syncClickThrough();
    }
    if (this.overlayWin && !this.overlayWin.isDestroyed() && this.overlayWin.isVisible()) {
      this.overlayWin.hide();
    }
    if (this.railWin && !this.railWin.isDestroyed() && this.railWin.isVisible()) {
      this.railWin.hide();
    }
    if (reason) {
      const key = `${reason}:${String(meta?.fg ?? meta?.err ?? '')}`;
      if (wasVisible || key !== this.lastHideLogKey) {
        this.lastHideLogKey = key;
        this.log(reason === 'watch-error' ? 'warn' : 'info', `hide (${reason})`, meta);
      }
    }
  }

  private clearRetry(): void {
    if (this.retryTimer) {
      clearTimeout(this.retryTimer);
      this.retryTimer = null;
    }
  }

  private scheduleDiscover(): void {
    this.clearRetry();
    if (!this.active || this.previewMode) return;
    const gen = this.generation;
    this.retryTimer = setTimeout(() => {
      this.retryTimer = null;
      if (this.active && !this.previewMode && gen === this.generation) {
        void this.discoverTarget();
      }
    }, 1500);
  }

  /**
   * 自动识别模式下，当已吸附窗口被隐藏到托盘（如启动器拉起游戏后藏进托盘）、尺寸异常，
   * 或用户切到另一个真实游戏窗口前台时，自动重新扫描并无缝换绑到真正的主游戏窗口。
   */
  private maybeReprobeTarget(foreground: string, mode: 'hidden' | 'foreground'): void {
    if (!this.autoDiscover || !this.active || this.previewMode || !this.opts.findWindows) return;
    if (this.reprobeInflight) return;
    const fg = normalizeHwndString(foreground);
    const now = Date.now();
    if (mode === 'foreground') {
      if (!fg || fg === '0' || fg === this.targetHwnd) return;
      if (fg === this.lastReprobeFg) return;
      if (now - this.lastReprobeAt < 500) return;
    } else if (now - this.lastReprobeAt < 1500) {
      return;
    }
    this.lastReprobeAt = now;
    if (mode === 'foreground') this.lastReprobeFg = fg;
    void this.reprobeTarget(fg, mode);
  }

  private async reprobeTarget(fg: string, mode: 'hidden' | 'foreground'): Promise<void> {
    if (!this.opts.findWindows) return;
    const gen = this.generation;
    const prevHwnd = this.targetHwnd;
    this.reprobeInflight = true;
    try {
      const windows = await this.opts.findWindows();
      if (
        !this.active ||
        this.previewMode ||
        !this.autoDiscover ||
        gen !== this.generation ||
        this.targetHwnd !== prevHwnd
      ) {
        return;
      }
      const best = pickAutoGameWindow(windows, fg);
      if (!best) return;
      const bestHwnd = normalizeHwndString(best.hwnd);
      if (!bestHwnd || bestHwnd === this.targetHwnd) return;

      const currentInList = prevHwnd ? windows.find((w) => normalizeHwndString(w.hwnd) === prevHwnd) : null;
      const shouldSwitch =
        mode === 'hidden' ||
        !currentInList ||
        scoreAutoGameWindow(best, fg) > scoreAutoGameWindow(currentInList, fg);

      if (shouldSwitch) {
        this.log('info', 'reprobe switch', {
          mode,
          fromHwnd: prevHwnd,
          toHwnd: bestHwnd,
          title: best.title,
          className: best.className,
          ...(best.processName ? { proc: best.processName } : {}),
          ...(best.displayClass ? { disp: best.displayClass } : {}),
          fg,
        });
        this.attachHwnd(bestHwnd, best.title || '明日方舟', best);
      }
    } catch {
      /* 窗口枚举偶发异常时保持当前绑定，不中断跟随 */
    } finally {
      this.reprobeInflight = false;
    }
  }

  private async discoverTarget(): Promise<void> {
    const gen = this.generation;
    if (!this.opts.findWindows) return;
    let windows: WinInfo[] = [];
    try {
      windows = await this.opts.findWindows();
    } catch (e) {
      this.log('warn', 'discover findWindows failed', { err: e instanceof Error ? e.message : String(e) });
      this.scheduleDiscover();
      return;
    }
    if (!this.active || this.previewMode || gen !== this.generation) return;
    const found = pickAutoGameWindow(windows);
    if (!found) {
      if (!this.lastDiscoverEmptyLogged) {
        this.lastDiscoverEmptyLogged = true;
        const diag = summarizeWindowDiagnostics(windows);
        this.log('info', 'discover: game window not found yet', {
          totalWindows: windows.length,
          ...(diag.candidates.length ? { candidates: diag.candidates } : {}),
          ...(diag.unmatched.length ? { unmatched: diag.unmatched } : {}),
        });
      }
      this.scheduleDiscover();
      return;
    }
    this.lastDiscoverEmptyLogged = false;
    this.attachHwnd(normalizeHwndString(found.hwnd), found.title || '明日方舟', found);
  }

  private attachHwnd(hwnd: string, title: string, meta?: Partial<WinInfo>): void {
    this.generation++;
    this.clearRetry();
    this.stopWatch?.();
    this.targetHwnd = hwnd;
    this.targetTitle = title;
    this.lastReprobeAt = 0;
    this.lastReprobeFg = '';
    this.lastHideLogKey = '';
    this.loggedVisible = false;
    this.lastModeLogSig = '';
    this.log('info', 'attach target window', {
      hwnd,
      title,
      auto: this.autoDiscover,
      ...(meta?.className ? { cls: meta.className } : {}),
      ...(meta?.processName ? { proc: meta.processName } : {}),
      ...(meta?.displayClass ? { disp: meta.displayClass } : {}),
      ...(meta?.childClass ? { childCls: meta.childClass } : {}),
    });
    const gen = this.generation;
    try {
      this.stopWatch = this.opts.watch(
        hwnd,
        (sample) => {
          if (gen === this.generation) this.handleSample(sample);
        },
        (errMsg) => {
          if (gen !== this.generation) return;
          this.stopWatch = null;
          const prev = this.targetHwnd;
          this.targetHwnd = null;
          this.hideBoth('watch-error', { targetHwnd: prev, err: errMsg });
          this.emitStatus();
          this.scheduleDiscover();
        },
      );
    } catch (e) {
      this.log('warn', 'watch start threw', { hwnd, err: e instanceof Error ? e.message : String(e) });
      this.scheduleDiscover();
    }
    this.emitStatus();
  }

  private pushPreferences(): void {
    const p = this.getPreferences();
    this.opts.onPreferencesChanged?.(p);
    if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:prefs', p);
    }
    if (this.railReady && this.railWin && !this.railWin.isDestroyed()) {
      this.railWin.webContents.send('rail:prefs', p);
    }
  }

  private emitStatus(force = false): void {
    const st = this.getStatus();
    const sig = JSON.stringify(st);
    if (!force && sig === this.lastStatusSig) return;
    this.lastStatusSig = sig;
    this.opts.onStatusChanged?.(st);
    if (this.overlayReady && this.overlayWin && !this.overlayWin.isDestroyed()) {
      this.overlayWin.webContents.send('overlay:status', st);
    }
    if (this.railReady && this.railWin && !this.railWin.isDestroyed()) {
      this.railWin.webContents.send('rail:status', st);
    }
  }
}
