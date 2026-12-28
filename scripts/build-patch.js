/**
 * 增量补丁包生成器：从 `release/win-unpacked/resources/` 产出轻量化覆盖升级包。
 *
 * 用法：
 *   node scripts/build-patch.js [options]
 *     --resources <dir>          源 resources 目录（默认 release/win-unpacked/resources）
 *     --base-manifest <file>     旧版 app-manifest.json（可选；提供时自动比对 sim 与 assets 差异并记录 removedFiles）
 *     --minimum-manifest <file>  指定差异基线时，额外覆盖最低支持版本的变更
 *     --include-sim              包含推演核心（默认开启）
 *     --code-only                仅打包代码/UI/脚本/工具（不含 vendor/stronghold-sim 与 assets，体积 < 1.2 MB）
 *     --out <zipPath>            自定义输出路径（默认 release/arknights-live-<ver>-patch-win-x64.zip）
 *     --force-electron-mismatch  忽略 base-manifest 与当前 electronVersion 不一致错误
 *
 * 老玩家手工升级方式：
 *   直接将补丁包解压覆盖到旧版 `arknights-live` 根目录即可（包内根路径为 `resources/...`）。
 */
const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');
const { classifyLayer, generateManifest, verifyManifest } = require('./build-manifest');

// 标准 IEEE 802.3 CRC32 表
const CRC32_TABLE = (() => {
  const tbl = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) {
      c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    }
    tbl[i] = c >>> 0;
  }
  return tbl;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC32_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function toDosTimeDate(date) {
  const d = date instanceof Date ? date : new Date();
  const year = Math.max(1980, d.getFullYear()) - 1980;
  const dosDate = ((year & 0x7f) << 9) | (((d.getMonth() + 1) & 0x0f) << 5) | (d.getDate() & 0x1f);
  const dosTime = ((d.getHours() & 0x1f) << 11) | ((d.getMinutes() & 0x3f) << 5) | ((d.getSeconds() >> 1) & 0x1f);
  return { dosTime, dosDate };
}

/**
 * 纯 Node 高压缩率 ZIP 写入器（DEFLATE level 9 + UTF-8 文件名标志 0x0800，兼容 Windows 资源管理器与 Expand-Archive）。
 * entries: Array<{ zipPath: string, data: Buffer, mtime?: Date }>
 */
function writeZipFile(outZipPath, entries) {
  const localParts = [];
  const centralParts = [];
  let offset = 0;

  for (const entry of entries) {
    const zipPath = entry.zipPath.replace(/\\/g, '/').replace(/^\/+/, '');
    const nameBuf = Buffer.from(zipPath, 'utf8');
    const raw = entry.data;
    const rawCrc = crc32(raw);
    const deflated = zlib.deflateRawSync(raw, { level: 9 });
    const useDeflate = deflated.length < raw.length;
    const payload = useDeflate ? deflated : raw;
    const method = useDeflate ? 8 : 0;
    const { dosTime, dosDate } = toDosTimeDate(entry.mtime);

    const localHdr = Buffer.alloc(30);
    localHdr.writeUInt32LE(0x04034b50, 0);
    localHdr.writeUInt16LE(20, 4);
    localHdr.writeUInt16LE(0x0800, 6); // UTF-8
    localHdr.writeUInt16LE(method, 8);
    localHdr.writeUInt16LE(dosTime, 10);
    localHdr.writeUInt16LE(dosDate, 12);
    localHdr.writeUInt32LE(rawCrc, 14);
    localHdr.writeUInt32LE(payload.length, 18);
    localHdr.writeUInt32LE(raw.length, 22);
    localHdr.writeUInt16LE(nameBuf.length, 26);
    localHdr.writeUInt16LE(0, 28);

    const centralHdr = Buffer.alloc(46);
    centralHdr.writeUInt32LE(0x02014b50, 0);
    centralHdr.writeUInt16LE(0x0014, 4);
    centralHdr.writeUInt16LE(20, 6);
    centralHdr.writeUInt16LE(0x0800, 8);
    centralHdr.writeUInt16LE(method, 10);
    centralHdr.writeUInt16LE(dosTime, 12);
    centralHdr.writeUInt16LE(dosDate, 14);
    centralHdr.writeUInt32LE(rawCrc, 16);
    centralHdr.writeUInt32LE(payload.length, 20);
    centralHdr.writeUInt32LE(raw.length, 24);
    centralHdr.writeUInt16LE(nameBuf.length, 28);
    centralHdr.writeUInt16LE(0, 30);
    centralHdr.writeUInt16LE(0, 32);
    centralHdr.writeUInt16LE(0, 34);
    centralHdr.writeUInt16LE(0, 36);
    centralHdr.writeUInt32LE(0, 38);
    centralHdr.writeUInt32LE(offset, 42);

    localParts.push(localHdr, nameBuf, payload);
    centralParts.push(centralHdr, nameBuf);
    offset += localHdr.length + nameBuf.length + payload.length;
  }

  const centralBuf = Buffer.concat(centralParts);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(centralBuf.length, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);

  fs.mkdirSync(path.dirname(outZipPath), { recursive: true });
  fs.writeFileSync(outZipPath, Buffer.concat([...localParts, centralBuf, eocd]));
}

