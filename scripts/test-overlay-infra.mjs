/**
 * 阶段 1 基础设施自动化回归测试：
 * 1. overlay-geometry（全屏判定、居中窗口窄侧栏吸附、空隙不足自动隐藏）
 * 2. OverlayController（默认 forward 穿透、Alt 长按解锁/松开恢复、F9 锁定切换、客户区对齐、全屏隐藏侧栏、切后台隐藏、偏好持久化）
 * 3. phase-layout（5 阶段自动排布、A/B 混合风格、Boss 卡避开首个盟约圆与 4 人头像、右侧敌情避开技能头像）
 * 4. board-projection（5×9 单应透视矩阵精度、四角边界、朝向三角与路线投影）
 *
 * 运行：node scripts/run-node22.js scripts/test-overlay-infra.mjs
 */
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const { isFullscreenClient, computeRailPlacement, RAIL_MIN_WIDTH } = require(path.join(root, 'dist/main/overlay-geometry.js'));
const { OverlayController } = require(path.join(root, 'dist/main/overlay-window.js'));
const { DEFAULT_OVERLAY_PREFERENCES, loadOverlayPreferences, normalizeOverlayPreferences: normalizeMainPrefs } = require(path.join(root, 'dist/main/overlay-prefs.js'));
const { resolveBuildFeatures } = require(path.join(root, 'dist/main/features.js'));

// Node 22.17 需启用 NODE_OPTIONS=--experimental-strip-types，Node 24 默认支持。
const { predictedLayerTotals } = await import('../ui/shared/predicted-layers.ts');
const phaseMod = await import('../ui/shared/phase-layout.ts');
const updaterUiMod = await import('../ui/shared/updater-ui.ts');
const enemyExpandMod = await import('../ui/shared/enemy-expand.ts');
const enemyIconMod = await import('../ui/shared/enemy-icon.ts');
const projMod = await import('../ui/shared/board-projection.ts');
const routesMod = await import('../ui/shared/routes-solver.ts');
const { LiveEngine } = require(path.join(root, 'dist/engine/engine.js'));
const { DamageTracker } = require(path.join(root, 'dist/engine/combat.js'));
const { loadChessData } = require(path.join(root, 'dist/engine/chess.js'));
const { readRecord } = require(path.join(root, 'dist/engine/record.js'));
const {
  resolveFixtureRecord,
  tryResolvePrivateRecord,
} = require(path.join(root, 'scripts/record-helper.js'));

let passed = 0;
function test(name, fn) {
  fn();
  passed++;
  console.log(`  [PASS] ${name}`);
}
async function testAsync(name, fn) {
  await fn();
  passed++;
  console.log(`  [PASS] ${name}`);
}

console.log('=== Stage 1 Overlay & SideRail Infrastructure Tests ===');

test('overlay-geometry: 全屏判定与窗口化外侧窄侧栏计算', () => {
  const display = { x: 0, y: 0, width: 1920, height: 1080 };
  const work = { x: 0, y: 0, width: 1920, height: 1040 };

  assert.equal(isFullscreenClient({ x: 0, y: 0, width: 1920, height: 1080 }, display), true);
  assert.equal(isFullscreenClient({ x: 160, y: 80, width: 1600, height: 900 }, display), false);

  // 全屏时自动隐藏外侧窄侧栏
  assert.equal(computeRailPlacement({ x: 0, y: 0, width: 1920, height: 1080 }, work, display), null);

  // 居中窗口（1600×900，左右各剩 160px 空隙）→ 正常吸附右侧
  const centered = computeRailPlacement({ x: 160, y: 70, width: 1600, height: 900 }, work, display, 'right', 156);
  assert.ok(centered);
  assert.equal(centered.side, 'right');
  assert.equal(centered.bounds.width, 156);
  assert.equal(centered.bounds.x, 160 + 1600 + 4);

  // 左右空隙均不足 RAIL_MIN_WIDTH（如 1820 宽窗口，每侧仅 50px）→ 返回 null
  const tooNarrow = computeRailPlacement({ x: 50, y: 20, width: 1820, height: 1000 }, work, display);
  assert.equal(tooNarrow, null);

  // 右侧空间不足但左侧够宽 → 自动切到左侧
  const leftOnly = computeRailPlacement({ x: 180, y: 60, width: 1700, height: 900 }, work, display, 'right', 156);
  assert.ok(leftOnly);
  assert.equal(leftOnly.side, 'left');
  assert.ok(leftOnly.bounds.width >= RAIL_MIN_WIDTH);
});

function createMockWindow(handleNum) {
  const listeners = new Map();
  const ignoreLog = [];
  const sent = [];
  const win = {
    _visible: false,
    _destroyed: false,
    _bounds: { x: 0, y: 0, width: 100, height: 100 },
    _alwaysOnTop: null,
    ignoreLog,
    sent,
    isDestroyed: () => win._destroyed,
    isVisible: () => win._visible,
    showInactive: () => { win._visible = true; },
    hide: () => { win._visible = false; },
    destroy: () => { win._destroyed = true; win._visible = false; },
    setMenu: () => {},
    setBounds: (b) => { win._bounds = { ...b }; },
    setAlwaysOnTop: (flag, level) => { win._alwaysOnTop = { flag, level }; },
    setIgnoreMouseEvents: (ignore, opts) => { ignoreLog.push({ ignore, opts: opts || null }); },
    getNativeWindowHandle: () => {
      const buf = Buffer.alloc(8);
      buf.writeBigUInt64LE(BigInt(handleNum));
      return buf;
    },
    loadFile: async () => {},
    on: (ev, fn) => { listeners.set(ev, fn); },
    removeAllListeners: () => { listeners.clear(); },
    webContents: {
      send: (ch, payload) => { sent.push({ ch, payload }); },
    },
  };
  return win;
}

