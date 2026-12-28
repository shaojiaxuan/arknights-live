/** 路径解析（开发态 vs 打包态 userData / extraResources / 外部 Stronghold-Protocol）回归测试。 */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { getPluginsDir, inspectAssetsHealth, resolveAppPaths } = require('../dist/main/paths');

// 1) 开发态默认路径：records/exports 在仓库根，runtimeRoot 为仓库根
{
  const existing = new Set([path.resolve('X:/work/arknights/Stronghold-Protocol/server/data.js')]);
  const p = resolveAppPaths({
    isPackaged: false,
    appRoot: 'X:/work/arknights-live',
    userDataDir: 'C:/Users/demo/AppData/Roaming/arknights-live',
    env: {},
    existsSync: (f) => existing.has(path.resolve(f)),
  });
  assert.equal(p.runtimeRoot, path.resolve('X:/work/arknights-live'));
  assert.equal(p.assetsDir, path.resolve('X:/work/arknights-live/assets'));
  assert.equal(p.recordsDir, path.resolve('X:/work/arknights-live/records'));
  assert.equal(p.exportsDir, path.resolve('X:/work/arknights-live/exports'));
  assert.equal(p.logsDir, path.resolve('X:/work/arknights-live/logs'));
  assert.equal(p.liveCaptureScript, path.resolve('X:/work/arknights-live/scripts/live-capture.ps1'));
  assert.equal(p.capturerExe, path.resolve('X:/work/arknights-live/bin/ak-cap.exe'));
  assert.equal(p.winHelperExe, path.resolve('X:/work/arknights-live/bin/ak-win.exe'));
  assert.equal(p.updaterExe, path.resolve('X:/work/arknights-live/bin/ak-updater.exe'));
  assert.equal(p.manifestFile, path.resolve('X:/work/arknights-live/app-manifest.json'));
  assert.equal(p.updatesDir, path.resolve('C:/Users/demo/AppData/Roaming/arknights-live/updates'));
  assert.equal(p.pluginsDir, path.resolve('C:/Users/demo/AppData/Roaming/arknights-live/plugins'));
  assert.equal(p.simWorkerHostScript, path.resolve('X:/work/arknights-live/scripts/sim-worker-host.mjs'));
  assert.equal(p.spRoot, path.resolve('X:/work/arknights/Stronghold-Protocol'));
}

// 2) 打包态默认路径：只读在 resources/app（asar: false），素材/脚本/推演核心在 resourcesPath，可写数据全落 userData
{
  const existing = new Set([path.resolve('C:/Apps/arknights-live/resources/vendor/stronghold-sim/server/data.js')]);
  const p = resolveAppPaths({
    isPackaged: true,
    appRoot: 'C:/Apps/arknights-live/resources/app',
    resourcesPath: 'C:/Apps/arknights-live/resources',
    exeDir: 'C:/Apps/arknights-live',
    userDataDir: 'C:/Users/demo/AppData/Roaming/arknights-live',
    env: {},
    existsSync: (f) => existing.has(path.resolve(f)),
  });
  assert.equal(p.dataDir, path.resolve('C:/Apps/arknights-live/resources/app/data'));
  assert.equal(p.rendererDir, path.resolve('C:/Apps/arknights-live/resources/app/renderer'));
  assert.equal(p.runtimeRoot, path.resolve('C:/Apps/arknights-live/resources'));
  assert.equal(p.assetsDir, path.resolve('C:/Apps/arknights-live/resources/assets'));
  assert.equal(p.liveCaptureScript, path.resolve('C:/Apps/arknights-live/resources/scripts/live-capture.ps1'));
  assert.equal(p.capturerExe, path.resolve('C:/Apps/arknights-live/resources/bin/ak-cap.exe'));
  assert.equal(p.winHelperExe, path.resolve('C:/Apps/arknights-live/resources/bin/ak-win.exe'));
  assert.equal(p.updaterExe, path.resolve('C:/Apps/arknights-live/resources/bin/ak-updater.exe'));
  assert.equal(p.manifestFile, path.resolve('C:/Apps/arknights-live/resources/app-manifest.json'));
  assert.equal(p.updatesDir, path.resolve('C:/Users/demo/AppData/Roaming/arknights-live/updates'));
  assert.equal(p.pluginsDir, path.resolve('C:/Users/demo/AppData/Roaming/arknights-live/plugins'));
  assert.equal(p.watchWindowScript, path.resolve('C:/Apps/arknights-live/resources/scripts/watch-window.ps1'));
  assert.equal(p.simWorkerHostScript, path.resolve('C:/Apps/arknights-live/resources/scripts/sim-worker-host.mjs'));
  assert.equal(p.recordsDir, path.resolve('C:/Users/demo/AppData/Roaming/arknights-live/records'));
  assert.equal(p.exportsDir, path.resolve('C:/Users/demo/AppData/Roaming/arknights-live/exports'));
  assert.equal(p.logsDir, path.resolve('C:/Users/demo/AppData/Roaming/arknights-live/logs'));
  assert.equal(p.selftestDir, path.resolve('C:/Users/demo/AppData/Roaming/arknights-live/selftest'));
  assert.equal(p.spRoot, path.resolve('C:/Apps/arknights-live/resources/vendor/stronghold-sim'));
}

