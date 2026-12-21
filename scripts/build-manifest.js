/**
 * 生成与校验分层元数据清单 `resources/app-manifest.json`。
 *
 * 作为未来增量补丁与在线热更的统一契约：
 *  - 记录 schemaVersion / appVersion / electronVersion / arch / builtAt / simUpstream
 *  - 按 3 个清晰分层统计文件数与总字节数：
 *      core   : app/, bin/, scripts/, LICENSE, ASSETS.md
 *      sim    : vendor/stronghold-sim/
 *      assets : assets/
 *  - 提供完整文件级 { size, sha256 } 映射，并支持自动归档到 release/manifests/
 *
 * 用法：
 *   node scripts/build-manifest.js [resourcesDir] [--archive] [--verify]
 */
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

const LAYER_DEFS = {
  core: ['app', 'bin', 'scripts', 'LICENSE', 'ASSETS.md'],
  sim: ['vendor/stronghold-sim', 'vendor/placement-solver'],
  assets: ['assets'],
};

function toPosix(rel) {
  return rel.split(path.sep).join('/');
}

function sha256File(filePath) {
  const hash = crypto.createHash('sha256');
  hash.update(fs.readFileSync(filePath));
  return hash.digest('hex');
}

function walkRootEntry(resourcesDir, entryRel, out) {
  const full = path.join(resourcesDir, entryRel);
  if (!fs.existsSync(full)) return;
  const st = fs.statSync(full);
  if (st.isFile()) {
    out.push(toPosix(entryRel));
    return;
  }
  if (!st.isDirectory()) return;
  const stack = [entryRel];
  while (stack.length) {
    const curRel = stack.pop();
    const curFull = path.join(resourcesDir, curRel);
    const items = fs.readdirSync(curFull, { withFileTypes: true });
    for (const it of items) {
      const nextRel = path.join(curRel, it.name);
      if (it.isDirectory()) stack.push(nextRel);
      else if (it.isFile()) out.push(toPosix(nextRel));
    }
  }
}

function readElectronVersion(projectRoot) {
  const installedPkg = path.join(projectRoot, 'node_modules', 'electron', 'package.json');
  try {
    if (fs.existsSync(installedPkg)) {
      const v = JSON.parse(fs.readFileSync(installedPkg, 'utf8')).version;
      if (typeof v === 'string' && v.trim()) return v.trim();
    }
  } catch { /* ignore */ }
  try {
    const pkg = JSON.parse(fs.readFileSync(path.join(projectRoot, 'package.json'), 'utf8'));
    const raw = pkg.devDependencies?.electron || pkg.dependencies?.electron || '';
    return String(raw).replace(/^[^\d]*/, '').trim() || 'unknown';
  } catch {
    return 'unknown';
  }
}

function readAppVersion(resourcesDir, projectRoot) {
  for (const p of [
    path.join(resourcesDir, 'app', 'package.json'),
    path.join(projectRoot, 'package.json'),
  ]) {
    try {
      if (fs.existsSync(p)) {
        const v = JSON.parse(fs.readFileSync(p, 'utf8')).version;
        if (typeof v === 'string' && v.trim()) return v.trim();
      }
    } catch { /* ignore */ }
  }
  return '0.0.0';
}

function readSimUpstream(resourcesDir) {
  const upPath = path.join(resourcesDir, 'vendor', 'stronghold-sim', 'UPSTREAM.json');
  if (!fs.existsSync(upPath)) return null;
  try {
    const up = JSON.parse(fs.readFileSync(upPath, 'utf8'));
    const commit = typeof up.commit === 'string' && up.commit ? up.commit.slice(0, 8) : null;
    const commitDate = typeof up.commitDate === 'string' && up.commitDate ? up.commitDate : null;
    if (!commit && !commitDate) return null;
    return { commit, commitDate };
  } catch {
    return null;
  }
}

function formatStamp(d = new Date()) {
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}_${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
}

function classifyLayer(relPosix) {
  for (const [layer, roots] of Object.entries(LAYER_DEFS)) {
    for (const r of roots) {
      if (relPosix === r || relPosix.startsWith(`${r}/`)) return layer;
    }
  }
  return null;
}

/**
 * 扫描 resourcesDir 并生成 `resources/app-manifest.json`。
 */
