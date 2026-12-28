const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
const { assertDataTarget, assertMigrationSource, migrateLocalData } = require('../dist/main/data-migration');

const tmp = fs.mkdtempSync(path.join(__dirname, '../dist/data-migration-'));
const careerDir = path.join(tmp, '用户');
const recordsDir = path.join(careerDir, 'records');
const source = { careerDir, recordsDir };
const cache = 'skland-garrison-cache.json';
const marker = '.ak-migration-incomplete';
const linkDir = (from, to) => fs.symlinkSync(from, to, process.platform === 'win32' ? 'junction' : 'dir');
const write = (file, content = 'test') => {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
};

try {
  const assets = ['对局.jsonl', 'markers/对局.jsonl', 'videos/对局.avi', '对局.mp4', 'live/场次/match.mp4',
    'live/场次/match.mp4.frames.jsonl', 'live/场次/battle.pcapng', 'live/场次/session.json'];
  for (const file of assets) write(path.join(recordsDir, file), file);
  write(path.join(careerDir, cache), '{"uid":"1","recent":[]}');
  const target = path.join(careerDir, "迁移到 O'Brien");
  write(path.join(target, '用户自有.txt'));
  const db = new DatabaseSync(path.join(careerDir, 'career.db'));
  try {
    db.exec(`PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
      CREATE TABLE record_favorites (name TEXT PRIMARY KEY);
      INSERT INTO record_favorites VALUES ('对局.jsonl');`);
    assert(fs.statSync(path.join(careerDir, 'career.db-wal')).size > 0);
    migrateLocalData(source, target);
    assert.equal(fs.existsSync(path.join(target, 'career.db-wal')), false);
    assertDataTarget(target, false);
    const copy = new DatabaseSync(path.join(target, 'career.db'), { readOnly: true });
    try {
      assert.equal(copy.prepare('SELECT name FROM record_favorites').get().name, '对局.jsonl');
      assert.equal(copy.prepare('PRAGMA quick_check').get().quick_check, 'ok');
    } finally { copy.close(); }
    assert.equal(db.prepare('SELECT name FROM record_favorites').get().name, '对局.jsonl');
  } finally { db.close(); }
  for (const file of assets) {
    assert.equal(fs.readFileSync(path.join(recordsDir, file), 'utf8'), file);
    assert.equal(fs.readFileSync(path.join(target, 'records', file), 'utf8'), file);
  }
  assert.deepEqual(fs.readFileSync(path.join(target, cache)), fs.readFileSync(path.join(careerDir, cache)));
  assert(fs.existsSync(path.join(target, '用户自有.txt')));
  assert(!fs.existsSync(path.join(target, marker)));
  assert.throws(() => migrateLocalData(source, target), /不会覆盖/);
  console.log('PASS migration copies WAL, favorites, video, packet captures and legacy cache without moving originals');

  // 只探测可写性。模拟 Windows ACL 拒绝，不能依赖 accessSync 或触碰数据库内容。
  const originalOpen = fs.openSync;
  for (const name of ['records', 'career.db']) {
    fs.openSync = function(file, flags, ...args) {
      if ((name === 'records' && path.dirname(file) === path.join(target, name) && flags === 'wx')
        || (name === 'career.db' && file === path.join(target, name) && flags === 'r+')) throw new Error('拒绝写入');
      return originalOpen(file, flags, ...args);
    };
    try { assert.throws(() => assertDataTarget(target, false), /拒绝写入/); }
    finally { fs.openSync = originalOpen; }
  }
  for (const name of ['records', 'career.db', 'career.db-wal', 'career.db-shm', 'career.db-journal', cache]) {
    const dir = fs.mkdtempSync(path.join(tmp, 'existing-'));
    const file = path.join(dir, name);
    if (name === 'records') fs.mkdirSync(file);
    else write(file, '');
    assert.throws(() => assertDataTarget(dir, true), /不会覆盖/);
    if (name.startsWith('career.db-')) assert.throws(() => assertDataTarget(dir, false), /缺失/);
    assert.deepEqual(fs.readdirSync(dir), [name]);
  }
  const interrupted = path.join(tmp, 'interrupted');
  fs.mkdirSync(path.join(interrupted, marker), { recursive: true });
  for (const migrate of [true, false]) assert.throws(() => assertDataTarget(interrupted, migrate), /未完成/);
  assert.throws(() => assertDataTarget('relative', true), /绝对路径/);

  assert.throws(() => assertMigrationSource(source, path.join(recordsDir, '新建', '嵌套')), /嵌套/);
  assert.throws(() => assertMigrationSource(source, tmp), /嵌套/);
  const alias = path.join(tmp, 'alias');
  linkDir(recordsDir, alias);
  assert.throws(() => migrateLocalData(source, path.join(alias, '子目录')), /嵌套/);
  assert(!fs.existsSync(path.join(recordsDir, '子目录')));
  const redirect = path.join(tmp, 'redirect');
  fs.mkdirSync(path.join(redirect, 'records'), { recursive: true });
  linkDir(recordsDir, path.join(redirect, 'records', 'live'));
  assert.throws(() => assertDataTarget(redirect, false), /链接/);
  console.log('PASS target checks reject ACL failures, existing data, orphan journals, incomplete migrations and nesting');

  const failure = path.join(tmp, 'failed');
  write(path.join(failure, 'keep.txt'));
  const child = path.join(recordsDir, 'live', '场次', 'link');
  linkDir(target, child);
  assert.throws(() => migrateLocalData(source, failure), /链接/);
  assert.deepEqual(fs.readdirSync(failure), ['keep.txt']);
  assert(fs.existsSync(path.join(target, '用户自有.txt')));
  fs.unlinkSync(child);
  const corrupt = path.join(tmp, 'corrupt');
  write(path.join(corrupt, 'career.db'), 'this is not SQLite');
  assert.throws(() => migrateLocalData({ recordsDir, careerDir: corrupt }, failure));
  assert.deepEqual(fs.readdirSync(failure), ['keep.txt']);

  // 目标在复制时出现同名文件。不能覆盖、回滚误删或允许直接切换到残缺目录。
  const originalCopy = fs.copyFileSync;
  const conflict = path.join(failure, 'records', '对局.jsonl');
  fs.copyFileSync = function(from, to, flags) {
    if (to === conflict) write(to, '外部写入');
    return originalCopy(from, to, flags);
  };
  try { assert.throws(() => migrateLocalData(source, failure), /未完成/); }
  finally { fs.copyFileSync = originalCopy; }
  assert.equal(fs.readFileSync(conflict, 'utf8'), '外部写入');
  assert(!fs.existsSync(path.join(failure, 'career.db')));
  assert.throws(() => assertDataTarget(failure, false), /未完成/);
  console.log('PASS rollback removes only owned files and retains a marker on unsafe cleanup');
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}