// 2b) 桌面、安装目录、用户数据中的外部仓库不得自动覆盖发行版内核。
{
  const existing = new Set([
    path.resolve('C:/Apps/arknights-live/Stronghold-Protocol/server/data.js'),
    path.resolve('C:/Apps/Stronghold-Protocol/server/data.js'),
    path.resolve('C:/Users/demo/AppData/Roaming/arknights-live/Stronghold-Protocol/server/data.js'),
    path.resolve('C:/Apps/arknights-live/resources/vendor/stronghold-sim/server/data.js'),
  ]);
  const opts = {
    isPackaged: true,
    appRoot: 'C:/Apps/arknights-live/resources/app.asar',
    resourcesPath: 'C:/Apps/arknights-live/resources',
    exeDir: 'C:/Apps/arknights-live',
    userDataDir: 'C:/Users/demo/AppData/Roaming/arknights-live',
    env: {},
    existsSync: (f) => existing.has(path.resolve(f)),
  };
  const builtin = path.resolve('C:/Apps/arknights-live/resources/vendor/stronghold-sim');
  const external = path.resolve('C:/Apps/Stronghold-Protocol');
  assert.equal(resolveAppPaths(opts).spRoot, builtin);
  assert.equal(resolveAppPaths({ ...opts, env: { SP_ROOT: external } }).spRoot, external);
  assert.equal(resolveAppPaths({ ...opts, configuredSpRoot: external }).spRoot, external);
  assert.equal(resolveAppPaths({ ...opts, env: { SP_ROOT: 'X:/missing' } }).spRoot, builtin);
  existing.delete(path.join(builtin, 'server', 'data.js'));
  assert.equal(resolveAppPaths(opts).spRoot, '');
}

// 3) 环境变量覆盖与缺失 Stronghold-Protocol 优雅降级
{
  const p = resolveAppPaths({
    isPackaged: true,
    appRoot: 'C:/Apps/arknights-live/resources/app.asar',
    resourcesPath: 'C:/Apps/arknights-live/resources',
    exeDir: 'C:/Apps/arknights-live',
    userDataDir: 'C:/Users/demo/AppData/Roaming/arknights-live',
    env: {
      AK_DATA_DIR: 'E:/MyData',
    },
    existsSync: () => false,
  });
  assert.equal(p.recordsDir, path.resolve('E:/MyData/records'));
  assert.equal(p.exportsDir, path.resolve('E:/MyData/exports'));
  assert.equal(p.logsDir, path.resolve('E:/MyData/logs'));
  assert.equal(p.updatesDir, path.resolve('E:/MyData/updates'));
  assert.equal(p.pluginsDir, path.resolve('C:/Users/demo/AppData/Roaming/arknights-live/plugins'));
  assert.equal(
    getPluginsDir('C:/Users/demo/AppData/Roaming/arknights-live', {
      AK_DATA_DIR: 'E:/MyData',
      AK_PLUGINS_DIR: 'F:/CustomPlugins',
    }),
    path.resolve('F:/CustomPlugins'),
  );
  assert.equal(p.spRoot, '');
}

// 4) 素材目录完整性检查（完整 / 缺失目录 / 仅缺子目录）
{
  const realAssets = inspectAssetsHealth(path.resolve(__dirname, '..', 'assets'));
  assert.equal(realAssets.ok, true, '仓库根目录 assets 应通过完整性检测');
  assert.equal(realAssets.exists, true);
  assert(
    realAssets.enemyIcons > 0 &&
      realAssets.operatorAvatars > 0 &&
      realAssets.covenantIcons > 0 &&
      realAssets.strategyIcons > 0 &&
      realAssets.careerBanners > 0,
  );
  assert.deepEqual(realAssets.missingDirs, []);

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-assets-health-'));
  try {
    const missingAll = inspectAssetsHealth(path.join(tmpDir, 'nonexistent'));
    assert.equal(missingAll.ok, false);
    assert.equal(missingAll.exists, false);
    assert.deepEqual(missingAll.missingDirs, [
      'enemy-icons',
      'operator-avatars',
      'covenant-icons',
      'strategy-icons',
      'career',
    ]);

    const partialDir = path.join(tmpDir, 'partial');
    fs.mkdirSync(path.join(partialDir, 'operator-avatars'), { recursive: true });
    fs.mkdirSync(path.join(partialDir, 'covenant-icons'), { recursive: true });
    fs.mkdirSync(path.join(partialDir, 'strategy-icons'), { recursive: true });
    fs.writeFileSync(path.join(partialDir, 'operator-avatars', 'char_a.png'), 'x');
    fs.writeFileSync(path.join(partialDir, 'covenant-icons', 'cov_a.png'), 'x');
    fs.writeFileSync(path.join(partialDir, 'strategy-icons', 'band_a.webp'), 'x');
    const partial = inspectAssetsHealth(partialDir);
    assert.equal(partial.ok, false);
    assert.equal(partial.exists, true);
    assert.equal(partial.enemyIcons, 0);
    assert.equal(partial.operatorAvatars, 1);
    assert.equal(partial.covenantIcons, 1);
    assert.equal(partial.strategyIcons, 1);
    assert.equal(partial.careerBanners, 0);
    assert.deepEqual(partial.missingDirs, ['enemy-icons', 'career']);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

console.log('PASS app path resolution (dev, packaged asar+resourcesPath+userData, env overrides, SP discovery, assets health)');
