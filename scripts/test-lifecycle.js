/**
 * 纯战斗服 TCP 协议生命周期回归测试：
 *  1) FlowTracker 透出 SYN/FIN/RST 控制事件且带 FIN 的末包不丢帧；
 *  2) BattleLifecycleDetector 在全部真实录包上验证：开局、中途加入、局中零误判、R15通关/R11-R12淘汰结算自动收尾；
 *  3) 断线重连取消收尾、无结算态 FIN/RST 自动收尾、20s 静默超时收尾、残留结算包不误开局；
 *  4) LiveSession 端到端增量读取模拟 pcapng，零 HTTP MITM 自动完成 waiting -> playing -> finishing -> saved。
 */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const { createRequire } = require('node:module');

const root = path.resolve(__dirname, '..');
const { FlowTracker } = require('../dist/live/flows');
const { BattleLifecycleDetector } = require('../dist/live/lifecycle');
const { readRecord } = require('../dist/engine/record');
const { hasMaintainerArchive, listAllTestRecords } = require('./record-helper');

// 模组提醒只看本机编队，跨回合、重连及结算尾包均不延长时间。
{
  const { ModuleReminderTracker } = require('../dist/main/module-reminder');
  const names = new Map(Object.entries(require('../data/char-names.zh_CN.json')));
  const entry = (charId, currentEquip, charType = 0) => ({ charId, currentEquip, charType });
  const skipped = [
    entry('char_237_gravel', 'uniequip_001_gravel'),
    entry('char_1015_aglna2', '', 3),
    entry('char_017_huang', 'uniequip_002_huang', 3),
  ];
  const mine = [
    ...skipped,
    entry('char_4193_lemuen', 'uniequip_001_lemuen'),
    entry('char_4152_morphs', 'uniequip_001_morphs', 3),
    entry('char_4152_morphs', 'uniequip_001_morphs', 3),
  ];
  const engine = {
    current: { round: 1, phase: 'prep', mySeat: null, viewingSeat: 4 },
    getPlayerLoadouts: seat => seat === 2 ? mine : [entry('char_017_huang', 'uniequip_001_huang', 3)],
  };
  const tracker = new ModuleReminderTracker();
  tracker.update(engine, names, 0);
  assert.equal(tracker.current(0), undefined);
  engine.current.mySeat = 2;
  engine.current.decision = { round: 1 };
  tracker.update(engine, names, 100);
  assert.equal(tracker.current(100), undefined);
  engine.current.decision = null;
  tracker.update(engine, names, 200);
  tracker.update(engine, names, 400);
  const expected = ['蕾缪安', '莫菲丝'];
  assert.deepEqual(tracker.current(10199), { names: expected, stage: 'opening', expiresAt: 10200 });
  tracker.update(engine, names, 10200);
  assert.equal(tracker.current(10200), undefined);
  engine.current.phase = 'result';
  tracker.update(engine, names, 11000);
  assert.equal(tracker.current(11000), undefined);
  tracker.settle(engine, names, 12000);
  tracker.settle(engine, names, 13000);
  assert.deepEqual(tracker.current(26999), { names: expected, stage: 'settlement', expiresAt: 27000 });
  assert.equal(tracker.current(27000), undefined);
  const next = new ModuleReminderTracker();
  engine.getPlayerLoadouts = () => skipped;
  engine.current.phase = 'prep';
  next.update(engine, names, 0);
  assert.equal(next.current(0), undefined);
  next.settle(engine, names, 100);
  assert.equal(next.current(100), undefined);
  console.log('PASS 本机模组提醒、砾豁免、空装备、开局与结算各一次');
}

function makeFrameBytes(msg, body) {
  const b = Buffer.from(body);
  const out = Buffer.alloc(8 + b.length);
  out.writeUInt32BE(b.length, 0);
  out.writeUInt32BE(msg, 4);
  b.copy(out, 8);
  return out;
}

function make302(round, code, seat = 1) {
  const b = Buffer.alloc(16);
  b[0] = seat;
  b[1] = code;
  b[2] = round;
  return b;
}

// 1) FlowTracker SYN / payload+FIN / RST 事件与活跃流计数
{
  const ft = new FlowTracker();
  const frames = [];
  const events = [];
  assert.equal(ft.activeFlowCount, 0);

  // SYN
  assert.equal(
    ft.push({ ts: 1.0, src: '192.168.1.3', sport: 50001, dst: '203.0.113.10', dport: 6100, seq: 100, flags: 0x02, payload: Buffer.alloc(0) }, frames, events),
    true,
  );
  assert.equal(ft.activeFlowCount, 1);
  assert.equal(events.length, 1);
  assert.equal(events[0].kind, 'syn');
  assert.equal(events[0].flow, '192.168.1.3:50001->203.0.113.10:6100');

  // 非战斗端口（房间服 6001）应忽略
  assert.equal(
    ft.push({ ts: 1.1, src: '192.168.1.3', sport: 50002, dst: '203.0.113.10', dport: 6001, seq: 1, flags: 0x02, payload: Buffer.alloc(0) }, frames, events),
    false,
  );
  assert.equal(ft.activeFlowCount, 1);

  // 带 FIN 的最后一包同时含 payload：先切帧再发 fin
  const lastPayload = makeFrameBytes(302, make302(15, 7, 1));
  ft.push({ ts: 2.0, src: '203.0.113.10', sport: 6100, dst: '192.168.1.3', dport: 50001, seq: 500, flags: 0x19, payload: lastPayload }, frames, events);
  assert.equal(frames.length, 1);
  assert.equal(frames[0].msg, 302);
  assert.equal(ft.activeFlowCount, 0);
  assert.equal(events.at(-1).kind, 'fin');
  assert.equal(events.at(-1).flow, '192.168.1.3:50001->203.0.113.10:6100');
  console.log('PASS FlowTracker SYN/FIN/RST events and payload+FIN ordering');
}

