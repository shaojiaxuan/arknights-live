/**
 * 运行编译后的主进程、真实 ReplayController / LiveEngine / OverlayController 发送逻辑。
 * 只替换 Electron、外部抓包和 worker，所有写入（含删除试验）限定在临时目录。
 */
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { setTimeout as sleep } from 'node:timers/promises';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const require = createRequire(import.meta.url);
const root = fileURLToPath(new URL('../', import.meta.url));
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-dual-'));
const records = path.join(tmp, 'records');
const captureDir = path.join(records, 'live', '2026-01-02_03-04-05');
const pcap = path.join(captureDir, 'battle.pcapng');
const matchDir = path.join(records, 'live', '2026-01-02_04-00-00');
process.env.AK_RECORDS_DIR = records;
process.env.AK_DEV_FEATURES = '0';
const app = Object.assign(new EventEmitter(), {
  whenReady: async () => {}, getPath: () => tmp, disableHardwareAcceleration() {},
});
const ipc = new Map(), shortcuts = new Map(), messages = [], output = [], dialogs = [];
const invoke = (channel, ...args) => ipc.get(channel)({}, ...args);
const last = name => messages.findLast(m => m.name === name)?.payload;
const frame = () => last('frame');
const display = { workArea: { x: 0, y: 0, width: 1920, height: 1080 } };
let session, overlay, simHostInst, menu, trashed, shownCount = 0;
let mainWin;
class Window extends EventEmitter {
  visible = true;
  webContents = { on() {}, send: (name, payload) => messages.push({ name, payload: structuredClone(payload) }) };
  constructor() { super(); if (!mainWin) mainWin = this; }
  isDestroyed() { return false; }
  isVisible() { return this.visible; }
  isFocused() { return true; }
  isMaximized() { return false; }
  isMinimized() { return false; }
  getBounds() { return display.workArea; }
  setMaximizable() {}
  setMinimumSize() {}
  setBounds() {}
  setMenu() {}
  loadFile() {}
  show() { this.visible = true; shownCount++; this.emit('show'); }
  focus() {}
  restore() { this.visible = true; this.emit('restore'); }
  hide() { this.visible = false; this.emit('hide'); }
}
class Tray extends EventEmitter {
  setToolTip() {}
  setContextMenu() {}
  isDestroyed() { return false; }
  destroy() {}
}
const electron = {
  app, BrowserWindow: Window, Tray, powerMonitor: new EventEmitter(),
  ipcMain: { handle: (name, handler) => ipc.set(name, handler) },
  screen: { getPrimaryDisplay: () => display, getDisplayMatching: () => display },
  globalShortcut: {
    register: (key, fn) => shortcuts.set(key, fn), isRegistered: key => shortcuts.has(key),
    unregister: key => shortcuts.delete(key), unregisterAll: () => shortcuts.clear(),
  },
  Menu: { buildFromTemplate: items => ({ popup: () => { menu = items; } }) },
  nativeImage: { createEmpty: () => ({}) },
  dialog: { showMessageBox: async (_, props) => { dialogs.push(props); return { response: 0 }; } },
  shell: { trashItem: async file => {
    assert.equal(path.dirname(file), records);
    trashed = file; // 只验证传给系统回收站的路径，不操作系统回收站。
  } },
  protocol: {
    registerSchemesAsPrivileged() {},
    handle() {},
  },
};
require.cache[require.resolve('electron')] = { id: require.resolve('electron'), exports: electron, loaded: true };

let nextStartError = null;
class Session extends EventEmitter {
  current = { phase: 'waiting', dir: captureDir, capture: { pcap }, frames: 0 };
  constructor() { super(); session = this; }
  async start() {
    if (nextStartError) {
      const err = nextStartError;
      nextStartError = null;
      this.current = { ...this.current, phase: 'starting', message: '正在请求管理员权限抓包…' };
      this.emit('status', this.current);
      throw err;
    }
    this.emit('status', this.current);
  }
  async stop() {
    this.current = { ...this.current, phase: 'saved' };
    this.emit('saved', { continuing: false, file: path.join(records, 'final.jsonl') });
    this.emit('finished', this.current);
    return this.current;
  }
  hasElevatedHotkeys() { return this.elevated; }
  hasElevatedCollapse() { return this.nativeCollapse; }
  hasElevatedExpand() { return this.nativeExpand; }
  hasElevatedHotkeyVk() { return this.nativeHotkeyVk; }
  setForegroundCapture(active, key, expandKey) {
    this.binding = active ? key : '';
    this.expandBinding = active ? expandKey : '';
  }
  captureLogFile() { return null; }
  begin(batch) {
    this.current = { ...this.current, phase: 'playing', dir: matchDir, frames: 0 };
    this.emit('match-start', { prematchFrames: [] });
    this.emit('status', this.current);
    this.current = { ...this.current, frames: batch.length };
    this.emit('frames', batch);
  }
}
require('../dist/live/session.js').LiveSession = Session;