await testAsync('OverlayController: 默认 forward 穿透、无 Alt 误触、F8/F9/F10/Esc 探针、非抢焦侧栏与全屏状态联动', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-ov-test-'));
  const prefsFile = path.join(tmpDir, 'overlay-prefs.json');
  const created = [];
  let f8MarkCount = 0;
  const escCaptureHistory = [];
  const displays = {
    screenToDipRect: (_w, r) => ({ ...r }),
    getDisplayMatching: () => ({
      bounds: { x: 0, y: 0, width: 1920, height: 1080 },
      workArea: { x: 0, y: 0, width: 1920, height: 1040 },
    }),
    getPrimaryDisplay: () => ({
      bounds: { x: 0, y: 0, width: 1920, height: 1080 },
      workArea: { x: 0, y: 0, width: 1920, height: 1040 },
    }),
  };

  let watchCallback = null;
  const ctrl = new OverlayController({
    createWindow: (opts) => {
      const w = createMockWindow(created.length === 0 ? 5001 : 5002);
      w._opts = opts;
      created.push(w);
      return w;
    },
    displays,
    watch: (_hwnd, onSample) => {
      watchCallback = onSample;
      return () => { watchCallback = null; };
    },
    overlayHtml: 'overlay.html',
    overlayPreload: 'overlay-preload.js',
    railHtml: 'rail.html',
    railPreload: 'rail-preload.js',
    preferencesFile: prefsFile,
    onF8Mark: () => { f8MarkCount += 1; },
    onEscapeCaptureChange: (active) => { escCaptureHistory.push(active); },
  });

  ctrl.start('12345');
  assert.equal(created.length, 2);
  const [overlayWin, railWin] = created;
  assert.equal(overlayWin._opts.transparent, true);
  assert.equal(overlayWin._opts.frame, false);
  assert.equal(railWin._opts.focusable, false, '窗口化侧栏应为 focusable:false 避免抢占游戏焦点');
  assert.ok(watchCallback);

  // 1) 居中窗口化采样：Overlay 贴合 client 区，默认 forward 穿透，SideRail 在右侧显示（railVisible=true）
  ctrl.overlayRendererReady();
  watchCallback({
    exists: true, visible: true, minimized: false, foreground: '12345',
    x: 160, y: 70, width: 1600, height: 930,
    client: { x: 168, y: 100, width: 1584, height: 891 },
    cursor: { x: 168 + 792, y: 100 + 445 },
  });
  assert.equal(overlayWin.isVisible(), true);
  assert.equal(railWin.isVisible(), true);
  assert.equal(ctrl.getStatus().railVisible, true);
  assert.deepEqual(overlayWin._bounds, { x: 168, y: 100, width: 1584, height: 891 });
  assert.deepEqual(overlayWin.ignoreLog.at(-1), { ignore: true, opts: { forward: true } });
  const curMsg = overlayWin.sent.filter((m) => m.ch === 'overlay:cursor').at(-1);
  assert.ok(curMsg && curMsg.payload.inside === true && Math.abs(curMsg.payload.x - 0.5) < 0.01);
  assert.equal(ctrl.getStatus().mode, 'windowed');
  assert.equal(ctrl.getStatus().unlocked, false);

  // 2) 裸 Alt 不再误触发解锁（避免 Alt+Tab 切窗闪烁）
  watchCallback({
    exists: true, visible: true, minimized: false, foreground: '12345',
    x: 160, y: 70, width: 1600, height: 930,
    client: { x: 168, y: 100, width: 1584, height: 891 },
    altDown: true,
  });
  assert.equal(ctrl.getStatus().unlocked, false, '裸 Alt 不应触发布局解锁');
  assert.deepEqual(overlayWin.ignoreLog.at(-1), { ignore: true, opts: { forward: true } });

  // 3) F9 切换布局编辑态 + F8 探针打点去重 + F10 切换全屏顶隙下拉栏 + Esc 探针一键收起
  assert.equal(ctrl.toggleHotkeyUnlock('ui'), true);
  assert.equal(ctrl.getStatus().unlockReason, 'hotkey');
  assert.deepEqual(overlayWin.ignoreLog.at(-1), { ignore: false, opts: null });
  assert.equal(ctrl.toggleHotkeyUnlock('ui'), false);
  assert.deepEqual(overlayWin.ignoreLog.at(-1), { ignore: true, opts: { forward: true } });

  watchCallback({
    exists: true, visible: true, minimized: false, foreground: '12345',
    x: 160, y: 70, width: 1600, height: 930,
    client: { x: 168, y: 100, width: 1584, height: 891 },
    f8Pressed: true,
    f9Pressed: true,
    f10Pressed: true,
  });
  assert.equal(f8MarkCount, 1, 'f8Pressed 探针应触发打点');
  ctrl.triggerF8Mark('hotkey');
  assert.equal(f8MarkCount, 1, '280ms 内 F8 globalShortcut 重复回调应防抖忽略');
  assert.equal(ctrl.getStatus().unlocked, true, '游戏获焦时 f9Pressed 应直接切换解锁');
  assert.equal(ctrl.toggleHotkeyUnlock('hotkey'), true, '280ms 内 F9 重复回调应被防抖忽略');
  const drawerToggles = overlayWin.sent.filter((m) => m.ch === 'overlay:drawer:toggle').length;
  assert.equal(drawerToggles, 1, 'f10Pressed 应触发全屏顶隙下拉栏切换');
  ctrl.toggleDrawer('hotkey');
  assert.equal(overlayWin.sent.filter((m) => m.ch === 'overlay:drawer:toggle').length, 1, '280ms 内 F10 重复回调应防抖忽略');

  // 弹窗与布局解锁解耦：openModal 不应翻转 unlocked，动态捕获 Escape 且 Esc 探针/热键可同时关闭弹窗、退出布局编辑并立刻恢复穿透
  ctrl.openModal('team');
  assert.equal(escCaptureHistory.at(-1), true, '有弹窗/解锁态时应动态开启 Escape 捕获');
  assert.deepEqual(overlayWin.sent.filter((m) => m.ch === 'overlay:modal').at(-1)?.payload, { tab: 'team' });
  ctrl.setHoverInteractive(true);
  watchCallback({
    exists: true, visible: true, minimized: false, foreground: '12345',
    x: 160, y: 70, width: 1600, height: 930,
    client: { x: 168, y: 100, width: 1584, height: 891 },
    escPressed: true,
  });
  assert.equal(ctrl.getStatus().unlocked, false, 'escPressed 应退出布局解锁态');
  assert.equal(escCaptureHistory.at(-1), false, 'Esc 关闭所有浮层后应立即释放 Escape 捕获，避免干扰游戏自身 Esc');
  assert.deepEqual(overlayWin.ignoreLog.at(-1), { ignore: true, opts: { forward: true } }, 'Esc 后应立即恢复点击穿透');
  assert.deepEqual(overlayWin.sent.filter((m) => m.ch === 'overlay:modal').at(-1)?.payload, { tab: null });
  assert.ok(overlayWin.sent.some((m) => m.ch === 'overlay:escape'), 'escPressed 应通知前端收起下拉栏');

  // 全屏下拉栏展开时动态捕获 Escape，按 Esc 热键立即收起并释放捕获
  ctrl.setDrawerOpen(true);
  assert.equal(escCaptureHistory.at(-1), true, '全屏顶隙下拉栏展开时应动态开启 Escape 捕获');
  assert.equal(ctrl.isEscapeCaptureActive(), true);
  // 提权热键桥：非目标窗口前台必须忽略
  assert.equal(ctrl.handleElevatedHotkey('Escape', '999999'), false, '非游戏前台的提权热键应被忽略');
  assert.equal(ctrl.handleElevatedHotkey('`', '999999'), false, '非游戏前台的提权 ` 热键应被忽略');
  assert.equal(ctrl.isEscapeCaptureActive(), true);
  ctrl.handleEscape('ui');
  assert.equal(escCaptureHistory.at(-1), false, 'handleEscape 后应立即释放 Escape 捕获');
  assert.equal(ctrl.handleElevatedHotkey('Escape', '12345'), false, '无覆盖层展开时提权 Esc 不应误消费');

  // 3.5) 悬停交互放行（直点按钮 / 方案 B 顶隙下拉栏）：仅放行点击而不触发 unlocked，且 ` 键切全波敌情
  assert.equal(ctrl.isForegroundActive(), true, '游戏前台期间 isForegroundActive 应为 true');
  assert.equal(ctrl.isPreviewMode(), false, '正常吸附模式 isPreviewMode 应为 false');
  ctrl.setHoverInteractive(true);
  assert.equal(ctrl.getStatus().unlocked, false, '悬停直点区域不应翻转 unlocked 解锁态');
  assert.deepEqual(overlayWin.ignoreLog.at(-1), { ignore: false, opts: null });
  ctrl.setHoverInteractive(false);
  assert.deepEqual(overlayWin.ignoreLog.at(-1), { ignore: true, opts: { forward: true } });

  const prevWaveToggles = overlayWin.sent.filter((m) => m.ch === 'overlay:wave-plan:toggle').length;
  assert.equal(ctrl.handleElevatedHotkey('`', '12345'), true, '游戏前台下提权 ` 热键应展开/收起敌情列表');
  assert.equal(overlayWin.sent.filter((m) => m.ch === 'overlay:wave-plan:toggle').length, prevWaveToggles + 1, '提权 ` 热键应触发波次展开切换');
  // 模拟超过 280ms 防抖窗口后校验提权 F8/F9/F10 分发（与非前台过滤）
  ctrl.lastDrawerToggleAt = 0;
  ctrl.lastHotkeyToggleAt = 0;
  ctrl.lastF8At = 0;
  const prevDrawerToggles = overlayWin.sent.filter((m) => m.ch === 'overlay:drawer:toggle').length;
  assert.equal(ctrl.handleElevatedHotkey('F10', '999999'), false, '非游戏前台的提权 F10 应被忽略');
  assert.equal(ctrl.handleElevatedHotkey('F10', '12345'), true, '游戏前台下提权 F10 热键应切换顶栏');
  assert.equal(overlayWin.sent.filter((m) => m.ch === 'overlay:drawer:toggle').length, prevDrawerToggles + 1);
  ctrl.handleEscape('ui');
  assert.equal(ctrl.handleElevatedHotkey('F9', '12345'), true, '游戏前台下提权 F9 热键应切换布局解锁');
  assert.equal(ctrl.getStatus().unlocked, true);
  ctrl.handleEscape('ui');
  assert.equal(ctrl.getStatus().unlocked, false);
  const prevMarks = f8MarkCount;
  assert.equal(ctrl.handleElevatedHotkey('F8', '12345'), true, '游戏前台下提权 F8 热键应触发打点');
  assert.equal(f8MarkCount, prevMarks + 1);
  watchCallback({
    exists: true, visible: true, minimized: false, foreground: '12345',
    x: 160, y: 70, width: 1600, height: 930,
    client: { x: 168, y: 100, width: 1584, height: 891 },
    waveTogglePressed: true,
  });
  ctrl.toggleWavePlanExpand('hotkey');
  assert.equal(overlayWin.sent.filter((m) => m.ch === 'overlay:wave-plan:toggle').length, prevWaveToggles + 1, '280ms 内多通道 ` 键重复回调应被防抖忽略');

  // 3.6) 一键隐屏态切换
  assert.equal(ctrl.toggleWidgetsHidden(), true);
  assert.equal(ctrl.getStatus().widgetsHidden, true);
  assert.equal(ctrl.toggleWidgetsHidden(), false);
  assert.equal(ctrl.getStatus().widgetsHidden, false);

  // 4) 切无边框全屏：Overlay 覆盖全屏，SideRail 自动隐藏（railVisible=false，方案 B 自动接管）
  watchCallback({
    exists: true, visible: true, minimized: false, foreground: '12345',
    x: 0, y: 0, width: 1920, height: 1080,
    client: { x: 0, y: 0, width: 1920, height: 1080 },
  });
  assert.equal(ctrl.getStatus().mode, 'fullscreen');
  assert.equal(ctrl.getStatus().railVisible, false);
  assert.equal(overlayWin.isVisible(), true);
  assert.equal(railWin.isVisible(), false);

  // 5) 切到其他应用前台：双窗隐藏
  watchCallback({
    exists: true, visible: true, minimized: false, foreground: '99999',
    x: 0, y: 0, width: 1920, height: 1080,
    client: { x: 0, y: 0, width: 1920, height: 1080 },
  });
  assert.equal(overlayWin.isVisible(), false);
  assert.equal(railWin.isVisible(), false);

  // 6) 风格固定为 hybrid + 透明度持久化与布局重置（含准备态可选 readyBoardQuad）
  const customReadyQuad = {
    topLeft: { x: 0.28, y: 0.24 },
    topRight: { x: 0.85, y: 0.24 },
    bottomRight: { x: 0.89, y: 0.66 },
    bottomLeft: { x: 0.25, y: 0.66 },
  };
  ctrl.setPreferences({
    themeOverride: 'hud',
    drawerPercent: 125,
    panelOpacity: 0,
    readyBoardQuad: customReadyQuad,
    scaleOverrides: { prep: { enemy: 0.8 }, boss_combat: { boss_damage: 0.85 } },
  });
  assert.equal(ctrl.getPreferences().themeOverride, 'hybrid', '悬浮窗风格应固定为 A/B 混合');
  assert.equal(ctrl.getPreferences().panelOpacity, 0, '0 是有效值，不得被夹到更高');
  ctrl.setPreferences({ panelOpacity: 7 });
  assert.equal(ctrl.getPreferences().panelOpacity, 1);
  ctrl.setPreferences({ railEnabled: true });
  assert.equal(ctrl.getPreferences().panelOpacity, 1, '其他设置不影响不透明度');
  ctrl.setPreferences({ panelOpacity: null });
  assert.equal(ctrl.getPreferences().panelOpacity, null);
  assert.deepEqual(ctrl.getPreferences().readyBoardQuad, customReadyQuad);
  assert.deepEqual(ctrl.getPreferences().scaleOverrides, { prep: { enemy: 0.8 }, boss_combat: { boss_damage: 0.85 } });
  // 单独复位某个挂件缩放（移除键）后不得残留旧值
  ctrl.setPreferences({ scaleOverrides: { boss_combat: { boss_damage: 0.85 } } });
  assert.deepEqual(ctrl.getPreferences().scaleOverrides, { boss_combat: { boss_damage: 0.85 } }, '清空单个挂件缩放后不得回弹旧值');
  assert.ok(fs.existsSync(prefsFile));
  assert.equal(loadOverlayPreferences(prefsFile).drawerPercent, 125);

  // deferSave=true 仅更新内存并即时广播，不立即同步落盘；resetLayout()、防抖到期、dispose() 均须正确落盘
  ctrl.setPreferences({ panelOpacity: 0.25 });
  assert.equal(JSON.parse(fs.readFileSync(prefsFile, 'utf8')).panelOpacity, 0.25);
  const prevPrefsPush = overlayWin.sent.filter((m) => m.ch === 'overlay:prefs').length;
  ctrl.setPreferences({ panelOpacity: 0.55 }, { deferSave: true });
  assert.equal(ctrl.getPreferences().panelOpacity, 0.55, 'deferSave 应立刻更新内存态');
  assert.equal(
    overlayWin.sent.filter((m) => m.ch === 'overlay:prefs').length,
    prevPrefsPush + 1,
    'deferSave 仍应实时广播给悬浮窗预览',
  );
  assert.equal(
    JSON.parse(fs.readFileSync(prefsFile, 'utf8')).panelOpacity,
    0.25,
    'deferSave 期间不应立即触发同步磁盘写入',
  );
  ctrl.resetLayout();
  assert.equal(ctrl.getPreferences().drawerPercent, 100);
  assert.equal(
    JSON.parse(fs.readFileSync(prefsFile, 'utf8')).panelOpacity,
    0.55,
    'resetLayout 应取消延迟定时器并保留已调的 panelOpacity 同步落盘',
  );
  assert.deepEqual(ctrl.getPreferences().positionOverrides, {});
  assert.deepEqual(ctrl.getPreferences().scaleOverrides, {}, '重置布局时应清空所有单挂件缩放覆写');
  assert.deepEqual(ctrl.getPreferences().boardQuad, DEFAULT_OVERLAY_PREFERENCES.boardQuad);
  assert.equal(ctrl.getPreferences().readyBoardQuad, null, '重置布局时应清空手动准备态校准，回归自动透视推导');
  ctrl.setPreferences({ panelOpacity: 0.7 }, { deferSave: true });
  assert.equal(JSON.parse(fs.readFileSync(prefsFile, 'utf8')).panelOpacity, 0.55);
  await new Promise((r) => setTimeout(r, 320));
  assert.equal(JSON.parse(fs.readFileSync(prefsFile, 'utf8')).panelOpacity, 0.7, '防抖到期后应自动落盘');
  ctrl.setPreferences({ panelOpacity: null });

  // 7) 预览模式限幅在 workArea 内（不压任务栏），复用窗口时主动重推帧与预览状态
  const prematchPayload = { state: { round: 0, phase: 'prematch', banPool: { source: 'prematch', bonds: [{ id: 'iberiaShip' }], options: [] } } };
  ctrl.updateFrame(prematchPayload);
  const prevFrameCount = overlayWin.sent.filter((m) => m.ch === 'overlay:frame').length;
  const previewSt = ctrl.startPreview();
  assert.equal(previewSt.attached, true);
  assert.ok(previewSt.targetTitle.includes('预览'));
  assert.ok(overlayWin._bounds.y + overlayWin._bounds.height <= 1040, '预览窗口底边不得超出 workArea 被任务栏遮挡');
  assert.ok(overlayWin.sent.filter((m) => m.ch === 'overlay:frame').length > prevFrameCount, '预览模式应同步最新帧数据');
  assert.equal(overlayWin.sent.filter((m) => m.ch === 'overlay:status').at(-1)?.payload?.targetTitle, previewSt.targetTitle);
  assert.equal(previewSt.preview, true);
  // 预览前在跟随游戏：退出预览（含重复点开预览）后恢复跟随；直接停止则不恢复
  ctrl.stop();
  assert.equal(ctrl.startPreview().preview, true);
  assert.deepEqual([ctrl.stopPreview().preview, ctrl.isActive()], [false, false], '预览前未启动，退出后应回到空闲');
  ctrl.start('12345');
  ctrl.startPreview();
  ctrl.startPreview();
  assert.deepEqual([ctrl.stopPreview().preview, ctrl.isActive(), ctrl.getTargetWindow()?.hwnd], [false, true, '12345']);
  ctrl.startPreview();
  ctrl.stop();
  assert.equal(ctrl.stopPreview().mode, 'idle', '停止使用后不应恢复跟随');

  ctrl.setPreferences({ panelOpacity: 0.4 }, { deferSave: true });
  assert.equal(JSON.parse(fs.readFileSync(prefsFile, 'utf8')).panelOpacity, null, 'dispose 前 deferSave 尚未同步落盘');
  ctrl.dispose();
  assert.equal(JSON.parse(fs.readFileSync(prefsFile, 'utf8')).panelOpacity, 0.4, 'dispose() 应把待落盘的 deferSave 改动刷盘');
  fs.rmSync(tmpDir, { recursive: true, force: true });
});

