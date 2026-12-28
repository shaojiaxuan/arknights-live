import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';

const { PluginManager, registerPluginIpc } = createRequire(import.meta.url)('../dist/main/plugins');
const pluginsDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-compute-'));
const backend = 'sim-backend';
const proposer = 'formation-proposer';
const options = { pluginsDir, currentAppVersion: '0.4.0' };
function makePlugin(id, overrides = {}) {
  const dir = path.join(pluginsDir, id);
  fs.mkdirSync(dir);
  fs.writeFileSync(path.join(dir, 'plugin.json'), JSON.stringify({
    kind: backend, id, name: id, entry: 'worker.mjs', version: '1.0.0', apiVersion: 1,
    compat: { gameVersions: ['v1'] }, ...overrides,
  }));
  const file = path.join(dir, 'worker.mjs');
  fs.writeFileSync(file, 'throw new Error("should not execute during scan")');
  return file;
}

try {
  const script = makePlugin('sample');
  const second = makePlugin('another', { permissions: ['sim:run'] });
  makePlugin('propose', { kind: proposer, permissions: ['formation:propose'] });
  makePlugin('traversal', { entry: '../sample/worker.mjs' });
  makePlugin('denied', { permissions: ['audio:events'] });
  fs.renameSync(makePlugin('wrong', { entry: 'worker.exe' }), path.join(pluginsDir, 'wrong', 'worker.exe'));
  fs.writeFileSync(makePlugin('extra') + '.map', 'unexpected');
  fs.writeFileSync(path.join(pluginsDir, 'registry.json'), JSON.stringify({ schemaVersion: 1, audio: { muted: true } }));
  const manager = new PluginManager(options);
  assert.equal(manager.getSnapshot().audio.muted, true);
  assert.deepEqual(manager.getSnapshot().plugins.filter(p => p.status === 'ready').map(p => p.id).sort(),
    ['another', 'propose', 'sample']);
  assert.equal(manager.getCompute(backend), null);
  const handlers = {};
  const parent = { webContents: { mainFrame: {} }, isDestroyed: () => false };
  const event = { sender: parent.webContents, senderFrame: parent.webContents.mainFrame };
  let response = 0, prompts = 0;
  registerPluginIpc({
    manager, getParentWindow: () => parent,
    ipcMain: { handle: (name, cb) => { handlers[name] = cb; } },
    dialog: { showMessageBox: async (window, opts) => {
      assert.equal(window, parent);
      assert.equal(opts.defaultId, 0);
      assert.equal(opts.cancelId, 0);
      assert.match(opts.detail, /沙箱.*[\s\S]+[0-9a-f]{64}/);
      prompts++;
      return { response };
    } },
  });
  const select = (id, kind = backend, source = event) => handlers['plugins:compute:set'](source, kind, id);
  assert.equal((await select('sample', backend, { ...event, senderFrame: {} })).ok, false);
  assert.equal((await select('sample', 'theme')).ok, false);
  assert.equal((await select('denied')).ok, false);
  assert.equal((await select('sample', proposer)).ok, false);
  assert.equal(prompts, 0);
  assert.equal((await select('sample')).ok, false);
  assert.equal(manager.getCompute(backend), null);
  response = 1;
  assert.ok((await select('sample')).ok);
  const original = manager.getCompute(backend);
  assert.deepEqual(original.gameVersions, ['v1']);
  assert.equal(original.resolveEntry(), fs.realpathSync(script));
  assert.equal(manager.resolveActivePluginAssetScope('sample'), null);
  assert.ok((await select('propose', proposer)).ok);
  manager.setComputeNotice(backend, '测试回退');
  manager.setAudioSettings({ muted: false });
  manager.setActiveTheme(null);
  assert.equal(manager.getCompute(backend).key, original.key);
  assert.equal(manager.getSnapshot().computeNotices[backend], '测试回退');
  assert.equal(new PluginManager(options).getCompute(backend).resolveEntry(), fs.realpathSync(script));
  manager.reload();
  assert.notEqual(manager.getCompute(backend).key, original.key);
  assert.throws(original.resolveEntry);
  assert.deepEqual(manager.getSnapshot().computeNotices, {});
  assert.ok((await select('another')).ok);
  assert.deepEqual(manager.getSnapshot().plugins.filter(p => p.enabled).map(p => p.id).sort(), ['another', 'propose']);
  const active = manager.getCompute(backend);
  fs.appendFileSync(second, '\n// changed');
  assert.throws(active.resolveEntry);
  manager.reload();
  assert.equal(manager.getCompute(backend), null);
  assert.equal(new PluginManager(options).getCompute(backend), null);
  assert.equal(manager.getCompute(proposer).id, 'propose');
  assert.ok((await select(null, proposer)).ok);
  assert.equal(new PluginManager(options).getCompute(proposer), null);
  const changed = await manager.setActiveCompute(backend, 'sample', async () => {
    fs.appendFileSync(path.join(pluginsDir, 'sample', 'plugin.json'), '\n');
    return true;
  });
  assert.equal(changed.ok, false);
  assert.equal(manager.getCompute(backend), null);
  assert.equal(prompts, 4);
  console.log('PASS Tier 2 manifest, consent, persistence, revocation and replacement');
} finally {
  fs.rmSync(pluginsDir, { recursive: true, force: true });
}