// 使用原有 updateFrame / updateSim，同时验证两扇窗口的实际 IPC。
const windows = require('../dist/main/overlay-window.js');
windows.OverlayController = class extends windows.OverlayController {
  constructor(options) {
    super(options);
    overlay = this;
    const sink = { isVisible: () => false, setIgnoreMouseEvents() {}, isDestroyed: () => false, webContents: {
      send: (name, payload) => output.push({ name, payload }),
    } };
    this.overlayWin = this.railWin = sink;
    this.overlayReady = this.railReady = true;
  }
  start() {
    assert.equal(this.lastFramePayload.listening, true);
    assert.equal(this.lastFramePayload.state.round, 0);
    assert.equal(this.lastSimPayload.result, null);
    this.targetHwnd = '42';
    this.active = true;
    this.opts.onStatusChanged?.(this.getStatus());
  }
  stop() {
    this.targetHwnd = null;
    this.active = false;
    this.opts.onStatusChanged?.(this.getStatus());
  }
  detachTarget() {
    this.targetHwnd = null;
    this.opts.onStatusChanged?.(this.getStatus());
  }
  dispose() { this.stop(); }
};
const sims = require('../dist/main/sim-service.js');
const jobs = [];
sims.SimWorkerHostClient = class extends sims.SimWorkerHostClient {
  constructor(opts) { super(opts); simHostInst = this; }
  run(job) { jobs.push(job); }
};
function complete(priority) {
  const job = jobs.findLast(j => j.priority === priority);
  assert.ok(job, 'missing job ' + priority);
  const { round, seat, currentRound, isSelf, isFutureWave } = job.snapshot;
  job.result({ round, seat, currentRound, isSelf, isFutureWave, seeds: job.seeds, origin: priority });
}
function item(file, label) {
  invoke('records:context-menu', file);
  return menu.find(i => i.label?.startsWith(label));
}
const { readRecord } = require('../dist/engine/record.js');
const { parseGamePhase } = require('../dist/engine/parsers.js');
const { resolveFixtureRecord } = require('./record-helper.js');
function battle(frame, round) {
  if (frame.msg !== 302 || frame.dir !== 's2c') return false;
  const phase = parseGamePhase(frame.data);
  return phase?.round === round && phase.phase === 'battle';
}