test('REQ-033: 收起状态持久化、快捷键去重、背景更新、校准穿透与侧栏恢复', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-ov-collapse-'));
  const preferencesFile = path.join(dir, 'prefs.json');
  const display = {
    bounds: { x: 0, y: 0, width: 1920, height: 1080 },
    workArea: { x: 0, y: 0, width: 1920, height: 1040 },
  };
  const windows = [];
  const states = [];
  let marks = 0;
  const create = () => {
    const ctrl = new OverlayController({
      createWindow: () => {
        const win = createMockWindow(6000 + windows.length);
        windows.push(win);
        return win;
      },
      displays: {
        screenToDipRect: (_win, rect) => ({ ...rect }),
        getDisplayMatching: () => display,
        getPrimaryDisplay: () => display,
      },
      watch: () => () => {},
      overlayHtml: '', overlayPreload: '', railHtml: '', railPreload: '', preferencesFile,
      onStatusChanged: st => states.push(st),
      onF8Mark: () => marks++,
    });
    ctrl.start('12345');
    ctrl.overlayRendererReady();
    ctrl.railRendererReady();
    return ctrl;
  };
  const normal = { exists: true, visible: true, minimized: false, foreground: '12345',
    x: 160, y: 70, width: 1600, height: 930 };
  const full = { ...normal, ...display.bounds };
  const through = { ignore: true, opts: { forward: true } };
  let ctrl = create();
  try {
    const [overlay, rail] = windows;
    ctrl.handleSample(normal);
    assert.equal(rail.isVisible(), true);
    ctrl.setCalibrating(true);
    ctrl.openModal('team');
    ctrl.setDrawerOpen(true);
    ctrl.setHoverInteractive(true);
    assert.equal(ctrl.isEscapeCaptureActive(), true);
    assert.equal(ctrl.getPreferences().collapseShortcut, 'F7');
    ctrl.setPreferences({ collapseShortcut: '' });
    assert.equal(ctrl.handleElevatedHotkey('Collapse', '12345'), false, '禁用时忽略提权热键');
    ctrl.setPreferences({ collapseShortcut: 'shift+ctrl+f6' });
    assert.equal(ctrl.getPreferences().collapseShortcut, 'Ctrl+Shift+F6');
    assert.equal(ctrl.handleElevatedHotkey('Collapse', '99999'), false);
    assert.equal(ctrl.getStatus().widgetsHidden, false);
    assert.equal(ctrl.handleElevatedHotkey('Collapse', '12345'), true);
    assert.equal(ctrl.toggleCollapsed('hotkey'), true, '提权和全局快捷键同一次按下只收起一次');
    assert.equal(loadOverlayPreferences(preferencesFile).collapsed, true);
    assert.equal(ctrl.getStatus().unlocked, false);
    assert.equal(ctrl.getStatus().calibrating, false);
    assert.equal(rail.isVisible(), false);
    assert.equal(overlay.isVisible(), true);
    assert.deepEqual(overlay.ignoreLog.at(-1), through);
    assert.equal(overlay.sent.filter(m => m.ch === 'overlay:modal').at(-1).payload.tab, null);
    assert.ok(overlay.sent.some(m => m.ch === 'overlay:escape'));
    ctrl.setDrawerOpen(true);
    assert.equal(ctrl.isEscapeCaptureActive(), false, '旧抽屉悬停事件不得在收起后占用 Esc');
    ctrl.handleSample({ ...normal, f8Pressed: true, waveTogglePressed: true });
    assert.equal(marks, 1);
    assert.ok(!overlay.sent.some(m => m.ch === 'overlay:wave-plan:toggle'));
    assert.equal(ctrl.isForegroundActive(), true);
    assert.equal(rail.isVisible(), false);
    ctrl.updateFrame({ round: 15 });
    ctrl.updateSim({ status: 'ready' });
    assert.equal(overlay.sent.filter(m => m.ch === 'overlay:frame').at(-1).payload.round, 15);
    assert.equal(rail.sent.filter(m => m.ch === 'rail:sim').at(-1).payload.status, 'ready');
    ctrl.resetLayout();
    ctrl.dispose();
    ctrl = create();
    const [fresh, side] = windows.slice(-2);
    ctrl.handleSample(normal);
    assert.equal(ctrl.getStatus().widgetsHidden, true, '重启后沿用收起偏好');
    assert.equal(ctrl.getPreferences().collapseShortcut, 'Ctrl+Shift+F6');
    assert.equal(side.isVisible(), false);
    ctrl.handleSample({ ...normal, x: 0 });
    ctrl.setHoverInteractive(true);
    ctrl.toggleWidgetsHidden();
    assert.deepEqual(fresh.ignoreLog.at(-1), through, '恢复后旧热区必须立刻穿透');
    assert.equal(side.isVisible(), true);
    assert.equal(side._bounds.x, 1604, '按收起期间最新停靠坐标恢复侧栏');
    ctrl.setPreferences({ collapsed: true });
    ctrl.handleSample({ ...full, f10Pressed: true });
    assert.equal(ctrl.getStatus().mode, 'fullscreen');
    assert.equal(ctrl.getStatus().widgetsHidden, false);
    assert.equal(ctrl.isEscapeCaptureActive(), true);
    assert.equal(side.isVisible(), false);
    assert.ok(fresh.sent.some(m => m.ch === 'overlay:drawer:toggle'));
    ctrl.setPreferences({ collapsed: true });
    ctrl.toggleHotkeyUnlock('ui');
    assert.equal(ctrl.getStatus().unlocked, true);
    assert.equal(ctrl.getPreferences().collapsed, false);
    ctrl.setPreferences({ collapsed: true });
    ctrl.setCalibrating(true);
    assert.equal(ctrl.getStatus().calibrating, true);
    assert.equal(ctrl.getStatus().widgetsHidden, false);
    ctrl.setPreferences({ collapsed: true });
    ctrl.openModal(null);
    assert.equal(ctrl.getStatus().widgetsHidden, true);
    ctrl.openModal('sim');
    assert.equal(ctrl.getStatus().widgetsHidden, false);
    ctrl.setPreferences({ collapsed: true, railEnabled: false });
    ctrl.handleSample(normal);
    ctrl.toggleDrawer('ui');
    assert.equal(side.isVisible(), false);
    ctrl.setPreferences({ collapsed: true, railEnabled: true });
    ctrl.handleSample({ ...normal, foreground: '99999' });
    ctrl.toggleWidgetsHidden();
    assert.ok(!fresh.isVisible() && !side.isVisible(), '切到后台时恢复不得抢显');
    ctrl.setPreferences({ collapsed: true });
    assert.equal(ctrl.startPreview().railVisible, false);
    ctrl.setPreferences({ collapsed: false });
    assert.equal(side.isVisible(), true, '无窗口采样的预览也应即时恢复侧栏');
    assert.ok(states.every(st => !st.widgetsHidden || !(st.railVisible || st.unlocked || st.calibrating)));
  } finally {
    ctrl.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

await testAsync('OverlayController: 先开软件后进游戏——启动器/过渡窗隐藏或真游戏前台时自动无缝换绑', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-ov-reprobe-'));
  const prefsFile = path.join(tmpDir, 'overlay-prefs.json');
  const created = [];
  const displays = {
    screenToDipRect: (_w, r) => ({ ...r }),
    getDisplayMatching: () => ({
      bounds: { x: 0, y: 0, width: 1920, height: 1080 },
      workArea: { x: 0, y: 0, width: 1920, height: 1040 },
    }),
    getPrimaryDisplay: () => ({
      bounds: { x: 0, y: 0, width: 1920, height: 1080 },
      workArea: { x: 0, y: 0, width: 1920, height: 1040 },
    }),
  };

  let visibleWindows = [{ hwnd: '100', title: '明日方舟', className: 'SplashHelperWnd' }];
  let findCalls = 0;
  const watchers = new Map();

  const ctrl = new OverlayController({
    createWindow: (opts) => {
      const w = createMockWindow(created.length === 0 ? 6001 : 6002);
      w._opts = opts;
      created.push(w);
      return w;
    },
    displays,
    findWindows: async () => {
      findCalls++;
      return visibleWindows.slice();
    },
    watch: (hwnd, onSample) => {
      const entry = { hwnd, onSample, stopped: false };
      watchers.set(hwnd, entry);
      return () => {
        entry.stopped = true;
      };
    },
    overlayHtml: 'overlay.html',
    overlayPreload: 'overlay-preload.js',
    railHtml: 'rail.html',
    railPreload: 'rail-preload.js',
    preferencesFile: prefsFile,
  });

  const flush = () => new Promise((r) => setTimeout(r, 10));

  // A) 自动模式先吸附到过渡/辅助窗 100；随后 100 藏进托盘（visible=false），真游戏 Unity 窗 200 启动
  ctrl.start();
  await flush();
  assert.equal(ctrl.getTargetWindow()?.hwnd, '100', '初始应先吸附到当前唯一候选窗 100');
  const [overlayWin] = created;

  visibleWindows = [{ hwnd: '200', title: '明日方舟', className: 'UnityWndClass' }];
  watchers.get('100').onSample({
    exists: true, visible: false, minimized: false, foreground: '200',
    x: 0, y: 0, width: 1280, height: 720,
  });
  await flush();
  assert.equal(watchers.get('100').stopped, true, '换绑后应停掉旧窗口探针');
  assert.equal(ctrl.getTargetWindow()?.hwnd, '200', '旧窗隐藏后必须自动换绑到真游戏窗 200');
  watchers.get('200').onSample({
    exists: true, visible: true, minimized: false, foreground: '200',
    x: 0, y: 0, width: 1920, height: 1080,
    client: { x: 0, y: 0, width: 1920, height: 1080 },
  });
  assert.equal(overlayWin.isVisible(), true, '换绑真游戏窗后悬浮窗应立即显示');

  // B) 切到普通应用（Chrome fg=999）只探测一次，不反复轮询，且保持在 200 上不丢绑
  const callsBeforeChrome = findCalls;
  watchers.get('200').onSample({
    exists: true, visible: true, minimized: false, foreground: '999',
    x: 0, y: 0, width: 1920, height: 1080,
    client: { x: 0, y: 0, width: 1920, height: 1080 },
  });
  await flush();
  watchers.get('200').onSample({
    exists: true, visible: true, minimized: false, foreground: '999',
    x: 0, y: 0, width: 1920, height: 1080,
    client: { x: 0, y: 0, width: 1920, height: 1080 },
  });
  await flush();
  assert.equal(findCalls, callsBeforeChrome + 1, '停留在同一非游戏前台窗口时最多只探测一次');
  assert.equal(ctrl.getTargetWindow()?.hwnd, '200');

  // C) 旧窗 100 仍可见留在后台，真游戏 300 抢占前台时自动换绑
  ctrl.stop();
  watchers.clear();
  visibleWindows = [{ hwnd: '100', title: '明日方舟', className: 'SplashHelperWnd' }];
  ctrl.start();
  await flush();
  assert.equal(ctrl.getTargetWindow()?.hwnd, '100');
  visibleWindows = [
    { hwnd: '100', title: '明日方舟', className: 'SplashHelperWnd' },
    { hwnd: '300', title: '明日方舟', className: 'UnityWndClass' },
  ];
  watchers.get('100').onSample({
    exists: true, visible: true, minimized: false, foreground: '300',
    x: 100, y: 100, width: 1280, height: 720,
  });
  await flush();
  assert.equal(ctrl.getTargetWindow()?.hwnd, '300', '真游戏窗取得前台时必须无缝换绑');

  // D) 手动指定句柄时，不越权自动改绑到其他窗口
  ctrl.stop();
  watchers.clear();
  ctrl.start('100', '自定义 MuMu');
  await flush();
  assert.equal(ctrl.getTargetWindow()?.hwnd, '100');
  assert.equal(ctrl.getTargetWindow()?.title, '自定义 MuMu');
  watchers.get('100').onSample({
    exists: true, visible: true, minimized: false, foreground: '300',
    x: 100, y: 100, width: 1280, height: 720,
  });
  await flush();
  assert.equal(ctrl.getTargetWindow()?.hwnd, '100', '用户显式手选窗口时不得被自动换绑');

  // E) MuMu 模拟器自动吸附：顶栏外框用于 SideRail 贴边，内嵌 nemuwin client 区域用于 Overlay 精准对齐，多开切前台自动换绑
  ctrl.stop();
  watchers.clear();
  visibleWindows = [
    { hwnd: '462500', title: 'MuMu安卓设备', className: 'Qt5156QWindowIcon', processName: 'MuMuNxDevice.exe', displayClass: 'nemuwin' },
    { hwnd: '462501', title: '小号设备', className: 'Qt5156QWindowIcon', processName: 'MuMuNxDevice.exe', displayClass: 'nemuwin' },
  ];
  ctrl.start();
  await flush();
  assert.equal(ctrl.getTargetWindow()?.hwnd, '462500', '自动模式应直接吸附 MuMu安卓设备');
  watchers.get('462500').onSample({
    exists: true, visible: true, minimized: false, foreground: '462500',
    x: 200, y: 60, width: 1542, height: 907,
    client: { x: 203, y: 100, width: 1536, height: 864 },
  });
  const [mumuOv, mumuRail] = created;
  assert.equal(mumuOv.isVisible(), true);
  assert.equal(mumuRail.isVisible(), true);
  assert.deepEqual(mumuOv._bounds, { x: 203, y: 100, width: 1536, height: 864 }, 'Overlay 应精准贴合去掉 MuMu 顶栏后的 16:9 安卓画面');
  assert.equal(mumuRail._bounds.x, 200 + 1542 + 4, 'SideRail 应紧贴 MuMu 外框右侧');
  assert.equal(mumuRail._bounds.y, 60, 'SideRail 顶边应与 MuMu 外框对齐');

  // 切到第二个 MuMu 实例前台时自动无缝换绑
  watchers.get('462500').onSample({
    exists: true, visible: true, minimized: false, foreground: '462501',
    x: 200, y: 60, width: 1542, height: 907,
    client: { x: 203, y: 100, width: 1536, height: 864 },
  });
  await flush();
  assert.equal(ctrl.getTargetWindow()?.hwnd, '462501', '切到另一 MuMu 实例前台时应自动换绑');

  ctrl.dispose();
  fs.rmSync(tmpDir, { recursive: true, force: true });
});

test('features: 打包开发者开关（用户版默认关闭、开发态开启、环境变量与 build-features.json 覆盖）', () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-feat-test-'));
  // 未打包本地开发默认开启
  assert.equal(resolveBuildFeatures({ appRoot: tmpDir, isPackaged: false, env: {} }).devFeatures, true);
  // 打包态缺省保守关闭
  assert.equal(resolveBuildFeatures({ appRoot: tmpDir, isPackaged: true, env: {} }).devFeatures, false);
  // 写入 dist/build-features.json
  fs.mkdirSync(path.join(tmpDir, 'dist'), { recursive: true });
  fs.writeFileSync(path.join(tmpDir, 'dist', 'build-features.json'), JSON.stringify({ devFeatures: false }));
  assert.equal(resolveBuildFeatures({ appRoot: tmpDir, isPackaged: false, env: {} }).devFeatures, false);
  fs.writeFileSync(path.join(tmpDir, 'dist', 'build-features.json'), JSON.stringify({ devFeatures: true }));
  assert.equal(resolveBuildFeatures({ appRoot: tmpDir, isPackaged: true, env: {} }).devFeatures, true);
  // 环境变量优先
  assert.equal(resolveBuildFeatures({ appRoot: tmpDir, isPackaged: false, env: { AK_DEV_FEATURES: '0' } }).devFeatures, false);
  assert.equal(resolveBuildFeatures({ appRoot: tmpDir, isPackaged: true, env: { AK_DEV_FEATURES: '1' } }).devFeatures, true);
  fs.rmSync(tmpDir, { recursive: true, force: true });
});

