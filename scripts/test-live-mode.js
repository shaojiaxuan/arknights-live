/** 最新无 306 录包 + 主进程 IPC/会话时序回归。只模拟窗口与抓包，不启动游戏或监听。 */
const assert = require('node:assert/strict');
const fs = require('node:fs'), path = require('node:path'), vm = require('node:vm');
const { createRequire } = require('node:module');
const { EventEmitter } = require('node:events');
const { LiveEngine, detectSeat } = require('../dist/engine/engine');
const { loadChessData } = require('../dist/engine/chess');
const { readRecord } = require('../dist/engine/record');
const { parsePlayerContents } = require('../dist/engine/parsers');
const {
  listAllTestRecords,
  resolveFixtureRecord,
  tryResolvePrivateRecord,
} = require('./record-helper');
const root = path.resolve(__dirname, '..');
const latest = tryResolvePrivateRecord('2026-11-24_15-56-16') || resolveFixtureRecord('fixture-v3_1-multi-early-stop.jsonl');
const past = tryResolvePrivateRecord('2026-11-23_22-34-14') || resolveFixtureRecord('fixture-v3_1-multi-full.jsonl');
const { frames } = readRecord(latest);
const data = loadChessData(root);
assert(!frames.some(f => f.msg === 306));
assert.equal(detectSeat(frames), 4);
const engine = new LiveEngine(data, 1, false); // 默认座位故意不等于本机
for (const f of frames) {
  engine.push(f);
  const ms = f.t - frames[0].t;
  if (ms === 12889) {
    assert.equal(engine.current.mySeat, 4);
    assert.equal(engine.current.gold, 4);
    assert.equal(engine.current.command.name, '替身娃娃');
  }
  if (ms === 29978 || ms === 39387) {
    assert.deepEqual(engine.current.board.map(c => [c.id, c.n]), [[118, '卡达'], [119, '角峰']]);
  }
  if (ms === 39387) {
    assert.deepEqual(engine.current.covenants.map(c => [c.name, c.count, c.stackCount, c.active]),
      [['谢拉格', 1, 0, false], ['奥术', 1, 0, false], ['坚守', 1, 0, false]]);
  }
}
assert.equal(engine.current.board.length, 4);
assert.equal(engine.current.beq.length, 1);
// 306 多数来自队友也不能压过 302 的明确接收座位；结算 0、坏头不用于认人。
const teammate = Buffer.alloc(14); teammate[0] = 2;
const first = frames.find(f => f.msg === 302);
assert.equal(detectSeat([...[1, 2, 3].map(t => ({ t, dir: 's2c', msg: 306, data: teammate })), first]), 4);
assert.equal(detectSeat([{ ...first, data: Buffer.from([0, 7, 1, ...Array(8).fill(0)]) }]), null);
const receipt = frames.find(f => f.msg === 354);
assert.equal(parsePlayerContents(receipt.data, 19, data.charIds, data.itemIds).roster.chars[0].entityId, 118);
for (let end = 0; end < 65; end++) assert.equal(parsePlayerContents(receipt.data.subarray(0, end), 19, data.charIds, data.itemIds), null);
console.log('PASS first-round seat, board, covenants, commands and counted roster without any 306');

// 淘汰后下一轮包头先改指存活队友，随后才有手动观战。用公开样例模拟，不引入私人录包。
{
  const { parseTeamBondTables } = require('../dist/engine/bonds');
  const { buildMatchReview, briefFromReview } = require('../dist/engine/review');
  const rec = readRecord(resolveFixtureRecord('fixture-v3_1_1-multi-full.jsonl'));
  const phases = rec.frames.filter(f => f.msg === 302);
  const opening = rec.frames.find(f => f.msg === 300);
  const ids = new Set([...data.bonds.values()].map(b => b.identifier));
  const spectating = phases.slice(2, 5).map(f => {
    const payload = Buffer.from(f.data);
    const mine = parseTeamBondTables(payload, ids).find(p => p.seat === 1);
    payload[mine.shelf - 10] = 0; // 段头 hp
    payload[0] = 2;
    return { ...f, data: payload };
  });
  const stream = [opening, ...phases.slice(0, 2), ...spectating];
  assert.equal(detectSeat(stream), 1, '观战阶段包占多数也不能改变本人');
  const live = new LiveEngine(data, 4, false);
  const snap = rec.frames.find(f => f.msg === 306 && f.data[0] === 2);
  live.push({ ...snap, t: opening.t });
  assert.equal(live.current.mySeat, 2, '中途监听时先按快照推测');
  for (const f of stream) live.push(f);
  assert.equal(live.current.mySeat, 1);
  assert.equal(live.current.hp, 0);
  const t = stream.at(-1).t;
  live.push({ t: t + 1, dir: 'c2s', msg: 355, data: Buffer.from([2]) });
  live.push({ ...snap, t: t + 2 });
  assert.equal(live.current.viewingSeat, 2);
  assert.equal(live.current.mySeat, 1);
  assert.equal(live.current.hp, 0);
  const review = buildMatchReview({ ...rec, frames: stream }, data);
  assert.equal(review.meta.mySeat, 1);
  assert.equal(review.meta.finalHp, 0);
  assert.equal(briefFromReview(review).player.nick, '玩家1');
}

