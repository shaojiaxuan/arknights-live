/**
 * 插件安全导入器：支持本地文件夹导入与 .zip 压缩包解压导入。
 *
 * 全部先在隔离暂存目录展开并运行完整 schema/CSS/路径安全校验，
 * 通过后再原子替换安装到 plugins/<plugin-id>/，彻底杜绝半截写入、符号链接覆盖与 ZIP 路径穿越。
 */
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { extractZipEntries, isSafeRelPath } from '../updater';
import {
  MAX_ASSET_FILE_BYTES,
  MAX_IMPORT_ZIP_BYTES,
  MAX_MANIFEST_BYTES,
  MAX_PLUGIN_FILES,
  MAX_PLUGIN_TOTAL_BYTES,
  isStrictlyInsideDir,
  isValidPluginId,
  resolveSafePluginFile,
} from './security';
import { validatePluginDirectory } from './validator';

export interface ImportPreparedResult {
  ok: true;
  pluginId: string;
  name: string;
  version: string;
  conflict?: {
    pluginId: string;
    name: string;
    existingVersion?: string;
    incomingVersion?: string;
  };
}

export interface ImportFailedResult {
  ok: false;
  error: string;
  conflict?: {
    pluginId: string;
    name: string;
    existingVersion?: string;
    incomingVersion?: string;
  };
}

function samePath(a: string, b: string): boolean {
  const ra = path.resolve(a);
  const rb = path.resolve(b);
  return process.platform === 'win32' ? ra.toLowerCase() === rb.toLowerCase() : ra === rb;
}

function lstatOrNull(p: string): fs.Stats | null {
  try {
    return fs.lstatSync(p);
  } catch {
    return null;
  }
}

function bestEffortRm(p: string): void {
  try {
    fs.rmSync(p, { recursive: true, force: true });
  } catch {
    /* best effort */
  }
}

function copyDirectorySafe(
  srcDir: string,
  destDir: string,
  limits: { maxFiles: number; maxTotalBytes: number; maxFileBytes: number },
): void {
  const srcLstat = fs.lstatSync(srcDir);
  if (srcLstat.isSymbolicLink() || !srcLstat.isDirectory()) {
    throw new Error('导入源目录无效或为符号链接');
  }
  fs.mkdirSync(destDir, { recursive: true });
  let files = 0;
  let totalBytes = 0;

  const walk = (curSrc: string, curDest: string, depth: number): void => {
    if (depth > 8) throw new Error('导入目录嵌套超过 8 层');
    for (const ent of fs.readdirSync(curSrc, { withFileTypes: true })) {
      if (!isSafeRelPath(ent.name)) {
        throw new Error(`导入目录包含非法文件名: ${ent.name}`);
      }
      const from = path.join(curSrc, ent.name);
      const to = path.join(curDest, ent.name);
      const lst = fs.lstatSync(from);
      if (lst.isSymbolicLink()) {
        throw new Error(`导入目录禁止包含符号链接: ${ent.name}`);
      }
      if (lst.isDirectory()) {
        fs.mkdirSync(to, { recursive: true });
        walk(from, to, depth + 1);
      } else if (lst.isFile()) {
        files += 1;
        totalBytes += lst.size;
        if (files > limits.maxFiles) throw new Error(`插件文件数超过上限 (${limits.maxFiles})`);
        if (lst.size > limits.maxFileBytes) throw new Error(`单文件体积超限: ${ent.name}`);
        if (totalBytes > limits.maxTotalBytes) throw new Error('插件总体积超过上限');
        fs.copyFileSync(from, to);
      }
    }
  };

  walk(srcDir, destDir, 0);
}

function isZipMetadataJunk(relPath: string): boolean {
  const parts = relPath.split('/');
  if (parts[0] === '__MACOSX') return true;
  const base = parts[parts.length - 1];
  return base === '.DS_Store' || base.startsWith('._');
}