test('phase-layout: 5 阶段自动排布、A/B 混合规则与实机避让红线', () => {
  assert.equal(phaseMod.resolveOverlayPhase(null), 'idle');
  // 6 选 1 悬赏/装备/机变决策触发 decision
  assert.equal(phaseMod.resolveOverlayPhase({ round: 3, phase: 'prep', decision: { round: 3, kind: 'bounty', picked: false, options: [] } }), 'decision');
  // 休整期三连三选一（state.options）与指令三选一绝不触发 decision，避免压住底部选牌区
  assert.equal(phaseMod.resolveOverlayPhase({ round: 5, phase: 'prep', options: ['a', 'b', 'c'], picked: null, decision: null }), 'prep');
  assert.equal(phaseMod.resolveOverlayPhase({ round: 5, phase: 'prep', commandChoices: [{ id: 'x' }], decision: null }), 'prep');
  assert.equal(phaseMod.resolveOverlayPhase({ round: 9, phase: 'prep', options: ['a', 'b'], picked: 0, decision: null }), 'prep');
  assert.equal(phaseMod.resolveOverlayPhase({ round: 9, phase: 'battle', decision: null }), 'combat');
  assert.equal(phaseMod.resolveOverlayPhase({ round: 14, phase: 'prep', decision: null }), 'boss_prep');
  assert.equal(phaseMod.resolveOverlayPhase({ round: 14, phase: 'battle', decision: null }), 'boss_combat');

  // R9 休整：推演在左上可遮退出区（风格 A，右缘不碰首个盟约），敌情在右侧技能头像下方（top >= 39%，风格 B）
  const combat = phaseMod.computePhaseLayout('combat');
  assert.equal(combat.enemy.anchor.width, 22.5);
  assert.ok(combat.enemy.anchor.left + combat.enemy.anchor.width < 29.5);
  const prep = phaseMod.computePhaseLayout('prep');
  assert.equal(prep.sim.visible, true);
  assert.equal(prep.sim.theme, 'tactical');
  assert.ok((prep.sim.anchor.left ?? 0) + prep.sim.anchor.width <= 26.5, 'R9 推演卡不能碰顶部首个盟约');
  assert.equal(prep.enemy.visible, true);
  assert.equal(prep.enemy.theme, 'hud');
  assert.ok((prep.enemy.anchor.top ?? 0) >= 39, '右侧敌情必须位于技能头像(y<=37%)下方');

  // 悬赏决策：敌情滑到底部居中（风格 A），模拟隐藏
  const dec = phaseMod.computePhaseLayout('decision');
  assert.equal(dec.enemy.visible, true);
  assert.equal(dec.enemy.theme, 'tactical');
  assert.equal(dec.enemy.anchor.centerX, true);
  assert.equal(dec.sim.visible, false);

  // R14 Boss 休整与作战：Boss 卡必须 top >= 17.5%（绝不遮首个盟约圆）且 left >= 8%（绝不遮最左 4 人头像）
  const bp = phaseMod.computePhaseLayout('boss_prep');
  assert.equal(bp.boss_predict.visible, true);
  assert.ok((bp.boss_predict.anchor.top ?? 0) >= 17.5, 'Boss 预测卡不能遮挡第一个盟约圆');
  assert.ok((bp.boss_predict.anchor.left ?? 0) >= 8.0, 'Boss 预测卡不能遮挡最左 4 人头像');
  assert.equal(bp.enemy.theme, 'hud');

  const bc = phaseMod.computePhaseLayout('boss_combat');
  assert.equal(bc.boss_damage.visible, true);
  assert.ok((bc.boss_damage.anchor.top ?? 0) >= 17.5, 'Boss 伤害条不能遮挡第一个盟约圆');
  assert.ok((bc.boss_damage.anchor.left ?? 0) >= 8.0, 'Boss 伤害条不能遮挡最左 4 人头像');
  assert.equal(bc.boss_predict.visible, false);
  assert.equal(bc.ban_pool.visible, false, '进入对局后赛前 Ban 悬浮窗必须自动隐藏');

  // 赛前阶段：有 banPool 时进入 prematch（含无 802 时 s2c:300 到达后的 round=0 idle 窗口），贴底左下显示 ban_pool
  const pmState = { round: 0, phase: 'prematch', banPool: { source: 'prematch', bonds: [{ id: 'iberiaShip' }], options: [] } };
  assert.equal(phaseMod.resolveOverlayPhase(pmState), 'prematch');
  const battlePreR1 = { round: 0, phase: 'idle', banPool: { source: 'battle', bonds: [{ id: 'iberiaShip' }], options: [] } };
  assert.equal(phaseMod.resolveOverlayPhase(battlePreR1), 'prematch', 'R1 未开始但已收到 Ban 池时应进入 prematch');
  assert.equal(phaseMod.resolveOverlayPhase({ round: 0, phase: 'prematch', banPool: null }), 'idle');
  assert.equal(phaseMod.resolveOverlayPhase({ round: 0, phase: 'idle', banPool: { source: 'battle', bonds: [], options: [] } }), 'idle');
  const pm = phaseMod.computePhaseLayout('prematch');
  assert.equal(pm.ban_pool.visible, true);
  assert.equal(pm.ban_pool.anchor.top, undefined, '赛前 Ban 窗应贴底定位，避免窗口模式下下半截断');
  assert.ok((pm.ban_pool.anchor.bottom ?? 99) <= 3, '赛前 Ban 窗必须贴近底边（bottom <= 3%）');
  assert.ok((pm.ban_pool.anchor.left ?? 0) + pm.ban_pool.anchor.width <= 68.5, '赛前 Ban 窗右缘绝不能遮挡右侧地图/敌方领袖/特训敌人');
  assert.equal(pm.sim.visible, false);
  assert.equal(pm.enemy.visible, false);
  assert.equal(pm.boss_predict.visible, false);
  assert.equal(pm.boss_damage.visible, false);
  assert.equal(prep.ban_pool.visible, false, '休整期赛前 Ban 窗应隐藏（收进顶栏/侧栏轻量胶囊）');
});

test('board-projection: 4×9 实战棋盘透视精度（上红门/下红门/蓝门对齐）与朝向三角', () => {
  const proj = new projMod.BoardProjector(projMod.DEFAULT_BOARD_QUAD);
  const topLeftTile = proj.tileCenter(5, 2);
  const topRightTile = proj.tileCenter(5, 10);
  const botLeftTile = proj.tileCenter(2, 2);
  const botRightTile = proj.tileCenter(2, 10);

  // 透视近大远小：底排 (row=2) 横跨宽度 > 顶排 (row=5) 横跨宽度
  const topSpan = topRightTile.x - topLeftTile.x;
  const botSpan = botRightTile.x - botLeftTile.x;
  assert.ok(botSpan > topSpan, `预期底排透视宽度(${botSpan.toFixed(3)}) > 顶排(${topSpan.toFixed(3)})`);
  assert.ok(topRightTile.y < 0.25, `上红门 row=5 应在顶行附近，实测 y=${topRightTile.y.toFixed(3)}`);
  assert.ok(botLeftTile.y > 0.45 && botLeftTile.y < 0.52, `蓝门/下红门 row=2 应在 0.45..0.52，实测 y=${botLeftTile.y.toFixed(3)}`);

  // 四个朝向尖端均在正确一侧
  const c = proj.tileCenter(4, 6);
  assert.ok(proj.tileFacingEdge(4, 6, 0).tip.y < c.y, '朝上尖端 y 应小于中心');
  assert.ok(proj.tileFacingEdge(4, 6, 1).tip.x > c.x, '朝右尖端 x 应大于中心');
  assert.ok(proj.tileFacingEdge(4, 6, 2).tip.y > c.y, '朝下尖端 y 应大于中心');
  assert.ok(proj.tileFacingEdge(4, 6, 3).tip.x < c.x, '朝左尖端 x 应小于中心');
});

test('routes-solver: 原版 grid.js 流场对齐（m01/m11 垂直、m04 斜走）+ 悬赏单路径去重', () => {
  const routeData = JSON.parse(fs.readFileSync(path.join(root, 'data', 'routes.json'), 'utf8'));
  const checkLow = (mName, expected) => {
    const m = JSON.parse(fs.readFileSync(path.join(root, 'assets/maps/tunlab/maps', `${mName}-initial.json`), 'utf8'));
    const st = {
      round: 1, modeId: 'mode_multi_abyss', gameVersion: 'V3_1_1', mapId: `act3autochess_${mName}`,
      wave: { round: 1, actions: [{ index: 0, id: 'enemy_1007_slime', count: 2 }] },
    };
    const res = routesMod.solveRoutesForEnemy(routeData, st, { enemyId: 'enemy_1007_slime', name: '源石虫' }, m.cells);
    assert.equal(res.length, 1, `${mName} 应去重为 1 条路径`);
    assert.deepEqual(res[0].segments[0].map((p) => [p.row, p.col]), expected, `${mName} 路径应与官方 grid.js 一致`);
  };
  checkLow('m01', [[2, 10], [2, 8], [5, 8], [5, 4], [2, 4], [2, 2]]);
  checkLow('m04', [[2, 10], [3, 7], [3, 4], [2, 4], [2, 2]]);
  checkLow('m11', [[2, 10], [2, 9], [3, 9], [3, 6], [2, 6], [2, 2]]);

  // 上红门 (5, 10) 必须按官方 UP/RIGHT/DOWN/LEFT 流场走上方通道，绝不误汇合到下路
  const checkHigh = (mName, expected) => {
    const m = JSON.parse(fs.readFileSync(path.join(root, 'assets/maps/tunlab/maps', `${mName}-initial.json`), 'utf8'));
    const walkable = new Set(m.cells.filter((c) => c.passable === 'ALL').map((c) => `${c.row},${c.col}`));
    const unblockable = new Set(m.cells.filter((c) => c.passable === 'ALL' && c.buildable && c.buildable !== 'ALL' && c.buildable !== 'MELEE').map((c) => `${c.row},${c.col}`));
    const pts = routesMod.solveSmoothedWalk(walkable, { row: 5, col: 10 }, { row: 2, col: 2 }, unblockable).map((p) => [p.row, p.col]);
    assert.deepEqual(pts, expected, `${mName} 上红门路径应走上路并与官方 grid.js 一致`);
  };
  checkHigh('m01', [[5, 10], [5, 4], [2, 4], [2, 2]]);
  checkHigh('m02', [[5, 10], [5, 3], [2, 3], [2, 2]]);
  checkHigh('m04', [[5, 10], [5, 8], [4, 8], [4, 4], [2, 4], [2, 2]]);
  checkHigh('m11', [[5, 10], [5, 6], [4, 6], [4, 3], [2, 3], [2, 2]]);

  // R4 含上下双门地面动作时，悬赏怪只走首个地面单路径（不双门、不重复 4 次）
  const m11 = JSON.parse(fs.readFileSync(path.join(root, 'assets/maps/tunlab/maps/m11-initial.json'), 'utf8'));
  const r4State = {
    round: 4, modeId: 'mode_multi_abyss', gameVersion: 'V3_1_1', mapId: 'act3autochess_m11',
    wave: { round: 4, actions: [{ index: 0, id: 'a', count: 1 }, { index: 1, id: 'b', count: 1 }, { index: 2, id: 'c', count: 1 }, { index: 3, id: 'd', count: 1 }] },
  };
  const bountyRes = routesMod.solveRoutesForEnemy(routeData, r4State, { enemyId: 'enemy_1007_slime', name: '术师快艇', isBounty: true }, m11.cells);
  assert.equal(bountyRes.length, 1, '悬赏怪应固定仅返回 1 条单路径');
});

test('夏栎并列时按均值合并战中预测，提示随机来源', () => {
  const prep = {
    prepStart: [],
    prepEnd: ['精准', '灵巧'].map(name => ({ name, layers: 2, randomSources: ['夏栎'] })),
  };
  const rows = predictedLayerTotals(prep, [{ name: '精准', avgLayers: 23 }]);
  assert.deepEqual(rows.map(r => [r.name, r.total]), [['精准', 25], ['灵巧', 2]]);
  assert(rows.every(row => row.random));
  assert.match(rows[0].parts.join(' '), /夏栎.*随机/);
  assert.equal(predictedLayerTotals(null).length, 0);
});

test('LiveEngine decision + predictedLayers: 真实录包 R3 两波悬赏 span=2 与实时休整进/出叠层预测', () => {
  const recPath = tryResolvePrivateRecord('2026-12-09_21-13-16') || resolveFixtureRecord('fixture-v3_1_1-multi-full.jsonl');
  const data = loadChessData(root);
  const rec = readRecord(recPath);
  const eng = new LiveEngine(data, rec.header.seat, true);
  let sawDecision = false;
  let sawTwoWaveBounty = false;
  let clearedAfterDecision = false;
  let sawPrepEndPred = false;
  let sawPrepStartPred = false;
  for (const f of rec.frames) {
    eng.push(f);
    const st = eng.current;
    if (st.round >= 3 && phaseMod.resolveOverlayPhase(st) === 'decision') {
      sawDecision = true;
      if (st.round === 3 && st.decision?.kind === 'bounty' && st.decision.options.some((o) => (o.span ?? 1) >= 2)) {
        sawTwoWaveBounty = true;
      }
    } else if (sawDecision && st.round >= 3 && phaseMod.resolveOverlayPhase(st) === 'prep') {
      clearedAfterDecision = true;
    }
    if (st.predictedLayers?.prepEnd?.length) sawPrepEndPred = true;
    if (st.predictedLayers?.prepStart?.length) sawPrepStartPred = true;
  }
  assert.equal(sawDecision, true, '真实录包决策期应触发 decision 阶段');
  assert.equal(sawTwoWaveBounty, true, 'R3 悬赏决策选项应标注 span >= 2（持续两波）');
  assert.equal(clearedAfterDecision, true, '进入正式休整后应自动退出 decision 切回 prep');
  assert.equal(sawPrepEndPred, true, '真实对局休整期应能实时预测休整结束叠层（prepEnd）');
  assert.ok(sawPrepStartPred || sawPrepEndPred, '应能区分输出休整进入/结束预计叠层');

  // 单人模式 3 选 1 悬赏决策（R3 生效两回合）同样必须触发 decision 且带 span >= 2 + R4 波次计划
  const singlePath = tryResolvePrivateRecord('2026-12-12_21-31-23') || resolveFixtureRecord('fixture-v3_1_1-single-full.jsonl');
  const sRec = readRecord(singlePath);
  const sEng = new LiveEngine(data, sRec.header.seat, true);
  let sTwoWave = false;
  let sHasR4 = false;
  for (const f of sRec.frames) {
    sEng.push(f);
    const st = sEng.current;
    if (st.round === 3 && phaseMod.resolveOverlayPhase(st) === 'decision') {
      if (st.decision?.kind === 'bounty' && st.decision.options.length === 3 && st.decision.options.some((o) => (o.span ?? 1) >= 2)) {
        sTwoWave = true;
        sHasR4 = st.wavePlan.some((w) => w.round === 4 && w.enemies.length > 0);
      }
    }
  }
  assert.equal(sTwoWave, true, '单人 R3 悬赏决策（3 选 1）必须识别为 bounty 且 span >= 2');
  assert.equal(sHasR4, true, '单人 R3 悬赏决策必须能查到下波 R4 敌情用于双波并排展示');
});