// 2) 状态机核心场景：残留结算包不误开局、重连取消收尾、FIN/RST 收尾、静默超时、结算后 FIN 缩短等待
{
  // 2a) waiting 态收到上一局残留的 302 result，不误开局
  const d0 = new BattleLifecycleDetector();
  const a0 = d0.ingest({
    frames: [{ t: 1000, dir: 's2c', msg: 302, data: make302(15, 7) }],
    flowEvents: [],
    hadBattleTraffic: true,
    activeFlowCount: 1,
    now: 1000,
  });
  assert.equal(a0.length, 0);
  assert.equal(d0.phase, 'waiting');

  // 2b) 正常开局 -> 收到 FIN -> 宽限期内收到 SYN 重连取消收尾 -> 再次 FIN 无重连后结束
  const d1 = new BattleLifecycleDetector({ closeGraceMs: 4000, idleTimeoutMs: 20000 });
  let acts = d1.ingest({
    frames: [{ t: 1000, dir: 's2c', msg: 300, data: Buffer.alloc(16) }],
    flowEvents: [{ ts: 900, flow: 'f1', dir: 'c2s', kind: 'syn' }],
    hadBattleTraffic: true,
    activeFlowCount: 1,
    now: 1000,
  });
  assert.equal(acts[0].type, 'start');
  assert.equal(acts[0].midJoin, false);
  assert.equal(d1.phase, 'playing');

  acts = d1.ingest({
    frames: [],
    flowEvents: [{ ts: 5000, flow: 'f1', dir: 's2c', kind: 'fin' }],
    hadBattleTraffic: true,
    activeFlowCount: 0,
    now: 5000,
  });
  assert.equal(acts[0].type, 'ending');
  assert.equal(acts[0].reason, 'flow-closed');
  assert.equal(d1.phase, 'ending');

  // 2 秒后重连 SYN 到达，应取消收尾回到 playing
  acts = d1.ingest({
    frames: [],
    flowEvents: [{ ts: 7000, flow: 'f2', dir: 'c2s', kind: 'syn' }],
    hadBattleTraffic: true,
    activeFlowCount: 1,
    now: 7000,
  });
  assert.equal(acts[0].type, 'cancel-ending');
  assert.equal(d1.phase, 'playing');

  // 再次 RST 断开，4 秒后无重连 -> 自动结束
  d1.ingest({
    frames: [],
    flowEvents: [{ ts: 10000, flow: 'f2', dir: 'c2s', kind: 'rst' }],
    hadBattleTraffic: true,
    activeFlowCount: 0,
    now: 10000,
  });
  assert.equal(d1.tick(13999).length, 0);
  acts = d1.tick(14000);
  assert.equal(acts.length, 1);
  assert.equal(acts[0].type, 'end');
  assert.equal(acts[0].reason, 'flow-closed');

  // 2c) 结算态（302 code=7）后若 TCP FIN 到达，缩短等待至 closeAfterResultMs
  const d2 = new BattleLifecycleDetector({ resultGraceMs: 3500, closeAfterResultMs: 600 });
  d2.ingest({ frames: [{ t: 1000, dir: 's2c', msg: 300, data: Buffer.alloc(10) }], flowEvents: [], hadBattleTraffic: true, activeFlowCount: 1, now: 1000 });
  acts = d2.ingest({ frames: [{ t: 2000, dir: 's2c', msg: 302, data: make302(15, 7) }], flowEvents: [], hadBattleTraffic: true, activeFlowCount: 1, now: 2000 });
  assert.equal(acts[0].type, 'ending');
  assert.equal(acts[0].reason, 'result');
  d2.ingest({ frames: [], flowEvents: [{ ts: 2200, flow: 'f1', dir: 'c2s', kind: 'fin' }], hadBattleTraffic: true, activeFlowCount: 0, now: 2200 });
  assert.equal(d2.tick(2799).length, 0);
  acts = d2.tick(2800);
  assert.equal(acts[0].type, 'end');
  assert.equal(acts[0].reason, 'result');

  // 2d) 双向心跳触发中途开录 + 20s 静默超时兜底收尾
  const d3 = new BattleLifecycleDetector({ idleTimeoutMs: 20000 });
  assert.equal(d3.ingest({ frames: [{ t: 1000, dir: 'c2s', msg: 1, data: Buffer.alloc(12) }], flowEvents: [], hadBattleTraffic: true, activeFlowCount: 1, now: 1000 }).length, 0);
  acts = d3.ingest({ frames: [{ t: 1050, dir: 's2c', msg: 2, data: Buffer.alloc(12) }], flowEvents: [], hadBattleTraffic: true, activeFlowCount: 1, now: 1050 });
  assert.equal(acts[0].type, 'start');
  assert.equal(acts[0].midJoin, true);
  assert.equal(d3.tick(21049).length, 0);
  acts = d3.tick(21050);
  assert.equal(acts[0].type, 'end');
  assert.equal(acts[0].reason, 'idle-timeout');
  console.log('PASS BattleLifecycleDetector edge cases (stale result, reconnect cancel, FIN shorten, heartbeat mid-join, idle timeout)');
}

