// REQ-035。重放迁移后的公开录包，旧目录仍然存在，所有关联读取和清理必须局限于新目录。
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { resolveFixtureRecord } = require('./record-helper');
const { loadChessData } = require('../dist/engine/chess');
const { readRecord } = require('../dist/engine/record');
const { buildMatchReview } = require('../dist/engine/review');
const { findCompanionVideo, sessionMedia } = require('../dist/engine/record-media');
const { collectRecordCleanupPlan, executeRecordFullDelete } = require('../dist/main/record-cleanup');
const { migrateLocalData } = require('../dist/main/data-migration');
const { SklandClient } = require('../dist/main/skland');

const tmp = fs.mkdtempSync(path.join(__dirname, '../dist/test-relocated-'));
try {
  const userData = path.join(tmp, '用户');
  const old = path.join(tmp, '旧目录', 'records');
  const target = path.join(tmp, '新目录');
  const root = path.join(target, 'records');
  const first = '2026-12-01_15-00-00', second = '2026-12-01_15-35-00_2';
  const names = [first + '_首局.jsonl', second + '_次局.jsonl'];
  const live = (dir, stamp, file) => path.join(dir, 'live', stamp, file);
  const video = dir => path.join(dir, 'videos', first + '_首局.mp4');
  for (const dir of [userData, target, path.join(old, 'videos'), live(old, first, ''), live(old, second, '')])
    fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(old, names[0]), 'first');
  fs.copyFileSync(resolveFixtureRecord('fixture-v3_1-multi-early-stop.jsonl'), path.join(old, names[1]));
  fs.writeFileSync(live(old, first, 'battle.pcapng'), 'pcap');
  fs.writeFileSync(live(old, first, 'session.json'), JSON.stringify({ recordFile: names[0], captureDir: live(old, first, '') }));
  const session = JSON.stringify({
    recordFile: 'D:\\data\\records\\' + names[1],
    captureDir: 'D:\\data\\records\\live\\' + first,
    video: { file: video(old) },
  });
  fs.writeFileSync(live(old, second, 'session.json'), session);
  fs.writeFileSync(video(old), 'movie');
  fs.writeFileSync(video(old) + '.frames.jsonl', '{"i":0,"at":1000}\n');
  migrateLocalData({ recordsDir: old, careerDir: userData }, target);

  const one = path.join(root, names[0]), two = path.join(root, names[1]);
  const review = buildMatchReview(readRecord(two), loadChessData(path.join(__dirname, '..')));
  assert.equal(review.meta.file, two);
  assert.ok(review.rounds.length > 0);
  assert.equal(review.meta.videoFile, video(root));
  assert.ok(fs.existsSync(review.meta.videoFile + '.frames.jsonl'));
  assert.equal(fs.readFileSync(live(root, second, 'session.json'), 'utf8'), session);
  const ordinary = collectRecordCleanupPlan(one, root, []);
  assert.ok(!ordinary.targets.some(t => t.path === video(root)), '另一局仍在引用的录像不依赖收藏保护');
  const plan = collectRecordCleanupPlan(one, root, [names[1]]);
  assert.deepEqual(plan.targets.map(t => t.path), [one]);
  assert.equal(plan.preservedSharedPcaps.length, 1);
  executeRecordFullDelete(plan, [names[1]]);
  assert.equal(findCompanionVideo(two), video(root));
  assert.ok(fs.existsSync(live(root, first, 'battle.pcapng')));
  fs.unlinkSync(video(root));
  assert.equal(findCompanionVideo(two), null, '原路径仍有录像也不能越界读取');
  fs.writeFileSync(live(root, second, 'match.avi'), 'new movie');
  assert.equal(findCompanionVideo(two), live(root, second, 'match.avi'));
  executeRecordFullDelete(collectRecordCleanupPlan(two, root, []), []);
  assert(!fs.existsSync(live(root, first, 'battle.pcapng')));
  assert.equal(fs.readFileSync(live(old, first, 'battle.pcapng'), 'utf8'), 'pcap');
  assert.equal(fs.readFileSync(video(old), 'utf8'), 'movie');
  assert.ok(fs.existsSync(path.join(old, names[0])));

  const unsafe = sessionMedia(root, root, { captureDir: '../live/' + first, video: { file: '../videos/x.avi' } });
  assert.equal(unsafe.captureDir, null);
  assert.equal(unsafe.videoFile, null);
  const byPcap = sessionMedia(root, root, { capture: { pcap: live(old, first, 'battle.pcapng') } });
  assert.equal(byPcap.captureDir, path.join(root, 'live', first));
  fs.writeFileSync(live(old, second, 'match.avi'), 'redirect');
  fs.renameSync(path.join(root, 'live'), path.join(root, 'archive'));
  fs.symlinkSync(path.join(old, 'live'), path.join(root, 'live'), process.platform === 'win32' ? 'junction' : 'dir');
  assert.equal(findCompanionVideo(two), null, '子目录软链不能把回放指向旧盘');

  // 数据目录仅保存战绩，始终从用户配置目录读取账号凭证。
  const auth = path.join(userData, 'skland-auth.json');
  fs.writeFileSync(auth, JSON.stringify({ cred: 'fake', uid: '1' }));
  const client = new SklandClient(userData, undefined, target);
  client.writeCache({ uid: '1', recent: [], seasonId: 'new' });
  assert.equal(client.getStatus().cached.seasonId, 'new');
  assert.equal(new SklandClient(userData).getStatus().cached, null);
  assert(!fs.existsSync(path.join(target, 'skland-auth.json')));
  console.log('PASS 迁移后复盘、历史绝对路径映射、共享录像和抓包保护、森空岛缓存隔离');
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}