test('CovenantAttributor liveBattleDelta: 战斗中 c2s:339 逐帧实时递增，进协防/下回合无缝落账不跳变', () => {
  const privRec = tryResolvePrivateRecord('2026-12-09_21-13-16');
  const data = loadChessData(root);
  if (privRec) {
    const rec = readRecord(privRec);
    const eng = new LiveEngine(data, rec.header.seat, true);
    const r9Timeline = [];
    let r9AssistVal = null;
    let r9AssistLiveLeft = null;
    for (const f of rec.frames) {
      eng.push(f);
      const st = eng.current;
      if (st.round === 9 && st.phase === 'battle') {
        const b = st.covenantAttribution?.bonds.find((x) => x.name === '不屈');
        if (b) {
          const eff = b.roundDelta + (b.liveBattleDelta ?? 0);
          if (r9Timeline.length === 0 || r9Timeline.at(-1) !== eff) r9Timeline.push(eff);
        }
      } else if (st.round === 9 && st.phase === 'assist' && r9AssistVal === null) {
        const b = st.covenantAttribution?.bonds.find((x) => x.name === '不屈');
        if (b) {
          r9AssistVal = b.roundDelta;
          r9AssistLiveLeft = b.liveBattleDelta ?? 0;
        }
      }
    }
    assert.ok(r9Timeline.length >= 5, `R9 战斗期不屈叠层应逐次实时递增多步，实际轨迹: ${JSON.stringify(r9Timeline)}`);
    assert.equal(r9Timeline.at(-1), r9AssistVal, `R9 战中最终实时叠层(${r9Timeline.at(-1)})应与进协防落账(${r9AssistVal})无缝一致`);
    assert.equal(r9AssistLiveLeft, 0, '进协防落账后 liveBattleDelta 应归零防止重复计算');

    // 切入 R10 休整瞬间，R9 最终叠层必须完整保留在 prevRound / prevRoundDelta 中不被清零丢失
    let r10PrevRound = null;
    let r10PrevBuqu = null;
    const eng2 = new LiveEngine(data, rec.header.seat, true);
    for (const f of rec.frames) {
      eng2.push(f);
      const st = eng2.current;
      if (st.round === 10 && st.phase === 'prep' && r10PrevRound === null) {
        r10PrevRound = st.covenantAttribution?.prevRound ?? null;
        const b = st.covenantAttribution?.bonds.find((x) => x.name === '不屈');
        r10PrevBuqu = b?.prevRoundDelta ?? 0;
        break;
      }
    }
    assert.equal(r10PrevRound, 9, '切入 R10 时 prevRound 应保留为 9');
    assert.equal(r10PrevBuqu, r9AssistVal, `切入 R10 时上回合不屈叠层(${r10PrevBuqu})应完整保留为 ${r9AssistVal}`);
  } else {
    const rec = readRecord(resolveFixtureRecord('fixture-v3_1_1-multi-full.jsonl'));
    const eng = new LiveEngine(data, rec.header.seat, true);
    const battleLivePeaks = new Map(); // round -> Map<bondId, maxEff>
    const settledChecks = [];
    for (const f of rec.frames) {
      eng.push(f);
      const st = eng.current;
      const bonds = st.covenantAttribution?.bonds || [];
      if (st.phase === 'battle' && st.round >= 1 && st.round <= 13) {
        for (const b of bonds) {
          if ((b.liveBattleDelta ?? 0) > 0) {
            if (!battleLivePeaks.has(st.round)) battleLivePeaks.set(st.round, new Map());
            const m = battleLivePeaks.get(st.round);
            const eff = b.roundDelta + b.liveBattleDelta;
            m.set(b.bondId, Math.max(m.get(b.bondId) ?? 0, eff));
          }
        }
      } else if (st.phase === 'prep' && st.covenantAttribution?.prevRound != null) {
        const prevR = st.covenantAttribution.prevRound;
        const peaks = battleLivePeaks.get(prevR);
        if (peaks && !settledChecks.includes(prevR)) {
          for (const [bid, peakEff] of peaks.entries()) {
            const b = bonds.find((x) => x.bondId === bid);
            assert.ok(b && (b.prevRoundDelta ?? 0) >= peakEff, `R${prevR}→R${st.round} ${bid} prevRoundDelta 应保留战中叠层`);
            assert.equal(b.liveBattleDelta ?? 0, 0, '休整期 liveBattleDelta 应已归零');
          }
          settledChecks.push(prevR);
        }
      }
    }
    assert.ok(settledChecks.length >= 2, `公开样例应验证至少 2 个回合战中实时叠层无缝落账，实际 ${settledChecks.length}`);
  }
});

