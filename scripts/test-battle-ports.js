/** 战斗服多端口（6100-6109）回归：端口解析、FlowTracker、pcapng 离线转帧、提权参数与脚本语法。 */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');
const { EventEmitter } = require('node:events');
const { createRequire } = require('node:module');
const { spawnSync } = require('node:child_process');

const root = path.resolve(__dirname, '..');
const { DEFAULT_BATTLE_PORTS_SPEC, parseBattlePorts, formatBattlePorts, l3Of, tcpOf } = require('../dist/engine/net');
const { framesFromPcapng } = require('../dist/engine/convert');
const { FlowTracker } = require('../dist/live/flows');

// 1) 端口规格解析与压缩
assert.equal(DEFAULT_BATTLE_PORTS_SPEC, '6100-6109');
const def = parseBattlePorts();
assert.equal(def.size, 10);
assert(def.has(6100) && def.has(6101) && def.has(6109));
assert(!def.has(6000) && !def.has(6001) && !def.has(6110));
assert.deepEqual([...parseBattlePorts('6100,6101')].sort((a, b) => a - b), [6100, 6101]);
assert.deepEqual([...parseBattlePorts(6100)], [6100]);
assert.equal(formatBattlePorts('6101,6100,6105'), '6100-6101,6105');
assert.equal(formatBattlePorts(), '6100-6109');
assert.throws(() => parseBattlePorts(''));
assert.throws(() => parseBattlePorts('6105-6100'));
assert.throws(() => parseBattlePorts('abc'));
assert.throws(() => parseBattlePorts(0));

function makeFrame(msg, body) {
  const b = Buffer.from(body);
  const out = Buffer.alloc(8 + b.length);
  out.writeUInt32BE(b.length, 0);
  out.writeUInt32BE(msg, 4);
  b.copy(out, 8);
  return out;
}

// 2) FlowTracker 同时支持 6100 / 6101，且忽略房间服 6000 / 6001
const tracker = new FlowTracker();
const out = [];
tracker.push({ ts: 1, src: '203.0.113.10', sport: 6100, dst: '192.168.1.3', dport: 57030, seq: 100, flags: 0x18, payload: makeFrame(302, [4, 1, 2]) }, out);
tracker.push({ ts: 2, src: '192.168.1.3', sport: 57030, dst: '203.0.113.10', dport: 6100, seq: 200, flags: 0x18, payload: makeFrame(376, [1]) }, out);
tracker.push({ ts: 3, src: '203.0.113.10', sport: 6101, dst: '192.168.1.3', dport: 57031, seq: 300, flags: 0x18, payload: makeFrame(306, [4, 0, 0, 1]) }, out);
tracker.push({ ts: 4, src: '198.51.100.20', sport: 6000, dst: '192.168.1.3', dport: 54705, seq: 400, flags: 0x18, payload: makeFrame(101, [9]) }, out);
tracker.push({ ts: 5, src: '198.51.100.20', sport: 6001, dst: '192.168.1.3', dport: 54706, seq: 500, flags: 0x18, payload: makeFrame(102, [9]) }, out);
assert.deepEqual(
  out.map((f) => [f.dir, f.msg, [...f.data]]),
  [
    ['s2c', 302, [4, 1, 2]],
    ['c2s', 376, [1]],
    ['s2c', 306, [4, 0, 0, 1]],
  ],
);

