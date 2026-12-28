'use strict';

/**
 * 本体日志、悬浮窗状态跳变去重日志、以及抓包进程中途退出检测回归测试。
 */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const Module = require('node:module');
const os = require('node:os');
const path = require('node:path');

const { createAppLogger } = require('../dist/main/logger');
const { OverlayController } = require('../dist/main/overlay-window');

function testResponsiveness() {
  const { Responsiveness } = require('../dist/main/responsiveness');
  let now = 0;
  const logs = [];
  const health = new Responsiveness((level, msg, meta) => logs.push({ level, msg, meta }),
    () => ({ phase: 'waiting' }), () => now);
  now += 1000;
  health.tick();
  assert.equal(logs.length, 0);
  health.measure('window-sample', () => {
    health.measure('hotkeys', () => { now += 6000; });
    now += 10;
  });
  health.tick();
  assert.deepEqual(logs[0], { level: 'warn', msg: 'main loop delayed', meta: {
    delayMs: 5010, slowest: { operation: 'window-sample', durationMs: 6010 },
    maxHotkeysMs: 6000, phase: 'waiting',
  } });
  now += 2100;
  health.tick();
  assert.equal(logs.length, 1, '短时间重复告警应限频');
  health.setSuspended(true);
  now += 60000;
  health.tick();
  health.setSuspended(false);
  now += 1000;
  health.tick();
  assert.equal(logs.length, 1, '休眠不计入卡顿');
  health.measure('live-broadcast', () => { now += 600; });
  now += 400;
  health.tick();
  assert.equal(logs[1].msg, 'slow main callback');
  assert.equal(logs[1].meta.maxHotkeysMs, 0);
  assert.throws(() => health.measure('window-sample', () => { throw Error('sample failed'); }), /sample failed/);
  now += 12000;
  health.tick();
  assert.equal(logs[2].meta.delayMs, 11000);
  assert.equal(logs[2].meta.slowest, undefined);
}

