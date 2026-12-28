// REQ-034。直接构造旧版数据库，覆盖迁移、重建、移动、并发连接与脏数据。
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
const modulePath = require.resolve('../dist/main/career-db');
const { CareerStore, careerDbName, localIndexVersion } = require(modulePath);
const root = fs.mkdtempSync(path.join(__dirname, '../dist/favorite-db-'));
const folder = path.join(root, 'old');
const moved = path.join(root, 'new');
const name = "2026-12-26_13-00-00_博士's_🛡.jsonl";
const db = (file, fn) => {
  const conn = new DatabaseSync(file);
  try { fn(conn); } finally { conn.close(); }
};

try {
  fs.mkdirSync(folder);
  db(path.join(folder, careerDbName), conn => {
    conn.exec(`
      CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
      INSERT INTO meta VALUES ('schema', '1');
      CREATE TABLE local_index (file TEXT PRIMARY KEY, sig TEXT NOT NULL, version INTEGER NOT NULL, item TEXT NOT NULL);
      INSERT INTO local_index VALUES ('old.jsonl', '1:2', ${localIndexVersion}, '{"round":14}');
    `);
  });

  const store = new CareerStore(folder, { migrateFiles: true });
  try {
    assert.deepEqual(store.listFavorites(), []);
    assert.equal(store.localIndex()['old.jsonl'].item.round, 14);
    assert.equal(store.isFavorite(name), false);
    assert.equal(store.setFavorite(name, true), true);
    assert.equal(store.setFavorite(name, true), true);
    assert.equal(store.isFavorite(name), true);
    for (const bad of [null, 1, {}, '..', '.jsonl', 'x.txt', 'x.jsonl ', 'x\0.jsonl', 'x\r.jsonl',
      '../x.jsonl', 'C:\\x.jsonl', 'd:x.jsonl', '/x.jsonl', '\\\\host\\x.jsonl', 'x.jsonl:ads.jsonl',
      'child\\x.jsonl', 'child/x.jsonl', 'CON.jsonl', 'com2.bak.jsonl', 'LPT1.jsonl', 'x\ud800.jsonl']) {
      assert.throws(() => store.setFavorite(bad, true), /无效/);
      assert.equal(store.isFavorite(bad), false);
    }
    assert.throws(() => store.setFavorite(name, 'false'), /无效/);
    const worker = new CareerStore(folder);
    try {
      assert.equal(worker.isFavorite(name), true);
      worker.pruneLocal([]);
      worker.putLocal([[path.join(folder, name), { sig: '1:3', item: { round: 15 } }]]);
      worker.clearLocal();
      assert.deepEqual(store.localIndex(), {});
      assert.deepEqual(store.listFavorites(), [name]);
    } finally {
      worker.close();
    }
  } finally {
    store.close();
  }

  fs.renameSync(folder, moved);
  db(path.join(moved, careerDbName), conn => {
    assert.equal(conn.prepare("SELECT value FROM meta WHERE key = 'schema'").get().value, '2');
    conn.exec(`
      INSERT INTO record_favorites VALUES ('../x.jsonl', '../x.jsonl');
      INSERT INTO record_favorites VALUES ('wrong-key.jsonl', 'some-name.jsonl');
      UPDATE meta SET value = '9' WHERE key = 'schema';
    `);
  });
  const reopened = new CareerStore(moved);
  try {
    assert.deepEqual(reopened.listFavorites(), [name]);
    assert.ok(reopened.listFavorites(true).includes('wrong-key.jsonl'));
    assert.equal(reopened.isFavorite(name), true);
    assert.equal(reopened.isFavorite('wrong-key.jsonl'), true, '脏行不能解除原主键的删除保护');
    reopened.setFavorite('wrong-key.jsonl', true);
    assert.deepEqual(reopened.listFavorites(), [name, 'wrong-key.jsonl']);
    reopened.setFavorite('wrong-key.jsonl', false);
    assert.equal(reopened.setFavorite(name, false), false);
    assert.equal(reopened.setFavorite(name, false), false);
    assert.deepEqual(reopened.listFavorites(), []);
  } finally {
    reopened.close();
  }
  db(path.join(moved, careerDbName), conn => {
    assert.equal(conn.prepare("SELECT value FROM meta WHERE key = 'schema'").get().value, '9');
  });

  // 不改全局 process，不依赖本机文件系统是否大小写敏感。sqlite 仍使用真实临时库。
  for (const platform of ['linux', 'darwin', 'win32']) {
    const mod = {};
    new Function('exports', 'require', 'process', fs.readFileSync(modulePath, 'utf8'))(mod, require, { platform });
    const local = new mod.CareerStore(path.join(root, platform));
    try {
      const win = platform === 'win32';
      local.setFavorite('Ä-Test.jsonl', true);
      assert.equal(local.isFavorite('ä-test.jsonl'), win);
      assert.equal(local.isFavorite('Ä-Test.JSONL'), win);
      local.setFavorite('ä-test.jsonl', true);
      assert.equal(local.listFavorites().length, win ? 1 : 2);
      local.setFavorite('ä-test.jsonl', false);
      assert.equal(local.isFavorite('Ä-Test.jsonl'), !win);
    } finally {
      local.close();
    }
  }
  console.log('PASS 收藏库升级、持久化、并发索引重建、迁移、脏数据隔离和跨平台文件名');
} finally {
  fs.rmSync(root, { recursive: true, force: true });
}