// 3) 构造最小 pcapng（含 6100 双向流量 + 6000 房间服噪声），验证 framesFromPcapng 离线转帧与流归并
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
function ipv4TcpPayload(srcIp, sport, dstIp, dport, seq, flags, payload) {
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
function ipv4TcpPacket(srcIp, sport, dstIp, dport, seq, flags, payload) {
  const ip = ipv4TcpPayload(srcIp, sport, dstIp, dport, seq, flags, payload);
  const eth = Buffer.alloc(14 + ip.length);
  eth.writeUInt16BE(0x0800, 12);
  ip.copy(eth, 14);
  return eth;
}
function pppoeTcpPacket(srcIp, sport, dstIp, dport, seq, flags, payload, opts = {}) {
  const ip = ipv4TcpPayload(srcIp, sport, dstIp, dport, seq, flags, payload);
  const vlanTags = opts.vlanTags ?? [];
  const pppHdr = opts.compressedPpp ? Buffer.from([0x21]) : Buffer.from([0x00, opts.pppProtoLo ?? 0x21]);
  const pppoe = Buffer.alloc(6 + pppHdr.length + ip.length);
  pppoe[0] = opts.verType ?? 0x11;
  pppoe[1] = opts.code ?? 0x00;
  pppoe.writeUInt16BE(opts.sid ?? 0x0042, 2);
  pppoe.writeUInt16BE(pppHdr.length + ip.length, 4);
  pppHdr.copy(pppoe, 6);
  ip.copy(pppoe, 6 + pppHdr.length);
  const eth = Buffer.alloc(14 + vlanTags.length * 4 + pppoe.length);
  let off = 12;
  for (const tpid of vlanTags) {
    eth.writeUInt16BE(tpid, off);
    eth.writeUInt16BE(100, off + 2);
    off += 4;
  }
  eth.writeUInt16BE(0x8864, off);
  pppoe.copy(eth, off + 2);
  return eth;
}
function epb(tsUs, frame) {
  const body = Buffer.alloc(20 + frame.length);
  body.writeUInt32LE(0, 0);
  const hi = Math.floor(tsUs / 0x100000000);
  const lo = tsUs >>> 0;
  body.writeUInt32LE(hi, 4);
  body.writeUInt32LE(lo, 8);
  body.writeUInt32LE(frame.length, 12);
  body.writeUInt32LE(frame.length, 16);
  frame.copy(body, 20);
  return block(0x00000006, body);
}
const shbBody = Buffer.alloc(16);
shbBody.writeUInt32LE(0x1a2b3c4d, 0);
shbBody.writeUInt16LE(1, 4);
shbBody.writeBigInt64LE(-1n, 8);
const idbBody = Buffer.alloc(8);
idbBody.writeUInt16LE(1, 0);
idbBody.writeUInt32LE(65535, 4);

const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'arknights-ports-'));
const synthPcap = path.join(tempDir, 'port6100.pcapng');
const pcapBuf = Buffer.concat([
  block(0x0a0d0d0a, shbBody),
  block(0x00000001, idbBody),
  epb(1_000_000, ipv4TcpPacket('192.168.1.3', 57030, '203.0.113.10', 6100, 1000, 0x02, Buffer.alloc(0))),
  epb(1_005_000, ipv4TcpPacket('203.0.113.10', 6100, '192.168.1.3', 57030, 2000, 0x12, Buffer.alloc(0))),
  epb(1_010_000, ipv4TcpPacket('203.0.113.10', 6100, '192.168.1.3', 57030, 2001, 0x18, makeFrame(302, [4, 1, 1]))),
  epb(1_020_000, ipv4TcpPacket('192.168.1.3', 57030, '203.0.113.10', 6100, 1001, 0x18, makeFrame(376, [7]))),
  epb(1_030_000, ipv4TcpPacket('198.51.100.20', 6000, '192.168.1.3', 54705, 3001, 0x18, makeFrame(999, [1, 2]))),
]);
fs.writeFileSync(synthPcap, pcapBuf);

const converted = framesFromPcapng(synthPcap);
assert.deepEqual(converted.flows, ['192.168.1.3:57030->203.0.113.10:6100'], '6100 双向流归到同一个四元组且排除 6000');
assert.equal(converted.gaps, 0);
assert.deepEqual(
  converted.frames.map((f) => [f.dir, f.msg, [...f.data]]),
  [
    ['s2c', 302, [4, 1, 1]],
    ['c2s', 376, [7]],
  ],
);
assert.equal(framesFromPcapng(synthPcap, 6101).frames.length, 0, '显式只查 6101 时不含 6100 帧');

