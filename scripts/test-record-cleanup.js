/**
 * 完全删除（含原始抓包与录像）单元测试：
 * 1. 单局录包：同时清除 .jsonl、markers/、散落同名录像、live/<stamp>/（含 battle.pcapng 与 match.mp4）
 * 2. 连续多局共用同一 battle.pcapng：
 *    - 先删第 1 局时，删除第 1 局 .jsonl + 录像 + session.json，保留被第 2 局共用的 battle.pcapng
 *    - 再删第 2 局（最后一局）时，清除第 2 局及残留的共享抓包目录，零孤儿文件
 * 3. 收藏保护：计划和执行分别校验收藏，同秒目录、连续监听及跨目录媒体均受保护
 * 4. 路径越界保护：伪造指向 recordsDir 外部的 captureDir 绝不会被加入删除计划
 */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const { collectRecordCleanupPlan, executeRecordFullDelete } = require('../dist/main/record-cleanup');

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-cleanup-test-'));
const recordsDir = path.join(tmp, 'records');
const outsideFile = path.join(tmp, 'precious-outside.txt');
fs.mkdirSync(path.join(recordsDir, 'live'), { recursive: true });
fs.mkdirSync(path.join(recordsDir, 'markers'), { recursive: true });
fs.mkdirSync(path.join(recordsDir, 'videos'), { recursive: true });
fs.writeFileSync(outsideFile, 'DO NOT DELETE');

// 1) 单局完整清理（含散落录像、打点与 live/<stamp>/）
{
  const name = '2026-12-12_22-47-41_歌利亚_通关.jsonl';
  const rec = path.join(recordsDir, name);
  const marker = path.join(recordsDir, 'markers', name);
  const looseVid = path.join(recordsDir, 'videos', '2026-12-12_22-47-41_歌利亚_通关.mp4');
  const liveDir = path.join(recordsDir, 'live', '2026-12-12_22-47-41');
  fs.mkdirSync(liveDir, { recursive: true });
  fs.writeFileSync(rec, 'jsonl-data');
  fs.writeFileSync(marker, 'marker-data');
  fs.writeFileSync(looseVid, 'loose-video');
  fs.writeFileSync(path.join(liveDir, 'battle.pcapng'), Buffer.alloc(4096));
  fs.writeFileSync(path.join(liveDir, 'match.mp4'), Buffer.alloc(8192));
  fs.writeFileSync(
    path.join(liveDir, 'session.json'),
    JSON.stringify({ recordFile: name, sessionStamp: '2026-12-12_22-47-41', captureDir: liveDir }),
  );

  const plan = collectRecordCleanupPlan(rec, recordsDir, []);
  assert.equal(plan.preservedSharedPcaps.length, 0);
  assert(plan.targets.some((t) => t.path === path.resolve(rec)));
  assert(plan.targets.some((t) => t.path === path.resolve(marker)));
  assert(plan.targets.some((t) => t.path === path.resolve(looseVid)));
  assert(plan.targets.some((t) => t.path === path.resolve(liveDir) && t.isDir));
  assert(plan.totalBytes > 12000);

  const favorite = process.platform === 'win32' ? name.toUpperCase() : name;
  const blocked = collectRecordCleanupPlan(rec, recordsDir, [favorite]);
  assert.deepEqual(blocked.targets, []);
  assert.equal(blocked.totalBytes, 0);
  assert.deepEqual(executeRecordFullDelete(plan, [favorite]), { deletedCount: 0, freedBytes: 0 });
  for (const t of plan.targets) assert(fs.existsSync(t.path), '确认框打开后收藏须立即保护整局');
  assert.equal(executeRecordFullDelete(blocked, []).deletedCount, 0, '取消收藏不能扩大已确认范围');

  executeRecordFullDelete(plan, []);
  assert.equal(fs.existsSync(rec), false);
  assert.equal(fs.existsSync(marker), false);
  assert.equal(fs.existsSync(looseVid), false);
  assert.equal(fs.existsSync(liveDir), false);
  console.log('PASS single-match full delete removes jsonl + markers + loose video + live dir');
}