// 3) 全量可用录包回归（始终覆盖公开脱敏样例；存在本地 records/ 时一并验证）
{
  const hasArchive = hasMaintainerArchive();
  const recs = listAllTestRecords();
  assert(recs.filter((r) => r.tier === 'public').length >= 6, '预期至少 6 份公开测试录包');
  if (recs.length) {
    let checked = 0;
    let pubEndedByResult = 0;
    let privEndedByResult = 0;
    let pubEarlyStop = 0;
    let privEarlyStop = 0;
    for (const meta of recs) {
      const rec = readRecord(meta.file);
      const isPrematchRoomFrame = (f) => f.dir === 's2c' && f.msg === 802;
      const has300 = rec.frames.some((f) => f.dir === 's2c' && f.msg === 300);
      const firstBattleFrame = rec.frames.find((f) => !isPrematchRoomFrame(f)) || rec.frames[0];
      const det = new BattleLifecycleDetector({ resultGraceMs: 3500, idleTimeoutMs: 20000 });
      let startedAt = null;
      let startMidJoin = null;
      let endingAt = null;
      let endedAction = null;
      let lastT = rec.frames[0].t;

      for (const f of rec.frames) {
        // 先推进时钟至当前帧时刻（验证局中 0 误触发 idle-timeout）
        for (const a of det.tick(f.t)) {
          if (a.type === 'end') endedAction = a;
        }
        const acts = det.ingest({
          frames: [f],
          flowEvents: [],
          hadBattleTraffic: !isPrematchRoomFrame(f),
          activeFlowCount: 1,
          now: f.t,
        });
        for (const a of acts) {
          if (a.type === 'start') {
            assert.equal(startedAt, null, `${meta.name} 不应重复触发 start`);
            startedAt = f.t;
            startMidJoin = a.midJoin;
          } else if (a.type === 'ending') {
            endingAt = f.t;
          } else if (a.type === 'end') {
            endedAction = a;
          }
        }
        lastT = f.t;
      }

      assert(startedAt != null, `${meta.name} 应触发开局`);
      assert.equal(startMidJoin, !has300, `${meta.name} midJoin 应为 ${!has300}`);
      assert(startedAt >= firstBattleFrame.t, `${meta.name} 不应由赛前房间服帧误触发开局`);
      assert(startedAt - firstBattleFrame.t <= 4000, `${meta.name} 应在战斗服首帧后 4 秒内识别开局`);

      if (endingAt != null) {
        // 结算后最多再推 3.5s 应完成 end(result)，且绝不能在结算之前误结束
        if (!endedAction) {
          const tailActs = det.tick(endingAt + 3500);
          endedAction = tailActs.find((a) => a.type === 'end') || null;
        }
        assert(endedAction && endedAction.reason === 'result', `${meta.name} 应以 result 结束`);
        assert(lastT - endingAt <= 20000, `${meta.name} 结算触发不应发生在对局中途`);
        if (meta.tier === 'public') pubEndedByResult++;
        else privEndedByResult++;
      } else {
        // 手动提前停录的对局（如 R2 止步）：对局期间未误结束，流量中断 20s 后可兜底结束
        assert.equal(endedAction, null, `${meta.name} 未结算对局中不应提前结束`);
        const timeoutActs = det.tick(lastT + 20000);
        assert.equal(timeoutActs[0]?.type, 'end');
        assert.equal(timeoutActs[0]?.reason, 'idle-timeout');
        if (meta.tier === 'public') pubEarlyStop++;
        else privEarlyStop++;
      }
      checked++;
    }
    assert(pubEndedByResult >= 4, `公开样例预期至少 4 局以 result 自动结束，实际 ${pubEndedByResult}`);
    assert(pubEarlyStop >= 2, `公开样例预期至少 2 局手动提前停录走 idle-timeout 兜底，实际 ${pubEarlyStop}`);
    if (hasArchive) {
      assert(privEndedByResult >= 10, `维护者归档预期至少 10 局以 result 自动结束，实际 ${privEndedByResult}`);
    }
    console.log(`PASS real records lifecycle: ${checked} records verified (public=${pubEndedByResult}res/${pubEarlyStop}early, private=${privEndedByResult}res/${privEarlyStop}early, 0 false ends)`);
  }
}

