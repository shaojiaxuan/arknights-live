/**
 * 编译内置轻量级 Npcap 抓包器（native/ak-cap/ak-cap.c -> bin/ak-cap.exe）。
 *
 * 优先使用 MinGW-w64 gcc（静态链接，零外部 DLL 依赖，产物体积 ~24 KB）；
 * 其次尝试 MSVC cl。若产物已比源码新则跳过编译（可传 --force 强制重编）。
 */
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '..');
const nativeDir = path.join(root, 'native', 'ak-cap');
const src = path.join(nativeDir, 'ak-cap.c');
const rcFile = path.join(nativeDir, 'ak-cap.rc');
const manifestFile = path.join(nativeDir, 'ak-cap.manifest');
const pkgFile = path.join(root, 'package.json');
const outDir = path.join(root, 'bin');
const out = path.join(outDir, 'ak-cap.exe');
const force = process.argv.includes('--force');

const cross = process.platform === 'linux' && process.env.AK_CROSS_WIN === '1';
if (process.platform !== 'win32' && !cross) {
  console.log('skip ak-cap build on non-Windows platform');
  process.exit(0);
}

function readAppVersion() {
  try {
    const raw = String(JSON.parse(fs.readFileSync(pkgFile, 'utf8')).version || '0.2.0').trim();
    const m = raw.match(/^(\d+)\.(\d+)\.(\d+)/);
    if (m) return { major: Number(m[1]), minor: Number(m[2]), patch: Number(m[3]), str: raw };
  } catch {
    /* ignore */
  }
  return { major: 0, minor: 2, patch: 0, str: '0.2.0' };
}

if (!cross && !force && fs.existsSync(out)) {
  const inputs = [src, rcFile, manifestFile, pkgFile].filter((f) => fs.existsSync(f));
  const latestSrcMtime = Math.max(...inputs.map((f) => fs.statSync(f).mtimeMs));
  const outMtime = fs.statSync(out).mtimeMs;
  if (outMtime >= latestSrcMtime && fs.statSync(out).size > 4096) {
    console.log(`ak-cap.exe is up to date (${Math.round(fs.statSync(out).size / 1024)} KB)`);
    process.exit(0);
  }
}

fs.mkdirSync(outDir, { recursive: true });

function which(cmd) {
  const r = spawnSync('where', [cmd], { encoding: 'utf8', windowsHide: true });
  if (r.status !== 0) return null;
  return r.stdout.split(/\r?\n/).map((s) => s.trim()).find(Boolean) || null;
}

function findWindres(gccPath) {
  if (cross) return 'x86_64-w64-mingw32-windres';
  if (gccPath) {
    const sibling = path.join(path.dirname(gccPath), 'windres.exe');
    if (fs.existsSync(sibling)) return sibling;
  }
  return which('windres');
}

const ver = readAppVersion();

const gcc = process.env.AK_CC || (cross ? 'x86_64-w64-mingw32-gcc' : which('gcc'));
if (gcc) {
  const resObj = path.join(outDir, 'ak-cap.res.o');
  let hasRes = false;
  const windres = fs.existsSync(rcFile) ? findWindres(gcc) : null;
  if (windres) {
    const wr = spawnSync(
      windres,
      [
        `-DAK_VER_MAJOR=${ver.major}`,
        `-DAK_VER_MINOR=${ver.minor}`,
        `-DAK_VER_PATCH=${ver.patch}`,
        '-O', 'coff',
        '-i', path.basename(rcFile),
        '-o', resObj,
      ],
      { cwd: nativeDir, stdio: 'inherit' },
    );
    if (wr.status === 0 && fs.existsSync(resObj)) {
      hasRes = true;
    } else {
      if (cross) throw wr.error || new Error('windres failed');
      console.warn('windres 编译 ak-cap.rc 失败，将继续不带版本资源编译');
    }
  }
  const args = [
    '-O2', '-Wall', '-Wextra', '-std=c11',
    '-static', '-s',
    '-o', out,
    src,
    ...(hasRes ? [resObj] : []),
    '-liphlpapi', '-lws2_32', '-lshell32', '-luser32', '-ladvapi32',
  ];
  const r = spawnSync(gcc, args, { stdio: 'inherit' });
  if (cross && r.status !== 0) throw r.error || new Error('MinGW compilation failed');
  if (hasRes) {
    try { fs.rmSync(resObj, { force: true }); } catch {}
  }
  if (r.status === 0) {
    console.log(`Built ${out} (${Math.round(fs.statSync(out).size / 1024)} KB${hasRes ? ', PE version+manifest' : ''}) via ${gcc}`);
    process.exit(0);
  }
  process.exit(r.status ?? 1);
}

const cl = which('cl');
if (cl) {
  const resFile = path.join(outDir, 'ak-cap.res');
  let hasRes = false;
  const rcTool = fs.existsSync(rcFile) ? which('rc') : null;
  if (rcTool) {
    const rr = spawnSync(
      rcTool,
      [
        '/nologo',
        `/DAK_VER_MAJOR=${ver.major}`,
        `/DAK_VER_MINOR=${ver.minor}`,
        `/DAK_VER_PATCH=${ver.patch}`,
        `/fo${resFile}`,
        path.basename(rcFile),
      ],
      { cwd: nativeDir, stdio: 'inherit' },
    );
    if (rr.status === 0 && fs.existsSync(resFile)) hasRes = true;
  }
  const args = [
    '/nologo', '/O2', '/W4', '/MT', '/utf-8', '/std:c11',
    src,
    ...(hasRes ? [resFile] : []),
    `/Fe:${out}`,
    'iphlpapi.lib', 'ws2_32.lib', 'shell32.lib', 'user32.lib', 'advapi32.lib',
  ];
  const r = spawnSync(cl, args, { cwd: outDir, stdio: 'inherit' });
  try { fs.rmSync(path.join(outDir, 'ak-cap.obj'), { force: true }); } catch {}
  if (hasRes) {
    try { fs.rmSync(resFile, { force: true }); } catch {}
  }
  if (r.status === 0) {
    console.log(`Built ${out} (${Math.round(fs.statSync(out).size / 1024)} KB${hasRes ? ', PE version+manifest' : ''}) via MSVC cl`);
    process.exit(0);
  }
  process.exit(r.status ?? 1);
}

if (fs.existsSync(out)) {
  console.warn('No C compiler found; reusing existing bin/ak-cap.exe');
  process.exit(0);
}

console.error('未找到 C 编译器（gcc / cl），无法编译 native/ak-cap/ak-cap.c');
process.exit(1);