function testLoggerCore() {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-logger-'));
  try {
    // 预先放一个 10 天前的旧日志与一个无关文件
    fs.writeFileSync(path.join(tmp, 'app-2026-12-01.log'), 'old\n', 'utf8');
    fs.writeFileSync(path.join(tmp, 'app-2026-12-18.log'), 'recent\n', 'utf8');
    fs.writeFileSync(path.join(tmp, 'notes.txt'), 'keep\n', 'utf8');

    const fixedNow = new Date(2026, 11, 20, 15, 30, 5, 123); // 2026-12-20
    const logger = createAppLogger(tmp, { maxBytes: 1024, retainDays: 7, now: () => fixedNow });
    logger.info('app', 'startup', { version: '0.2.3', elevated: false });

    const mainFile = path.join(tmp, 'app-2026-12-20.log');
    assert.equal(logger.currentFile(), mainFile);
    assert.equal(fs.existsSync(mainFile), true);
    assert.equal(fs.existsSync(path.join(tmp, 'app-2026-12-01.log')), false, '超过保留期的旧日志应自动清理');
    assert.equal(fs.existsSync(path.join(tmp, 'app-2026-12-18.log')), true, '保留期内的日志应保留');
    assert.equal(fs.existsSync(path.join(tmp, 'notes.txt')), true, '非日志命名文件不得误删');

    const text = fs.readFileSync(mainFile, 'utf8');
    assert.match(text, /\[2026-12-20 15:30:05\.123\] \[INFO \] \[app\] startup \{"version":"0\.2\.3","elevated":false\}/);

    // 镜像 live-capture.log 尾部
    const capLog = path.join(tmp, 'live-capture.log');
    fs.writeFileSync(capLog, '[15:30:01] line1\n[15:30:02] ak-cap pid=123\n', 'utf8');
    const mirrored = logger.mirrorFileTail('capture', capLog, 10);
    assert.equal(mirrored, 2);
    const afterMirror = fs.readFileSync(mainFile, 'utf8');
    assert.match(afterMirror, /\[capture:file\] \[15:30:02\] ak-cap pid=123/);

    // 超过 maxBytes 自动轮转到 .1.log
    for (let i = 0; i < 20; i++) {
      logger.warn('test', `payload-${i}-${'x'.repeat(80)}`);
    }
    assert.equal(fs.existsSync(path.join(tmp, 'app-2026-12-20.1.log')), true, '超限应轮转归档为 .1.log');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

function testLoggerRotateDenied() {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-logger-eperm-'));
  try {
    let deny = true;
    const rotateErrors = [];
    const fixedNow = new Date(2026, 11, 20, 16, 0, 0, 0);
    const logger = createAppLogger(tmp, {
      maxBytes: 1024,
      retainDays: 7,
      now: () => fixedNow,
      renameFile: (src, dst) => {
        if (deny) {
          const err = new Error(`EPERM: operation not permitted, rename '${src}' -> '${dst}'`);
          err.code = 'EPERM';
          throw err;
        }
        fs.renameSync(src, dst);
      },
      onRotateError: (err, info) => rotateErrors.push({ code: err.code, info }),
    });

    // 连续超限写入 20 条：重命名被拒绝时应用保持可用，且仅输出 1 次诊断提示（不循环刷日志）
    for (let i = 0; i < 20; i++) {
      logger.warn('test', `denied-${i}-${'x'.repeat(80)}`);
    }
    const mainFile = path.join(tmp, 'app-2026-12-20.log');
    const archive1 = path.join(tmp, 'app-2026-12-20.1.log');
    assert.equal(fs.existsSync(archive1), false, '重命名被拒绝时不应生成 .1.log');
    assert.equal(rotateErrors.length, 1, '同日多次重命名失败仅应触发 1 次诊断回调');
    assert.equal(rotateErrors[0].code, 'EPERM');

    const text = fs.readFileSync(mainFile, 'utf8');
    const notices = text.match(/log rotation skipped \(EPERM\)/g) ?? [];
    assert.equal(notices.length, 1, '日志文件中同日仅应记录 1 次轮转失败提示');
    assert.match(text, /denied-19-/, '重命名失败不应阻断后续日志写入');

    // 权限恢复后，下一次写入应自动完成轮转
    deny = false;
    logger.warn('test', `recovered-${'x'.repeat(80)}`);
    assert.equal(fs.existsSync(archive1), true, '重命名恢复后应自动完成轮转');
    assert.match(fs.readFileSync(mainFile, 'utf8'), /recovered-/);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

function makeFakeWindow() {
  let visible = false;
  const handlers = new Map();
  return {
    isDestroyed: () => false,
    isVisible: () => visible,
    showInactive: () => { visible = true; },
    hide: () => { visible = false; },
    destroy: () => { visible = false; },
    setBounds: () => {},
    setAlwaysOnTop: () => {},
    setIgnoreMouseEvents: () => {},
    setMenu: () => {},
    loadFile: async () => {},
    getNativeWindowHandle: () => Buffer.alloc(8),
    on: (ev, cb) => { handlers.set(ev, cb); },
    removeAllListeners: () => { handlers.clear(); },
    webContents: { send: () => {} },
  };
}

function testOverlayTransitionLogs() {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-ovlog-'));
  try {
    const entries = [];
    let emitSample = null;
    let emitError = null;
    const ctrl = new OverlayController({
      createWindow: () => makeFakeWindow(),
      displays: {
        screenToDipRect: (_w, r) => ({ ...r }),
        getDisplayMatching: () => ({ bounds: { x: 0, y: 0, width: 1920, height: 1080 }, workArea: { x: 0, y: 0, width: 1920, height: 1040 } }),
        getPrimaryDisplay: () => ({ bounds: { x: 0, y: 0, width: 1920, height: 1080 }, workArea: { x: 0, y: 0, width: 1920, height: 1040 } }),
      },
      watch: (_hwnd, onSample, onError) => {
        emitSample = onSample;
        emitError = onError;
        return () => {};
      },
      overlayHtml: 'overlay.html',
      overlayPreload: 'overlay-preload.js',
      railHtml: 'rail.html',
      railPreload: 'rail-preload.js',
      preferencesFile: path.join(tmp, 'prefs.json'),
      onLog: (level, msg, meta) => entries.push({ level, msg, meta }),
    });

    ctrl.start('12345');
    const activeSample = {
      exists: true,
      visible: true,
      minimized: false,
      foreground: '12345',
      x: 0,
      y: 0,
      width: 1920,
      height: 1080,
      client: { x: 0, y: 0, width: 1920, height: 1080 },
    };
    // 连续喂 5 次相同活跃样本，应只记录 1 次 show，且带外框/工作区/侧栏原因诊断字段
    for (let i = 0; i < 5; i++) emitSample(activeSample);
    const showLogs = entries.filter((e) => e.msg === 'show');
    assert.equal(showLogs.length, 1, '重复活跃样本不得刷屏 show');
    assert.equal(showLogs[0].meta.railReason, 'fullscreen');
    assert.ok(showLogs[0].meta.outer && showLogs[0].meta.workArea);

    // 切到其他窗口 4 次，应只记录 1 次 hide (fg-changed)，并带 fgClass/fgProc 排障线索
    for (let i = 0; i < 4; i++) {
      emitSample({ ...activeSample, foreground: '99999', fgClass: 'Qt5156QWindowToolSaveBits', fgProc: 'MuMuNxDevice.exe' });
    }
    const fgHides = entries.filter((e) => e.msg === 'hide (fg-changed)');
    assert.equal(fgHides.length, 1, '重复失焦样本应去重');
    assert.equal(fgHides[0].meta.fg, '99999');
    assert.equal(fgHides[0].meta.fgClass, 'Qt5156QWindowToolSaveBits');
    assert.equal(fgHides[0].meta.fgProc, 'MuMuNxDevice.exe');

    // 触发 watch-window 报错
    emitError('读取游戏窗口超时');
    const watchErr = entries.find((e) => e.msg === 'hide (watch-error)');
    assert(watchErr && watchErr.level === 'warn' && watchErr.meta.err === '读取游戏窗口超时');

    ctrl.dispose();
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

async function testMidRunCaptureCrashDetection() {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-capcrash-'));
  const origLoad = Module._load;
  let captureState = { status: 'running', detail: 'ak-cap pid=4242', pcap: null, updatedAt: null };
  let sessionLogs = [];

  try {
    const captureModPath = require.resolve('../dist/live/capture');
    const sessionModPath = require.resolve('../dist/live/session');
    delete require.cache[sessionModPath];

    Module._load = function (request, parent, isMain) {
      if (parent && parent.filename === sessionModPath && request === './capture') {
        return {
          npcapPresent: () => true,
          findCapturer: () => ({ exe: 'ak-cap.exe', kind: 'builtin' }),
          checkProcessElevated: async () => true,
          listInterfaces: async () => [
            { index: 1, name: '\\Device\\NPF_{MOCK}', desc: '以太网', ip: '192.168.1.10', virtual: false, recommended: true },
          ],
          LiveCapture: class {
            constructor(opts) {
              this.pcapFile = path.join(opts.dir, 'battle.pcapng');
              this.logFile = path.join(opts.dir, 'live-capture.log');
              captureState.pcap = this.pcapFile;
            }
            start() {
              fs.mkdirSync(path.dirname(this.pcapFile), { recursive: true });
              fs.writeFileSync(this.pcapFile, Buffer.alloc(48));
            }
            status() {
              return { ...captureState };
            }
            async waitRunning() {
              return { ...captureState };
            }
            async stop() {
              return { ...captureState };
            }
          },
        };
      }
      return origLoad.call(this, request, parent, isMain);
    };

    const { LiveSession } = require(sessionModPath);
    const session = new LiveSession('fake.ps1', 'ak-cap.exe');
    const finishedPromise = new Promise((resolve) => session.once('finished', resolve));

    await session.start({
      ifIndex: 1,
      continuous: true,
      recordVideo: false,
      captureHealthIntervalMs: 50,
      onLog: (level, msg, meta) => sessionLogs.push({ level, msg, meta }),
      dataDir: tmp,
      recordsDir: tmp,
      scriptDir: tmp,
    });

    // 模拟 ak-cap 运行中途异常退出
    captureState = {
      status: 'error',
      detail: 'ak-cap 提前退出，退出码 1',
      pcap: captureState.pcap,
      updatedAt: new Date().toISOString(),
    };

    const fin = await Promise.race([
      finishedPromise,
      new Promise((_, reject) => setTimeout(() => reject(new Error('未在预期时间内检测到抓包中途退出')), 3000)),
    ]);

    assert.equal(fin.phase, 'error', '抓包中途退出应以 error 态收尾');
    assert.match(fin.message, /抓包进程中途退出.*ak-cap 提前退出/);
    assert(
      sessionLogs.some((l) => l.level === 'error' && l.msg === 'capture exited unexpectedly mid-session'),
      '应记录抓包中途退出错误日志',
    );
    delete require.cache[captureModPath];
    delete require.cache[sessionModPath];
  } finally {
    Module._load = origLoad;
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

(async () => {
  testResponsiveness();
  testLoggerCore();
  testLoggerRotateDenied();
  testOverlayTransitionLogs();
  await testMidRunCaptureCrashDetection();
  console.log('PASS app logger (rolling/rotate-denied/retention/mirror), overlay transition dedup logs, and mid-run capture crash detection');
})().catch((err) => {
  console.error(err);
  process.exitCode = 1;
});
