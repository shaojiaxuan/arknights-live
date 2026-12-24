/**
 * 跨 Node 版本的 Windows 打包入口（封装 electron-builder API）：
 * - 当系统 Node < 20 时，自动复用本地 Electron 内置的 Node 24（ELECTRON_RUN_AS_NODE=1）执行；
 * - 默认复用 node_modules/electron/dist（避免重复下载 100+ MB Electron 二进制）；
 *   如需强制重新下载可传 --download-electron。
 *
 * 用法：
 *   node scripts/pack.js --dir            仅产出未压缩目录 release/win-unpacked/（默认用户发行版，不含复盘攻略与开发入口）
 *   node scripts/pack.js --target zip     产出便携压缩包 release/arknights-live-<ver>-win-x64.zip
 *   node scripts/pack.js --dev            开启开发者开关（包含复盘攻略工作台与开发者调试项）
 *   node scripts/pack.js                  按 electron-builder.yml 产出 zip + nsis 安装包
 */
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const { generateManifest, verifyManifest } = require('./build-manifest');

const root = path.resolve(__dirname, '..');
const rawArgs = process.argv.slice(2);
const electronDist = path.join(root, 'node_modules', 'electron', 'dist');
const electronExe = path.join(electronDist, process.platform === 'win32' ? 'electron.exe' : 'electron');
const majorNode = Number((process.versions.node || '0').split('.')[0]) || 0;