/** 清理 macOS Finder 冗余元数据并在单一顶层目录下含 plugin.json 时自动剥离该顶层目录。 */
function normalizeZipEntries(rawEntries: Map<string, Buffer>): Map<string, Buffer> {
  const cleaned = new Map<string, Buffer>();
  for (const [key, buf] of rawEntries.entries()) {
    if (isZipMetadataJunk(key)) continue;
    cleaned.set(key, buf);
  }
  if (cleaned.has('plugin.json')) return cleaned;

  const topSegments = new Set<string>();
  const topLower = new Set<string>();
  for (const key of cleaned.keys()) {
    const slash = key.indexOf('/');
    if (slash <= 0) return cleaned;
    const seg = key.slice(0, slash);
    topSegments.add(seg);
    topLower.add(seg.toLowerCase());
    if (topSegments.size > 1) return cleaned;
  }
  if (topSegments.size !== 1 || topLower.size !== 1) return cleaned;

  const prefix = `${[...topSegments][0]}/`;
  if (!cleaned.has(`${prefix}plugin.json`)) return cleaned;

  const stripped = new Map<string, Buffer>();
  const seenLower = new Set<string>();
  for (const [key, buf] of cleaned.entries()) {
    const nextKey = key.slice(prefix.length);
    if (!nextKey || !isSafeRelPath(nextKey)) {
      throw new Error(`ZIP 解包后路径非法: ${key}`);
    }
    const low = nextKey.toLowerCase();
    if (seenLower.has(low)) {
      throw new Error(`ZIP 解包后存在大小写冲突条目: ${nextKey}`);
    }
    seenLower.add(low);
    stripped.set(nextKey, buf);
  }
  return stripped;
}

function readExistingVersion(targetDir: string): string | undefined {
  const checked = resolveSafePluginFile(targetDir, 'plugin.json', {
    allowedExtensions: ['.json'],
    maxBytes: MAX_MANIFEST_BYTES,
  });
  if (!checked.ok) return undefined;
  try {
    const raw = JSON.parse(fs.readFileSync(checked.realPath, 'utf8'));
    return typeof raw?.version === 'string' ? raw.version.trim() : undefined;
  } catch {
    return undefined;
  }
}