try {
  fs.mkdirSync(matchDir, { recursive: true });
  fs.mkdirSync(captureDir, { recursive: true });
  fs.writeFileSync(pcap, 'test');
  const a = path.join(records, 'a.jsonl'), b = path.join(records, 'b.jsonl');
  fs.copyFileSync(resolveFixtureRecord('fixture-v3_1_1-multi-full.jsonl'), a);
  fs.copyFileSync(resolveFixtureRecord('fixture-v3_1-multi-full.jsonl'), b);
  const { frames } = readRecord(a);
  const batch = frames.slice(0, frames.findIndex(f => battle(f, 2)) + 1);
  const at5 = frames.find(f => battle(f, 5)).t;
  assert.ok(batch.length);
  require('../dist/main/main.js');
  await sleep(0);
  // Electron 日志处理器会吞掉 Node 未捕获的断言异常，测试必须以非零退出。
  process.removeAllListeners('uncaughtException');
  process.removeAllListeners('unhandledRejection');
  invoke('ui:ready');
  invoke('studio:mode:set', 'replay');
  invoke('record:open', a);
  invoke('replay:seekAt', at5);
  complete('low');
  assert.equal(overlay.lastFramePayload.state.round, 5);
  assert.equal(overlay.lastSimPayload.result.origin, 'low');
  output.length = 0;
  invoke('live:start', {});
  await sleep(0);
  assert.equal(last('live:status').listening, true);
  assert.equal(frame().source, 'replay');
  assert.equal(frame().state.round, 5);
  console.log('[PASS 1] offline preview / replace both caches before start / retain replay');

  assert.ok(!shortcuts.has('F7'));
  overlay.setFgActive(true);
  shortcuts.get('F7')();
  assert.equal(overlay.getStatus().widgetsHidden, true);
  invoke('overlay:prefs:set', { collapseShortcut: 'Ctrl+F2' });
  assert.ok(!shortcuts.has('F7') && shortcuts.has('Ctrl+F2'));
  session.elevated = true;
  session.emit('status', session.current);
  assert.ok(shortcuts.has('Ctrl+F2') && !shortcuts.has('F9'), '旧版桥回退到 Electron');
  session.nativeCollapse = true;
  session.nativeExpand = true;
  session.nativeHotkeyVk = true;
  session.emit('status', session.current);
  assert.equal(session.binding, 'Ctrl+F2');
  assert.equal(session.expandBinding, '`');
  assert.ok(!shortcuts.has('Ctrl+F2'), '提权桥独占');
  invoke('overlay:prefs:set', { collapseShortcut: 'Alt+Q', expandShortcut: 'Num0' });
  assert.equal(session.binding, 'Alt+Q');
  assert.equal(session.expandBinding, 'Num0');
  assert.ok(!shortcuts.has('Alt+Q') && !shortcuts.has('num0'), 'v3 提权桥独占非 F 键双自定义热键');
  // ak-cap 0.4.4（nativeExpand=true, nativeHotkeyVk=false）：Ctrl+F2 走原生，Num0 回退 Electron
  invoke('overlay:prefs:set', { collapseShortcut: 'Ctrl+F2', expandShortcut: 'Num0' });
  session.nativeHotkeyVk = false;
  session.emit('status', session.current);
  assert.ok(!shortcuts.has('Ctrl+F2') && shortcuts.has('num0'), 'ak-cap 0.4.4 应将 v3 专属 Num0 交给 Electron 同时保留 F 键原生托管');
  invoke('overlay:prefs:set', { collapseShortcut: 'Alt+Q', expandShortcut: 'Num0' });
  session.nativeExpand = false;
  session.emit('status', session.current);
  assert.ok(shortcuts.has('Alt+Q') && shortcuts.has('num0'), '旧版桥对非 F 键收起与非反引号展开键回退 Electron（含 num0 映射）');
  // 录键挂起全局热键：挂起期间释放 Electron 热键与提权前景标志，恢复后还原
  invoke('overlay:hotkeys:suspend', true);
  assert.equal(shortcuts.size, 0, '录键挂起期间必须释放全部全局热键');
  assert.equal(session.binding, '');
  invoke('overlay:hotkeys:suspend', false);
  assert.ok(shortcuts.has('Alt+Q') && shortcuts.has('num0'), '取消录键挂起后应立即恢复热键');
  invoke('overlay:prefs:set', { expandShortcut: '' });
  const beforeSuppressed = output.length;
  session.emit('hotkey', { key: '`', fg: '42' });
  assert.equal(output.slice(beforeSuppressed).some(e => e.name === 'overlay:wave-plan:toggle'), false,
    '旧版桥且禁用展开键时必须拦截默认反引号事件');
  invoke('overlay:prefs:set', { collapseShortcut: 'Ctrl+F2', expandShortcut: 'Alt+E' });
  overlay.setFgActive(false);
  assert.equal(session.binding, '');
  assert.equal(session.expandBinding, '');
  assert.ok(!shortcuts.has('Alt+E'), '退出前台立即释放自定义展开键');
  session.elevated = false;
  session.emit('status', session.current);
  assert.ok(!shortcuts.has('Ctrl+F2'), '退出前台立即释放');
  overlay.setFgActive(true);
  assert.ok(shortcuts.has('Alt+E'), '离线前台接管自定义展开键');
  invoke('overlay:prefs:set', { expandShortcut: '`' });
  assert.ok(!shortcuts.has('Alt+E') && shortcuts.has('`'));
  overlay.setFgActive(false);
  assert.ok(!shortcuts.has('`'));
  const before = output.length;
  invoke('record:open', b);
  assert.equal(frame().activeRecordFile, b);
  assert.equal(frame().reset, true);
  assert.equal(frame().listening, true);
  invoke('replay:seekAt', frame().marks.find(m => m.round === 4).t);
  assert.equal(frame().state.round, 4);
  invoke('replay:restart');
  assert.equal(frame().progress.t, 0);
  invoke('replay:step');
  assert.ok(frame().progress.cursor > 0);
  invoke('record:open', a);
  invoke('replay:seek', at5 - frame().t0);
  invoke('replay:speed', 4);
  invoke('replay:skipbattle', false);
  assert.equal(frame().skipBattle, false);
  assert.equal(frame().speed, 4);
  const t = frame().progress.t;
  invoke('replay:play');
  assert.equal(output.length, before, '回放控制不得写入悬浮窗');
  const playing = frame();
  session.emit('prematch', { frames: batch.slice(0, 1) });
  session.emit('prematch-clear');
  session.begin(batch);
  assert.equal(frame(), playing);
  assert.equal(frame().playing, true);
  assert.deepEqual(last('live:status').liveMeta, { phase: 'playing', captureWarning: undefined, round: 2, frames: batch.length });
  await sleep(145);
  invoke('replay:pause');
  assert.ok(frame().progress.t > t);
  assert.equal(frame().state.round, 5);
  assert.equal(overlay.lastFramePayload.state.round, 2);
  console.log('[PASS 2] waiting / switch files / seek / step / speed / playback through match start');

  invoke('replay:seekAt', at5);
  assert.match(invoke('sim:get').reason, /暂停自动推演/);
  invoke('sim:view', { seat: frame().state.mySeat, run: true });
  complete('low');
  assert.equal(last('sim:state').result.origin, 'low');
  complete('high');
  assert.equal(overlay.lastSimPayload.result.origin, 'high');
  assert.equal(invoke('sim:get').result.origin, 'low');
  invoke('sim:run', { force: true });
  complete('low');
  assert.equal(overlay.lastSimPayload.result.origin, 'high');
  // 悬浮窗 / 窄栏在 Studio 浏览回放期间点击 ↻ 重算，必须命中 live 管线而非 replay 管线。
  const jobsBeforeOverlayRun = jobs.length;
  ipc.get('sim:run')({ sender: overlay.overlayWin.webContents }, { force: true });
  assert.equal(jobs.length, jobsBeforeOverlayRun + 1);
  assert.equal(jobs.at(-1).priority, 'high');
  assert.equal(jobs.at(-1).snapshot.round, 2);
  complete('high');
  assert.equal(overlay.lastSimPayload.result.origin, 'high');
  assert.equal(invoke('sim:get').result.origin, 'low');
  console.log('[PASS 3] deferAuto / sim:view / sim:run / overlay sender routing / simultaneous results');

  const mark = invoke('mark:add', 'replay');
  assert.equal(mark.file, path.join(records, 'markers', 'a.jsonl'));
  const line = JSON.parse(fs.readFileSync(mark.file, 'utf8'));
  assert.equal(line.mode, 'replay');
  assert.equal(line.round, 5);
  assert.equal(line.recordAt, frame().progress.t);
  shortcuts.get('F8')();
  overlay.lastF8At = 0;
  session.emit('hotkey', { key: 'F8', fg: '42' });
  const liveMarks = path.join(matchDir, 'markers.jsonl');
  const rows = fs.readFileSync(liveMarks, 'utf8').trim().split('\n').map(s => JSON.parse(s));
  assert.equal(rows.length, 2);
  assert.equal(rows[0].pcapBytes, 4);
  assert.ok(rows.every(row => row.round === 2 && row.mode === 'live'));
  invoke('replay:play');
  const position = frame().progress.t;
  invoke('studio:source:set', 'live');
  assert.equal(frame().source, 'live');
  assert.ok(frame().reset && frame().history.length);
  assert.equal(frame().history.filter(s => s.kind === 'mark').length, 2);
  assert.equal(invoke('mark:add').file, liveMarks);
  assert.equal(last('sim:state').result.origin, 'high');
  invoke('studio:source:set', 'replay');
  assert.equal(frame().playing, false);
  assert.ok(frame().reset && frame().progress.t >= position);
  assert.equal(frame().history.filter(s => s.kind === 'mark').length, 1);
  assert.equal(last('sim:state').result.origin, 'low');
  assert.equal(overlay.getStatus().widgetsHidden, true, '收起期间实时跟踪、回放和打点继续工作');
  invoke('overlay:prefs:set', { collapsed: false });
  console.log('[PASS 4] F8 / UI marker paths / separate histories / pause and restore');

  const savedView = frame();
  session.emit('saved', { continuing: true, file: path.join(records, 'new.jsonl'), dir: matchDir });
  assert.equal(last('live:saved').continuing, true);
  session.current = { phase: 'waiting', frames: 0, dir: captureDir, capture: { pcap } };
  session.emit('match-end');
  assert.equal(frame(), savedView);
  assert.equal(frame().activeRecordFile, a);
  assert.equal(overlay.lastFramePayload.state.round, 0);
  session.begin(batch);
  assert.equal(frame(), savedView);
  for (const target of ['overlay', 'rail']) {
    const liveFrames = output.filter(m => m.name === target + ':frame');
    assert.ok(liveFrames.length && liveFrames.every(m => m.payload.listening && [0, 2].includes(m.payload.state.round)));
    const results = output.filter(m => m.name === target + ':sim' && m.payload.result);
    assert.ok(results.length && results.every(m => m.payload.result.origin === 'high'));
  }
  console.log('[PASS 5] continuous save / match end / next match / zero replay output on both windows');

  for (const dir of [captureDir, matchDir]) {
    const linked = path.join(records, path.basename(dir) + '_test.jsonl');
    fs.writeFileSync(linked, '');
    item(linked, '完全删除').click();
    assert.equal(dialogs.at(-1).type, 'error');
    assert.ok(fs.existsSync(linked) && fs.existsSync(pcap));
  }
  assert.equal(item(liveMarks, '移至回收站').enabled, false);
  assert.deepEqual(invoke('records:favorites'), []);
  assert.throws(() => invoke('records:favorite:set', liveMarks, true));
  assert.throws(() => invoke('records:favorite:set', b, 'false'));
  item(b, '完全删除').click();
  assert.equal(invoke('records:favorite:set', b, true), true);
  await sleep(0);
  assert.ok(fs.existsSync(b), '确认框弹出后收藏也应受保护');
  assert.deepEqual(invoke('records:favorites'), [b]);
  for (const label of ['完全删除', '移至回收站']) assert.equal(item(b, label).enabled, false);
  assert.equal(invoke('records:favorite:set', b, false), false);
  item(b, '完全删除').click();
  await sleep(0);
  assert.ok(!fs.existsSync(b));
  assert.equal(frame().activeRecordFile, a);
  const old = session;
  await invoke('live:stop');
  assert.equal(last('live:status').listening, false);
  assert.equal(frame(), savedView);
  old.emit('frames', batch);
  assert.equal(overlay.lastFramePayload.state.round, 5);
  console.log('[PASS 6] protect capture and match directories / delete old file / stop preserves replay');

  invoke('live:start', {});
  session.begin(batch);
  item(a, '移至回收站').click();
  await sleep(0);
  assert.equal(dialogs.at(-1).type, 'warning', dialogs.at(-1).message);
  assert.equal(trashed, a);
  assert.equal(frame().activeRecordFile, null);
  assert.equal(frame().source, 'live');
  assert.equal(frame().state.round, 2);
  assert.equal(invoke('studio:source:set', 'replay'), 'live');
  await invoke('live:stop');
  assert.equal(frame().listening, false);
  assert.equal(frame().state.round, 0);
  assert.equal(frame().history.length, 0);
  console.log('[PASS 7] delete open replay / preserve live engine / stop returns live view to empty');
  invoke('studio:mode:set', 'career');
  invoke('live:start', {});
  assert.equal(frame().source, 'live');
  assert.equal(frame().listening, true);
  session.begin(batch);
  assert.equal(frame().state.round, 2);
  const next = path.join(records, 'next.jsonl');
  fs.copyFileSync(a, next);
  const count = output.length;
  invoke('record:open', next);
  invoke('replay:seekAt', at5);
  const savedPosition = frame().progress;
  assert.equal(frame().state.round, 5);
  assert.equal(output.length, count);
  assert.match(invoke('sim:get').reason, /暂停自动推演/);
  invoke('sim:prefs:set', { enabled: false });
  assert.equal(invoke('sim:get').status, 'disabled');
  assert.equal(overlay.lastSimPayload.status, 'disabled');
  invoke('sim:prefs:set', { enabled: true, seeds: 6 });
  assert.match(invoke('sim:get').reason, /暂停自动推演/);
  const jobCount = jobs.length;
  session.current = { phase: 'waiting', dir: captureDir, frames: 0, capture: { pcap } };
  session.emit('match-end');
  assert.equal(jobs.length, jobCount + 1);
  assert.equal(jobs.at(-1).priority, 'low');
  complete('low');
  assert.equal(invoke('sim:get').status, 'ready');
  assert.equal(overlay.lastSimPayload.result, null);
  assert.deepEqual(frame().progress, savedPosition);
  await invoke('live:stop');
  console.log('[PASS 8] fresh start / open during battle / mirrored preferences / auto resumes in waiting');

  // 启动失败回滚：关闭悬浮层、向 frame 与 live:status 同时广播 error 阶段与完整报错，并唤回主窗口展示
  invoke('studio:mode:set', 'career');
  invoke('studio:source:set', 'live');
  const shownBefore = shownCount;
  nextStartError = new Error('等待管理员授权超时');
  invoke('live:start', {});
  await sleep(20);
  assert.equal(overlay.active, false, '启动失败必须停止悬浮层');
  assert.equal(last('live:status').listening, false);
  assert.equal(last('live:status').live.phase, 'error');
  assert.match(last('live:status').live.message, /启动失败：等待管理员授权超时/);
  assert.equal(frame().listening, false);
  assert.equal(frame().live.phase, 'error');
  assert.match(frame().live.message, /启动失败：等待管理员授权超时/);
  assert.ok(shownCount > shownBefore, '启动失败应唤回主窗口以展示报错');
  console.log('[PASS 9] startup failure rolls back overlay, broadcasts phase=error to Studio, and reveals main window');

  // 10) 主进程业务生命周期与推演子进程空闲回收策略联动（经 ComputeRegistry 转发）
  invoke('sim:prefs:set', { enabled: true });
  invoke('studio:mode:set', 'career');
  assert.equal(simHostInst.currentIdlePolicy, 'standby', '生涯主页未监听时应为 standby');
  invoke('studio:mode:set', 'replay');
  invoke('record:open', next);
  assert.equal(simHostInst.currentIdlePolicy, 'replay-active', '可见回放页应为 replay-active');
  mainWin.hide();
  assert.equal(simHostInst.currentIdlePolicy, 'standby', '主窗口藏进托盘且无对局时应切为 standby');
  mainWin.show();
  assert.equal(simHostInst.currentIdlePolicy, 'replay-active', '主窗口恢复显示回放页应回到 replay-active');
  invoke('studio:mode:set', 'career');
  assert.equal(simHostInst.currentIdlePolicy, 'standby', '退出回放棋盘回到生涯页应切为 standby');
  invoke('live:start', {});
  await sleep(0);
  assert.equal(simHostInst.currentIdlePolicy, 'between-matches', '已监听且吸附游戏窗口等待开局时应为 between-matches');
  session.begin(batch);
  assert.equal(simHostInst.currentIdlePolicy, 'match-active', '实时对局进行中必须为 match-active');
  session.current = { phase: 'waiting', dir: captureDir, capture: { pcap }, frames: 0 };
  session.emit('match-end');
  assert.equal(simHostInst.currentIdlePolicy, 'between-matches', '单局结束游戏仍在时进入局间宽限 between-matches');
  overlay.detachTarget();
  assert.equal(simHostInst.currentIdlePolicy, 'standby', '游戏窗口消失且不在回放时切为 standby');
  invoke('studio:mode:set', 'replay');
  invoke('studio:source:set', 'replay');
  assert.equal(simHostInst.currentIdlePolicy, 'replay-active', '游戏已关闭但用户在看回放时仍保持 replay-active');
  invoke('sim:prefs:set', { enabled: false });
  assert.equal(simHostInst.currentIdlePolicy, 'disabled', '关闭推演开关应立即切为 disabled');
  invoke('sim:prefs:set', { enabled: true });
  await invoke('live:stop');
  console.log('[PASS 10] main-process lifecycle policy sync via ComputeRegistry (match-active / replay-active / between-matches / standby / disabled)');
} finally {
  app.emit('will-quit');
  fs.rmSync(tmp, { recursive: true, force: true });
}