if (majorNode < 20 && !process.env.AK_PACK_REEXEC && fs.existsSync(electronExe)) {
  const env = { ...process.env, ELECTRON_RUN_AS_NODE: '1', AK_PACK_REEXEC: '1' };
  delete env.ELECTRON_NO_ATTACH_CONSOLE;
  const child = spawn(electronExe, [__filename, ...rawArgs], {
    cwd: root,
    env,
    stdio: 'inherit',
  });
  child.on('exit', (code, signal) => {
    if (signal) process.kill(process.pid, signal);
    process.exit(code ?? 0);
  });
  child.on('error', (err) => {
    console.error('启动打包子进程失败:', err.message);
    process.exit(1);
  });
} else {
  // 通过 ELECTRON_RUN_AS_NODE=1 运行时，Electron 默认把 *.asar 当作虚拟目录，
  // 会导致 electron-builder 读取刚生成的 app.asar 头校验时触发 EISDIR，必须关闭。
  process.noAsar = true;
  const builder = require('electron-builder');
  const isDir = rawArgs.includes('--dir');
  const isDevBuild = rawArgs.includes('--dev');
  const forceDownload = rawArgs.includes('--download-electron');
  const targets = [];
  for (let i = 0; i < rawArgs.length; i++) {
    if (rawArgs[i] === '--target' && rawArgs[i + 1]) {
      targets.push(rawArgs[++i]);
    }
  }

  // 写入本次打包特性标记（打包结束后清理，确保本地 npm start 默认仍保持开发态）
  const featuresFile = path.join(root, 'dist', 'build-features.json');
  fs.mkdirSync(path.dirname(featuresFile), { recursive: true });
  fs.writeFileSync(
    featuresFile,
    JSON.stringify({ devFeatures: isDevBuild, channel: isDevBuild ? 'dev' : 'user' }, null, 2) + '\n',
    'utf8',
  );

  const KEEP_LOCALES = new Set(['zh-CN.pak', 'en-US.pak']);
  const USER_STRIP_APP_PATHS = [
    'renderer',
    path.join('dist', 'main', 'review-window.js'),
    path.join('dist', 'main', 'skland.js'),
  ];
  const config = {
    extends: path.join(root, 'electron-builder.yml'),
    afterPack: async (context) => {
      // 用户发行版（默认关闭开发者开关）：彻底剔除复盘攻略工作台页面与相关主进程脚本
      const appDir = path.join(context.appOutDir, 'resources', 'app');
      if (!isDevBuild) {
        let stripped = 0;
        for (const rel of USER_STRIP_APP_PATHS) {
          const full = path.join(appDir, rel);
          if (fs.existsSync(full)) {
            fs.rmSync(full, { recursive: true, force: true });
            stripped += 1;
          }
        }
        console.log(`  • build mode: USER release (devFeatures=false, stripped ${stripped} dev-only review targets)`);
      } else {
        console.log('  • build mode: DEV build (devFeatures=true, includes review studio & dev tools)');
      }

      // 显式清理多余 Chromium 多语言包（仅保留 zh-CN / en-US），立省 ~47 MB
      const localesDir = path.join(context.appOutDir, 'locales');
      if (fs.existsSync(localesDir)) {
        let removed = 0;
        let savedBytes = 0;
        for (const name of fs.readdirSync(localesDir)) {
          if (KEEP_LOCALES.has(name)) continue;
          const full = path.join(localesDir, name);
          try {
            const st = fs.statSync(full);
            if (st.isFile()) {
              savedBytes += st.size;
              fs.unlinkSync(full);
              removed += 1;
            }
          } catch { /* ignore */ }
        }
        if (removed > 0) {
          console.log(`  • trimmed locales: removed ${removed} unused .pak files (-${(savedBytes / 1024 / 1024).toFixed(1)} MB)`);
        }
      }

      // 生成并校验分层资源清单 resources/app-manifest.json（并归档到 release/manifests/）
      const resourcesDir = path.join(context.appOutDir, 'resources');
      const { manifest, archiveFile } = generateManifest(resourcesDir, {
        projectRoot: root,
        arch: 'x64',
        archive: true,
      });
      const verified = verifyManifest(resourcesDir);
      const mb = (b) => (b / 1024 / 1024).toFixed(2);
      console.log(
        `  • built app-manifest.json: ${verified.checked} files ` +
          `(core ${mb(manifest.layers.core.totalBytes)} MB / sim ${mb(manifest.layers.sim.totalBytes)} MB / assets ${mb(manifest.layers.assets.totalBytes)} MB)`,
      );
      if (archiveFile) {
        console.log(`  • archived manifest: ${path.relative(root, archiveFile)}`);
      }

      // 注：Windows Defender 扫描刚复制的 250MB 主程序时，可能短暂持有内存映射导致紧随其后的 resEdit
      // 截断写入触发 UNKNOWN/EBUSY；已在下方对 app-builder-lib 的 editWindowsResources 包装自动重试。
    },
  };
  if (!forceDownload && process.env.AK_ELECTRON_WIN_DIST) {
    config.electronDist = path.resolve(process.env.AK_ELECTRON_WIN_DIST);
  } else if (!forceDownload && process.platform === 'win32' && fs.existsSync(electronExe)) {
    config.electronDist = electronDist;
  }

  // 包装 app-builder-lib 的 editWindowsResources：遇到 Windows Defender 扫描锁（UNKNOWN/EBUSY/EPERM/EACCES）时自动退避重试
  try {
    const resEditPath = path.join(path.dirname(require.resolve('app-builder-lib')), 'util', 'resEdit.js');
    const resEditMod = require(resEditPath);
    if (resEditMod && typeof resEditMod.editWindowsResources === 'function') {
      const origEditWindowsResources = resEditMod.editWindowsResources;
      const RETRYABLE_CODES = new Set(['UNKNOWN', 'EBUSY', 'EPERM', 'EACCES']);
      resEditMod.editWindowsResources = async function editWindowsResourcesWithRetry(editOpts) {
        const maxAttempts = 12;
        for (let attempt = 1; attempt <= maxAttempts; attempt++) {
          try {
            return await origEditWindowsResources(editOpts);
          } catch (err) {
            const code = err && err.code;
            if (!RETRYABLE_CODES.has(code) || attempt === maxAttempts) {
              throw err;
            }
            const delayMs = Math.min(3000, 1000 + attempt * 500);
            console.warn(
              `  • resEdit 写入 ${path.basename(editOpts.file || 'exe')} 受阻 ` +
                `(${code}, errno=${err.errno}, syscall=${err.syscall})，${delayMs}ms 后重试 (${attempt}/${maxAttempts})…`,
            );
            await new Promise((r) => setTimeout(r, delayMs));
          }
        }
      };
    }
  } catch (wrapErr) {
    console.warn('  • 跳过 resEdit 重试包装:', wrapErr && wrapErr.message ? wrapErr.message : wrapErr);
  }

  const opts = {
    projectDir: root,
    x64: true,
    dir: isDir,
    win: isDir ? ['dir'] : targets.length ? targets : undefined,
    publish: 'never',
    config,
  };

  const cleanupFeatures = () => {
    try {
      if (fs.existsSync(featuresFile)) fs.unlinkSync(featuresFile);
    } catch { /* ignore */ }
  };

  builder
    .build(opts)
    .then((artifacts) => {
      cleanupFeatures();
      console.log('打包完成：');
      for (const a of artifacts) console.log('  -', a);
    })
    .catch((err) => {
      cleanupFeatures();
      console.error('打包失败:', err && err.stack ? err.stack : err);
      process.exit(1);
    });
}
