/**
 * 本地代理 / 回环抓包（REQ-028 / Issue #1）端到端回归测试：
 *  1) 透明重定向本地代理（127.0.0.1:1111，模拟 UU 加速器）：
 *     同端口并发跑 房间服流（含 802 Ban 池）+ 战斗服流 + HTTPS TLS 噪声 + HTTP GET 噪声，
 *     验证按内容自动分轨、房间服 c2s:5/s2c:6 不误开局、战斗服不丢首帧、在线 LiveSession 与离线 framesFromPcapng 完全一致；
 *  2) 持续监听第 2 局：第 1 局结算残余心跳不误开新局，第 2 局同代理端口新连接正常开录并保存；
 *  3) 标准 SOCKS5（免认证 + 账密认证）与 HTTP CONNECT 本地代理握手自动剥离；
 *  4) 未知 16 字节自定义私有头自动偏移同步；
 *  5) 无 SYN 中途开录自动按卫戍 c2s/s2c 互斥消息号锁方向；
 *  6) 代理无法识别（不透明加密）与 loopback=off 告警提示；
 *  7) 真实 bin/ak-cap.exe 进程定向（--proxy-pid）回环旁路与 TLS 噪声丢弃验证（若 Npcap 允许非提权打开）。
 */
const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const { createRequire } = require('node:module');

const root = path.resolve(__dirname, '..');
const { ProxyFlowRouter } = require('../dist/engine/proxy-flow');
const { framesFromPcapng, framesFromPackets, extractPrematchBanFrames } = require('../dist/engine/convert');
const { readPcapng } = require('../dist/engine/pcapng');
const { listInterfaces, npcapPresent, virtualEgressAlternative } = require('../dist/live/capture');

function testVirtualEgress() {
  const wlan = { index: 4, name: 'wifi', desc: 'WLAN', backend: 'npcap', ip: '192.168.1.2', recommended: true, virtual: false };
  const vpn = { index: 8, name: 'vpn', desc: 'TestVPN', backend: 'npcap', ip: '198.18.0.1', recommended: false, virtual: true };
  const row = { ip: vpn.ip, name: vpn.desc, type: 'Other', up: true };
  const hint = (list, rows = [row], egress = vpn.ip) => virtualEgressAlternative(list, { rows, egress, admin: false });
  const list = Object.freeze([Object.freeze(wlan), Object.freeze(vpn)]);
  assert.equal(hint(list), vpn);
  assert.equal(hint([wlan]), undefined);
  assert.equal(hint(list, [row], ''), undefined);
  assert.equal(hint(list, [row, row]), undefined);
  assert.equal(hint([...list, vpn]), undefined);
  for (const patch of [{ up: false }, { type: 'Ppp' }, { type: 'Loopback' }, { name: 'other' }]) {
    assert.equal(hint(list, [{ ...row, ...patch }]), undefined);
  }
  for (const patch of [{ backend: 'etw' }, { virtual: false }, { recommended: true }]) {
    assert.equal(hint([wlan, { ...vpn, ...patch }]), undefined);
  }
  for (const ip of ['169.254.1.1', '127.0.0.1', '0.0.0.0']) {
    assert.equal(hint([wlan, { ...vpn, ip }], [{ ...row, ip }], ip), undefined);
  }
  console.log('PASS Npcap virtual egress suggestion leaves recommendation untouched');
}
testVirtualEgress();

