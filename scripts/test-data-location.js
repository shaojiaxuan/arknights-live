const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { CareerStore } = require('../dist/main/career-db');
const { DataLocation } = require('../dist/main/data-location');
const { registerDataLocation } = require('../dist/main/data-location-ipc');
const { resolveAppPaths } = require('../dist/main/paths');

async function run(tmp) {
  function folder(name) {
    const dir = path.join(tmp, name);
    fs.mkdirSync(dir, { recursive: true });
    return dir;
  }
  const user = folder('profile');
  const defaults = resolveAppPaths({
    isPackaged: true, appRoot: folder('install/resources/app'), resourcesPath: folder('install/resources'),
    userDataDir: user, env: {}, existsSync: () => false,
  });
  const old = folder('profile/records');
  const rec = '战绩.jsonl';
  fs.writeFileSync(path.join(old, rec), 'original');
  const db = new CareerStore(user);
  db.setFavorite(rec, true);
  db.close();
  const restart = (env = {}, paths = defaults) => {
    const app = new DataLocation(paths, user, env);
    app.start();
    return app;
  };
  const nested = folder('nested');
  const withPlugins = root => restart({}, { ...defaults, pluginsDir: path.join(root, 'records', 'addons') });
  assert.throws(() => withPlugins(nested).prepare('switch', nested), /插件/);
  assert.throws(() => withPlugins(user).prepare('migrate', nested), /插件/);
  const guard = restart();
  const planned = guard.prepare('migrate', folder('new'));
  guard.schedule(planned);
  fs.renameSync(old, old + '-before');
  const other = folder('other');
  fs.symlinkSync(other, old, process.platform === 'win32' ? 'junction' : 'dir');
  assert.match(restart().info.warning, /真实路径/);
  assert.deepEqual(fs.readdirSync(planned.target), []);
  fs.unlinkSync(old);
  fs.renameSync(old + '-before', old);
  const first = restart();
  assert.equal(first.info.careerDir, user);
  assert.throws(() => first.prepare('switch', folder('profile/plugins/test')));
  assert.throws(() => first.prepare('switch', defaults.runtimeRoot));
  assert.throws(() => first.prepare('migrate', folder('profile/records/danger')));
  const target = folder("新目录 ' !");
  first.schedule(first.prepare('migrate', target));
  assert.equal(first.info.root, user);
  assert.ok(!fs.existsSync(path.join(target, 'career.db')));
  const second = restart();
  assert.equal(second.info.warning, '');
  assert.equal(second.info.root, target);
  assert.equal(second.info.careerDir, target);
  assert.equal(fs.readFileSync(path.join(second.info.recordsDir, rec), 'utf8'), 'original');
  assert.throws(() => second.prepare('switch', folder('profile/records/live/unsafe')), /录包目录/);
  const moved = new CareerStore(target);
  assert.ok(moved.isFavorite(rec));
  moved.close();
  assert.ok(fs.existsSync(path.join(old, rec)));
  assert.equal(restart({}, { ...defaults, runtimeRoot: folder('new-app') }).info.root, target);
  assert.equal(restart({ AK_DATA_DIR: user }).info.override, true);
  assert.throws(() => restart({ AK_RECORDS_DIR: old }).prepare('reset', ''));
  assert.equal(restart().info.root, target);
  console.log('PASS settings survive restart, update and environment override, preserve DB and recordings');

  const bad = folder('conflict');
  second.schedule(second.prepare('migrate', bad));
  fs.writeFileSync(path.join(bad, 'career.db'), 'conflict');
  const failed = restart();
  assert.equal(failed.info.root, target);
  assert.ok(failed.info.warning);
  failed.schedule(failed.prepare('switch', bad));
  const corrupt = restart();
  assert.ok(corrupt.info.warning);
  assert.equal(corrupt.info.root, target);
  assert.equal(fs.readFileSync(path.join(bad, 'career.db'), 'utf8'), 'conflict');
  assert.equal(restart().info.warning, '');
  const next = folder('empty');
  failed.schedule(failed.prepare('switch', next));
  const switched = restart();
  assert.equal(switched.info.root, next);
  assert.deepEqual(fs.readdirSync(switched.info.recordsDir), []);
  fs.renameSync(next, next + '-offline');
  const fallback = restart();
  assert.equal(fallback.info.root, user);
  assert.equal(fallback.info.custom, false);
  assert.ok(fallback.info.warning);
  assert.ok(!fs.existsSync(next));
  fallback.schedule(fallback.prepare('switch', target));
  const protectedCache = path.join(target, 'skland-garrison-cache.json');
  fs.writeFileSync(protectedCache, '{invalid');
  new CareerStore(target, { migrateFiles: true }).close();
  assert.equal(fs.readFileSync(protectedCache, 'utf8'), '{invalid');
  const restored = restart();
  assert.equal(restored.info.root, target);
  restored.schedule(restored.prepare('reset', ''));
  fs.renameSync(old, old + '-hold');
  fs.writeFileSync(old, 'conflict');
  const aborted = restart();
  assert.ok(aborted.info.warning);
  assert.equal(aborted.info.root, target);
  fs.unlinkSync(old);
  fs.renameSync(old + '-hold', old);
  aborted.schedule(aborted.prepare('reset', ''));
  assert.equal(restart().info.root, user);
  fs.writeFileSync(first.configFile, '{');
  assert.ok(restart().info.warning);
  fs.unlinkSync(first.configFile);
  console.log('PASS stale requests, target conflict, offline disk, cancel/reset and malformed config');

  const handlers = new Map();
  const ipc = { handle: (name, cb) => handlers.set(name, cb) };
  let response = 1, listening = false, restarts = 0, startDuring = false;
  const dialog = {
    showOpenDialog: async () => ({ filePaths: [target] }),
    showMessageBox: async () => {
      if (startDuring) listening = true;
      return { response };
    },
  };
  registerDataLocation(ipc, dialog, restart(), () => listening, () => { restarts++; });
  const change = () => handlers.get('data:change')({}, 'switch');
  assert.equal(await change(), false);
  response = 0;
  startDuring = true;
  await assert.rejects(change(), /监听/);
  await assert.rejects(change(), /监听/);
  listening = startDuring = false;
  const switching = change();
  await assert.rejects(change(), /其他操作/);
  assert.ok(await switching);
  assert.equal(restarts, 1);
  assert.equal(restart().info.root, target);
  console.log('PASS confirmation, duplicate requests, live startup during dialog and restart IPC');
}
const tmp = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'ak-location-')));
run(tmp).catch(error => { console.error(error); process.exitCode = 1; })
  .finally(() => fs.rmSync(tmp, { recursive: true, force: true }));