function buildPatch(opts = {}) {
  const root = opts.projectRoot || path.resolve(__dirname, '..');
  const resourcesDir = path.resolve(opts.resourcesDir || path.join(root, 'release', 'win-unpacked', 'resources'));
  if (!fs.existsSync(resourcesDir)) {
    throw new Error(`找不到源 resources 目录：${resourcesDir}（请先执行 pack:dir / pack:zip）`);
  }

  const manifestPath = path.join(resourcesDir, 'app-manifest.json');
  if (!fs.existsSync(manifestPath)) {
    generateManifest(resourcesDir, { projectRoot: root, archive: false });
  }
  const { manifest: curManifest } = verifyManifest(resourcesDir);

  const includeSim = opts.codeOnly ? false : (opts.includeSim !== false);
  let baseManifest = null;
  if (opts.baseManifest) {
    const basePath = path.resolve(opts.baseManifest);
    if (!fs.existsSync(basePath)) throw new Error(`找不到基线清单：${basePath}`);
    baseManifest = JSON.parse(fs.readFileSync(basePath, 'utf8'));
    if (
      baseManifest.electronVersion &&
      curManifest.electronVersion &&
      baseManifest.electronVersion !== curManifest.electronVersion &&
      !opts.forceElectronMismatch
    ) {
      throw new Error(
        `Electron 运行时版本不一致（基线 ${baseManifest.electronVersion} vs 当前 ${curManifest.electronVersion}），` +
          '无法制作增量补丁包，请分发完整便携包（或传 --force-electron-mismatch 强制继续）。',
      );
    }
  }

  // 通用补丁保留完整 core 和 sim，资源按最早支持的完整包做累计差分。
  const assetBase = require('./patch-assets.json');
  if (!baseManifest && !opts.codeOnly && curManifest.electronVersion !== assetBase.electronVersion) {
    throw new Error('Electron 底座已变化，请更新 scripts/patch-assets.json 并分发完整包');
  }
  const selected = new Set();
  const baseFiles = baseManifest?.files || null;
  const minimumFiles = opts.minimumManifest ? JSON.parse(fs.readFileSync(opts.minimumManifest)).files : null;
  const neededByMinimum = (rel, meta) => minimumFiles && minimumFiles[rel]?.sha256 !== meta.sha256;
  let coreCount = 0;
  let simCount = 0;
  let assetCount = 0;

  for (const [rel, meta] of Object.entries(curManifest.files)) {
    const layer = classifyLayer(rel);
    if (layer === 'core') {
      // 核心代码/UI/脚本/工具始终完整打入，保证直接覆盖旧版时自洽
      selected.add(rel);
      coreCount += 1;
    } else if (layer === 'sim' && includeSim) {
      if (!baseFiles || baseFiles[rel]?.sha256 !== meta.sha256 || neededByMinimum(rel, meta)) {
        selected.add(rel);
        simCount += 1;
      }
    } else if (layer === 'assets' && !opts.codeOnly) {
      // v0.2.7 的补丁写了完整清单却漏发新增资源，不能只信该版本的清单。
      const cumulative = assetBase.sha256[rel] !== meta.sha256;
      const changed = baseFiles ? baseFiles[rel]?.sha256 !== meta.sha256 : cumulative;
      if (changed || neededByMinimum(rel, meta) || (baseManifest?.appVersion === '0.2.7' && cumulative)) {
        selected.add(rel);
        assetCount += 1;
      }
    }
  }

  const removedFiles = [];
  if (baseFiles) {
    for (const rel of Object.keys(baseFiles)) {
      if (curManifest.files[rel]) continue;
      const layer = classifyLayer(rel);
      if (layer === 'sim' && !includeSim) continue;
      if (layer === 'assets' && opts.codeOnly) continue;
      removedFiles.push(rel);
    }
    removedFiles.sort();
  }

  const entries = [];
  const sortedRel = [...selected].sort();
  for (const rel of sortedRel) {
    const full = path.join(resourcesDir, rel);
    const st = fs.statSync(full);
    entries.push({
      zipPath: `resources/${rel}`,
      data: fs.readFileSync(full),
      mtime: st.mtime,
    });
  }

  // 写入当前完整 app-manifest.json
  entries.push({
    zipPath: 'resources/app-manifest.json',
    data: fs.readFileSync(manifestPath),
    mtime: new Date(),
  });

  // 写入补丁元数据 patch-meta.json
  const patchMeta = {
    schemaVersion: 1,
    kind: opts.codeOnly ? 'code-only' : (baseManifest ? 'diff' : 'core+sim+assets'),
    assetBaseVersion: opts.codeOnly ? null : (baseManifest?.appVersion ?? assetBase.appVersion),
    fromVersion: baseManifest?.appVersion ?? null,
    toVersion: curManifest.appVersion,
    requiredElectronVersion: curManifest.electronVersion,
    arch: curManifest.arch || 'x64',
    builtAt: new Date().toISOString(),
    counts: {
      core: coreCount,
      sim: simCount,
      assets: assetCount,
      totalFiles: sortedRel.length,
    },
    removedFiles,
  };
  entries.push({
    zipPath: 'resources/patch-meta.json',
    data: Buffer.from(JSON.stringify(patchMeta, null, 2) + '\n', 'utf8'),
    mtime: new Date(),
  });

  const defaultName = opts.codeOnly
    ? `arknights-live-${curManifest.appVersion}-code-patch-win-${curManifest.arch || 'x64'}.zip`
    : `arknights-live-${curManifest.appVersion}-patch-win-${curManifest.arch || 'x64'}.zip`;
  const outZip = path.resolve(opts.out || path.join(root, 'release', defaultName));

  writeZipFile(outZip, entries);
  const zipBytes = fs.statSync(outZip).size;
  return { outZip, zipBytes, patchMeta };
}

