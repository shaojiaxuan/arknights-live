/**
 * 编译站位求解器（native/placement-solver，Rust -> bin/sh_place.exe）。
 *
 * 求解器来自 AlphaArk（https://github.com/Archettto/alpha-ark）的引擎，加了命令行入口 src/place.rs；
 * 运行时数据与模型在 vendor/placement-solver（data/、models/）。
 * 没装 Rust（cargo）时跳过并提示，应用照常构建，只是悬浮层的「求解」按钮不可用；传 --require 时找不到 cargo 直接报错（CI 用）。
 * 产物比源码新则跳过编译（--force 强制重编）。
 */
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
const crateDir = path.join(root, 'native', 'placement-solver');
const outDir = path.join(root, 'bin');
const exeName = process.platform === 'win32' ? 'sh_place.exe' : 'sh_place';
const out = path.join(outDir, exeName);
const force = process.argv.includes('--force');
const require_ = process.argv.includes('--require');

function newestMtime(dir) {
  let t = 0;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, ent.name);
    if (ent.isDirectory()) { if (ent.name !== 'target') t = Math.max(t, newestMtime(p)); }
    else t = Math.max(t, fs.statSync(p).mtimeMs);
  }
  return t;
}

if (!force && fs.existsSync(out) && fs.statSync(out).mtimeMs >= newestMtime(crateDir)) {
  console.log(`${exeName} is up to date (${Math.round(fs.statSync(out).size / 1024)} KB)`);
  process.exit(0);
}

const probe = spawnSync('cargo', ['--version'], { encoding: 'utf8', windowsHide: true, shell: process.platform === 'win32' });
if (probe.status !== 0) {
  const msg = '未找到 cargo（Rust），跳过站位求解器编译；需要时安装 https://rustup.rs 后运行 npm run build:solver';
  if (require_) { console.error(msg); process.exit(1); }
  console.warn(msg);
  process.exit(0);
}
console.log(probe.stdout.trim());

const r = spawnSync('cargo', ['build', '--release', '--bin', 'sh_place'], {
  cwd: crateDir,
  stdio: 'inherit',
  windowsHide: true,
  shell: process.platform === 'win32',
  env: { ...process.env, CARGO_TARGET_DIR: path.join(crateDir, 'target') },
});
if (r.status !== 0) {
  console.error(`cargo build failed (exit ${r.status})`);
  process.exit(r.status || 1);
}
fs.mkdirSync(outDir, { recursive: true });
fs.copyFileSync(path.join(crateDir, 'target', 'release', exeName), out);
console.log(`built ${path.relative(root, out)} (${Math.round(fs.statSync(out).size / 1024)} KB)`);