// 3b) PPPoE（0x8864）、VLAN/QinQ + PPPoE、压缩 PPP 协议号与 DLT_PPP（linktype=9）封装解析
const pppoePcap = path.join(tempDir, 'pppoe6101.pcapng');
const pppoeBuf = Buffer.concat([
  block(0x0a0d0d0a, shbBody),
  block(0x00000001, idbBody),
  epb(2_000_000, pppoeTcpPacket('10.30.112.101', 51234, '203.0.113.10', 6101, 100, 0x02, Buffer.alloc(0))),
  epb(2_005_000, pppoeTcpPacket('203.0.113.10', 6101, '10.30.112.101', 51234, 200, 0x12, Buffer.alloc(0), { vlanTags: [0x8100] })),
  epb(2_010_000, pppoeTcpPacket('203.0.113.10', 6101, '10.30.112.101', 51234, 201, 0x18, makeFrame(302, [4, 2, 3]), { vlanTags: [0x88a8, 0x8100] })),
  epb(2_020_000, pppoeTcpPacket('10.30.112.101', 51234, '203.0.113.10', 6101, 101, 0x18, makeFrame(376, [9]), { compressedPpp: true })),
]);
fs.writeFileSync(pppoePcap, pppoeBuf);
const pppoeConverted = framesFromPcapng(pppoePcap);
assert.deepEqual(pppoeConverted.flows, ['10.30.112.101:51234->203.0.113.10:6101'], 'PPPoE 拨号双向流应正常解包归并');
assert.deepEqual(
  pppoeConverted.frames.map((f) => [f.dir, f.msg, [...f.data]]),
  [
    ['s2c', 302, [4, 2, 3]],
    ['c2s', 376, [9]],
  ],
);
assert.equal(
  l3Of(1, pppoeTcpPacket('10.30.112.101', 51234, '203.0.113.10', 6101, 1, 0x18, Buffer.alloc(0), { pppProtoLo: 0x57 })),
  null,
  'PPPoE 非 IPv4 负载（如 IPv6 0x0057）应返回 null',
);
assert.equal(
  l3Of(1, pppoeTcpPacket('10.30.112.101', 51234, '203.0.113.10', 6101, 1, 0x18, Buffer.alloc(0), { code: 0xa7 })),
  null,
  'PPPoE 非 Session 报文（code!=0x00）应返回 null',
);
const rawIpForPpp = ipv4TcpPayload('10.30.112.101', 51234, '203.0.113.10', 6101, 500, 0x18, makeFrame(300, [1]));
for (const hdr of [Buffer.from([0xff, 0x03, 0x00, 0x21]), Buffer.from([0x00, 0x21]), Buffer.from([0x21])]) {
  const seg = tcpOf(l3Of(9, Buffer.concat([hdr, rawIpForPpp])));
  assert(seg && seg.dport === 6101 && seg.src === '10.30.112.101', `DLT_PPP 帧头 ${hdr.toString('hex')} 应解出 TCP 6101`);
}
assert.equal(l3Of(9, Buffer.concat([Buffer.from([0xff, 0x03, 0x00, 0x57]), rawIpForPpp])), null);

// 4) 提权脚本参数默认传 -Ports "6100-6109"
function load(relative, mocks) {
  const file = path.join(root, relative);
  const local = createRequire(file);
  const module = { exports: {} };
  const wrapper = vm.runInNewContext('(function(require,module,exports,__dirname){' + fs.readFileSync(file, 'utf8') + '\n})', {
    console, Buffer, process, setTimeout, clearTimeout, setInterval: () => 1, clearInterval() {},
  });
  wrapper((name) => (Object.hasOwn(mocks, name) ? mocks[name] : local(name)), module, module.exports, path.dirname(file));
  return module.exports;
}
const launches = [];
const { LiveCapture } = load('dist/live/capture.js', {
  'node:child_process': { spawn: (...args) => { launches.push(args); return new EventEmitter(); } },
});
assert.throws(
  () => new LiveCapture({ dir: tempDir, tag: 'mock-missing', ifIndex: 4, scriptPath: path.join(tempDir, 'nonexistent.ps1') }).start(),
  /缺少内置抓包组件/,
  '缺失 ak-cap.exe 且兜底脚本不存在时应立刻报错，而非白等提权超时',
);
new LiveCapture({ dir: tempDir, tag: 'mock', ifIndex: 4, scriptPath: path.join(root, 'scripts', 'live-capture.ps1') }).start();
const cmd = launches.at(-1)[1].at(-1);
assert(cmd.includes('\'"-Ports"\',\'"6100-6109"\''), `默认应传 6100-6109 且单引号包双引号，实际：${cmd}`);

// 5) PowerShell 脚本语法检查（仅 Windows，不实际运行抓包）
if (process.platform === 'win32') {
  const psCheck = spawnSync(
    'powershell.exe',
    [
      '-NoProfile',
      '-Command',
      `$err=$null; [void][System.Management.Automation.Language.Parser]::ParseFile('${path.join(root, 'scripts', 'live-capture.ps1').replace(/'/g, "''")}',[ref]$null,[ref]$err); if($err.Count){$err | ForEach-Object{$_.Message}; exit 1}`,
    ],
    { encoding: 'utf8', windowsHide: true },
  );
  assert.equal(psCheck.status, 0, `live-capture.ps1 语法错误：${psCheck.stdout} ${psCheck.stderr}`);
}

fs.rmSync(tempDir, { recursive: true, force: true });
console.log('PASS battle multi-port parsing, FlowTracker 6100/6101 (ignoring 6000/6001), pcapng conversion, LiveCapture default args, and live-capture.ps1 syntax');