let liveBoundaries = 0;
const allRecords = listAllTestRecords();
for (const meta of allRecords) {
  const file = meta.name + '.jsonl';
  const sample = readRecord(meta.file);
  const live = new LiveEngine(loadChessData(root), 4, false);
  const replay = new LiveEngine(loadChessData(root), detectSeat(sample.frames), true);
  for (const f of sample.frames) {
    live.push(f); replay.push(f);
    if (f.dir !== 's2c' || f.msg !== 302) continue;
    for (const field of ['mySeat', 'round', 'phase', 'gold', 'board', 'bench', 'beq', 'covenants', 'command', 'wave', 'assistance'])
      assert.deepEqual(live.current[field], replay.current[field], file + ' ' + field + ' @' + f.t);
    liveBoundaries++;
  }
}
console.log(`PASS live/replay parity across ${allRecords.length} records: ${liveBoundaries} team snapshots`);

function deferred() { let resolve, reject; const promise = new Promise((a, b) => { resolve = a; reject = b; }); return { promise, resolve, reject }; }
const settle = () => new Promise(resolve => setImmediate(resolve));
function loadMocked(relative, mocks, globals = {}) {
  const file = path.join(root, relative), local = createRequire(file), module = { exports: {} };
  const wrapper = vm.runInNewContext('(function(require,module,exports,__dirname){' + fs.readFileSync(file, 'utf8') + '\n})', {
    console, Buffer, process: { platform: process.platform, arch: process.arch, versions: process.versions, env: {}, argv: [], on() {}, once() {}, off() {} }, setTimeout, clearTimeout,
    setInterval, clearInterval, ...globals,
  }, { filename: file });
  wrapper(name => Object.hasOwn(mocks, name) ? mocks[name] : local(name), module, module.exports, path.dirname(file));
  return module.exports;
}

const sessions = [], messages = [], ipc = new Map();
let saveDialog;
class FakeSession extends EventEmitter {
  constructor() { super(); this.current = { phase: 'idle', frames: 0, dir: null }; this.startGate = deferred(); this.stopGate = deferred(); this.stopCalls = 0; sessions.push(this); }
  status(phase) { this.current = { ...this.current, phase, message: phase }; this.emit('status', this.current); }
  hasElevatedHotkeys() { return false; }
  captureLogFile() { return null; }
  setForegroundCapture() {}
  setEscapeCapture() {}
  start() { this.status('starting'); return this.startGate.promise.then(() => { this.status('waiting'); return this.current; }); }
  stop() { this.stopCalls++; this.status('finishing'); return this.stopGate.promise; }
  complete(file) {
    if (file) this.emit('saved', { file });
    this.status(file ? 'saved' : 'error');
    this.emit('finished', this.current);
    this.stopGate.resolve(this.current);
  }
}
class FakeWindow extends EventEmitter {
  constructor(opts = {}) {
    super();
    this.bounds = { x: 40, y: 40, width: opts.width || 452, height: opts.height || 700 };
    this.loaded = '';
    this.webContents = {
      isDestroyed: () => false,
      on: () => {},
      send: (topic, payload) => messages.push({ topic, payload: structuredClone(payload) }),
    };
  }
  setMenu() {}
  loadFile(f) { this.loaded = f; }
  on() {}
  show() {} focus() {} showInactive() {} hide() {} minimize() {} close() {} restore() {} destroy() {}
  isDestroyed() { return false; }
  isMaximized() { return false; }
  isMinimized() { return false; }
  isVisible() { return true; }
  unmaximize() {}
  setMaximizable() {}
  getBounds() { return { ...this.bounds }; }
  setMinimumSize() {}
  setBounds(b) { this.bounds = { ...b }; }
}
class FakeTray extends EventEmitter {
  setToolTip() {}
  setContextMenu() {}
  isDestroyed() { return false; }
  destroy() {}
}
const invoke = (name, ...args) => ipc.get(name)({}, ...args);
const last = () => messages.filter(m => m.topic === 'frame').at(-1).payload;

