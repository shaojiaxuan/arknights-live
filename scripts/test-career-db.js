// Run after npm run build. Uses a temp directory only; records/ is read, never written.
const assert = require('node:assert/strict');
const fs = require('node:fs'), os = require('node:os'), path = require('node:path');
const { CareerStore, localIndexVersion } = require('../dist/main/career-db');
const { SklandClient } = require('../dist/main/skland');
const { CareerIndex, listCareerRecords } = require('../dist/main/career-index');

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'career-db-'));
const rec = (id, ts, success, layer = 3) => ({
  id, date: '', ts, startTs: ts - 60000, endTs: ts, modeCode: 'SINGLE', modeLabel: '单人模拟', difficultyLabel: '规程',
  success, passRound: success ? 15 : 9, strategyId: 'band_x', initiator: '', strategyName: '复奏',
  bonds: [{ id: 'b1', name: '精准', layer, active: true }], topBondName: '精准', topBondLayer: layer,
});
const summary = (uid, seasonId, recent, fetchedAt) => ({
  fetchedAt, uid, nickName: '博士', seasonId, seasonName: '规程', totalGames: recent.length, wins: 0, winRate: 0,
  bestBondName: '', bestBondLayer: 0, recent, career: { platedCount: 1, totalBadges: 2, topTitles: [] },
});

try {
  // 1. 首次启用：接管旧 JSON 缓存后删除文件
  fs.writeFileSync(path.join(tmp, 'skland-garrison-cache.json'),
    JSON.stringify(summary('u1', 's1', [rec('a', 1000, true), rec('b', 2000, false)], '2026-12-01T00:00:00Z')));
  const file = path.join(tmp, 'x.jsonl');
  fs.writeFileSync(path.join(tmp, 'career-summary-v3.json'),
    JSON.stringify({ [file]: { sig: '1:2', item: { file, name: 'x' } } }));
  fs.writeFileSync(path.join(tmp, 'career-summary-v2.json'), '{}');
  let store = new CareerStore(tmp, { migrateFiles: true });
  for (const n of ['skland-garrison-cache.json', 'career-summary-v2.json', 'career-summary-v3.json'])
    assert.equal(fs.existsSync(path.join(tmp, n)), false, n);
  assert.deepEqual(store.localIndex(), {}, '旧引擎的摘要不沿用');
  store.putLocal([[file, { sig: '1:2', item: { file, name: 'x' } }]]);
  const { DatabaseSync } = require('node:sqlite');
  const raw = new DatabaseSync(store.file);
  raw.prepare('INSERT INTO local_index (file, sig, version, item) VALUES (?, ?, ?, ?)').run('old.jsonl', '1:1', localIndexVersion - 1, '{}');
  raw.close();
  assert.deepEqual(Object.keys(store.localIndex()), [file], '旧版本的行视为失效');
  let h = store.sklandHistory('u1');
  assert.deepEqual(h.recent.map((r) => r.id), ['b', 'a']);
  assert.equal(h.wins, 1);
  assert.equal(h.career.platedCount, 1);

  // 2. 再次同步：接口窗口滑动，旧战绩保留，新战绩累积，重复记录更新而不重复
  const added = store.saveSkland(summary('u1', 's1', [rec('b', 2000, true, 7), rec('c', 3000, true)], '2026-12-02T00:00:00Z'));
  assert.equal(added, 1);
  h = store.sklandHistory('u1');
  assert.deepEqual(h.recent.map((r) => r.id), ['c', 'b', 'a']);
  assert.equal(h.totalGames, 3);
  assert.equal(h.wins, 3);
  assert.equal(h.winRate, 100);
  assert.equal(h.bestBondLayer, 7);
  assert.equal(h.fetchedAt, '2026-12-02T00:00:00Z');

  // 3. 赛季与角色互相隔离；默认取最近一次同步的赛季
  store.saveSkland(summary('u1', 's2', [rec('d', 4000, false)], '2026-12-03T00:00:00Z'));
  store.saveSkland(summary('u2', 's1', [rec('e', 5000, true)], '2026-12-04T00:00:00Z'));
  assert.deepEqual(store.sklandHistory('u1').recent.map((r) => r.id), ['d']);
  assert.deepEqual(store.sklandHistory('u1', 's1').recent.map((r) => r.id), ['c', 'b', 'a']);
  assert.deepEqual(store.sklandHistory('u2').recent.map((r) => r.id), ['e']);
  assert.equal(store.sklandHistory('nobody'), null);

  // 4. 没有 id 的战绩用时间与策略去重
  const noId = { ...rec('', 6000, true), id: '' };
  assert.equal(store.saveSkland(summary('u3', 's1', [noId], 'x')), 1);
  assert.equal(store.saveSkland(summary('u3', 's1', [noId], 'y')), 0);

  // 5. 本地摘要：版本不符视为失效，删除的文件被清理
  const f2 = path.join(tmp, 'y.jsonl');
  store.putLocal([[f2, { sig: '3:4', item: { file: f2 } }]]);
  assert.deepEqual(Object.keys(store.localIndex()).sort(), [file, f2].sort());
  store.pruneLocal([f2]);
  assert.deepEqual(Object.keys(store.localIndex()), [f2]);
  store.close();

  // 6. 森空岛客户端：状态读累积历史；清除凭证保留历史，重新绑定后恢复
  fs.writeFileSync(path.join(tmp, 'skland-auth.json'), JSON.stringify({ cred: 'test-cred', uid: 'u1' }));
  store = new CareerStore(tmp);
  const client = new SklandClient(tmp, store);
  assert.deepEqual(client.getStatus().cached.recent.map((r) => r.id), ['d']);
  assert.equal(client.clearAuth().cached, null);
  fs.writeFileSync(path.join(tmp, 'skland-auth.json'), JSON.stringify({ cred: 'test-cred', uid: 'u1' }));
  assert.equal(client.getStatus().cached.recent.length, 1);
  store.close();
  console.log('PASS legacy cache takeover, accumulated history beyond the API window, season and role isolation, prune, keep history on clear');
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}

// 7. 统计线程：首次解析入库，第二次直接命中数据库
const records = path.resolve(__dirname, '..', 'records');
if (fs.existsSync(records) && listCareerRecords(records).length) {
  const cache = fs.mkdtempSync(path.join(os.tmpdir(), 'career-db-scan-'));
  (async () => {
    try {
      const root = path.resolve(__dirname, '..');
      const first = await new CareerIndex().scan(records, root, cache, () => {});
      const store = new CareerStore(cache);
      assert.equal(Object.keys(store.localIndex()).length, first.length);
      store.close();
      const started = Date.now();
      const second = await new CareerIndex().scan(records, root, cache, () => {});
      assert.deepEqual(second.map((r) => r.file).sort(), first.map((r) => r.file).sort());
      console.log(`PASS worker indexes ${first.length} record(s) into career.db, rescan from cache in ${Date.now() - started} ms`);
    } finally {
      fs.rmSync(cache, { recursive: true, force: true });
    }
  })().catch((err) => {
    console.error(err);
    process.exit(1);
  });
}
