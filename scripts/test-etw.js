const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { execFileSync, spawnSync } = require('node:child_process');
const { readPcapng } = require('../dist/engine/pcapng');
const { l3Of, tcpOf } = require('../dist/engine/net');
const { FlowTracker } = require('../dist/live/flows');
const { BattleLifecycleDetector } = require('../dist/live/lifecycle');

if (process.platform !== 'win32') {
  console.log('SKIP Windows ETW fixture on other platforms');
  process.exit(0);
}
const source = path.join(__dirname, 'test-etw.c');
const tmp = fs.mkdtempSync(path.resolve(__dirname, '../bin/etw-test-'));
const exe = path.join(tmp, 'etw-test.exe');
const opts = { cwd: tmp, stdio: 'inherit', windowsHide: true };
const has = cmd => spawnSync('where.exe', [cmd], { windowsHide: true }).status === 0;
try {
  if (process.env.AK_CC || has('gcc')) {
    execFileSync(process.env.AK_CC || 'gcc', ['-std=c11', '-O2', '-static', source, '-o', exe,
      '-liphlpapi', '-lws2_32', '-lshell32', '-luser32', '-ladvapi32'], opts);
  } else {
    execFileSync('cl', ['/nologo', '/std:c11', '/utf-8', '/MT', source, '/Fe:' + exe,
      'iphlpapi.lib', 'ws2_32.lib', 'shell32.lib', 'user32.lib', 'advapi32.lib'], opts);
  }
  execFileSync(exe, [], opts);
  const packets = readPcapng(fs.readFileSync(path.join(tmp, 'test.pcapng')));
  const decoded = packets.map(p => ({ ts: p.ts, ...tcpOf(l3Of(p.linktype, p.data)) }));
  assert.deepEqual(decoded.map(p => p.dport), [6000, 6000, 6000, 6000, 6100, 6100, 6100, 6100, 0xc101]);
  assert(packets.slice(0, -2).every(p => p.data.length === 40));
  const tracker = new FlowTracker(), lifecycle = new BattleLifecycleDetector();
  const frames = [], flowEvents = [];
  for (const packet of decoded.slice(-3)) tracker.push(packet, frames, flowEvents);
  assert.deepEqual(frames.map(f => [f.dir, f.msg]), [['c2s', 5], ['s2c', 6]]);
  assert.equal(lifecycle.phase, 'waiting');
  const actions = lifecycle.ingest({ frames, flowEvents, hadBattleTraffic: true, activeFlowCount: 1, now: 220 });
  assert.equal(actions[0].type, 'start');
  assert.equal(lifecycle.phase, 'playing');
  const status = JSON.parse(fs.readFileSync(path.join(tmp, 'status.json'), 'utf8'));
  assert.match(status.etwStats, /wifi=\d+ .*ipv6=1 .*portMatched=11 crossMediaDuplicates=2 written=9/);
  assert.match(status.etwStats, /receive\{events=2 wifi=2 wifiIP=1 protected=1 .*portMatched=1\}/);
  assert(fs.readFileSync(path.join(tmp, 'capture.log'), 'utf8').includes(status.etwStats));
  console.log('PASS ETW Native802.11, QoS, address 4, HT, filtering, deduplication, pcapng and statistics');
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}