// 2) 连续多局共享 battle.pcapng（先删第 1 局保留 pcap，再删第 2 局彻底清空）
{
  const n1 = '2026-12-12_21-31-23_歌利亚_R3止步.jsonl';
  const n2 = '2026-12-12_21-43-24_百炼嘉维尔_通关.jsonl';
  const r1 = path.join(recordsDir, n1);
  const r2 = path.join(recordsDir, n2);
  const d1 = path.join(recordsDir, 'live', '2026-12-12_21-31-23');
  const d2 = path.join(recordsDir, 'live', '2026-12-12_21-43-24');
  fs.mkdirSync(d1, { recursive: true });
  fs.mkdirSync(d2, { recursive: true });
  fs.writeFileSync(r1, 'match1');
  fs.writeFileSync(r2, 'match2');
  fs.writeFileSync(path.join(d1, 'battle.pcapng'), Buffer.alloc(10000));
  fs.writeFileSync(path.join(d1, 'match.mp4'), Buffer.alloc(2000));
  fs.writeFileSync(
    path.join(d1, 'session.json'),
    JSON.stringify({ recordFile: n1, sessionStamp: '2026-12-12_21-31-23', captureDir: d1 }),
  );
  fs.writeFileSync(path.join(d2, 'match.mp4'), Buffer.alloc(3000));
  fs.writeFileSync(
    path.join(d2, 'session.json'),
    JSON.stringify({ recordFile: n2, sessionStamp: '2026-12-12_21-31-23', captureDir: d1 }),
  );

  // 删除第 1 局：保留共享 battle.pcapng，但删除第 1 局 .jsonl、match.mp4、session.json
  const p1 = collectRecordCleanupPlan(r1, recordsDir, []);
  assert.equal(p1.preservedSharedPcaps.length, 1);
  const protectedPlan = collectRecordCleanupPlan(r1, recordsDir, [n2]);
  assert.deepEqual(protectedPlan.targets.map(t => t.path), [r1], '收藏的连续对局保护共享目录下的文件');
  assert.equal(protectedPlan.preservedSharedPcaps.length, 1);
  executeRecordFullDelete(p1, []);
  assert.equal(fs.existsSync(r1), false);
  assert.equal(fs.existsSync(path.join(d1, 'match.mp4')), false);
  assert.equal(fs.existsSync(path.join(d1, 'session.json')), false);
  assert.equal(fs.existsSync(path.join(d1, 'battle.pcapng')), true, '第 2 局仍存在时必须保留共享 battle.pcapng');
  assert.equal(fs.existsSync(r2), true);

  // 再删第 2 局：无其他存活对局共用，自动连同残留 d1（battle.pcapng）一并删除
  const p2 = collectRecordCleanupPlan(r2, recordsDir, []);
  assert.equal(p2.preservedSharedPcaps.length, 0);
  executeRecordFullDelete(p2, []);
  assert.equal(fs.existsSync(r2), false);
  assert.equal(fs.existsSync(d2), false);
  assert.equal(fs.existsSync(d1), false, '最后一局删除后应清理共享的原始抓包目录');
  console.log('PASS continuous multi-match shared pcap preserved until last match deleted');
}

// 3) 路径越界防护（恶意 session.json captureDir 指向外部）
{
  const n3 = '2026-12-13_10-00-00_越界测试.jsonl';
  const r3 = path.join(recordsDir, n3);
  const d3 = path.join(recordsDir, 'live', '2026-12-13_10-00-00');
  fs.mkdirSync(d3, { recursive: true });
  fs.writeFileSync(r3, 'match3');
  fs.writeFileSync(
    path.join(d3, 'session.json'),
    JSON.stringify({ recordFile: n3, captureDir: tmp, video: { file: outsideFile } }),
  );

  const p3 = collectRecordCleanupPlan(r3, recordsDir, []);
  executeRecordFullDelete(p3, []);
  assert.equal(fs.existsSync(outsideFile), true, '绝不能删除 recordsDir 之外的任何文件');
  assert.equal(fs.existsSync(r3), false);
  assert.equal(fs.existsSync(d3), false);
  console.log('PASS path-escape protection keeps external files untouched');
}

// 4) 收藏写入和媒体关联发生在确认期间。目录名与收藏文件名不同，只能通过 session.json 解析。
{
  const first = '2026-12-15_11-00-00_首局.jsonl';
  const favorite = '2026-12-15_11-01-00_收藏.jsonl';
  const file = path.join(recordsDir, first);
  const shared = path.join(recordsDir, 'live', '2026-12-15_11-00-00');
  const folder = path.join(recordsDir, 'live', 'renamed');
  const video = path.join(recordsDir, 'videos', first.replace('.jsonl', '.avi'));
  const pcap = path.join(shared, 'battle.pcapng');
  fs.mkdirSync(shared);
  fs.mkdirSync(folder);
  fs.writeFileSync(file, 'first');
  fs.writeFileSync(path.join(recordsDir, favorite), 'favorite');
  fs.writeFileSync(video, 'shared video');
  fs.writeFileSync(pcap, 'shared pcap');
  fs.writeFileSync(path.join(shared, 'match.mp4'), 'shared media');
  fs.writeFileSync(path.join(shared, 'session.json'), JSON.stringify({ recordFile: first }));
  const before = collectRecordCleanupPlan(file, recordsDir, []);
  assert(before.targets.some(t => t.isDir && t.path === shared));
  assert(before.targets.some(t => t.path === video));
  fs.writeFileSync(path.join(folder, 'session.json'), JSON.stringify({
    recordFile: favorite, captureDir: shared, video: { file: video },
  }));
  const after = collectRecordCleanupPlan(file, recordsDir, [favorite]);
  assert.deepEqual(after.targets.map(t => t.path), [file]);
  assert.deepEqual(executeRecordFullDelete(before, [favorite]), { deletedCount: 1, freedBytes: 5 });
  assert(!fs.existsSync(file));
  assert.equal(fs.readFileSync(video, 'utf8'), 'shared video');
  assert.equal(fs.readFileSync(pcap, 'utf8'), 'shared pcap');
  assert(fs.existsSync(path.join(shared, 'match.mp4')));
  assert(fs.existsSync(path.join(shared, 'session.json')));
  assert(fs.existsSync(path.join(recordsDir, favorite)));
  console.log('PASS favorite added after planning protects shared capture folder and loose video');
}