module.exports = { buildPatch, writeZipFile };

if (require.main === module) {
  const args = process.argv.slice(2);
  const opts = {
    codeOnly: args.includes('--code-only'),
    includeSim: !args.includes('--code-only'),
    forceElectronMismatch: args.includes('--force-electron-mismatch'),
  };
  for (let i = 0; i < args.length; i++) {
    if (args[i] === '--resources' && args[i + 1]) opts.resourcesDir = args[++i];
    else if (args[i] === '--base-manifest' && args[i + 1]) opts.baseManifest = args[++i];
    else if (args[i] === '--minimum-manifest' && args[i + 1]) opts.minimumManifest = args[++i];
    else if (args[i] === '--out' && args[i + 1]) opts.out = args[++i];
    else if (args[i] === '--include-sim') opts.includeSim = true;
  }

  try {
    const { outZip, zipBytes, patchMeta } = buildPatch(opts);
    const mb = (zipBytes / (1024 * 1024)).toFixed(2);
    console.log(`增量补丁包生成成功：${outZip} (${mb} MB)`);
    console.log(
      `  类型=${patchMeta.kind} | 目标版本=v${patchMeta.toVersion} | Electron=${patchMeta.requiredElectronVersion} | ` +
        `core=${patchMeta.counts.core} / sim=${patchMeta.counts.sim} / assets=${patchMeta.counts.assets} / removed=${patchMeta.removedFiles.length}`,
    );
  } catch (err) {
    console.error('增量补丁包生成失败:', err instanceof Error ? err.message : err);
    process.exit(1);
  }
}
