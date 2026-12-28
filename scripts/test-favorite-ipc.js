const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { registerRecordFavorites } = require('../dist/main/record-favorites');
const { CareerStore } = require('../dist/main/career-db');

async function test() {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-favorite-'));
  const root = path.join(tmp, 'records');
  const file = path.join(root, '测试.jsonl');
  const outside = path.join(tmp, '测试.jsonl');
  const handlers = new Map();
  const ipc = { handle: (key, fn) => handlers.set(key, (...args) => fn({}, ...args)) };
  const store = new CareerStore(tmp);
  try {
    fs.mkdirSync(root);
    for (const p of [file, outside]) fs.writeFileSync(p, '');
    const service = registerRecordFavorites(ipc, root, store);
    const set = handlers.get('records:favorite:set');
    for (const arg of [null, root, outside, '测试.jsonl', file + '.jsonl']) assert.throws(() => set(arg, true));
    if (process.platform !== 'win32') {
      const link = path.join(root, 'alias.jsonl');
      const child = path.join(tmp, 'other');
      fs.mkdirSync(child);
      fs.symlinkSync(child, path.join(root, 'nested'));
      const alias = root + '/nested/../测试.jsonl';
      assert.equal(service.canDelete(alias), false);
      assert.throws(() => set(alias, true));
      fs.symlinkSync(outside, link);
      assert.throws(() => set(link, true));
    }
    const moving = service.trash(file, async () => { throw new Error('busy'); });
    assert.throws(() => set(file, true), /正在删除/);
    await assert.rejects(moving, /busy/);
    assert.ok(set(file, true));
    await assert.rejects(service.trash(file, async () => {}), /取消收藏/);
    assert.deepEqual(handlers.get('records:favorites')(), [file]);
    assert.equal(service.canDelete(file), false);
    const recovery = registerRecordFavorites(ipc, root);
    assert.equal(recovery.canDelete(file), false);
    assert.throws(handlers.get('records:favorites'), /数据库不可用/);
    console.log('PASS favorites IPC path validation, trash races and database failure');
  } finally {
    store.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}
test().catch(error => { console.error(error); process.exitCode = 1; });