// 5) 同秒录包回退到旧目录查找视频。即使 session.json 损坏且收藏文件暂时不在，也不能误删。
{
  const stamp = '2026-12-16_09-00-00';
  const file = path.join(recordsDir, stamp + '_其他.jsonl');
  const favorite = stamp + '_2_收藏.jsonl';
  const dir = path.join(recordsDir, 'live', stamp);
  fs.mkdirSync(dir);
  fs.writeFileSync(file, 'other');
  fs.writeFileSync(path.join(dir, 'match.mp4'), 'shared');
  fs.writeFileSync(path.join(dir, 'session.json'), '{');
  const plan = collectRecordCleanupPlan(file, recordsDir, [favorite]);
  assert.deepEqual(plan.targets.map(t => t.path), [file]);
  executeRecordFullDelete(plan, [favorite]);
  assert(fs.existsSync(path.join(dir, 'match.mp4')));
  assert(!fs.existsSync(file));
  console.log('PASS favorite protects fallback video even without usable session metadata');
}

// 6) 根目录允许链接，子目录不允许。计划确认期间的链接替换也不能借道删除收藏或外部文件。
{
  const physical = path.join(tmp, 'physical');
  const linked = path.join(tmp, 'linked');
  const outside = path.join(tmp, 'outside');
  const media = path.join(physical, 'live', '2026-12-17_12-00-00');
  const linkDir = (from, to) => fs.symlinkSync(from, to, process.platform === 'win32' ? 'junction' : 'dir');
  const stamp = '2026-12-17_11-00-00';
  const name = stamp + '_普通.jsonl';
  const video = name.replace('.jsonl', '.mp4');
  const favorite = '2026-12-17_12-00-00_收藏.jsonl';
  fs.mkdirSync(media, { recursive: true });
  fs.mkdirSync(outside);
  linkDir(physical, linked);
  const file = path.join(linked, name);
  fs.writeFileSync(file, 'ordinary');
  fs.writeFileSync(path.join(physical, favorite), 'star');
  const entries = [['markers', name], ['videos', video], ['live', stamp]];
  for (const [folder, leaf] of entries) {
    const parent = path.join(physical, folder);
    fs.mkdirSync(parent, { recursive: true });
    if (folder === 'live') fs.mkdirSync(path.join(parent, leaf));
    else fs.writeFileSync(path.join(parent, leaf), 'old');
  }
  const original = collectRecordCleanupPlan(file, linked, [favorite]);
  assert.equal(original.targets.length, 4, '根目录软链允许清理正常关联文件');
  fs.writeFileSync(path.join(media, 'session.json'), JSON.stringify({
    recordFile: favorite, video: { file: path.join(physical, 'videos', video) },
  }));
  const oldPaths = collectRecordCleanupPlan(file, linked, [favorite]);
  assert(!oldPaths.targets.some(t => t.path === path.join(linked, 'videos', video)), '真实目录的媒体引用也能保护');
  fs.writeFileSync(path.join(outside, name), 'outside');
  fs.writeFileSync(path.join(media, video), 'inside favorite');
  fs.mkdirSync(path.join(outside, stamp));
  fs.writeFileSync(path.join(outside, stamp, 'match.mp4'), 'outside movie');
  fs.renameSync(media, path.join(physical, 'saved'));
  for (const [folder] of entries) {
    const parent = path.join(physical, folder);
    fs.renameSync(parent, parent + '-old');
    linkDir(folder === 'videos' ? path.join(physical, 'saved') : outside, parent);
  }
  const guarded = collectRecordCleanupPlan(file, linked, [favorite]);
  assert.deepEqual(guarded.targets.map(t => t.path), [file]);
  assert.equal(executeRecordFullDelete(original, [favorite]).deletedCount, 1);
  assert.equal(fs.readFileSync(path.join(outside, name), 'utf8'), 'outside');
  assert.equal(fs.readFileSync(path.join(physical, 'saved', video), 'utf8'), 'inside favorite');
  assert.equal(fs.readFileSync(path.join(outside, stamp, 'match.mp4'), 'utf8'), 'outside movie');
  assert(!fs.existsSync(file));
  console.log('PASS real-path protection rejects redirected media parents while allowing linked records root');
}

{
  const file = path.join(recordsDir, 'changed.jsonl');
  const video = path.join(recordsDir, 'changed.mp4');
  fs.writeFileSync(file, '');
  fs.writeFileSync(video, '');
  const plan = collectRecordCleanupPlan(file, recordsDir, []);
  fs.unlinkSync(video);
  fs.mkdirSync(video);
  fs.writeFileSync(path.join(video, 'keep'), 'keep');
  executeRecordFullDelete(plan, []);
  assert(fs.existsSync(path.join(video, 'keep')));
}
fs.rmSync(tmp, { recursive: true, force: true });