function installFromStagedDir(
  stagedDir: string,
  pluginsDir: string,
  opts: { overwrite?: boolean; currentAppVersion: string },
): ImportPreparedResult | ImportFailedResult {
  const checked = validatePluginDirectory(stagedDir, {
    requireDirNameMatchId: false,
    currentAppVersion: opts.currentAppVersion,
  });

  if (checked.record.status === 'error' || !checked.record.manifest) {
    return {
      ok: false,
      error: checked.record.errors.join('；') || '插件校验失败',
    };
  }
  if (checked.record.status === 'unsupported') {
    return {
      ok: false,
      error: checked.record.warnings.join('；') || '当前版本暂不支持该插件',
    };
  }

  const { id, name, version } = checked.record.manifest;
  if (!isValidPluginId(id)) {
    return { ok: false, error: `非法插件 ID: ${id}` };
  }

  fs.mkdirSync(pluginsDir, { recursive: true });
  const targetDir = path.join(pluginsDir, id);
  if (!isStrictlyInsideDir(pluginsDir, targetDir)) {
    return { ok: false, error: '目标安装路径越界，已拦截' };
  }

  const existingStat = lstatOrNull(targetDir);
  if (existingStat) {
    if (existingStat.isSymbolicLink()) {
      return { ok: false, error: `目标路径 "${id}" 为符号链接，已拒绝覆盖` };
    }
    if (!opts.overwrite) {
      return {
        ok: false,
        error: `已存在同 ID 插件 "${id}"，请确认是否覆盖`,
        conflict: {
          pluginId: id,
          name,
          existingVersion: readExistingVersion(targetDir),
          incomingVersion: version,
        },
      };
    }
  }

  const stamp = `${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
  const backupDir = existingStat ? path.join(pluginsDir, `.backup-${id}-${stamp}`) : null;
  const localTempDir = path.join(pluginsDir, `.install-${id}-${stamp}`);
  let movedExistingToBackup = false;

  try {
    copyDirectorySafe(stagedDir, localTempDir, {
      maxFiles: MAX_PLUGIN_FILES,
      maxTotalBytes: MAX_PLUGIN_TOTAL_BYTES,
      maxFileBytes: MAX_ASSET_FILE_BYTES,
    });
    if (backupDir) {
      fs.renameSync(targetDir, backupDir);
      movedExistingToBackup = true;
    }
    fs.renameSync(localTempDir, targetDir);
  } catch (err) {
    // 先尝试无损回滚原插件，再清理临时目录（各自隔离 try/catch 避免二次异常打断回滚）
    if (movedExistingToBackup && backupDir && lstatOrNull(backupDir) && !lstatOrNull(targetDir)) {
      try {
        fs.renameSync(backupDir, targetDir);
      } catch {
        /* best effort rollback */
      }
    }
    bestEffortRm(localTempDir);
    return {
      ok: false,
      error: `写入插件目录失败: ${err instanceof Error ? err.message : String(err)}`,
    };
  }

  // 新插件已原子落盘，清理旧备份失败不再回滚或报错
  if (backupDir) {
    bestEffortRm(backupDir);
  }
  return { ok: true, pluginId: id, name, version };
}

export function importPluginFromFolder(
  sourceFolder: string,
  pluginsDir: string,
  opts: { overwrite?: boolean; currentAppVersion: string },
): ImportPreparedResult | ImportFailedResult {
  const resolvedSource = path.resolve(sourceFolder);
  const srcStat = lstatOrNull(resolvedSource);
  if (!srcStat || srcStat.isSymbolicLink() || !srcStat.isDirectory()) {
    return { ok: false, error: '所选插件文件夹不存在、无效或为符号链接' };
  }
  const resolvedPluginsDir = path.resolve(pluginsDir);
  if (samePath(resolvedSource, resolvedPluginsDir) || isStrictlyInsideDir(resolvedSource, resolvedPluginsDir)) {
    return { ok: false, error: '请选择单个插件文件夹，而非 plugins 根目录或其上级目录' };
  }

  let stageRoot: string | null = null;
  try {
    stageRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-plugin-import-'));
    const stageDir = path.join(stageRoot, 'pkg');
    copyDirectorySafe(resolvedSource, stageDir, {
      maxFiles: MAX_PLUGIN_FILES,
      maxTotalBytes: MAX_PLUGIN_TOTAL_BYTES,
      maxFileBytes: MAX_ASSET_FILE_BYTES,
    });
    return installFromStagedDir(stageDir, resolvedPluginsDir, opts);
  } catch (err) {
    return { ok: false, error: err instanceof Error ? err.message : String(err) };
  } finally {
    if (stageRoot) bestEffortRm(stageRoot);
  }
}

export function importPluginFromZip(
  zipFilePath: string,
  pluginsDir: string,
  opts: { overwrite?: boolean; currentAppVersion: string },
): ImportPreparedResult | ImportFailedResult {
  const resolvedZip = path.resolve(zipFilePath);
  const lst = lstatOrNull(resolvedZip);
  if (!lst || lst.isSymbolicLink() || !lst.isFile()) {
    return { ok: false, error: '所选 ZIP 文件不存在或不是常规文件' };
  }

  let rawBuf: Buffer;
  let fd: number | null = null;
  try {
    fd = fs.openSync(resolvedZip, 'r');
    const st = fs.fstatSync(fd);
    if (!st.isFile()) {
      return { ok: false, error: '所选路径不是常规 ZIP 文件' };
    }
    if (st.size > MAX_IMPORT_ZIP_BYTES) {
      return {
        ok: false,
        error: `ZIP 压缩包体积超限（上限 ${Math.round(MAX_IMPORT_ZIP_BYTES / (1024 * 1024))} MB）`,
      };
    }
    rawBuf = fs.readFileSync(fd);
  } catch (err) {
    return { ok: false, error: `读取 ZIP 文件失败: ${err instanceof Error ? err.message : String(err)}` };
  } finally {
    if (fd !== null) {
      try {
        fs.closeSync(fd);
      } catch {
        /* ignore */
      }
    }
  }

  let stageRoot: string | null = null;
  try {
    const rawEntries = extractZipEntries(rawBuf, {
      maxEntryBytes: MAX_ASSET_FILE_BYTES,
      maxTotalBytes: MAX_PLUGIN_TOTAL_BYTES,
      // 允许目录项与 __MACOSX 冗余条目占少量额度，剥离后再严格卡 MAX_PLUGIN_FILES
      maxEntries: MAX_PLUGIN_FILES * 2,
    });
    const entries = normalizeZipEntries(rawEntries);
    if (entries.size > MAX_PLUGIN_FILES) {
      return { ok: false, error: `ZIP 插件文件数超过上限 (${MAX_PLUGIN_FILES})` };
    }

    stageRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-plugin-zip-'));
    const stageDir = path.join(stageRoot, 'pkg');
    fs.mkdirSync(stageDir, { recursive: true });
    for (const [rel, buf] of entries.entries()) {
      const dest = path.join(stageDir, rel);
      if (!isStrictlyInsideDir(stageDir, dest)) {
        throw new Error(`ZIP 解压目标越界: ${rel}`);
      }
      fs.mkdirSync(path.dirname(dest), { recursive: true });
      fs.writeFileSync(dest, buf);
    }
    return installFromStagedDir(stageDir, path.resolve(pluginsDir), opts);
  } catch (err) {
    return { ok: false, error: `导入 ZIP 插件失败: ${err instanceof Error ? err.message : String(err)}` };
  } finally {
    if (stageRoot) bestEffortRm(stageRoot);
  }
}