(async () => {
  const overlayStarts = [];
  let createdWin = null;
  class TrackedWindow extends FakeWindow {
    constructor(opts) { super(opts); if (!createdWin) createdWin = this; }
  }
  loadMocked('dist/main/main.js', {
    electron: { app: { disableHardwareAcceleration() {}, whenReady: () => Promise.resolve(), on() {}, once() {}, getPath: () => require('node:os').tmpdir(), quit() {} },
      BrowserWindow: TrackedWindow, Tray: FakeTray, Menu: { buildFromTemplate: (t) => t },
      nativeImage: { createEmpty: () => ({ isEmpty: () => true, resize: () => ({}) }), createFromPath: () => ({ isEmpty: () => true, resize: () => ({}) }) },
      screen: { getPrimaryDisplay: () => ({ workArea: { x:0, y:0, width: 1320, height: 960 } }), getDisplayMatching: () => ({workArea:{x:0,y:0,width:1320,height:960}}) },
      globalShortcut: { register() {}, isRegistered: () => false, unregister() {}, unregisterAll() {} }, ipcMain: { handle: (name, cb) => ipc.set(name, cb), on() {} }, shell: {},
      dialog: { showSaveDialog: () => saveDialog.promise } },
    '../live/session': { LiveSession: FakeSession }, '../live/windows': {},
    '../live/capture': {
      findCapturer: () => null,
      npcapPresent: () => false,
      etwAvailable: () => true,
      checkProcessElevated: async () => false,
    },
    '../live/video': {},
    '../live/window-watch': {},
    './overlay-window': {
      OverlayController: class {
        constructor() { this.active = false; }
        getPreferences() { return { enabled: true, railEnabled: true }; }
        getStatus() { return { active: this.active }; }
        getTargetWindow() { return null; }
        isActive() { return this.active; }
        isPreviewMode() { return false; }
        isForegroundActive() { return false; }
        isEscapeCaptureActive() { return false; }
        start(hwnd) { this.active = true; overlayStarts.push(hwnd ?? null); return { attached: false, mode: 'windowed' }; }
        stop() { this.active = false; }
        updateFrame() {}
        updateSim() {}
        dispose() {}
      },
    },
    './sim-service': {
      SimWorkerHostClient: class { dispose() {} },
      SimService: class {
        get current() { return null; }
        get preferences() { return { enabled: false, seeds: 10 }; }
        setPreferences(c) { return c; }
        setDeferAuto() {}
        reset() {}
        invalidateEngineResults() {}
        setCalibrationMatchId() {}
        updateCalibrationModel() {}
        recordBattleResult() {}
        setViewTarget() { return null; }
        noteBattleStart() {}
        onEngineUpdate() {}
        runManual() { return null; }
        dispose() {}
      },
    },
  }, { setInterval: () => 1, clearInterval() {} });
  await settle();
  // 复盘主页和回放共用同一个大窗，监听与悬浮仍需主动启动。
  assert(createdWin && createdWin.loaded.endsWith(path.join('studio', 'index.html')), 'Main window must load Studio UI');
  assert.equal(createdWin.getBounds().width, 1280, 'Default Studio width');
  assert.equal(overlayStarts.length, 0, 'Overlay follow should wait until live:start');
  assert.equal(invoke('studio:mode:set', 'replay'), 'replay');
  assert.equal(createdWin.getBounds().width, 1280);
  assert.equal(invoke('studio:mode:set', 'career'), 'career');
  assert.equal(createdWin.getBounds().width, 1280, 'Returning to career preserves width');
  assert(!ipc.has('review:open') && !ipc.has('review:ready'));
  assert(!ipc.has('damage:open') && !ipc.has('view:get'), 'Legacy damageWindow & windowLayout IPCs must be removed');
  assert(ipc.has('updater:state') && ipc.has('updater:check') && ipc.has('updater:download') && ipc.has('updater:apply'), 'Updater IPCs must be registered');
  const initialUpdate = invoke('updater:state');
  assert.equal(initialUpdate?.status, 'idle', 'Dev mode should stay idle without unsolicited network check');
  assert.equal(await invoke('updater:open-url', 'file:///C:/evil.exe'), false, 'Non-HTTPS update URL must be rejected');
  assert.equal(await invoke('updater:open-url', 'javascript:alert(1)'), false, 'javascript: URL must be rejected');
  assert.equal(await invoke('updater:open-url', 'https://evil.example/fake.zip'), false, 'Unmatched HTTPS update URL must be rejected');
  const cancelledIdle = await invoke('updater:cancel');
  assert.equal(cancelledIdle?.status, 'idle', 'updater:cancel should return current state');
  console.log('PASS Stage 3 Studio career/replay mode switch, deferred overlay start, updater IPC & legacy cleanup');
  invoke('record:open', past); invoke('replay:seek', 200000);
  assert(last().marks.length > 5); assert(last().info);
  invoke('live:start', { hwnd: 'test' });
  assert.equal(overlayStarts.length, 1, 'Overlay follow must start together with live:start');
  const firstSession = sessions.at(-1);
  assert(last().listening); assert.equal(last().info, null); assert.equal(last().state.mySeat, null);
  assert.equal(last().marks.length, 0);
  const lastReset = messages.filter(m => m.topic === 'frame' && m.payload.reset).at(-1)?.payload;
  assert(lastReset && Array.isArray(lastReset.history) && lastReset.history.length === 0);
  for (const phase of ['starting', 'waiting', 'playing', 'finishing']) {
    firstSession.status(phase);
    const before = JSON.stringify(last());
    for (const [name, arg] of [['play'], ['pause'], ['step'], ['speed', 8], ['seek', 1000], ['seekAt', frames[0].t], ['restart'], ['skipbattle', false]])
      invoke('replay:' + name, arg);
    assert.equal(JSON.stringify(last()), before, phase + ' replay IPC must not replace live state');
  }
  firstSession.status('starting'); firstSession.startGate.resolve(); await settle();
  firstSession.emit('frames', frames.filter(f => f.t - frames[0].t <= 39387));
  assert.equal(last().state.mySeat, 4); assert.equal(last().state.board.length, 2);
  assert.equal(last().state.covenants.length, 3); assert(last().listening);
  // 持续监听模式下单局结束：保存并触发 match-end 后，侧栏状态必须立刻重置为空（不残留上一场棋盘/盟约/日志）
  firstSession.emit('saved', { file: latest, continuing: true });
  firstSession.current = { ...firstSession.current, phase: 'waiting', frames: 0, message: '已保存，继续等待下一局…' };
  firstSession.emit('match-end', { matchIndex: 1, saved: latest, savedCount: 1 });
  firstSession.emit('status', firstSession.current);
  assert(last().listening, '持续监听单局结束后仍保持监听态');
  assert.equal(last().live.phase, 'waiting');
  assert.equal(last().state.round, 0, '单局结束后侧栏回合应清空');
  assert.equal(last().state.phase, 'idle', '单局结束后侧栏阶段应回到空闲等待');
  assert.equal(last().state.board.length, 0, '单局结束后棋盘不应残留上一场干员');
  assert.equal(last().state.covenants.length, 0, '单局结束后盟约不应残留上一场数据');
  assert.equal(last().state.mySeat, null, '单局结束后座位应重置');
  assert.equal(last().recent.length, 0, '单局结束后最近收包列表应清空');
  // 再次推送下一局帧后应正常进入新局，手动收尾后进入回放
  firstSession.emit('match-start', { matchIndex: 2 });
  firstSession.emit('frames', frames.filter(f => f.t - frames[0].t <= 39387));
  assert.equal(last().state.board.length, 2);
  firstSession.complete(latest);
  assert(!last().listening); assert.equal(last().live.phase, 'saved');
  assert(messages.some(m => m.topic === 'live:saved'), '收尾保存应向 Studio 发送 live:saved 通知');
  invoke('record:open', latest);
  assert.equal(last().info.seat, 4);
  invoke('replay:seek', 39387); assert.equal(last().state.board.length, 2);

  invoke('live:start', { hwnd: 'test' }); const failed = sessions.at(-1);
  failed.startGate.reject(new Error('模拟启动失败')); await settle();
  assert(last().listening, '启动失败后清理资源期间仍锁定');
  failed.complete(); await settle();
  assert(!last().listening); assert.match(last().live.message, /模拟启动失败/);
  invoke('record:open', past); assert(last().info);

  invoke('live:start', { hwnd: 'test' }); const stopping = sessions.at(-1);
  const stop = invoke('live:stop'); await settle();
  assert.equal(stopping.stopCalls, 0, '等待初始化结束后再停止，防止启动任务复活');
  assert(last().listening); stopping.startGate.resolve(); await settle();
  assert.equal(stopping.stopCalls, 1); assert(last().listening);
  stopping.complete(); await stop; assert(!last().listening);
  // 自动收尾失败也必须释放会话，恢复打开记录与再次监听。
  invoke('live:start', { hwnd: 'test' }); const active = sessions.at(-1);
  active.startGate.resolve(); await settle();
  const before = JSON.stringify(last());
  firstSession.emit('frames', frames); firstSession.status('error'); firstSession.complete(past);
  assert.equal(JSON.stringify(last()), before, '旧会话迟到事件不能覆盖新监听');
  active.complete(); assert(!last().listening); invoke('record:open', latest);
  console.log('PASS replay → live, dual-pipeline isolation, saved replay, startup failure, stop during startup, empty capture and stale callbacks');

  // 真实 LiveSession 收尾逻辑：并发停止必须等待同一次资源关闭。
  const { LiveSession } = loadMocked('dist/live/session.js', {
    './capture': {}, './windows': {}, './video': {}, './flows': { FlowTracker: class {} },
  });
  const session = new LiveSession('', ''); const gate = deferred(); let videoStops = 0, finished = 0;
  session.status.phase = 'playing';
  session.video = { stop: () => { videoStops++; return gate.promise; }, stats: () => ({}) };
  session.on('finished', () => finished++);
  const a = session.stop(), b = session.stop(); let done = false;
  b.then(() => { done = true; }); await settle(); assert(!done); assert.equal(videoStops, 1);
  gate.resolve({ frames: 0 }); await Promise.all([a, b]);
  assert.equal(finished, 1); assert.equal(session.current.phase, 'idle');
  console.log('PASS concurrent stops share actual resource cleanup and emit one terminal event');

  // 更新器主进程集成：事件转发、portableZip 白名单、对局中延后并在结束清提示、退出前同步释放资源并阻断新监听
  const realUpdater = require('../dist/main/updater');
  const uIpc = new Map();
  const uMsgs = [];
  const openedUrls = [];
  const uSessions = [];
  let uOverlayDisposed = 0;
  let uOverlayStartCalls = 0;
  let uOverlayPreviewCalls = 0;
  let uSimDisposeArgs = [];
  let uQuitCalls = 0;
  let shellOpenError = null;
  let fakeUpdaterInstance = null;
  class FakeUpdaterSession extends EventEmitter {
    constructor() { super(); this.current = { phase: 'idle', frames: 0, dir: null }; this.startGate = deferred(); uSessions.push(this); }
    status(phase) { this.current = { ...this.current, phase, message: phase }; this.emit('status', this.current); }
    hasElevatedHotkeys() { return false; }
    captureLogFile() { return null; }
    setForegroundCapture() {}
    setEscapeCapture() {}
    start() { this.status('waiting'); return this.startGate.promise; }
    stop() { this.status('idle'); this.emit('finished', this.current); return Promise.resolve(this.current); }
  }
  class FakeUpdaterService extends EventEmitter {
    constructor(opts) {
      super();
      this.opts = opts;
      this.cancelCalls = 0;
      this.clearDeferredCalls = 0;
      this.state = {
        status: 'ready',
        currentVersion: '0.3.0',
        latestVersion: '0.3.1',
        electronVersion: '45.3.2',
        releaseNotes: ['测试更新'],
        filesTotal: 1,
        filesDone: 1,
        bytesTotal: 100,
        bytesDone: 100,
        percent: 100,
        removedCount: 0,
        portableZip: {
          url: 'https://pan.quark.cn/s/allowed',
          fallbackUrl: 'https://github.com/c-x-b/arknights-live/releases/tag/v0.3.1',
        },
      };
      fakeUpdaterInstance = this;
    }
    getState() { return { ...this.state }; }
    emitState(patch) { this.state = { ...this.state, ...patch }; this.emit('state', this.getState()); return this.getState(); }
    async checkForUpdates() { return this.emitState({ status: 'available' }); }
    async downloadUpdate() { return this.emitState({ status: 'ready', percent: 100 }); }
    cancelDownload() { this.cancelCalls++; this.emitState({ status: 'available', percent: 0 }); }
    clearDeferredReason() {
      this.clearDeferredCalls++;
      if (!this.state.deferredReason) return;
      this.emitState({ deferredReason: undefined });
    }
    applyAndRestart() {
      if (this.opts.isLiveActive?.()) {
        const reason = '当前正在监听对局，请等待本局结束并停止监听后再重启更新';
        this.emitState({ deferredReason: reason });
        return { ok: false, deferred: true, reason };
      }
      this.emitState({ status: 'applying', deferredReason: undefined });
      this.opts.quitApp?.();
      return { ok: true };
    }
  }
  class UpdaterTrackedWindow extends FakeWindow {
    constructor(opts) {
      super(opts);
      this.webContents.send = (topic, payload) => uMsgs.push({ topic, payload: structuredClone(payload) });
    }
  }
  loadMocked('dist/main/main.js', {
    electron: {
      app: {
        disableHardwareAcceleration() {},
        whenReady: () => Promise.resolve(),
        on() {},
        once() {},
        getPath: () => require('node:os').tmpdir(),
        quit() { uQuitCalls++; },
      },
      BrowserWindow: UpdaterTrackedWindow,
      Tray: FakeTray,
      Menu: { buildFromTemplate: (t) => t },
      nativeImage: { createEmpty: () => ({ isEmpty: () => true, resize: () => ({}) }), createFromPath: () => ({ isEmpty: () => true, resize: () => ({}) }) },
      screen: { getPrimaryDisplay: () => ({ workArea: { x: 0, y: 0, width: 1320, height: 960 } }), getDisplayMatching: () => ({ workArea: { x: 0, y: 0, width: 1320, height: 960 } }) },
      globalShortcut: { register() {}, isRegistered: () => false, unregister() {}, unregisterAll() {} },
      ipcMain: { handle: (name, cb) => uIpc.set(name, cb), on() {} },
      shell: {
        openExternal: async (u) => {
          if (shellOpenError) throw shellOpenError;
          openedUrls.push(u);
        },
      },
      dialog: { showSaveDialog: () => Promise.resolve({ canceled: true }) },
    },
    './updater': { UpdaterService: FakeUpdaterService, isAllowedUpdateUrl: realUpdater.isAllowedUpdateUrl },
    '../live/session': { LiveSession: FakeUpdaterSession },
    '../live/windows': {},
    '../live/capture': { findCapturer: () => null, npcapPresent: () => false, etwAvailable: () => true, checkProcessElevated: async () => false },
    '../live/video': {},
    '../live/window-watch': {},
    './overlay-window': {
      OverlayController: class {
        constructor() { this.active = false; }
        getPreferences() { return { enabled: true, railEnabled: true }; }
        getStatus() { return { attached: false, mode: 'idle', preview: false }; }
        getTargetWindow() { return null; }
        isActive() { return this.active; }
        isPreviewMode() { return false; }
        isForegroundActive() { return false; }
        isEscapeCaptureActive() { return false; }
        start() { uOverlayStartCalls++; this.active = true; return { attached: false, mode: 'windowed' }; }
        startPreview() { uOverlayPreviewCalls++; return { attached: true, preview: true }; }
        stop() { this.active = false; }
        updateFrame() {}
        updateSim() {}
        dispose() { uOverlayDisposed++; }
      },
    },
    './sim-service': {
      SimWorkerHostClient: class { dispose(immediate) { uSimDisposeArgs.push(Boolean(immediate)); } },
      SimService: class {
        get current() { return null; }
        get preferences() { return { enabled: false, seeds: 10 }; }
        setPreferences(c) { return c; }
        setDeferAuto() {}
        reset() {}
        invalidateEngineResults() {}
        setCalibrationMatchId() {}
        updateCalibrationModel() {}
        recordBattleResult() {}
        setViewTarget() { return null; }
        noteBattleStart() {}
        onEngineUpdate() {}
        runManual() { return null; }
        dispose() {}
      },
    },
  }, { setInterval: () => 1, clearInterval() {} });
  await settle();
  const uInvoke = (name, ...args) => uIpc.get(name)({}, ...args);
  assert(fakeUpdaterInstance, 'UpdaterService must be instantiated on app ready');

  // 1) 'state' 事件转发到 Studio + updater:cancel 返回最新状态
  const cancelledState = await uInvoke('updater:cancel');
  assert.equal(fakeUpdaterInstance.cancelCalls, 1);
  assert.equal(cancelledState.status, 'available');
  assert(uMsgs.some((m) => m.topic === 'updater:state' && m.payload.status === 'available'), 'state 事件必须转发到 updater:state 通道');

  // 2) updater:open-url 严格校验白名单（仅允许当前 portableZip.url / fallbackUrl）
  assert.equal(await uInvoke('updater:open-url', 'https://evil.example/bad.zip'), false);
  assert.equal(await uInvoke('updater:open-url', 'https://pan.quark.cn/s/allowed'), true);
  assert.equal(await uInvoke('updater:open-url', 'https://github.com/c-x-b/arknights-live/releases/tag/v0.3.1'), true);
  assert.deepEqual(openedUrls, ['https://pan.quark.cn/s/allowed', 'https://github.com/c-x-b/arknights-live/releases/tag/v0.3.1']);

  // 2b) app:open-link 仅允许白名单键 source / issues，拒绝任意 URL 与原型键
  openedUrls.length = 0;
  for (const bad of ['https://evil.example', 'javascript:alert(1)', 'file:///C:/evil.exe', 'toString', '__proto__', 'constructor', null, 123]) {
    assert.equal(await uInvoke('app:open-link', bad), false, `app:open-link must reject ${String(bad)}`);
  }
  assert.equal(await uInvoke('app:open-link', 'source'), true);
  assert.equal(await uInvoke('app:open-link', 'issues'), true);
  assert.deepEqual(openedUrls, [
    'https://github.com/c-x-b/arknights-live#readme',
    'https://github.com/c-x-b/arknights-live/issues',
  ]);
  shellOpenError = new Error('no browser');
  assert.equal(await uInvoke('app:open-link', 'source'), false, 'shell.openExternal 异常时应安全返回 false');
  shellOpenError = null;

  // 3) 监听中 apply 被延后；停止监听（finishLive）后自动清掉 deferredReason
  await uInvoke('updater:download');
  assert.equal(await uInvoke('live:start', { hwnd: 'test' }), true);
  const sLive = uSessions.at(-1);
  sLive.startGate.resolve();
  await settle();
  const deferredRes = await uInvoke('updater:apply');
  assert.equal(deferredRes.ok, false);
  assert.equal(deferredRes.deferred, true);
  assert.equal(uQuitCalls, 0);
  assert(uMsgs.some((m) => m.topic === 'updater:state' && Boolean(m.payload.deferredReason)));
  await uInvoke('live:stop');
  assert(fakeUpdaterInstance.clearDeferredCalls >= 1, 'finishLive 应清理过期的 deferredReason');
  assert.equal(fakeUpdaterInstance.getState().deferredReason, undefined);

  // 4) 空闲时 apply 同步销毁覆盖层、立刻杀死模拟器子进程、退出应用，并拒绝退出窗口期的新启动请求
  const appliedRes = await uInvoke('updater:apply');
  assert.equal(appliedRes.ok, true);
  assert.equal(uOverlayDisposed, 1, 'quitApp 应同步销毁 OverlayController');
  assert.deepEqual(uSimDisposeArgs, [true], 'quitApp 应同步立刻终止 SimWorkerHost 子进程');
  assert.equal(uQuitCalls, 1);
  const prevOvStarts = uOverlayStartCalls;
  assert.throws(() => uInvoke('live:start', { hwnd: 'test' }), /正在更新退出/, '更新退出期间必须拒绝新的 live:start');
  await uInvoke('overlay:start', { hwnd: 'test' });
  await uInvoke('overlay:preview');
  assert.equal(uOverlayStartCalls, prevOvStarts, '更新退出期间不得新启 overlay:start');
  assert.equal(uOverlayPreviewCalls, 0, '更新退出期间不得新启 overlay:preview');
  console.log('PASS updater main-process integration: state forwarding, URL whitelist, live-defer clear & immediate teardown on apply');
})().catch(e => { console.error(e); process.exitCode = 1; });