function generateManifest(resourcesDir, opts = {}) {
  const projectRoot = opts.projectRoot || path.resolve(__dirname, '..');
  const arch = opts.arch || 'x64';
  const resolvedRes = path.resolve(resourcesDir);
  if (!fs.existsSync(resolvedRes)) {
    throw new Error(`resources 目录不存在: ${resolvedRes}`);
  }

  const layerStats = {};
  const allRelPaths = new Set();

  for (const [layerName, roots] of Object.entries(LAYER_DEFS)) {
    const list = [];
    for (const r of roots) {
      walkRootEntry(resolvedRes, r, list);
    }
    list.sort();
    layerStats[layerName] = {
      roots: [...roots],
      fileCount: list.length,
      totalBytes: 0,
    };
    for (const rel of list) allRelPaths.add(rel);
  }

  const sortedFiles = [...allRelPaths].sort();
  const files = {};
  for (const rel of sortedFiles) {
    const full = path.join(resolvedRes, rel);
    const size = fs.statSync(full).size;
    const sha256 = sha256File(full);
    files[rel] = { size, sha256 };
    const layer = classifyLayer(rel);
    if (layer && layerStats[layer]) {
      layerStats[layer].totalBytes += size;
    }
  }

  const now = new Date();
  const appVersion = readAppVersion(resolvedRes, projectRoot);
  const manifest = {
    schemaVersion: 1,
    appVersion,
    electronVersion: readElectronVersion(projectRoot),
    arch,
    builtAt: now.toISOString(),
    simUpstream: readSimUpstream(resolvedRes),
    layers: layerStats,
    files,
  };

  const outFile = path.join(resolvedRes, 'app-manifest.json');
  const jsonText = JSON.stringify(manifest, null, 2) + '\n';
  fs.writeFileSync(outFile, jsonText, 'utf8');

  let archiveFile = null;
  if (opts.archive) {
    const archiveDir = opts.archiveDir || path.join(projectRoot, 'release', 'manifests');
    fs.mkdirSync(archiveDir, { recursive: true });
    archiveFile = path.join(archiveDir, `manifest-v${appVersion}-${formatStamp(now)}.json`);
    fs.writeFileSync(archiveFile, jsonText, 'utf8');
  }

  return { manifest, outFile, archiveFile };
}

/**
 * 校验 resourcesDir/app-manifest.json 与磁盘实际文件的一致性。
 */
function verifyManifest(resourcesDir) {
  const resolvedRes = path.resolve(resourcesDir);
  const manifestFile = path.join(resolvedRes, 'app-manifest.json');
  if (!fs.existsSync(manifestFile)) {
    throw new Error(`缺少清单文件: ${manifestFile}`);
  }
  const m = JSON.parse(fs.readFileSync(manifestFile, 'utf8'));
  if (m.schemaVersion !== 1) throw new Error(`不支持的 schemaVersion: ${m.schemaVersion}`);
  if (!m.appVersion || !m.electronVersion || !m.files || typeof m.files !== 'object') {
    throw new Error('app-manifest.json 缺少必要顶层字段');
  }

  const counted = {
    core: { fileCount: 0, totalBytes: 0 },
    sim: { fileCount: 0, totalBytes: 0 },
    assets: { fileCount: 0, totalBytes: 0 },
  };
  let checked = 0;

  for (const [rel, meta] of Object.entries(m.files)) {
    const full = path.join(resolvedRes, rel);
    if (!fs.existsSync(full)) {
      throw new Error(`清单文件缺失: ${rel}`);
    }
    const st = fs.statSync(full);
    if (st.size !== meta.size) {
      throw new Error(`文件体积不匹配: ${rel} (expected ${meta.size}, actual ${st.size})`);
    }
    const digest = sha256File(full);
    if (digest !== meta.sha256) {
      throw new Error(`文件 sha256 不匹配: ${rel}`);
    }
    const layer = classifyLayer(rel);
    if (layer && counted[layer]) {
      counted[layer].fileCount += 1;
      counted[layer].totalBytes += st.size;
    }
    checked += 1;
  }

  for (const [layer, stats] of Object.entries(counted)) {
    const declared = m.layers?.[layer];
    if (!declared) throw new Error(`清单缺少层定义: ${layer}`);
    if (declared.fileCount !== stats.fileCount || declared.totalBytes !== stats.totalBytes) {
      throw new Error(
        `层 ${layer} 统计不一致 (declared ${declared.fileCount}/${declared.totalBytes}, actual ${stats.fileCount}/${stats.totalBytes})`,
      );
    }
  }

  return { checked, manifest: m };
}

module.exports = {
  LAYER_DEFS,
  classifyLayer,
  generateManifest,
  verifyManifest,
};

if (require.main === module) {
  const args = process.argv.slice(2);
  const doArchive = args.includes('--archive');
  const doVerify = args.includes('--verify');
  const posDir = args.find((a) => !a.startsWith('--'));
  const root = path.resolve(__dirname, '..');
  const resDir = posDir ? path.resolve(posDir) : path.join(root, 'release', 'win-unpacked', 'resources');

  if (doVerify) {
    const res = verifyManifest(resDir);
    console.log(
      `PASS app-manifest.json verified (${res.checked} files, v${res.manifest.appVersion}, electron ${res.manifest.electronVersion})`,
    );
  } else {
    const { manifest, outFile, archiveFile } = generateManifest(resDir, {
      projectRoot: root,
      archive: doArchive,
    });
    const mb = (b) => (b / (1024 * 1024)).toFixed(2);
    console.log(
      `Generated ${outFile} (v${manifest.appVersion}, electron ${manifest.electronVersion}):`,
    );
    for (const [name, info] of Object.entries(manifest.layers)) {
      console.log(`  - ${name.padEnd(7)}: ${String(info.fileCount).padStart(4)} files, ${mb(info.totalBytes).padStart(6)} MB`);
    }
    if (archiveFile) console.log(`Archived manifest: ${archiveFile}`);
  }
}