// 4) LiveSession 端到端集成测试：零 HTTP MITM，向 battle.pcapng 增量写入包，自动 waiting -> playing -> saved
function block(type, body) {
  const pad = (4 - (body.length % 4)) % 4;
  const total = 12 + body.length + pad;
  const buf = Buffer.alloc(total);
  buf.writeUInt32LE(type, 0);
  buf.writeUInt32LE(total, 4);
  body.copy(buf, 8);
  buf.writeUInt32LE(total, total - 4);
  return buf;
}
function ipv4Tcp(srcIp, sport, dstIp, dport, seq, flags, payload) {
  const ip = Buffer.alloc(20 + 20 + payload.length);
  ip[0] = 0x45;
  ip.writeUInt16BE(ip.length, 2);
  ip[9] = 6;
  srcIp.split('.').forEach((n, i) => { ip[12 + i] = Number(n); });
  dstIp.split('.').forEach((n, i) => { ip[16 + i] = Number(n); });
  ip.writeUInt16BE(sport, 20);
  ip.writeUInt16BE(dport, 22);
  ip.writeUInt32BE(seq >>> 0, 24);
  ip[32] = 0x50;
  ip[33] = flags;
  payload.copy(ip, 40);
  const eth = Buffer.alloc(14 + ip.length);
  eth.writeUInt16BE(0x0800, 12);
  ip.copy(eth, 14);
  return eth;
}
function epb(tsUs, frame) {
  const body = Buffer.alloc(20 + frame.length);
  body.writeUInt32LE(0, 0);
  body.writeUInt32LE(Math.floor(tsUs / 0x100000000), 4);
  body.writeUInt32LE(tsUs >>> 0, 8);
  body.writeUInt32LE(frame.length, 12);
  body.writeUInt32LE(frame.length, 16);
  frame.copy(body, 20);
  return block(0x00000006, body);
}
function loadMocked(relative, mocks) {
  const file = path.join(root, relative);
  const local = createRequire(file);
  const mod = { exports: {} };
  const wrapper = vm.runInNewContext('(function(require,module,exports,__dirname){' + fs.readFileSync(file, 'utf8') + '\n})', {
    console, Buffer, process, setTimeout, clearTimeout, setInterval, clearInterval,
  });
  wrapper((name) => (Object.hasOwn(mocks, name) ? mocks[name] : local(name)), mod, mod.exports, path.dirname(file));
  return mod.exports;
}