function makeFrame(msg, body) {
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

/** 构造可被 parseRoomBanPool 识别的最小合法 s2c:802 帧负载 */
function make802BanPayload() {
  const encStr = (s) => {
    const b = Buffer.from(s, 'utf8');
    const out = Buffer.alloc(2 + b.length);
    out.writeUInt16BE(b.length, 0);
    b.copy(out, 2);
    return out;
  };
  const hdr = Buffer.alloc(11);
  hdr[8] = 5; // state=5（确认 Ban 位）
  return Buffer.concat([
    hdr,
    encStr('mode_multi_1'),
    Buffer.from([0x00, 0x01, 0x00]), // setCount=1, idx=0
    Buffer.from([0x00, 0x01]),       // bondCount=1
    encStr('yanShip'),
    Buffer.from([0x00, 0x02, 0x00, 0x01, 0x00, 0x02]), // n=2, ids=[1,2]
  ]);
}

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

function ipv4TcpRaw(srcIp, sport, dstIp, dport, seq, flags, payload) {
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
  return ip;
}

function epb(tsUs, frame, ifaceId = 0) {
  const body = Buffer.alloc(20 + frame.length);
  body.writeUInt32LE(ifaceId, 0);
  body.writeUInt32LE(Math.floor(tsUs / 0x100000000), 4);
  body.writeUInt32LE(tsUs >>> 0, 8);
  body.writeUInt32LE(frame.length, 12);
  body.writeUInt32LE(frame.length, 16);
  frame.copy(body, 20);
  return block(0x00000006, body);
}

function pcapngHeader(linktype0 = 101, linktype1 = null) {
  const shbBody = Buffer.alloc(16);
  shbBody.writeUInt32LE(0x1a2b3c4d, 0);
  shbBody.writeUInt16LE(1, 4);
  shbBody.writeBigInt64LE(-1n, 8);
  const idb = (lt) => {
    const b = Buffer.alloc(8);
    b.writeUInt16LE(lt, 0);
    b.writeUInt32LE(65535, 4);
    return block(0x00000001, b);
  };
  return Buffer.concat([block(0x0a0d0d0a, shbBody), idb(linktype0), ...(linktype1 != null ? [idb(linktype1)] : [])]);
}

function makeTcpFlowBlocks({ clientPort, proxyPort, baseUs, c2sChunks, s2cChunks, includeSyn = true, includeFin = true, ifaceId = 0 }) {
  const out = [];
  let cSeq = 10000;
  let sSeq = 20000;
  let t = baseUs;
  if (includeSyn) {
    out.push(epb(t, ipv4TcpRaw('127.0.0.1', clientPort, '127.0.0.1', proxyPort, cSeq, 0x02, Buffer.alloc(0)), ifaceId));
    cSeq++;
    t += 1000;
    out.push(epb(t, ipv4TcpRaw('127.0.0.1', proxyPort, '127.0.0.1', clientPort, sSeq, 0x12, Buffer.alloc(0)), ifaceId));
    sSeq++;
    t += 1000;
  }
  const maxLen = Math.max(c2sChunks.length, s2cChunks.length);
  for (let i = 0; i < maxLen; i++) {
    if (i < c2sChunks.length && c2sChunks[i]?.length) {
      out.push(epb(t, ipv4TcpRaw('127.0.0.1', clientPort, '127.0.0.1', proxyPort, cSeq, 0x18, c2sChunks[i]), ifaceId));
      cSeq += c2sChunks[i].length;
      t += 5000;
    }
    if (i < s2cChunks.length && s2cChunks[i]?.length) {
      out.push(epb(t, ipv4TcpRaw('127.0.0.1', proxyPort, '127.0.0.1', clientPort, sSeq, 0x18, s2cChunks[i]), ifaceId));
      sSeq += s2cChunks[i].length;
      t += 5000;
    }
  }
  if (includeFin) {
    out.push(epb(t, ipv4TcpRaw('127.0.0.1', clientPort, '127.0.0.1', proxyPort, cSeq, 0x11, Buffer.alloc(0)), ifaceId));
    t += 1000;
    out.push(epb(t, ipv4TcpRaw('127.0.0.1', proxyPort, '127.0.0.1', clientPort, sSeq, 0x11, Buffer.alloc(0)), ifaceId));
  }
  return out;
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

// ---------- Test 1: 透明本地代理（127.0.0.1:1111）同端口混合 房间服 + 战斗服 + TLS + HTTP ----------
{
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-proxy-t1-'));
  try {
    const pcapFile = path.join(tmp, 'uu-sim.pcapng');
    const tlsClientHello = Buffer.from([0x16, 0x03, 0x01, 0x00, 0x20, ...Array(32).fill(0xaa)]);
    const httpGet = Buffer.from('GET /v1/config HTTP/1.1\r\nHost: ak.hypergryph.com\r\n\r\n');
    const ban802 = make802BanPayload();

    const buf = Buffer.concat([
      pcapngHeader(101),
      // 噪声 1：HTTPS TLS 到 127.0.0.1:1111
      ...makeTcpFlowBlocks({
        clientPort: 50001, proxyPort: 1111, baseUs: 1_000_000,
        c2sChunks: [tlsClientHello],
        s2cChunks: [Buffer.from([0x16, 0x03, 0x03, 0x00, 0x10, ...Array(16).fill(0xbb)])],
      }),
      // 噪声 2：HTTP GET 到 127.0.0.1:1111
      ...makeTcpFlowBlocks({
        clientPort: 50002, proxyPort: 1111, baseUs: 1_500_000,
        c2sChunks: [httpGet],
        s2cChunks: [Buffer.from('HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}')],
      }),
      // 房间服流到 127.0.0.1:1111（也有 c2s:5 / s2c:6，必须被识别为 room 而非 battle！）
      ...makeTcpFlowBlocks({
        clientPort: 50003, proxyPort: 1111, baseUs: 2_000_000,
        c2sChunks: [makeFrame(1, Buffer.alloc(12, 1)), makeFrame(5, Buffer.alloc(93, 2)), makeFrame(829, [1])],
        s2cChunks: [makeFrame(2, Buffer.alloc(12, 3)), makeFrame(6, Buffer.alloc(14, 4)), makeFrame(802, ban802)],
      }),
      // 战斗服流到 127.0.0.1:1111
      ...makeTcpFlowBlocks({
        clientPort: 50004, proxyPort: 1111, baseUs: 5_000_000,
        c2sChunks: [makeFrame(5, Buffer.alloc(104, 5)), makeFrame(376, [1])],
        s2cChunks: [makeFrame(6, Buffer.alloc(14, 6)), makeFrame(300, Buffer.alloc(48, 7)), makeFrame(302, make302(1, 1, 2))],
      }),
    ]);
    fs.writeFileSync(pcapFile, buf);

    const battle = framesFromPcapng(pcapFile);
    assert.equal(battle.gaps, 0);
    assert.deepEqual(battle.flows, ['127.0.0.1:50004->127.0.0.1:1111'], '应只提取战斗服四元组，排除房间服和 TLS/HTTP');
    assert.deepEqual(
      battle.frames.map((f) => `${f.dir}:${f.msg}`),
      ['c2s:5', 's2c:6', 'c2s:376', 's2c:300', 's2c:302'],
      '战斗服首包 c2s:5 / s2c:6 不得丢失',
    );

    const pkts = readPcapng(buf);
    const roomBan = extractPrematchBanFrames(pkts, undefined, battle.frames[0].t);
    assert.equal(roomBan.length, 1, '应从同端口 1111 的房间服流提取出 1 条赛前 s2c:802 Ban 位帧');
    assert.equal(roomBan[0].msg, 802);
    console.log('PASS Test 1: transparent 127.0.0.1:1111 demux (battle vs room vs TLS vs HTTP)');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

// ---------- Test 2: SOCKS5（免认证 + 账密认证）& HTTP CONNECT 握手自动剥离 ----------
{
  // 2a) SOCKS5 no-auth + IPv4 target 203.0.113.10:6101
  const s5c1 = Buffer.from([0x05, 0x01, 0x00]);
  const s5s1 = Buffer.from([0x05, 0x00]);
  const s5c2 = Buffer.from([0x05, 0x01, 0x00, 0x01, 203, 0, 113, 10, 0x17, 0xd5]); // port 6101
  const s5s2 = Buffer.from([0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0x1e, 0xd2]);

  // 2b) SOCKS5 user/pass auth + domain target
  const s5ac1 = Buffer.from([0x05, 0x02, 0x00, 0x02]);
  const s5as1 = Buffer.from([0x05, 0x02]);
  const s5acAuth = Buffer.from([0x01, 0x02, 0x61, 0x6b, 0x02, 0x70, 0x77]); // "ak" / "pw"
  const s5asAuth = Buffer.from([0x01, 0x00]);
  const dom = Buffer.from('game.example.com');
  const s5ac2 = Buffer.concat([Buffer.from([0x05, 0x01, 0x00, 0x03, dom.length]), dom, Buffer.from([0x17, 0xd4])]); // 6100
  const s5as2 = Buffer.from([0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);

  // 2c) HTTP CONNECT proxy
  const hcReq = Buffer.from('CONNECT 203.0.113.10:6102 HTTP/1.1\r\nHost: 203.0.113.10:6102\r\n\r\n');
  const hcRes = Buffer.from('HTTP/1.1 200 Connection Established\r\n\r\n');

  // 2d) SOCKS5 内部跑 HTTPS TLS（应静默忽略，不报 unrecognized）
  const s5TlsC = Buffer.from([0x05, 0x01, 0x00, 0x01, 1, 1, 1, 1, 0x01, 0xbb]); // 443

  const pkts = readPcapng(Buffer.concat([
    pcapngHeader(101),
    ...makeTcpFlowBlocks({
      clientPort: 51001, proxyPort: 7890, baseUs: 1_000_000,
      c2sChunks: [s5c1, s5c2, makeFrame(5, Buffer.alloc(64, 1)), makeFrame(376, [2])],
      s2cChunks: [s5s1, s5s2, makeFrame(6, Buffer.alloc(14, 2)), makeFrame(300, Buffer.alloc(32, 3))],
    }),
    ...makeTcpFlowBlocks({
      clientPort: 51002, proxyPort: 7890, baseUs: 2_000_000,
      c2sChunks: [s5ac1, s5acAuth, s5ac2, makeFrame(5, Buffer.alloc(64, 1))],
      s2cChunks: [s5as1, s5asAuth, s5as2, makeFrame(6, Buffer.alloc(14, 2)), makeFrame(302, make302(2, 1, 1))],
    }),
    ...makeTcpFlowBlocks({
      clientPort: 51003, proxyPort: 10809, baseUs: 3_000_000,
      c2sChunks: [hcReq, makeFrame(5, Buffer.alloc(64, 1))],
      s2cChunks: [hcRes, makeFrame(6, Buffer.alloc(14, 2)), makeFrame(300, Buffer.alloc(32, 4))],
    }),
    ...makeTcpFlowBlocks({
      clientPort: 51004, proxyPort: 7890, baseUs: 4_000_000,
      c2sChunks: [s5c1, s5TlsC, Buffer.from([0x16, 0x03, 0x01, 0x00, 0x10, ...Array(16).fill(0xcc)])],
      s2cChunks: [s5s1, s5s2],
    }),
  ]));

  const res = framesFromPackets(pkts);
  assert.equal(res.gaps, 0);
  assert.equal(res.flows.length, 3, `应识别出 3 条 SOCKS5/HTTP CONNECT 战斗流并忽略 TLS 流，实际：${res.flows}`);
  assert(res.frames.some((f) => f.dir === 'c2s' && f.msg === 376));
  assert(res.frames.some((f) => f.dir === 's2c' && f.msg === 302));
  assert(res.frames.filter((f) => f.msg === 300).length === 2);
  console.log('PASS Test 2: SOCKS5 (no-auth & user/pass) and HTTP CONNECT prefix stripping + TLS ignore');
}

// ---------- Test 3: 未知 16B 私有头偏移同步 + 无 SYN 中途加入方向锁 ----------
{
  const customHdrC = Buffer.from('UUPX0001deadbeef', 'latin1'); // 16B 模拟自定义元数据头
  const customHdrS = Buffer.from('UUPR0001cafebabe', 'latin1');

  const pktsCustom = readPcapng(Buffer.concat([
    pcapngHeader(101),
    ...makeTcpFlowBlocks({
      clientPort: 52001, proxyPort: 1111, baseUs: 1_000_000,
      c2sChunks: [Buffer.concat([customHdrC, makeFrame(5, Buffer.alloc(64, 9)), makeFrame(1, Buffer.alloc(12, 1))])],
      s2cChunks: [Buffer.concat([customHdrS, makeFrame(6, Buffer.alloc(14, 8)), makeFrame(302, make302(3, 1, 2))])],
    }),
  ]));
  const resCustom = framesFromPackets(pktsCustom);
  assert.equal(resCustom.flows.length, 1);
  assert.deepEqual(resCustom.frames.map((f) => `${f.dir}:${f.msg}`), ['c2s:1', 'c2s:5', 's2c:6', 's2c:302']);

  // 无 SYN 中途开录（故意把 clientPort 设得比 proxyPort 小，验证不依赖端口号大小也能靠消息号锁 c2s/s2c）
  const pktsMid = readPcapng(Buffer.concat([
    pcapngHeader(101),
    ...makeTcpFlowBlocks({
      clientPort: 12000, proxyPort: 55555, baseUs: 2_000_000,
      includeSyn: false, includeFin: false,
      c2sChunks: [makeFrame(376, [3])],
      s2cChunks: [makeFrame(302, make302(5, 1, 4)), makeFrame(306, [4, 0, 0, 5, 0, 0])],
    }),
  ]));
  const resMid = framesFromPackets(pktsMid);
  assert.deepEqual(resMid.flows, ['127.0.0.1:12000->127.0.0.1:55555']);
  assert.deepEqual(resMid.frames.map((f) => `${f.dir}:${f.msg}`), ['c2s:376', 's2c:302', 's2c:306']);
  console.log('PASS Test 3: custom binary header resync + SYN-less mid-join direction lock');
}

// ---------- Test 4: LiveSession 端到端持续监听两局（本地代理 127.0.0.1:1111）+ 代理告警诊断 ----------
(async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-proxy-session-'));
  try {
    let pcapPath = '';
    let mockStatus = { status: 'running', detail: 'ak-cap pid=1 (backend=etw, loopback=raw)', pcap: '', updatedAt: null, loopback: 'raw', localProxy: '127.0.0.1:1111' };
    const { LiveSession } = loadMocked('dist/live/session.js', {
      './capture': {
        findCapturer: () => ({ exe: 'ak-cap.exe', kind: 'builtin' }),
        npcapPresent: () => false,
        etwAvailable: () => true,
        normalizeCaptureBackend: (v) => (v === 'npcap' || v === 'etw' || v === 'auto' ? v : 'auto'),
        checkProcessElevated: async () => true,
        listInterfaces: async () => [{ index: 0, name: 'etw:all', desc: '全部网卡', ip: '192.168.1.3', virtual: false, recommended: true, backend: 'etw' }],
        LiveCapture: class {
          constructor(opts) {
            pcapPath = path.join(opts.dir, 'battle.pcapng');
            this.pcapFile = pcapPath;
            this.logFile = path.join(opts.dir, 'live-capture.log');
          }
          start() {
            fs.mkdirSync(path.dirname(this.pcapFile), { recursive: true });
            fs.writeFileSync(this.pcapFile, pcapngHeader(101));
          }
          status() { return { ...mockStatus, pcap: this.pcapFile }; }
          async waitRunning() { return this.status(); }
          async stop() { return { status: 'stopped', detail: 'ok', pcap: this.pcapFile, updatedAt: null }; }
        },
      },
      './windows': { listWindows: async () => [] },
      './video': { findFfmpeg: () => null },
    });

    const session = new LiveSession('', 'ak-cap.exe');
    const savedFiles = [];
    const prematchBatches = [];
    const statuses = [];
    session.on('saved', (ev) => savedFiles.push(ev.file));
    session.on('prematch', (ev) => prematchBatches.push(ev.frames));
    session.on('status', (st) => statuses.push(st));

    await session.start({
      continuous: true,
      recordVideo: false,
      lifecycle: { resultGraceMs: 120, closeAfterResultMs: 60, closeGraceMs: 200 },
      captureHealthIntervalMs: 100,
      dataDir: tmp,
      recordsDir: tmp,
      scriptDir: tmp,
    });

    // 1) 大厅阶段：TLS 噪声 + 房间服（c2s:5 / s2c:6 / s2c:802）均走 127.0.0.1:1111 -> 必须识别 Ban 位且绝不误开局
    fs.appendFileSync(pcapPath, Buffer.concat([
      ...makeTcpFlowBlocks({
        clientPort: 53001, proxyPort: 1111, baseUs: 1_000_000,
        c2sChunks: [Buffer.from([0x16, 0x03, 0x01, 0x00, 0x10, ...Array(16).fill(0x55)])],
        s2cChunks: [],
      }),
      ...makeTcpFlowBlocks({
        clientPort: 53002, proxyPort: 1111, baseUs: 1_200_000,
        c2sChunks: [makeFrame(5, Buffer.alloc(93, 1))],
        s2cChunks: [makeFrame(6, Buffer.alloc(14, 2)), makeFrame(802, make802BanPayload())],
      }),
    ]));
    await new Promise((r) => setTimeout(r, 380));
    assert.equal(prematchBatches.length, 1, '赛前应从本地代理房间流识别 Ban 位');
    assert.equal(session.current.phase, 'waiting', '房间服 c2s:5/s2c:6 绝不能误触发对局开局');

    // 2) 第 1 局开局 -> 结算（连接仍未断开并继续发残余心跳）
    fs.appendFileSync(pcapPath, Buffer.concat(
      makeTcpFlowBlocks({
        clientPort: 53003, proxyPort: 1111, baseUs: 3_000_000,
        includeFin: false,
        c2sChunks: [makeFrame(5, Buffer.alloc(104, 1)), makeFrame(376, [1])],
        s2cChunks: [makeFrame(6, Buffer.alloc(14, 2)), makeFrame(300, Buffer.alloc(32, 3)), makeFrame(302, make302(15, 7, 2))],
      }),
    ));
    for (let i = 0; i < 20 && savedFiles.length < 1; i++) await new Promise((r) => setTimeout(r, 100));
    assert.equal(savedFiles.length, 1, '第 1 局本地代理对局应自动保存');
    assert.equal(session.current.phase, 'waiting', '保存后应回到 waiting 等待第 2 局');

    // 结算画面旧连接残余心跳（同一 53003->1111，不带 SYN）不得误开第 2 局
    fs.appendFileSync(pcapPath, Buffer.concat([
      epb(4_000_000, ipv4TcpRaw('127.0.0.1', 53003, '127.0.0.1', 1111, 10200, 0x18, makeFrame(1, Buffer.alloc(12, 1)))),
      epb(4_005_000, ipv4TcpRaw('127.0.0.1', 1111, '127.0.0.1', 53003, 20200, 0x18, makeFrame(2, Buffer.alloc(12, 2)))),
    ]));
    await new Promise((r) => setTimeout(r, 350));
    assert.equal(session.current.phase, 'waiting', '上一局旧代理连接残余心跳不得误开第 2 局');

    // 3) 第 2 局新连接 53004->1111 正常开局并结算保存
    fs.appendFileSync(pcapPath, Buffer.concat(
      makeTcpFlowBlocks({
        clientPort: 53004, proxyPort: 1111, baseUs: 6_000_000,
        c2sChunks: [makeFrame(5, Buffer.alloc(104, 1))],
        s2cChunks: [makeFrame(6, Buffer.alloc(14, 2)), makeFrame(300, Buffer.alloc(32, 4)), makeFrame(302, make302(15, 7, 3))],
      }),
    ));
    for (let i = 0; i < 20 && savedFiles.length < 2; i++) await new Promise((r) => setTimeout(r, 100));
    assert.equal(savedFiles.length, 2, '第 2 局本地代理对局应自动保存');
    await session.stop();

    // 4) 告警场景 A：检测到本机代理但 loopback=off；告警场景 B：收到不透明加密二进制流
    mockStatus = { status: 'running', detail: 'ak-cap pid=2 (backend=etw, loopback=off)', pcap: '', updatedAt: null, loopback: 'off', localProxy: null };
    const sWarn = new LiveSession('', 'ak-cap.exe');
    const warnMsgs = [];
    sWarn.on('status', (st) => warnMsgs.push(st.message));
    await sWarn.start({ continuous: true, recordVideo: false, captureHealthIntervalMs: 50, dataDir: tmp, recordsDir: tmp, scriptDir: tmp });
    mockStatus = { ...mockStatus, localProxy: '127.0.0.1:1111' };
    await new Promise((r) => setTimeout(r, 350));
    assert(warnMsgs.some((m) => /回环抓包未就绪/.test(m)), `loopback=off 且检测到代理时应提示，实际：${warnMsgs.join(' | ')}`);
    await sWarn.stop();

    mockStatus = { status: 'running', detail: 'ak-cap pid=3 (backend=etw, loopback=raw)', pcap: '', updatedAt: null, loopback: 'raw', localProxy: '127.0.0.1:1111' };
    const sEnc = new LiveSession('', 'ak-cap.exe');
    const encMsgs = [];
    sEnc.on('status', (st) => encMsgs.push(st.message));
    await sEnc.start({ continuous: false, recordVideo: false, captureHealthIntervalMs: 50, dataDir: tmp, recordsDir: tmp, scriptDir: tmp });
    fs.appendFileSync(pcapPath, Buffer.concat(
      makeTcpFlowBlocks({
        clientPort: 54001, proxyPort: 1111, baseUs: 1_000_000,
        c2sChunks: [Buffer.alloc(2100, 0x7a)], // 非卫戍二进制流（如反作弊/SDK 长连接）
        s2cChunks: [],
      }),
    ));
    await new Promise((r) => setTimeout(r, 380));
    assert(!encMsgs.some((m) => /未识别到卫戍明文协议/.test(m)), `等待期非卫戍二进制流不应误弹黄条告警，实际：${encMsgs.join(' | ')}`);
    const stopSt = await sEnc.stop();
    assert.match(stopSt.message, /检测到本机代理（127\.0\.0\.1:1111），但未解出有效战斗帧/, `整局 0 帧收尾时应给出代理诊断提示，实际：${stopSt.message}`);

    console.log('PASS Test 4: LiveSession continuous 2-match local proxy lifecycle + loopback=off & quiet non-stronghold stream handling');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }

  // ---------- Test 5: 真实 ak-cap.exe 双接口（物理网卡 + NPF_Loopback 旁路）进程定向过滤验证 ----------
  const exe = path.join(root, 'bin', 'ak-cap.exe');
  if (!fs.existsSync(exe) || !npcapPresent()) {
    console.log('SKIP Test 5 (real ak-cap dual-capture check requires Npcap)');
    return;
  }
  const ifaces = await listInterfaces(true, exe, 'npcap');
  const phys = ifaces.find((i) => i.recommended && !i.virtual && !/loopback/i.test(`${i.name} ${i.desc}`));
  const hasLb = ifaces.some((i) => /loopback/i.test(`${i.name} ${i.desc}`));
  if (!phys || !hasLb) {
    console.log('SKIP Test 5 (no physical NIC + NPF_Loopback pair)');
    return;
  }

  const tmp5 = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-cap-dual-'));
  try {
    const pcap5 = path.join(tmp5, 'dual.pcapng');
    const stop5 = path.join(tmp5, 'live.stop');
    const status5 = path.join(tmp5, 'live-status.json');
    const log5 = path.join(tmp5, 'live-capture.log');

    const srv = net.createServer((sock) => {
      sock.once('data', (chunk) => {
        if (chunk[0] === 0x16 || chunk.subarray(0, 8).toString('ascii') === 'CONNECT ') {
          setTimeout(() => sock.end(), 30); // TLS / HTTPS CONNECT noise flow（保持 30ms 让回环读取完成）
          return;
        }
        sock.write(makeFrame(6, Buffer.alloc(14, 2)));
        sock.write(makeFrame(300, Buffer.alloc(64, 3)));
        sock.write(makeFrame(302, make302(15, 7, 1)));
        setTimeout(() => sock.end(), 50);
      });
    });
    await new Promise((r) => srv.listen(0, '127.0.0.1', r));
    const proxyPort = srv.address().port;

    const child = spawn(exe, [
      '-q',
      '-i', phys.name,
      '-f', 'tcp portrange 6000-6009 or tcp portrange 6100-6109',
      '--loopback', 'npcap',
      '--proxy-pid', String(process.pid),
      '-w', pcap5,
      '--stop-file', stop5,
      '--status-file', status5,
      '--log-file', log5,
      '--tag', 'dual-proxy-test',
    ], { stdio: ['ignore', 'pipe', 'pipe'] });

    const exited = new Promise((r) => child.on('exit', (code) => r(code)));
    for (let i = 0; i < 40; i++) {
      if (fs.existsSync(status5)) {
        const st = JSON.parse(fs.readFileSync(status5, 'utf8'));
        if (st.status === 'running' || st.status === 'error') break;
      }
      await new Promise((r) => setTimeout(r, 50));
    }
    if (!fs.existsSync(status5) || JSON.parse(fs.readFileSync(status5, 'utf8')).status !== 'running') {
      fs.writeFileSync(stop5, 'stop');
      await exited;
      srv.close();
      console.log('SKIP Test 5 (Npcap requires elevation on this host)');
      return;
    }

    // 1) 发一条 TLS 噪声流与一条 HTTPS CONNECT :443 隧道噪声流（均应被 ak-cap 快速丢弃）
    const tlsCli = net.createConnection({ host: '127.0.0.1', port: proxyPort }, () => {
      tlsCli.resume();
      tlsCli.write(Buffer.from([0x16, 0x03, 0x01, 0x00, 0x10, ...Array(16).fill(0xaa)]));
    });
    await new Promise((r) => tlsCli.on('close', r));

    const connectCli = net.createConnection({ host: '127.0.0.1', port: proxyPort }, () => {
      connectCli.resume();
      connectCli.write('CONNECT web.hycdn.cn:443 HTTP/1.1\r\nHost: web.hycdn.cn:443\r\n\r\n');
    });
    await new Promise((r) => connectCli.on('close', r));

    // 2) 发一条游戏战斗流（非 6100-6109 端口！靠 --proxy-pid + 回环旁路自动捕获）
    const gameCli = net.createConnection({ host: '127.0.0.1', port: proxyPort }, () => {
      gameCli.resume();
      gameCli.write(makeFrame(5, Buffer.alloc(96, 1)));
    });
    await new Promise((r) => gameCli.on('close', r));
    await new Promise((r) => setTimeout(r, 300));

    const runningSt = JSON.parse(fs.readFileSync(status5, 'utf8'));
    fs.writeFileSync(stop5, 'stop');
    const code = await exited;
    srv.close();

    assert.equal(code, 0);
    assert.equal(runningSt.loopback, 'npcap');
    assert.equal(runningSt.localProxy, `127.0.0.1:${proxyPort}`);
    const converted = framesFromPcapng(pcap5);
    assert.equal(converted.gaps, 0);
    assert(converted.frames.some((f) => f.dir === 'c2s' && f.msg === 5), '真实双路抓包应解出 c2s:5');
    assert(converted.frames.some((f) => f.dir === 's2c' && f.msg === 300), '真实双路抓包应解出 s2c:300');
    assert(converted.frames.some((f) => f.dir === 's2c' && f.msg === 302), '真实双路抓包应解出 s2c:302');
    const logText = fs.readFileSync(log5, 'utf8');
    assert.match(logText, /droppedNoise=2\b/, `应记录快速丢弃 2 条噪声流（TLS + CONNECT :443），实际日志：${logText}`);
    console.log(`PASS Test 5: real ak-cap dual-IDB capture (phys + NPF_Loopback, pid=${process.pid}, proxyPort=${proxyPort}, droppedNoise=2)`);
  } finally {
    fs.rmSync(tmp5, { recursive: true, force: true });
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