test('enemy-expand: R1 自动弹完整敌情，未手动收起时 R2 仅展示当前+下回合，且跨回合/跨局不残留', () => {
  const {
    INITIAL_ENEMY_EXPAND_STATE,
    computeWavePlanSig,
    syncEnemyExpandState,
    toggleEnemyExpandState,
    isEnemyPlanExpanded,
  } = enemyExpandMod;

  const samplePlan = [
    { round: 1, total: 2, groups: 1, enemies: [{ id: 'e1', name: '源石虫', count: 2 }] },
    { round: 2, total: 3, groups: 1, enemies: [{ id: 'e2', name: '猎狗', count: 3 }] },
    { round: 3, total: 4, groups: 1, enemies: [{ id: 'e3', name: '士兵', count: 4 }] },
  ];
  const sampleBosses = {
    normal: { id: 'b14', name: '常规Boss', enemyId: 'eb14', hidden: false },
    hidden: { id: 'b15', name: '隐秘Boss', enemyId: 'eb15', hidden: true },
  };
  const sig = computeWavePlanSig({ wavePlan: samplePlan, plannedBosses: sampleBosses });
  assert.ok(sig.length > 0);

  // 1) R1 休整自动展开全波敌情
  let exp = INITIAL_ENEMY_EXPAND_STATE;
  const r1Prep = { round: 1, phase: 'prep', variant: 'prep', planSig: sig, hasRemainingPlan: true };
  exp = syncEnemyExpandState(exp, r1Prep);
  assert.equal(isEnemyPlanExpanded(exp, r1Prep), true, 'R1 休整应自动展开全部敌情');

  // 2) 未手动收起直接进入 R1 战斗 → 立刻收起
  const r1Battle = { round: 1, phase: 'battle', variant: 'combat', planSig: sig, hasRemainingPlan: true };
  assert.equal(isEnemyPlanExpanded(exp, r1Battle), false, '进入战斗首帧即收起');
  exp = syncEnemyExpandState(exp, r1Battle);
  assert.equal(exp.expandedRound, null);

  // 战斗期间误按 ` 键不应悄悄置起展开态，避免污染 R2
  exp = toggleEnemyExpandState(exp, r1Battle);
  assert.equal(exp.expandedRound, null, '非休整期按快捷键不应翻转展开态');

  // 3) 进入 R2 休整 → 必须为收起态（只弹当前 R2 + 下回合 R3），绝不再弹完整敌情
  const r2Prep = { round: 2, phase: 'prep', variant: 'prep', planSig: sig, hasRemainingPlan: true };
  exp = syncEnemyExpandState(exp, r2Prep);
  assert.equal(isEnemyPlanExpanded(exp, r2Prep), false, 'R2 休整默认应只显示当前+下回合');

  // 4) 即便跳过战斗帧直接从 R1 展开态切到 R2 休整，渲染首帧也必须收起
  const directR1 = syncEnemyExpandState(INITIAL_ENEMY_EXPAND_STATE, r1Prep);
  assert.equal(isEnemyPlanExpanded(directR1, r2Prep), false, 'R1→R2 跨回合首帧即应收起');
  const directR2 = syncEnemyExpandState(directR1, r2Prep);
  assert.equal(directR2.expandedRound, null);

  // 5) R2 休整手动展开后未手动收起，进 R2 战斗 → R3 休整自动回到当前+下回合
  exp = toggleEnemyExpandState(exp, r2Prep);
  assert.equal(isEnemyPlanExpanded(exp, r2Prep), true, 'R2 手动点击/按 ` 仍可临时查看完整敌情');
  exp = syncEnemyExpandState(exp, { round: 2, phase: 'battle', variant: 'combat', planSig: sig, hasRemainingPlan: true });
  const r3Prep = { round: 3, phase: 'prep', variant: 'prep', planSig: sig, hasRemainingPlan: true };
  exp = syncEnemyExpandState(exp, r3Prep);
  assert.equal(isEnemyPlanExpanded(exp, r3Prep), false, 'R2 手动展开未收起时，R3 休整应自动回到当前+下回合');

  // 6) R1 内手动收起后，停留在 R1 休整期间不应再次自动弹出
  let r1Manual = syncEnemyExpandState(INITIAL_ENEMY_EXPAND_STATE, r1Prep);
  r1Manual = toggleEnemyExpandState(r1Manual, r1Prep);
  r1Manual = syncEnemyExpandState(r1Manual, r1Prep);
  assert.equal(isEnemyPlanExpanded(r1Manual, r1Prep), false, 'R1 手动收起后不应重复自动弹出');

  // 7) 连续监听下一局（哪怕 R1 怪与双 Boss 完全一致）：局间 idle 复位后，新局 R1 重新自动展开、R2 正常收起
  let nextMatch = toggleEnemyExpandState(exp, r3Prep);
  assert.equal(isEnemyPlanExpanded(nextMatch, r3Prep), true);
  nextMatch = syncEnemyExpandState(nextMatch, { round: 0, phase: 'idle', variant: 'prep', planSig: '', hasRemainingPlan: false });
  assert.equal(nextMatch.expandedRound, null);
  assert.equal(nextMatch.autoExpandedSig, '');
  nextMatch = syncEnemyExpandState(nextMatch, r1Prep);
  assert.equal(isEnemyPlanExpanded(nextMatch, r1Prep), true, '新对局 R1 休整应重新自动展开');
  nextMatch = syncEnemyExpandState(nextMatch, r1Battle);
  nextMatch = syncEnemyExpandState(nextMatch, r2Prep);
  assert.equal(isEnemyPlanExpanded(nextMatch, r2Prep), false, '新对局 R2 休整应仅展示当前+下回合');

  // 8) 真实录包全流程验证（R1 休整展开 → R1 作战收起 → R2 休整收起为当前+下回合）
  const recPath = tryResolvePrivateRecord('2026-12-12_21-43-24') || resolveFixtureRecord('fixture-v3_1_1-multi-full.jsonl');
  {
    const data = loadChessData(root);
    const rec = readRecord(recPath);
    const eng = new LiveEngine(data, rec.header.seat, true);
    let stExp = INITIAL_ENEMY_EXPAND_STATE;
    let sawR1Expanded = false;
    let r2ExpandedAtAnyPrepFrame = false;
    for (const f of rec.frames) {
      eng.push(f);
      const st = eng.current;
      const ovPhase = phaseMod.resolveOverlayPhase(st);
      const variant = phaseMod.computePhaseLayout(ovPhase).enemy.variant;
      const plan = (st.wavePlan ?? []).filter((w) => w.round >= 1 && w.round <= 13);
      const input = {
        round: st.round,
        phase: st.phase,
        variant,
        planSig: computeWavePlanSig(st),
        hasRemainingPlan: plan.some((w) => w.round >= st.round),
      };
      stExp = syncEnemyExpandState(stExp, input);
      const active = isEnemyPlanExpanded(stExp, input);
      if (st.round === 1 && variant === 'prep' && active) sawR1Expanded = true;
      if (st.round === 2 && variant === 'prep' && active) r2ExpandedAtAnyPrepFrame = true;
      if (st.round >= 3) break;
    }
    assert.equal(sawR1Expanded, true, '真实录包 R1 休整应自动弹出完整敌情');
    assert.equal(r2ExpandedAtAnyPrepFrame, false, '真实录包未手动收起时 R2 休整绝不应弹出完整敌情');
  }

  // 9) 赛前按 ` 查 Ban 位或上一局按过 ` 后切入 R1 休整：信号隔离且绝不误收起 R1 自动展开
  const { resolveBackquoteTarget } = enemyExpandMod;
  assert.equal(resolveBackquoteTarget('prematch'), 'ban_pool', '赛前 ` 仅分发给 BanPoolWidget');
  assert.equal(resolveBackquoteTarget('prep'), 'enemy', '常规休整期 ` 仅分发给 EnemyWidget');
  for (const ph of ['idle', 'decision', 'combat', 'boss_prep', 'boss_combat']) {
    assert.equal(resolveBackquoteTarget(ph), null, `${ph} 阶段不应分发 \` 切换信号`);
  }

  const overlayAppTsx = fs.readFileSync(path.join(root, 'ui/overlay/OverlayApp.tsx'), 'utf8');
  const enemyWidgetTsx = fs.readFileSync(path.join(root, 'ui/overlay/widgets/EnemyWidget.tsx'), 'utf8');
  assert.doesNotMatch(
    overlayAppTsx,
    /toggleSignal=\{phase\s*===\s*'prematch'\s*\?\s*0\s*:/,
    'OverlayApp 禁止在 prematch 将 EnemyWidget 的 toggleSignal 归零，否则切入 R1 时会跳变误触发收起',
  );
  assert.match(
    overlayAppTsx,
    /<BanPoolWidget[\s\S]*?toggleSignal=\{banToggleSeq\}/,
    'BanPoolWidget 应使用独立 banToggleSeq 信号',
  );
  assert.match(
    overlayAppTsx,
    /<EnemyWidget[\s\S]*?toggleSignal=\{waveToggleSeq\}/,
    'EnemyWidget 应直连单调递增的 waveToggleSeq 信号',
  );
  assert.match(
    enemyWidgetTsx,
    /toggleSignal\s*>\s*lastToggleSignalRef\.current/,
    'EnemyWidget 应仅响应单调递增的 toggleSignal，防止非递增跳变误翻转展开态',
  );
});

test('BanPool 赛前整块展示红线 + 胶囊/侧栏自定义滚动条与防重置不变量', () => {
  const overlayCss = fs.readFileSync(path.join(root, 'ui/overlay/overlay.css'), 'utf8');
  const railCss = fs.readFileSync(path.join(root, 'ui/rail/rail.css'), 'utf8');
  const banTsx = fs.readFileSync(path.join(root, 'ui/shared/BanPoolWidgets.tsx'), 'utf8');

  // 辅助：提取指定 CSS 选择器的声明块内容
  const cssBlock = (css, selector) => {
    const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const m = css.match(new RegExp(`(?:^|\\n)\\s*${escaped}\\s*\\{([^}]*)\\}`, 'm'));
    assert.ok(m, `未找到 CSS 规则: ${selector}`);
    return m[1];
  };
  const readU = (block, prop) => {
    const m = block.match(new RegExp(`${prop}\\s*:[^;]*?calc\\(([\\d.]+)\\s*\\*\\s*var\\(--u\\)\\)`));
    assert.ok(m, `未在 CSS 块中找到 ${prop} 的 var(--u) 数值:\n${block}`);
    return Number(m[1]);
  };

  // 1) 赛前面板 .ov-ban-card 始终整块展示：绝不允许裁剪或出现内部滚动条
  const banCard = cssBlock(overlayCss, '.ov-ban-card');
  assert.match(banCard, /overflow\s*:\s*visible\s*;/, '赛前 Ban 面板必须 overflow: visible 整块展示');
  assert.doesNotMatch(banCard, /overflow-y\s*:\s*(auto|scroll)/, '赛前 Ban 面板严禁出现纵向滚动条');
  assert.doesNotMatch(banCard, /max-height\s*:/, '赛前 Ban 面板严禁设置 max-height 裁剪底部定向栏');

  // 2) 基于真实 CSS 尺寸与锚点宽度做单行容纳与极限高度几何校验（10 人常规单行、12 人紧凑单行、5 排整块 ≤ 44vh）
  const pmAnchor = phaseMod.computePhaseLayout('prematch').ban_pool.anchor;
  const cardPadX = Number(banCard.match(/padding\s*:[^;]*?calc\(([\d.]+)\s*\*\s*var\(--u\)\)\s+calc\(([\d.]+)\s*\*\s*var\(--u\)\)/)?.[2] ?? 0);
  const cardPadY = Number(banCard.match(/padding\s*:[^;]*?calc\(([\d.]+)\s*\*\s*var\(--u\)\)/)?.[1] ?? 0);
  const gridGap = readU(cssBlock(overlayCss, '.ov-ban-card .bp-overlay-grid'), 'gap');
  const rowBlock = cssBlock(overlayCss, '.ov-ban-card .bp-row');
  const rowGap = readU(rowBlock, 'gap');
  const rowPadY = Number(rowBlock.match(/padding\s*:[^;]*?calc\(([\d.]+)\s*\*\s*var\(--u\)\)/)?.[1] ?? 0);
  const rowPadX = Number(rowBlock.match(/padding\s*:[^;]*?calc\(([\d.]+)\s*\*\s*var\(--u\)\)\s+calc\(([\d.]+)\s*\*\s*var\(--u\)\)/)?.[2] ?? 0);
  const leftW = readU(cssBlock(overlayCss, '.ov-ban-card .bp-row-left'), 'width');
  const stripGap = readU(cssBlock(overlayCss, '.ov-ban-card .bp-ops-strip'), 'gap');
  const opW = readU(cssBlock(overlayCss, '.ov-ban-card .bp-op.sz-sm'), 'width');
  const avH = readU(cssBlock(overlayCss, '.ov-ban-card .bp-op.sz-sm .bp-op-av'), 'height');
  const denseGap = readU(cssBlock(overlayCss, '.ov-ban-card .bp-row.is-dense .bp-ops-strip'), 'gap');
  const denseOpW = readU(cssBlock(overlayCss, '.ov-ban-card .bp-row.is-dense .bp-op.sz-sm'), 'width');

  const colW = (pmAnchor.width - 2 * cardPadX - gridGap) / 2;
  const availStripW = colW - 2 * rowPadX - 0.25 - rowGap - leftW;
  const need10 = 10 * opW + 9 * stripGap;
  const need12 = 12 * denseOpW + 11 * denseGap;
  assert.ok(need10 <= availStripW, `常规行应单行容纳 10 名干员，实际需 ${need10.toFixed(2)}u > 可用 ${availStripW.toFixed(2)}u`);
  assert.ok(need12 <= availStripW, `is-dense 紧凑档应单行容纳 12 名干员，实际需 ${need12.toFixed(2)}u > 可用 ${availStripW.toFixed(2)}u`);

  // 极限 5 排（10 个非空被 Ban 盟约）+ 2 行定向条总高须 ≤ 44vh（16:9 下 1u = 1.7778vh）
  const singleRowH = avH + 0.06 + 0.58 + 2 * rowPadY + 0.12;
  const worstTotalU = 1.65 + 5 * singleRowH + 4 * gridGap + 2.95 + 2 * cardPadY + 0.12;
  const worstTotalVh = worstTotalU * 1.7778;
  assert.ok(worstTotalVh <= 44, `极限 5 排赛前 Ban 面板整块高度应 ≤ 44vh，实测 ${worstTotalVh.toFixed(1)}vh`);

  // 3) 赛前面板合并同行定向条 + 战中 + 号按内容签名复位（严禁依赖易变的 [pool] 对象引用）
  assert.match(banTsx, /bp-recruit-bar/, '赛前覆盖层应将电话机与寻呼必出合并到同行 .bp-recruit-bar');
  assert.match(banTsx, /isDense\s*=\s*!isStudio\s*&&\s*!spanFull\s*&&\s*cnt\s*>=\s*11/, '超过 10 名剩余干员应自动启用 is-dense 单行紧凑档');
  assert.match(banTsx, /useEffect\(\(\)\s*=>\s*\{\s*setShowAllRecruit\(false\);\s*\},\s*\[poolSig\]\)/, '战中 + 号展开态必须按 poolSig 而非 pool 引用复位');

  // 4) 全屏胶囊与窗口侧栏：禁用会触发 Windows 原生灰条的标准 scrollbar-width/color，统一使用 webkit 细条并取消协防嵌套滚动
  for (const [label, css] of [['overlay.css', overlayCss], ['rail.css', railCss]]) {
    assert.doesNotMatch(css, /\bscrollbar-width\s*:/, `${label} 严禁使用 scrollbar-width（Chromium/Electron 会覆盖 ::-webkit-scrollbar 退回原生灰条）`);
    assert.doesNotMatch(css, /\bscrollbar-color\s*:/, `${label} 严禁使用 scrollbar-color（会退回原生滚动条）`);
    assert.match(css, /\*::-webkit-scrollbar\s*\{[^}]*width\s*:\s*4px/, `${label} 必须声明 4px 细滚动条`);
    assert.match(css, /\*::-webkit-scrollbar-button\s*\{[^}]*display\s*:\s*none/, `${label} 必须隐藏滚动条上下原生箭头按钮`);
    assert.match(css, /\*::-webkit-scrollbar-thumb\s*\{/, `${label} 必须声明深色半透明滚动条滑块`);
  }
  const drawer = cssBlock(overlayCss, '.ov-top-drawer');
  const drawerMaxVh = Number(drawer.match(/max-height\s*:\s*(?:calc\()?\s*([\d.]+)vh/)?.[1] ?? 0);
  assert.ok(drawerMaxVh >= 90, `全屏右上胶囊 max-height 应 ≥ 90vh 以避免展开时出现滚动条，当前 ${drawerMaxVh}vh`);
  assert.match(cssBlock(overlayCss, '.ov-top-drawer-body .lr-assist-section'), /overflow-y\s*:\s*visible/, '全屏胶囊内协防区块不得出现嵌套滚动条');
  assert.match(cssBlock(railCss, '.rail-body .lr-assist-section'), /overflow-y\s*:\s*visible/, '窗口侧栏内协防区块不得出现嵌套滚动条');
});

test('ready-board-projection: 准备态/观战态棋盘偏移推导、射影不变性及 LiveEngine c2s:307/s2c:310 联调', () => {
  // 1) 默认常规四角推导准备态四角，精确吻合实测 DEFAULT_READY_BOARD_QUAD
  const derivedDefault = projMod.deriveReadyBoardQuad(projMod.DEFAULT_BOARD_QUAD);
  for (const k of ['topLeft', 'topRight', 'bottomRight', 'bottomLeft']) {
    assert.ok(
      Math.abs(derivedDefault[k].x - projMod.DEFAULT_READY_BOARD_QUAD[k].x) < 2e-4 &&
      Math.abs(derivedDefault[k].y - projMod.DEFAULT_READY_BOARD_QUAD[k].y) < 2e-4,
      `默认推导 ${k} 应与实测一致，实际 ${JSON.stringify(derivedDefault[k])} vs ${JSON.stringify(projMod.DEFAULT_READY_BOARD_QUAD[k])}`,
    );
  }

  // 2) 非 16:9 屏幕（如 21:9 带鱼屏）用户校准常规四角后，射影推导自动保持严格对齐
  const scaleX = 16 / 21;
  const toUltrawide = (q) => ({
    topLeft: { x: 0.5 + (q.topLeft.x - 0.5) * scaleX, y: q.topLeft.y },
    topRight: { x: 0.5 + (q.topRight.x - 0.5) * scaleX, y: q.topRight.y },
    bottomRight: { x: 0.5 + (q.bottomRight.x - 0.5) * scaleX, y: q.bottomRight.y },
    bottomLeft: { x: 0.5 + (q.bottomLeft.x - 0.5) * scaleX, y: q.bottomLeft.y },
  });
  const uwBase = toUltrawide(projMod.DEFAULT_BOARD_QUAD);
  const uwExpectedReady = toUltrawide(projMod.DEFAULT_READY_BOARD_QUAD);
  const uwDerivedReady = projMod.deriveReadyBoardQuad(uwBase);
  for (const k of ['topLeft', 'topRight', 'bottomRight', 'bottomLeft']) {
    assert.ok(
      Math.abs(uwDerivedReady[k].x - uwExpectedReady[k].x) < 2e-4 &&
      Math.abs(uwDerivedReady[k].y - uwExpectedReady[k].y) < 2e-4,
      `21:9 推导 ${k} 应保持射影不变，实际 ${JSON.stringify(uwDerivedReady[k])} vs ${JSON.stringify(uwExpectedReady[k])}`,
    );
  }

  // 3) 偏移视角判定与 resolveActiveBoardQuad 优先级
  assert.equal(projMod.isShiftedBoardState({ phase: 'prep', prepReady: false, viewingSeat: null, mySeat: 1 }), false);
  assert.equal(projMod.isShiftedBoardState({ phase: 'prep', prepReady: true, viewingSeat: null, mySeat: 1 }), true);
  assert.equal(projMod.isShiftedBoardState({ phase: 'prep', prepReady: false, viewingSeat: 3, mySeat: 1 }), true);
  assert.equal(projMod.isShiftedBoardState({ phase: 'prep', prepReady: false, viewingSeat: 1, mySeat: 1 }), false);
  assert.equal(projMod.isShiftedBoardState({ phase: 'battle', prepReady: true, viewingSeat: 3, mySeat: 1 }), false);
  const customReady = {
    topLeft: { x: 0.28, y: 0.24 },
    topRight: { x: 0.85, y: 0.24 },
    bottomRight: { x: 0.89, y: 0.66 },
    bottomLeft: { x: 0.25, y: 0.66 },
  };
  assert.deepEqual(
    projMod.resolveActiveBoardQuad({ boardQuad: projMod.DEFAULT_BOARD_QUAD, readyBoardQuad: customReady }, true),
    customReady,
    '存在手动校准的 readyBoardQuad 时应优先使用',
  );
  assert.deepEqual(
    projMod.resolveActiveBoardQuad({ boardQuad: projMod.DEFAULT_BOARD_QUAD, readyBoardQuad: customReady }, false),
    projMod.DEFAULT_BOARD_QUAD,
    '非偏移态应始终使用常规 boardQuad',
  );

  // 4) LiveEngine 合成测试：c2s:307 乐观切换 + 500ms 内过滤途中旧 310 + 中途接入 310(state=3) 识别 + 进战斗自动复位
  const data = loadChessData(root);
  const eng = new LiveEngine(data, 1, true);
  const mk302 = (code, round) => {
    const b = Buffer.alloc(16);
    b[0] = 1; b[1] = code; b[2] = round;
    return b;
  };
  const mk310 = (seat, state, hp = 25) => {
    const b = Buffer.alloc(2 + 14);
    b.writeUInt16BE(1, 0);
    b[2] = seat; b[5] = 1; b.writeUInt16BE(hp, 6); b[8] = state;
    return b;
  };
  eng.push({ t: 1000, dir: 's2c', msg: 302, data: mk302(3, 1) });
  assert.equal(eng.current.prepReady, false);
  eng.push({ t: 2000, dir: 'c2s', msg: 307, data: Buffer.from([1]) });
  assert.equal(eng.current.prepReady, true, 'c2s:307=01 应立即切至准备态');
  // 途中旧 310(state=2) 在 500ms 内到达，不得误清准备态
  eng.push({ t: 2040, dir: 's2c', msg: 310, data: mk310(1, 2) });
  assert.equal(eng.current.prepReady, true, '500ms 内的途中旧 310(state=2) 不得覆盖刚发出的准备态');
  // 服务器确认 310(state=3)
  eng.push({ t: 2080, dir: 's2c', msg: 310, data: mk310(1, 3) });
  assert.equal(eng.current.prepReady, true);
  // 取消准备
  eng.push({ t: 3000, dir: 'c2s', msg: 307, data: Buffer.from([0]) });
  assert.equal(eng.current.prepReady, false, 'c2s:307=00 应立即取消准备态');
  eng.push({ t: 3070, dir: 's2c', msg: 310, data: mk310(1, 2) });
  assert.equal(eng.current.prepReady, false);
  // 漏抓 c2s:307 时，仅凭 s2c:310(state=3) 也能识别准备态
  eng.push({ t: 5000, dir: 's2c', msg: 310, data: mk310(1, 3) });
  assert.equal(eng.current.prepReady, true, '仅收到 s2c:310(state=3) 时应能识别准备态');
  // 进入战斗后自动复位
  eng.push({ t: 6000, dir: 's2c', msg: 302, data: mk302(4, 1) });
  assert.equal(eng.current.prepReady, false, '进入战斗后应自动复位 prepReady');

  // 5) 真实录包全流程验证（准备→取消准备→再准备→开战复位）
  const recPath = tryResolvePrivateRecord('2026-12-09_21-13-16') || resolveFixtureRecord('fixture-v3_1_1-multi-full.jsonl');
  {
    const rec = readRecord(recPath);
    const liveEng = new LiveEngine(data, rec.header.seat, true);
    let readyTransitions = 0;
    let cancelTransitions = 0;
    let stuckInBattle = false;
    let prevReady = false;
    for (const f of rec.frames) {
      liveEng.push(f);
      const st = liveEng.current;
      if (st.phase === 'prep') {
        if (!prevReady && st.prepReady) readyTransitions++;
        if (prevReady && !st.prepReady) cancelTransitions++;
      } else if (st.prepReady) {
        stuckInBattle = true;
      }
      prevReady = st.prepReady;
    }
    assert.ok(readyTransitions >= 8, `真实录包应检测到多次进入准备态，实测 ${readyTransitions}`);
    assert.ok(cancelTransitions >= 2, `真实录包应检测到多次取消准备，实测 ${cancelTransitions}`);
    assert.equal(stuckInBattle, false, '非休整阶段绝不得残留 prepReady=true');
  }
});

test('companion-status: 顶隙胶囊与侧栏状态文案严格区分启动中/等待开局/赛前/对局中', () => {
  // 抓包刚启动尚未就绪（liveStatus 为 null 或 phase=starting）时绝不得误报「对局中」
  const startingNull = phaseMod.resolveCompanionStatus({ phase: 'idle', round: 0 }, true, null);
  assert.equal(startingNull.dot, 'starting');
  assert.equal(startingNull.tabLabel, '启动中');
  assert.equal(startingNull.drawerSub, '启动中…');
  assert.equal(startingNull.railLabel, '启动中');

  const startingExplicit = phaseMod.resolveCompanionStatus({ phase: 'idle', round: 0 }, true, 'starting');
  assert.equal(startingExplicit.dot, 'starting');
  assert.equal(startingExplicit.drawerSub, '启动中…');

  // 抓包已就绪但尚未收到开局包（0 帧 waiting）时显示「等待开局」而非「对局中」
  const waiting = phaseMod.resolveCompanionStatus({ phase: 'idle', round: 0 }, true, 'waiting');
  assert.equal(waiting.dot, 'waiting');
  assert.equal(waiting.tabLabel, '待开局');
  assert.equal(waiting.drawerSub, '等待开局');
  assert.equal(waiting.railLabel, '待开局');

  // 赛前收到房间 Ban 池
  const prematch = phaseMod.resolveCompanionStatus({ phase: 'prematch', round: 0 }, true, 'waiting');
  assert.equal(prematch.dot, 'live');
  assert.equal(prematch.tabLabel, '赛前');
  assert.equal(prematch.drawerSub, 'Ban位');
  assert.equal(prematch.railLabel, '赛前');
  assert.equal(prematch.railRound, 'Ban');

  // 真正进入对局（livePhase=playing 或已推进到 R1）才显示绿灯与「对局中」
  const playingR0 = phaseMod.resolveCompanionStatus({ phase: 'idle', round: 0 }, true, 'playing');
  assert.equal(playingR0.dot, 'live');
  assert.equal(playingR0.tabLabel, '对局中');
  assert.equal(playingR0.drawerSub, '对局中');
  assert.equal(playingR0.railLabel, '对局中');

  const playingR3 = phaseMod.resolveCompanionStatus({ phase: 'prep', round: 3 }, true, 'playing');
  assert.equal(playingR3.dot, 'live');
  assert.equal(playingR3.tabLabel, 'R3');
  assert.equal(playingR3.drawerTitle, 'R3');
  assert.equal(playingR3.drawerSub, '对局中');
  assert.equal(playingR3.railLabel, '对局中');
  assert.equal(playingR3.railRound, 'R3');

  // 收尾保存 / 启动异常 / 非监听待机
  const finishing = phaseMod.resolveCompanionStatus({ phase: 'result', round: 15 }, true, 'finishing');
  assert.equal(finishing.dot, 'waiting');
  assert.equal(finishing.tabLabel, '保存中');
  assert.equal(finishing.drawerSub, '保存中…');

  const err = phaseMod.resolveCompanionStatus({ phase: 'idle', round: 0 }, true, 'error');
  assert.equal(err.dot, 'error');
  assert.equal(err.drawerSub, '启动异常');

  const idle = phaseMod.resolveCompanionStatus({ phase: 'prep', round: 5 }, false, null);
  assert.equal(idle.dot, 'idle');
  assert.equal(idle.tabLabel, 'R5');
  assert.equal(idle.drawerSub, '伴侣');
  assert.equal(idle.railLabel, '待机');
  assert.equal(idle.railRound, 'R5');
});

test('enemy-icon-fallback: 图标缺失防塌陷占位简称与 _2 回退回调', () => {
  assert.equal(enemyIconMod.shortEnemyFallbackLabel('假想敌：铳', 'enemy_9017_achunt'), '铳');
  assert.equal(enemyIconMod.shortEnemyFallbackLabel('盐风主教昆图斯', 'enemy_1521_dslily'), '盐风主');
  assert.equal(enemyIconMod.shortEnemyFallbackLabel('源石虫', 'enemy_1007_slime'), '源石虫');
  assert.equal(enemyIconMod.shortEnemyFallbackLabel('', 'enemy_2085_skzjxd_2'), 'skz');

  // _2 变体先回退一次基础 ID，不立即触发最终失败；再次失败才隐藏并触发 onFinalFail
  let finalFailed = 0;
  const img = { src: '', dataset: {}, style: { display: '' } };
  enemyIconMod.handleEnemyIconError(img, 'file:///assets', 'enemy_2085_skzjxd_2', () => { finalFailed += 1; });
  assert.equal(img.src, 'file:///assets/enemy-icons/enemy_2085_skzjxd.png');
  assert.equal(img.style.display, '');
  assert.equal(finalFailed, 0);

  enemyIconMod.handleEnemyIconError(img, 'file:///assets', 'enemy_2085_skzjxd_2', () => { finalFailed += 1; });
  assert.equal(img.style.display, 'none');
  assert.equal(finalFailed, 1);

  const overlayCss = fs.readFileSync(path.join(root, 'ui/overlay/overlay.css'), 'utf8');
  assert.match(overlayCss, /\.ov-plan-pill\s*\{[^}]*min-width\s*:/, '.ov-plan-pill 必须声明 min-width 防止图标缺失时塌陷叠字');
  assert.match(overlayCss, /\.ov-icon-fallback\s*\{/, 'overlay.css 必须声明 .ov-icon-fallback 占位样式');
});

test('fullscreen-top-bar: 解锁与 4 角校准态自动收起长抽屉为贴顶单行条，不遮挡棋盘右上角点', () => {
  const resolveMode = phaseMod.resolveFullscreenTopBarMode;
  assert.equal(resolveMode({ drawerOpen: false, unlocked: false, calibrating: false }), 'tab');
  assert.equal(resolveMode({ drawerOpen: true, unlocked: false, calibrating: false }), 'drawer');
  // 即使进入解锁/校准前抽屉仍为展开态，也必须立刻切为贴顶单行条而非长抽屉
  assert.equal(resolveMode({ drawerOpen: true, unlocked: true, calibrating: false }), 'edit_bar');
  assert.equal(resolveMode({ drawerOpen: false, unlocked: true, calibrating: false }), 'edit_bar');
  assert.equal(resolveMode({ drawerOpen: true, unlocked: true, calibrating: true }), 'calib_bar');
  assert.equal(resolveMode({ drawerOpen: false, unlocked: true, calibrating: true }), 'calib_bar');
  assert.equal(resolveMode({ drawerOpen: true, unlocked: false, calibrating: true }), 'calib_bar');

  const overlayCss = fs.readFileSync(path.join(root, 'ui/overlay/overlay.css'), 'utf8');
  assert.match(overlayCss, /\.ov-top-edit-bar\s*\{[^}]*top:\s*0/, '.ov-top-edit-bar 必须贴顶定位以避开棋盘右上校准角点');
  assert.match(overlayCss, /\.ov-top-edit-bar\.is-dimmed\s*\{[^}]*pointer-events:\s*none/, '拖拽校准角点时贴顶条应支持穿透淡出');
});

test('boss-damage-shared-coords (REQ-029): Boss 作战期 / R15 休整滞留 / 赛后滞留共用 boss_combat 坐标与缩放', () => {
  assert.equal(phaseMod.resolveWidgetOverridePhase('boss_combat', 'boss_damage'), 'boss_combat');
  assert.equal(phaseMod.resolveWidgetOverridePhase('boss_prep', 'boss_damage'), 'boss_combat');
  assert.equal(phaseMod.resolveWidgetOverridePhase('idle', 'boss_damage'), 'boss_combat');
  assert.equal(phaseMod.resolveWidgetOverridePhase('boss_prep', 'boss_predict'), 'boss_prep');
  assert.equal(phaseMod.resolveWidgetOverridePhase('prep', 'enemy'), 'prep');

  const prefs = phaseMod.normalizeOverlayPreferences({
    positionOverrides: { boss_combat: { boss_damage: { x: 14.5, y: 22.25 } } },
    scaleOverrides: { boss_combat: { boss_damage: 0.82 } },
  });
  const combatLay = phaseMod.computePhaseLayout('boss_combat', prefs);
  const prepLay = phaseMod.computePhaseLayout('boss_prep', prefs);
  const idleLay = phaseMod.computePhaseLayout('idle', prefs);

  for (const [name, lay] of [['boss_combat', combatLay], ['boss_prep', prepLay], ['idle', idleLay]]) {
    assert.equal(lay.boss_damage.anchor.left, 14.5, `${name} 应共用 boss_combat.boss_damage 的 left`);
    assert.equal(lay.boss_damage.anchor.top, 22.25, `${name} 应共用 boss_combat.boss_damage 的 top`);
    assert.equal(lay.boss_damage.scale, 0.82, `${name} 应共用 boss_combat.boss_damage 的 scale`);
  }

  // 历史配置兼容：仅存在 boss_prep.boss_damage 时自动迁移至 boss_combat，并保留 boss_prep.boss_predict
  const legacyRaw = {
    positionOverrides: {
      boss_prep: { boss_damage: { x: 11, y: 26 }, boss_predict: { x: 9, y: 18 } },
    },
    scaleOverrides: {
      boss_prep: { boss_damage: 0.78, boss_predict: 0.9 },
    },
  };
  for (const [label, fn] of [['ui', phaseMod.normalizeOverlayPreferences], ['main', normalizeMainPrefs]]) {
    assert.deepEqual([0, 0.5, 1, 7, null, 'x'].map((v) => fn({ panelOpacity: v }).panelOpacity), [0, 0.5, 1, 1, null, null], `${label}: 底色不透明度`);
    const migrated = fn(legacyRaw);
    assert.deepEqual(migrated.positionOverrides.boss_combat?.boss_damage, { x: 11, y: 26 }, `${label} 应迁移旧 boss_prep.boss_damage 坐标`);
    assert.equal(migrated.positionOverrides.boss_prep?.boss_damage, undefined, `${label} 迁移后应清理旧 boss_prep.boss_damage`);
    assert.deepEqual(migrated.positionOverrides.boss_prep?.boss_predict, { x: 9, y: 18 }, `${label} 不得误删 boss_prep.boss_predict`);
    assert.equal(migrated.scaleOverrides.boss_combat?.boss_damage, 0.78, `${label} 应迁移旧 boss_prep.boss_damage 缩放`);
    assert.equal(migrated.scaleOverrides.boss_prep?.boss_damage, undefined);
    assert.equal(migrated.scaleOverrides.boss_prep?.boss_predict, 0.9);
  }
});

test('overlay-opacity-migration: 旧版 opacity 没调过的保持原始设计，调过的折算到底色', () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-ov-opacity-'));
  const file = path.join(tmpDir, 'overlay-prefs.json');
  const load = (raw) => {
    fs.writeFileSync(file, JSON.stringify(raw));
    return loadOverlayPreferences(file).panelOpacity;
  };
  try {
    assert.equal(load({ opacity: 1 }), null);
    assert.equal(load({ opacity: 0.6 }), 0.51);
    assert.equal(load({ opacity: 0.6, panelOpacity: null }), null);
    assert.equal(load({ panelOpacity: 0 }), 0);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('overlay-auto-scale & scaleOverrides (REQ-030): 自动适配层、原点/手柄方位、缩放归一化与防双重缩放', () => {
  // 自动适配倍率（1920×1080 基准，范围 0.65..1.25）
  assert.equal(phaseMod.computeAutoScale(1920, 1080), 1);
  assert.equal(phaseMod.computeAutoScale(1536, 864), 0.8);
  assert.ok(Math.abs(phaseMod.computeAutoScale(1280, 720) - (1280 / 1920)) < 1e-3);
  assert.equal(phaseMod.computeAutoScale(960, 540), 0.65, '超小窗应夹紧到下限 0.65');
  assert.equal(phaseMod.computeAutoScale(2560, 1440), 1.25, '高分屏应夹紧到上限 1.25');
  assert.equal(phaseMod.computeAutoScale(2560, 1080), 1, '21:9 带鱼屏应按高度基准保持 1.0');
  assert.equal(phaseMod.computeAutoScale(0, 0), 1, '非法尺寸应回退 1.0');

  // 缩放原点与对角拖拽手柄映射
  assert.equal(phaseMod.resolveScaleOrigin({ top: 1.4, left: 0.9, width: 22.5 }), 'top left');
  assert.equal(phaseMod.resolveResizeHandleCorner('top left'), 'br');
  assert.equal(phaseMod.resolveScaleOrigin({ top: 39.5, right: 1.2, width: 21.5 }), 'top right');
  assert.equal(phaseMod.resolveResizeHandleCorner('top right'), 'bl');
  assert.equal(phaseMod.resolveScaleOrigin({ bottom: 1.4, left: 5.55, width: 62.1 }), 'bottom left');
  assert.equal(phaseMod.resolveResizeHandleCorner('bottom left'), 'tr');
  assert.equal(phaseMod.resolveScaleOrigin({ bottom: 38, right: 11.5, width: 35 }), 'bottom right');
  assert.equal(phaseMod.resolveResizeHandleCorner('bottom right'), 'tl');
  assert.equal(phaseMod.resolveScaleOrigin({ bottom: 1.6, left: 50, centerX: true, width: 60 }), 'bottom center');
  assert.equal(phaseMod.resolveResizeHandleCorner('bottom center'), 'tr');

  // 缩放夹紧与 1.0 清理（双端归一化一致）
  const rawScales = {
    scaleOverrides: {
      prep: { enemy: 0.2, sim: 2.8 },
      combat: { enemy: 1.001 },
      prematch: { ban_pool: 0.85 },
    },
  };
  for (const [label, fn] of [['ui', phaseMod.normalizeOverlayPreferences], ['main', normalizeMainPrefs]]) {
    const clean = fn(rawScales);
    assert.equal(clean.scaleOverrides.prep?.enemy, 0.6, `${label} 缩放下限应夹紧到 0.6`);
    assert.equal(clean.scaleOverrides.prep?.sim, 1.5, `${label} 缩放上限应夹紧到 1.5`);
    assert.equal(clean.scaleOverrides.combat, undefined, `${label} 接近 1.0 的缩放项应被省略`);
    assert.equal(clean.scaleOverrides.prematch?.ban_pool, 0.85);
  }

  for (const normalize of [phaseMod.normalizeOverlayPreferences, normalizeMainPrefs]) {
    for (const [drawerPercent, expected] of [[undefined, 100], [NaN, 100], [70, 80], [116, 115], [175, 150]]) {
      assert.equal(normalize({ drawerPercent }).drawerPercent, expected);
    }
  }
  // 防双重缩放静态守卫：Ban 窗固定 --u: 19.2px，顶栏抽屉与气泡接入 --ov-auto-scale
  const overlayCss = fs.readFileSync(path.join(root, 'ui/overlay/overlay.css'), 'utf8');
  assert.ok(overlayCss.includes('--ov-drawer-scale: calc(var(--ov-auto-scale, 1) * var(--ov-drawer-factor, 1))'));
  assert.match(overlayCss, /\.ov-ban-card\s*\{[^}]*--u:\s*19\.2px/, 'Ban 窗应使用 1080p 基准 --u: 19.2px 避免与自动适配层双重缩放');
  assert.match(overlayCss, /\.ov-top-drawer\s*\{[^}]*transform:\s*scale\(var\(--ov-drawer-scale\)\)/, '右上胶囊抽屉应接入自动适配层缩放');
  assert.match(overlayCss, /\.ov-top-bar-root\s+\.bp-popover\s*\{[^}]*var\(--ov-drawer-scale\)/, '右上胶囊 Ban 浮卡应随自动适配层同步偏移与缩放');
});

test('damage-tracker-duplicate-operators: 场上多名相同干员按实例独立统计且不与榜单重复放大', () => {
  const chess = loadChessData(root);
  const sampleChess = [...chess.charIds.keys()].find((id) => !chess.charIds.get(id).includes('diy'));
  assert.ok(sampleChess != null);

  // 构造最小 rememberTeam 缓冲区：seat 1 拥有 2 只同棋子不同实体(501/502)，seat 2 拥有 2 只同棋子不同实体(601/602)
  const buildTeamBuf = (entries) => {
    const chunks = [];
    const players = [];
    let off = 0;
    for (const [seat, uids] of entries) {
      const shelf = off;
      const head = Buffer.alloc(4);
      head[0] = 0; // 0 shelf items
      head.writeUInt16BE(uids.length, 2);
      chunks.push(head);
      off += 4;
      for (const uid of uids) {
        const rec = Buffer.alloc(11);
        rec.writeUInt32BE(uid, 0);
        rec.writeUInt16BE(0, 4); // 0 equips
        rec.writeUInt16BE(sampleChess, 6);
        chunks.push(rec);
        off += 11;
      }
      players.push({ seat, shelf });
    }
    return { buf: Buffer.concat(chunks), players };
  };

  const dt = new DamageTracker(chess);
  const { buf, players } = buildTeamBuf([[1, [501, 502]], [2, [601, 602]]]);
  dt.rememberTeam(buf, players);
  dt.ensure(14, 1000, true);

  // 1) seat 1 两只相同干员先后上报 op=3：必须各自独立条目，不能合并
  dt.apply(14, { seq: 1, sender: 1, duration: null, actions: [{ op: 3, params: [500000, 501, 1, 1] }] }, false, 1100);
  dt.apply(14, { seq: 2, sender: 1, duration: null, actions: [{ op: 3, params: [300000, 502, 1, 1] }] }, false, 1200);
  const r14 = dt.rounds[0];
  const s1Ops = r14.operators.filter((o) => o.seat === 1);
  assert.equal(s1Ops.length, 2, '同座位两只相同干员应拆成 2 条独立统计');
  assert.deepEqual(s1Ops.map((o) => [o.unitId, o.damage]), [[501, 500000], [502, 300000]]);
  assert.equal(r14.players.find((p) => p.seat === 1).damage, 800000);

  // 2) 随后服务端 op=20 推送单条汇总榜单 (seat 1, sampleChess, 800000)：不得新建第 3 条，也不得把 501 改写为 800000 导致重复放大
  dt.apply(14, { seq: 1, sender: null, duration: 100, actions: [{ op: 20, params: [1, sampleChess, 800000] }] }, true, 1300);
  const s1AfterTop = r14.operators.filter((o) => o.seat === 1);
  assert.equal(s1AfterTop.length, 2);
  assert.deepEqual(s1AfterTop.map((o) => [o.unitId, o.damage]), [[501, 500000], [502, 300000]]);
  assert.equal(r14.players.find((p) => p.seat === 1).damage, 800000);

  // 3) 中途入局：op=20 先到 (seat 2, 900000)，再收到 601 (400000) 和 602 (200000)
  dt.apply(14, { seq: 2, sender: null, duration: 100, actions: [{ op: 20, params: [2, sampleChess, 900000] }] }, true, 1400);
  dt.apply(14, { seq: 1, sender: 2, duration: null, actions: [{ op: 3, params: [400000, 601, 1, 2] }] }, false, 1500);
  dt.apply(14, { seq: 2, sender: 2, duration: null, actions: [{ op: 3, params: [200000, 602, 1, 2] }] }, false, 1600);
  const s2Ops = r14.operators.filter((o) => o.seat === 2);
  assert.equal(s2Ops.length, 2);
  assert.deepEqual(s2Ops.map((o) => [o.unitId, o.damage]), [[601, 400000], [602, 200000]]);
  assert.equal(r14.players.find((p) => p.seat === 2).damage, 900000, '座位总伤仍应保留 op=20 榜单下限');

  // 4) 对面半场未观测到 op=3 的 seat 3，若同包 op=20 出现两只相同干员同时进前 3，应保留为两条独立榜单记录
  dt.apply(14, {
    seq: 3,
    sender: null,
    duration: 100,
    actions: [{ op: 20, params: [3, sampleChess, 600000, 3, sampleChess, 350000] }],
  }, true, 1700);
  const s3Ops = r14.operators.filter((o) => o.seat === 3);
  assert.equal(s3Ops.length, 2);
  assert.deepEqual(s3Ops.map((o) => o.damage), [600000, 350000]);
  assert.equal(r14.players.find((p) => p.seat === 3).damage, 950000);
});

test('operator-avatars-coverage: 全量自选干员（含莫菲丝/罗兰/初旬）均有离线头像', () => {
  const names = JSON.parse(fs.readFileSync(path.join(root, 'data/char-names.zh_CN.json'), 'utf8'));
  const avDir = path.join(root, 'assets/operator-avatars');
  const missing = [];
  // 阿米娅在卫戍协议里是医疗形态，不在通用名单里
  for (const charId of [...Object.keys(names), 'char_1037_amiya3']) {
    const file = path.join(avDir, `${charId}.png`);
    if (!fs.existsSync(file) || fs.statSync(file).size < 100) {
      missing.push(`${charId}(${names[charId]})`);
    }
  }
  assert.deepEqual(missing, [], `缺少干员头像：${missing.join(', ')}`);
});

test('updater-ui: 修复进度、同版重启、跨版本确认和出错重试', () => {
  const { repairView, isUpdateBarVisible, getUpdateDismissKey } = updaterUiMod;
  const st = { repair: true, currentVersion: '0.3.1', latestVersion: '0.3.1', filesDone: 2, filesTotal: 3 };
  const scan = { ...st, status: 'checking' };
  assert.equal(isUpdateBarVisible({ updateState: scan }), true);
  assert.equal(repairView(scan).action, 'cancel');
  assert.match(repairView(scan).hint, /2 \/ 3/);
  assert.equal(repairView({ ...st, status: 'error' }).action, 'repair');
  assert.equal(repairView({ ...st, status: 'up-to-date' }).label, '重新检查');
  const ready = { ...st, status: 'ready' };
  assert.equal(repairView(ready).label, '重启并修复');
  assert.equal(repairView({ ...ready, deferredReason: '等待对局结束' }).hint, '等待对局结束');
  assert.notEqual(getUpdateDismissKey(ready), getUpdateDismissKey({ ...ready, repair: false }));
  assert.equal(repairView({ ...ready, repair: false }).disabled, true);
  assert.equal(repairView({ ...st, status: 'available', latestVersion: '0.3.2' }).label, '更新并修复');
});

test('updater-ui: 主动下载失败错误条保活、对局延后自动清理与阶段维度稍后关闭', () => {
  const {
    INITIAL_UPDATER_UI_STATE,
    reduceUpdaterStatePush,
    reduceUpdaterDownloadResult,
    reduceUpdaterApplyResult,
    isUpdateBarVisible,
    getUpdateDismissKey,
  } = updaterUiMod;

  const mk = (patch) => ({
    status: 'idle',
    currentVersion: '0.3.0',
    latestVersion: '0.3.1',
    electronVersion: '45.3.2',
    releaseNotes: ['修复若干问题'],
    filesTotal: 2,
    filesDone: 0,
    bytesTotal: 1024,
    bytesDone: 0,
    percent: 0,
    removedCount: 0,
    ...patch,
  });

  // 1) 后台静默检查失败不打扰顶栏
  let ui = INITIAL_UPDATER_UI_STATE;
  ui = reduceUpdaterStatePush(ui, mk({ status: 'checking' }));
  ui = reduceUpdaterStatePush(ui, mk({ status: 'error', error: 'timeout' }));
  assert.equal(ui.showErrorBar, false);
  assert.equal(isUpdateBarVisible(ui), false, '静默检查失败不得弹出顶栏错误条');

  // 2) 用户点击「立即更新 / 重试」后，经历 checking -> downloading -> error，错误条必须全程保活可见
  ui = { ...reduceUpdaterStatePush(ui, mk({ status: 'available' })), showErrorBar: true, dismissedKey: '', applyError: '' };
  ui = reduceUpdaterStatePush(ui, mk({ status: 'checking' }));
  ui = reduceUpdaterStatePush(ui, mk({ status: 'downloading', percent: 35 }));
  assert.equal(ui.showErrorBar, true, 'downloading 过渡态不得清空用户主动触发的 showErrorBar');
  const errState = mk({ status: 'error', error: 'SHA-256 校验失败' });
  ui = reduceUpdaterStatePush(ui, errState);
  ui = reduceUpdaterDownloadResult(ui, errState);
  assert.equal(ui.showErrorBar, true);
  assert.equal(isUpdateBarVisible(ui), true, '主动下载失败后顶栏必须展示错误与重试按钮');

  // 3) 重试成功后回到 ready，收起错误条；若此前稍后关闭了 available:0.3.1，ready:0.3.1 仍须正常展示
  ui = { ...ui, dismissedKey: getUpdateDismissKey(mk({ status: 'available' })), showErrorBar: true };
  const readyState = mk({ status: 'ready', percent: 100 });
  ui = reduceUpdaterStatePush(ui, readyState);
  ui = reduceUpdaterDownloadResult(ui, readyState);
  assert.equal(ui.showErrorBar, false);
  assert.equal(isUpdateBarVisible(ui), true, 'available 阶段点稍后不得隐藏 ready 阶段');

  // 4) 对局监听中点重启被延后：原因托管于 deferredReason，不写死 applyError；停止监听清空后前端立即恢复干净文案
  const deferredState = mk({ status: 'ready', percent: 100, deferredReason: '当前正在监听对局，请等待本局结束并停止监听后再重启更新' });
  ui = reduceUpdaterStatePush(ui, deferredState);
  ui = reduceUpdaterApplyResult(ui, { ok: false, deferred: true, reason: deferredState.deferredReason }, deferredState);
  assert.equal(ui.applyError, '', '对局延后不应重复写入 applyError 覆盖 deferredReason');
  assert.equal(ui.showErrorBar, false);
  ui = reduceUpdaterStatePush(ui, mk({ status: 'ready', percent: 100, deferredReason: undefined }));
  assert.equal(ui.applyError, '');
  assert.equal(ui.updateState.deferredReason, undefined, 'finishLive 清理 deferredReason 后前端不得残留旧提示');

  // 5) 非延后 ready 失败（如开发态限制）写入 applyError；进入 error 态（如缺少更新器）开启顶栏错误条
  ui = reduceUpdaterApplyResult(ui, { ok: false, reason: '开发模式不执行原地覆盖更新' }, readyState);
  assert.equal(ui.applyError, '开发模式不执行原地覆盖更新');
  assert.equal(ui.showErrorBar, false);
  const missingExeErr = mk({ status: 'error', error: '缺少内置更新程序' });
  ui = reduceUpdaterApplyResult(ui, { ok: false, reason: '缺少内置更新程序' }, missingExeErr);
  assert.equal(ui.applyError, '');
  assert.equal(ui.showErrorBar, true);
  assert.equal(isUpdateBarVisible(ui), true);
});

console.log(`\n全部通过：${passed} / ${passed}`);