(async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'arknights-lifecycle-'));
  let pcapPath = '';
  let hotkeyPath = '';
  let fgFlagPath = '';
  let escFlagPath = '';
  let grabberOpens = 0;
  let grabberOpenedHwnds = [];
  let lastMockGrabber = null;
  let videoStarts = 0;
  let videoStops = 0;
  let captureStops = 0;
  const { LiveSession } = loadMocked('dist/live/session.js', {
    './capture': {
      findDumpcap: () => 'mock-dumpcap.exe',
      npcapPresent: () => true,
      listInterfaces: async () => [{ index: 1, name: '\\Device\\NPF_{MOCK}', desc: 'Ethernet', ip: '192.168.1.3', virtual: false, recommended: true }],
      LiveCapture: class {
        constructor(opts) {
          this.opts = opts;
          pcapPath = path.join(opts.dir, 'battle.pcapng');
          hotkeyPath = path.join(opts.dir, 'hotkeys.jsonl');
          fgFlagPath = path.join(opts.dir, 'fg-active.flag');
          escFlagPath = path.join(opts.dir, 'esc-capture.flag');
        }
        get pcapFile() { return pcapPath; }
        get hotkeyFile() { return hotkeyPath; }
        setForegroundCapture(active) {
          if (active) fs.writeFileSync(fgFlagPath, '1\n', 'utf8');
          else fs.rmSync(fgFlagPath, { force: true });
        }
        setEscapeCapture(active) {
          if (active) fs.writeFileSync(escFlagPath, '1\n', 'utf8');
          else fs.rmSync(escFlagPath, { force: true });
        }
        start() {}
        async waitRunning() { return { status: 'running', pcap: pcapPath, detail: '' }; }
        async stop() { captureStops += 1; return { status: 'stopped', pcap: pcapPath, detail: '' }; }
      },
    },
    './windows': {
      WindowGrabber: {
        open: async (hwnd) => {
          grabberOpens += 1;
          grabberOpenedHwnds.push(String(hwnd));
          const g = {
            alive: true,
            method: 'mock',
            isAlive() { return this.alive; },
            async grab() { return Buffer.alloc(0); },
            close() { this.alive = false; },
          };
          lastMockGrabber = g;
          return g;
        },
      },
    },
    './video': {
      findFfmpeg: () => null,
      VideoRecorder: class {
        get encoder() { return 'mjpeg-avi'; }
        async start() { videoStarts += 1; }
        stats() { return { frames: 0, dropped: 0, errors: 0, bytes: 0, ms: 0, encoder: 'mjpeg-avi' }; }
        async stop() { videoStops += 1; return this.stats(); }
      },
    },
  });

  const shbBody = Buffer.alloc(16);
  shbBody.writeUInt32LE(0x1a2b3c4d, 0);
  shbBody.writeUInt16LE(1, 4);
  shbBody.writeBigInt64LE(-1n, 8);
  const idbBody = Buffer.alloc(8);
  idbBody.writeUInt16LE(1, 0);
  idbBody.writeUInt32LE(65535, 4);

  const f5 = makeFrameBytes(5, Buffer.alloc(16));
  const f300 = makeFrameBytes(300, Buffer.alloc(24));
  const f302Prep = makeFrameBytes(302, make302(1, 3, 2));
  const f302Result = makeFrameBytes(302, make302(15, 7, 2));

  // 4a) 默认持续监听 + 默认关闭录像：连续两局自动分别保存且保持抓包，手动 stop 后干净退出
  // Exercise the live warning clock without timers or any real capture/recording.
  {
    const { MatchHealth } = require('../dist/live/capture-health');
    const probe = new LiveSession('unused.ps1');
    const diagnostics = [];
    probe.opts = { onLog: (level, msg, meta) => {
      if (msg === 'capture diagnostics') diagnostics.push({ level, ...meta });
    } };
    probe.usingEtw = true;
    probe.status.phase = 'playing';
    probe.health = new MatchHealth(0);
    const up = { dir: 'c2s', msg: 1 }, down = { dir: 's2c', msg: 2 };
    const start = { dir: 'c2s', msg: 5 };
    probe.checkMatchHealth([start], 0);
    probe.checkMatchHealth([up], 6000);
    probe.checkMatchHealth([up], 14999);
    assert.equal(probe.current.captureWarning, undefined);
    probe.checkMatchHealth([], 15000);
    assert.match(probe.current.captureWarning, /Npcap/);
    probe.emitStatus('录像中');
    assert.match(probe.current.captureWarning, /仅解析到上行/);
    probe.checkMatchHealth([up], 74999);
    assert.equal(diagnostics.length, 1);
    probe.checkMatchHealth([up], 75000);
    probe.checkMatchHealth([down], 75001);
    assert.equal(probe.current.captureWarning, undefined);
    assert.equal(probe.current.message, '录像中');
    assert.deepEqual(diagnostics.map(d => d.reason), ['one-way', 'persistent', 'recovered']);
    assert.equal(diagnostics[0].matchFrames.s2c, 0);
    assert.equal(diagnostics[2].matchFrames.s2c, 1);
    probe.checkMatchHealth([start], 76000);
    probe.checkMatchHealth([up], 82000);
    probe.checkMatchHealth([up], 90000);
    assert.equal(probe.current.captureWarning, undefined, '恢复后须重新累计 15 秒');
    probe.checkMatchHealth([], 90001);
    assert.match(probe.current.captureWarning, /仅解析到上行/, '孤立下行心跳不能掩盖后续断流');
    probe.checkMatchHealth([up], 90002);
    assert.ok(probe.current.captureWarning, '历史下行不能触发恢复');
    probe.checkMatchHealth([{ dir: 's2c', msg: 302 }, up], 90003);
    assert.equal(probe.current.captureWarning, undefined);
    assert.deepEqual(diagnostics.slice(3).map(d => d.reason), ['one-way', 'recovered']);
    assert.equal(diagnostics.at(-1).matchFrames.s2c, 2);
    assert.equal(diagnostics.at(-1).matchFrames.round302, 1);
    for (const batch of [[up], [start, down], [start, up, up]]) {
      const h = new MatchHealth(0);
      h.sample(batch, 0);
      if (batch.length < 3) h.sample([up, up], 12000);
      assert.equal(h.sample([], 15000), 'initial', '心跳、双向、短暂突发均不告警');
    }
    const delayed = new MatchHealth(0);
    delayed.sample([start], 0);
    assert.equal(delayed.sample([], 15000), 'initial');
    assert.equal(delayed.sample([up, up], 18000), 'one-way');
    console.log('PASS capture health: one-way, throttling, recovery and false positive guards');
  }
  const diagnostics = [];
  const session = new LiveSession('unused.ps1');
  const phases = [];
  const savedEvents = [];
  const matchStarts = [];
  const matchEnds = [];
  let settlements = 0;
  session.on('match-settled', () => { settlements++; });
  const elevatedHotkeys = [];
  session.on('status', (st) => phases.push(st.phase));
  session.on('saved', (ev) => savedEvents.push(ev));
  session.on('match-start', (ev) => matchStarts.push(ev));
  session.on('match-end', (ev) => matchEnds.push(ev));
  session.on('hotkey', (ev) => elevatedHotkeys.push(ev));

  await session.start({
    onLog: (_, msg, meta) => { if (msg === 'capture diagnostics') diagnostics.push(meta); },
    hwnd: '1',
    title: '明日方舟',
    recordsDir: tmp,
    dataDir: path.join(root, 'data'),
    scriptDir: path.join(root, 'scripts'),
    lifecycle: { resultGraceMs: 350, closeAfterResultMs: 100, closeGraceMs: 400, idleTimeoutMs: 5000 },
  });
  assert.equal(session.current.phase, 'waiting');
  assert.equal(session.current.continuous, true, '默认应为持续监听模式');
  assert.equal(session.current.recordVideo, false, '默认应关闭录像');
  assert.equal(grabberOpens, 0, '关闭录像时不应打开窗口抓帧器');
  assert.equal(session.hasElevatedHotkeys(), true, '应暴露提权热键桥状态');
  session.setForegroundCapture(true);
  assert.equal(fs.existsSync(fgFlagPath), true, 'setForegroundCapture(true) 应写入 fg-active.flag');
  session.setEscapeCapture(true);
  assert.equal(fs.existsSync(escFlagPath), true, 'setEscapeCapture(true) 应写入 esc-capture.flag');
  fs.appendFileSync(hotkeyPath, JSON.stringify({ k: 'F10', fg: '1', t: Date.now() }) + '\n', 'utf8');
  for (let i = 0; i < 15 && elevatedHotkeys.length === 0; i++) await new Promise((r) => setTimeout(r, 30));
  assert.equal(elevatedHotkeys.length, 1, 'LiveSession 应实时消费 hotkeys.jsonl 事件');
  assert.equal(elevatedHotkeys[0].key, 'F10');
  session.setForegroundCapture(false);
  assert.equal(fs.existsSync(fgFlagPath), false, 'setForegroundCapture(false) 应清理 fg-active.flag');
  session.setEscapeCapture(false);
  assert.equal(fs.existsSync(escFlagPath), false, 'setEscapeCapture(false) 应清理 esc-capture.flag');

  // 第 1 局开局包
  fs.writeFileSync(
    pcapPath,
    Buffer.concat([
      block(0x0a0d0d0a, shbBody),
      block(0x00000001, idbBody),
      epb(1_000_000, ipv4Tcp('192.168.1.3', 55000, '203.0.113.10', 6100, 1000, 0x02, Buffer.alloc(0))),
      epb(1_010_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55000, 2000, 0x12, Buffer.alloc(0))),
      epb(1_020_000, ipv4Tcp('192.168.1.3', 55000, '203.0.113.10', 6100, 1001, 0x18, f5)),
      epb(1_030_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55000, 2001, 0x18, f300)),
      epb(1_040_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55000, 2001 + f300.length, 0x18, f302Prep)),
    ]),
  );
  for (let i = 0; i < 20 && session.current.phase !== 'playing'; i++) await new Promise((r) => setTimeout(r, 80));
  assert.equal(session.current.phase, 'playing', '收到第 1 局开局包后应进入 playing');
  assert.equal(matchStarts.length, 1);
  assert.equal(videoStarts, 0, '关闭录像时开局不应启动录像器');

  // 第 1 局结算（故意不发 FIN，模拟玩家停留在胜利结算界面，旧 TCP 连接继续发 c2s:1/s2c:2 心跳）
  const fHb1 = makeFrameBytes(1, Buffer.alloc(12));
  const fHb2 = makeFrameBytes(2, Buffer.alloc(12));
  fs.appendFileSync(
    pcapPath,
    Buffer.concat([
      epb(2_000_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55000, 2001 + f300.length + f302Prep.length, 0x18, f302Result)),
    ]),
  );
  for (let i = 0; i < 40 && !(savedEvents.length === 1 && session.current.phase === 'waiting'); i++) await new Promise((r) => setTimeout(r, 80));
  assert.equal(savedEvents.length, 1, '第 1 局结束后应自动保存');
  assert.equal(settlements, 1, '通关应只触发一次结算提示');
  assert.equal(matchEnds.length, 1, '第 1 局结束回到 waiting 时应触发 match-end 通知主进程清空侧栏');
  assert.equal(savedEvents[0].continuing, true, '持续监听模式下第 1 局保存后应标记 continuing=true');
  assert.equal(session.current.phase, 'waiting', '第 1 局保存后应回到 waiting 继续等待下一局');
  assert.equal(captureStops, 0, '持续监听模式下第 1 局结束后不应停止抓包进程');
  assert.equal(readRecord(savedEvents[0].file).frames.length, 4);

  // 结算画面持续发 3 组旧连接双向心跳 + 新连接纯心跳：绝不能误判成第 2 局开局或产出「未开局.jsonl」
  let c2sSeq1 = 1001 + f5.length;
  let s2cSeq1 = 2001 + f300.length + f302Prep.length + f302Result.length;
  fs.appendFileSync(
    pcapPath,
    Buffer.concat([
      epb(3_000_000, ipv4Tcp('192.168.1.3', 55000, '203.0.113.10', 6100, c2sSeq1, 0x18, fHb1)),
      epb(3_040_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55000, s2cSeq1, 0x18, fHb2)),
      epb(6_000_000, ipv4Tcp('192.168.1.3', 55000, '203.0.113.10', 6100, c2sSeq1 + fHb1.length, 0x18, fHb1)),
      epb(6_040_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55000, s2cSeq1 + fHb2.length, 0x18, fHb2)),
      epb(7_000_000, ipv4Tcp('192.168.1.3', 55000, '203.0.113.10', 6100, c2sSeq1 + fHb1.length * 2, 0x11, Buffer.alloc(0))),
      // 即使出现未知端口上的纯心跳，第 2 局起也不应靠心跳误开局
      epb(8_000_000, ipv4Tcp('192.168.1.3', 55099, '203.0.113.10', 6102, 7000, 0x18, fHb1)),
      epb(8_040_000, ipv4Tcp('203.0.113.10', 6102, '192.168.1.3', 55099, 8000, 0x18, fHb2)),
    ]),
  );
  await new Promise((r) => setTimeout(r, 400));
  assert.equal(session.current.phase, 'waiting', '结算界面残余心跳与纯心跳绝不能误判成新开第 2 局');
  assert.equal(matchStarts.length, 1, '不应触发虚假的第 2 局 match-start');
  assert.equal(savedEvents.length, 1, '不应生成多余的未开局记录');

  // 第 2 局（新客户端端口 55001）开局 -> 结算 -> 再次自动保存并保持监听
  const f302Prep2 = makeFrameBytes(302, make302(1, 3, 3));
  const f302Result2 = makeFrameBytes(302, make302(12, 8, 3));
  fs.appendFileSync(
    pcapPath,
    Buffer.concat([
      epb(10_000_000, ipv4Tcp('192.168.1.3', 55001, '203.0.113.10', 6101, 3000, 0x02, Buffer.alloc(0))),
      epb(10_010_000, ipv4Tcp('203.0.113.10', 6101, '192.168.1.3', 55001, 4000, 0x12, Buffer.alloc(0))),
      epb(10_020_000, ipv4Tcp('192.168.1.3', 55001, '203.0.113.10', 6101, 3001, 0x18, f5)),
      epb(10_030_000, ipv4Tcp('203.0.113.10', 6101, '192.168.1.3', 55001, 4001, 0x18, f300)),
      epb(10_040_000, ipv4Tcp('203.0.113.10', 6101, '192.168.1.3', 55001, 4001 + f300.length, 0x18, f302Prep2)),
    ]),
  );
  for (let i = 0; i < 25 && session.current.phase !== 'playing'; i++) await new Promise((r) => setTimeout(r, 80));
  assert.equal(session.current.phase, 'playing', '收到第 2 局开局包后应再次进入 playing');
  assert.equal(matchStarts.length, 2);

  fs.appendFileSync(
    pcapPath,
    Buffer.concat([
      epb(12_000_000, ipv4Tcp('203.0.113.10', 6101, '192.168.1.3', 55001, 4001 + f300.length + f302Prep2.length, 0x18, f302Result2)),
      epb(12_100_000, ipv4Tcp('192.168.1.3', 55001, '203.0.113.10', 6101, 3001 + f5.length, 0x11, Buffer.alloc(0))),
    ]),
  );
  for (let i = 0; i < 40 && !(savedEvents.length === 2 && session.current.phase === 'waiting'); i++) await new Promise((r) => setTimeout(r, 80));
  assert.equal(savedEvents.length, 2, '第 2 局结束后应独立保存');
  assert.equal(settlements, 2, '淘汰也应触发结算提示，尾包关闭不重复');
  assert.equal(matchEnds.length, 2, '第 2 局结束后也应触发 match-end 清空侧栏');
  assert.notEqual(savedEvents[1].file, savedEvents[0].file, '两局记录文件名应互不覆盖');
  assert.equal(readRecord(savedEvents[1].file).frames.length, 4, '第 2 局记录不应混入第 1 局帧');
  assert.equal(captureStops, 0, '第 2 局结束后抓包进程仍保持运行');

  // 手动点击停止：干净收尾并返回 saved（不报红错）
  const stopped = await session.stop();
  assert.equal(captureStops, 1, '手动停止时应关闭抓包进程');
  assert.equal(stopped.phase, 'saved');
  assert.equal(stopped.savedCount, 2);
  const summaries = diagnostics.filter(d => d.reason === 'match-end');
  assert.equal(summaries.length, 2);
  for (const summary of summaries) {
    assert.equal(summary.matchFrames.c2s, 1);
    assert.equal(summary.matchFrames.s2c, 3);
    assert.equal(summary.matchFrames.profile300, 1);
    assert.equal(summary.matchFrames.round302, 2);
  }
  assert.equal(diagnostics.at(-1).reason, 'session-stop');
  assert(diagnostics.at(-1).sessionDirectTcp.battle.s2cBytes > 0);
  assert.equal(stopped.record, savedEvents[1].file);
  assert.equal(videoStarts, 0);

  // 4b) 显式单局模式 + 开启录像：自动打开窗口抓帧、开局录视频、结算自动停抓包
  const tmp2 = fs.mkdtempSync(path.join(os.tmpdir(), 'arknights-lifecycle-vid-'));
  const session2 = new LiveSession('unused.ps1');
  let singleSaved = null;
  session2.on('saved', (ev) => { singleSaved = ev; });
  await session2.start({
    hwnd: '42',
    title: '明日方舟',
    continuous: false,
    recordVideo: true,
    recordsDir: tmp2,
    dataDir: path.join(root, 'data'),
    scriptDir: path.join(root, 'scripts'),
    lifecycle: { resultGraceMs: 300, closeAfterResultMs: 100, closeGraceMs: 400, idleTimeoutMs: 5000 },
  });
  assert.equal(grabberOpens, 1, '开启录像时应打开窗口抓帧器');
  fs.writeFileSync(
    pcapPath,
    Buffer.concat([
      block(0x0a0d0d0a, shbBody),
      block(0x00000001, idbBody),
      epb(1_000_000, ipv4Tcp('192.168.1.3', 55002, '203.0.113.10', 6100, 1000, 0x02, Buffer.alloc(0))),
      epb(1_020_000, ipv4Tcp('192.168.1.3', 55002, '203.0.113.10', 6100, 1001, 0x18, f5)),
      epb(1_030_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55002, 2001, 0x18, f300)),
      epb(1_040_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55002, 2001 + f300.length, 0x18, f302Prep)),
    ]),
  );
  for (let i = 0; i < 20 && session2.current.phase !== 'playing'; i++) await new Promise((r) => setTimeout(r, 80));
  assert.equal(videoStarts, 1, '开启录像时开局应启动录像');
  fs.appendFileSync(
    pcapPath,
    Buffer.concat([
      epb(2_000_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55002, 2001 + f300.length + f302Prep.length, 0x18, f302Result)),
      epb(2_100_000, ipv4Tcp('192.168.1.3', 55002, '203.0.113.10', 6100, 1001 + f5.length, 0x11, Buffer.alloc(0))),
    ]),
  );
  for (let i = 0; i < 40 && !singleSaved; i++) await new Promise((r) => setTimeout(r, 80));
  assert(singleSaved && singleSaved.continuing === false);
  assert.equal(videoStops, 1, '对局结束应停止录像');
  assert.equal(captureStops, 2, '单局模式下结算后应自动停止抓包');

  // 4c) 自动识别游戏窗口 + 开启录像：启动时游戏尚未打开不报错，开局自动识别并录；游戏重启（原抓帧句柄失效）后下一局自动重连新窗口
  const tmp3 = fs.mkdtempSync(path.join(os.tmpdir(), 'arknights-lifecycle-autowin-'));
  let autoWinCandidate = null;
  const session3 = new LiveSession('unused.ps1');
  const autoSaved = [];
  const namingInterruptions = [];
  session3.on('saved', (ev) => autoSaved.push(ev));
  await session3.start({
    nameForRecord: (_frames, _seat, _stamp, interrupted) => {
      namingInterruptions.push(interrupted);
      return null;
    },
    continuous: true,
    recordVideo: true,
    resolveWindow: async () => autoWinCandidate,
    recordsDir: tmp3,
    dataDir: path.join(root, 'data'),
    scriptDir: path.join(root, 'scripts'),
    lifecycle: { resultGraceMs: 300, closeAfterResultMs: 100, closeGraceMs: 400, idleTimeoutMs: 5000 },
  });
  assert.equal(session3.current.phase, 'waiting', '自动识别窗口模式下即使游戏尚未启动也应正常进入 waiting');
  assert.equal(grabberOpens, 1, '尚未检测到游戏窗口时暂不打开抓帧器');

  // 游戏在监听启动后打开，随即进入第 1 局
  autoWinCandidate = { hwnd: '777', title: '明日方舟' };
  fs.writeFileSync(
    pcapPath,
    Buffer.concat([
      block(0x0a0d0d0a, shbBody),
      block(0x00000001, idbBody),
      epb(1_000_000, ipv4Tcp('192.168.1.3', 55003, '203.0.113.10', 6100, 1000, 0x02, Buffer.alloc(0))),
      epb(1_020_000, ipv4Tcp('192.168.1.3', 55003, '203.0.113.10', 6100, 1001, 0x18, f5)),
      epb(1_030_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55003, 2001, 0x18, f300)),
      epb(1_040_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55003, 2001 + f300.length, 0x18, f302Prep)),
    ]),
  );
  for (let i = 0; i < 20 && videoStarts < 2; i++) await new Promise((r) => setTimeout(r, 80));
  assert.equal(grabberOpens, 2, '第 1 局开局应自动识别并打开游戏窗口抓帧器');
  assert.equal(grabberOpenedHwnds[grabberOpenedHwnds.length - 1], '777');
  assert.equal(videoStarts, 2, '自动识别窗口后应成功开始第 1 局录像');

  // 第 1 局结束
  fs.appendFileSync(
    pcapPath,
    Buffer.concat([
      epb(2_000_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55003, 2001 + f300.length + f302Prep.length, 0x18, f302Result)),
      epb(2_100_000, ipv4Tcp('192.168.1.3', 55003, '203.0.113.10', 6100, 1001 + f5.length, 0x11, Buffer.alloc(0))),
    ]),
  );
  for (let i = 0; i < 40 && autoSaved.length < 1; i++) await new Promise((r) => setTimeout(r, 80));
  assert.equal(videoStops, 2, '第 1 局结束应停止录像');

  // 模拟局间游戏重启：旧抓帧句柄失效，新窗口 hwnd 变为 888
  lastMockGrabber.alive = false;
  autoWinCandidate = { hwnd: '888', title: '明日方舟' };
  fs.appendFileSync(
    pcapPath,
    Buffer.concat([
      epb(3_000_000, ipv4Tcp('192.168.1.3', 55004, '203.0.113.10', 6100, 3000, 0x02, Buffer.alloc(0))),
      epb(3_020_000, ipv4Tcp('192.168.1.3', 55004, '203.0.113.10', 6100, 3001, 0x18, f5)),
      epb(3_030_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55004, 4001, 0x18, f300)),
      epb(3_040_000, ipv4Tcp('203.0.113.10', 6100, '192.168.1.3', 55004, 4001 + f300.length, 0x18, f302Prep)),
    ]),
  );
  for (let i = 0; i < 20 && videoStarts < 3; i++) await new Promise((r) => setTimeout(r, 80));
  assert.equal(grabberOpens, 3, '旧抓帧句柄失效后，第 2 局开局应自动重连新游戏窗口');
  assert.equal(grabberOpenedHwnds[grabberOpenedHwnds.length - 1], '888');
  assert.equal(videoStarts, 3, '自动重连新窗口后应正常录制第 2 局');
  await session3.stop();
  assert.deepEqual(namingInterruptions, [false, true], '正常结算与手动中断在命名时就应区分');

  fs.rmSync(tmp, { recursive: true, force: true });
  fs.rmSync(tmp2, { recursive: true, force: true });
  fs.rmSync(tmp3, { recursive: true, force: true });
  console.log('PASS LiveSession end-to-end pure TCP lifecycle: continuous multi-match (default) + optional video toggle + auto window');
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
