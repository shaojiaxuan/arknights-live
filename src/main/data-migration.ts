import fs from 'node:fs';
import { randomUUID } from 'node:crypto';
import path from 'node:path';
import { careerDbName } from './career-db';

type Source = { recordsDir: string; careerDir: string };
const markerName = '.ak-migration-incomplete';
const legacyCache = 'skland-garrison-cache.json';
const sqliteFiles = [careerDbName, ...['-wal', '-shm', '-journal'].map(s => careerDbName + s)];
const dataFiles = [...sqliteFiles, legacyCache, 'career-summary-v2.json', 'career-summary-v3.json'];

function absolute(dir: string): string {
  if (!path.isAbsolute(dir)) throw new Error('数据目录必须是绝对路径');
  return path.resolve(dir);
}

function stat(file: string) {
  return fs.lstatSync(file, { throwIfNoEntry: false });
}

/** 新目录可能还不存在。解析最近的既有父级，不能用链接绕过嵌套检查。 */
function resolveRoot(dir: string) {
  const requested = absolute(dir);
  let parent = requested;
  while (!stat(parent)) {
    const next = path.dirname(parent);
    if (parent === next) throw new Error('数据目录所在的磁盘不可用');
    parent = next;
  }
  if (!fs.statSync(parent).isDirectory()) throw new Error('数据目录不是文件夹');
  const root = path.resolve(fs.realpathSync.native(parent), path.relative(parent, requested));
  return { root, parent };
}

function contains(parent: string, file: string): boolean {
  const rel = path.relative(parent, file);
  return !path.isAbsolute(rel) && rel !== '..' && !rel.startsWith('..' + path.sep);
}

function validateEntry(file: string, directory: boolean) {
  const item = stat(file);
  if (item && !(directory ? item.isDirectory() : item.isFile())) {
    throw new Error('数据目录包含链接或类型异常的路径：' + file);
  }
  return item;
}

/** Windows 下 access 不能完整反映 ACL。独占创建后删除自己的探针，已有 DB 只打开不写入。 */
function checkWritableDirectory(dir: string): void {
  const file = path.join(dir, '.ak-write-' + randomUUID());
  const fd = fs.openSync(file, 'wx', 0o600);
  try {
    fs.writeSync(fd, 'ok');
  } finally {
    fs.closeSync(fd);
    fs.unlinkSync(file);
  }
}

function validateCareer(dir: string): void {
  for (const name of [...sqliteFiles, legacyCache]) validateEntry(path.join(dir, name), false);
  if (!stat(path.join(dir, careerDbName)) && sqliteFiles.slice(1).some(name => stat(path.join(dir, name)))) {
    throw new Error('生涯数据库缺失，仅发现日志文件，无法安全切换数据目录');
  }
}

function requireEmptyDestination(root: string): void {
  for (const name of ['records', ...dataFiles]) {
    if (stat(path.join(root, name))) throw new Error('目标已有数据，迁移不会覆盖：' + name);
  }
}

/** 配置保存前和启动时复用。直接切换不遍历全部录包，迁移必须独占所有数据路径。 */
export function assertDataTarget(targetRoot: string, migrate: boolean): void {
  const { root, parent } = resolveRoot(targetRoot);
  if (stat(path.join(root, markerName))) throw new Error('此目录有未完成的数据迁移，请核对数据后选择其他目录');
  if (migrate) requireEmptyDestination(root);
  checkWritableDirectory(parent);
  if (migrate) return;
  const records = path.join(root, 'records');
  if (validateEntry(records, true)) {
    checkWritableDirectory(records);
    for (const name of ['live', 'markers', 'videos']) {
      const sub = path.join(records, name);
      if (validateEntry(sub, true)) checkWritableDirectory(sub);
    }
  }
  validateCareer(root);
  for (const name of ['career-summary-v2.json', 'career-summary-v3.json']) validateEntry(path.join(root, name), false);
  const database = path.join(root, careerDbName);
  if (stat(database)) fs.closeSync(fs.openSync(database, 'r+'));
}

export function assertMigrationSource(source: Source, targetRoot: string): void {
  const { root: records } = resolveRoot(source.recordsDir);
  const { root: career } = resolveRoot(source.careerDir);
  const { root: target } = resolveRoot(targetRoot);
  if (contains(records, target) || contains(target, records) || contains(target, career)) {
    throw new Error('迁移目录与原数据目录重叠，不能嵌套迁移');
  }
  // careerDir 可能就是默认 userData，允许在其中新建独立的数据目录。
  validateCareer(career);
}

function exportCareer(file: string, output: string): void {
  const { DatabaseSync } = require('node:sqlite') as typeof import('node:sqlite');
  const db = new DatabaseSync(file, { readOnly: true, allowExtension: false });
  try {
    db.exec('PRAGMA trusted_schema=OFF; PRAGMA busy_timeout=5000;');
    // 以一个数据库快照读取已提交的 WAL，参数绑定也兼容带单引号的目录。
    db.prepare('VACUUM INTO ?').run(output);
  } finally {
    db.close();
  }
}

/**
 * 重启后、抓包及生涯库启动前执行。独占标记既是中断保护，也是 SQLite 的暂存目录。
 * 只创建新文件，任何情况下均不移动或删除源数据。
 */
export function migrateLocalData(source: Source, targetRoot: string): void {
  assertMigrationSource(source, targetRoot);
  assertDataTarget(targetRoot, true);
  const { root } = resolveRoot(targetRoot);
  const { root: records } = resolveRoot(source.recordsDir);
  const { root: career } = resolveRoot(source.careerDir);
  const marker = path.join(root, markerName);
  const stage = path.join(marker, randomUUID() + '.db');
  const owned: { file: string; dev: bigint; ino: bigint; directory: boolean }[] = [];
  const remember = (file: string) => {
    const st = fs.lstatSync(file, { bigint: true });
    owned.push({ file, dev: st.dev, ino: st.ino, directory: st.isDirectory() });
  };
  function copyFile(from: string, to: string) {
    fs.copyFileSync(from, to, fs.constants.COPYFILE_EXCL);
    remember(to);
    const st = fs.statSync(from);
    fs.utimesSync(to, st.atime, st.mtime);
  }
  function copyRecords(from: string, to: string) {
    fs.mkdirSync(to);
    remember(to);
    if (from === records && !stat(from)) return;
    for (const name of fs.readdirSync(from)) {
      const file = path.join(from, name);
      const dest = path.join(to, name);
      const st = fs.lstatSync(file);
      if (st.isDirectory()) copyRecords(file, dest);
      else if (st.isFile()) copyFile(file, dest);
      else throw new Error('录包目录包含链接或特殊文件，已停止迁移：' + file);
    }
  }

  fs.mkdirSync(root, { recursive: true });
  fs.mkdirSync(marker, { mode: 0o700 });
  const lock = fs.lstatSync(marker, { bigint: true });
  const verifyMarker = () => {
    const current = fs.lstatSync(marker, { bigint: true });
    if (current.dev !== lock.dev || current.ino !== lock.ino || path.relative(marker, fs.realpathSync.native(marker))) {
      throw new Error('目标目录在迁移期间发生变化');
    }
  };
  try {
    // 获得独占标记后再次检查，防止此前已有另一进程完成迁移。
    verifyMarker();
    requireEmptyDestination(root);
    const database = path.join(career, careerDbName);
    if (stat(database)) {
      exportCareer(database, stage);
      copyFile(stage, path.join(root, careerDbName));
      verifyMarker();
      fs.unlinkSync(stage);
    }
    const old = path.join(career, legacyCache);
    if (stat(old)) copyFile(old, path.join(root, legacyCache));
    copyRecords(records, path.join(root, 'records'));
    verifyMarker();
    fs.rmdirSync(marker);
  } catch (error) {
    let complete = true;
    // 不递归删除目标目录。并发新增的文件、替换过的路径和原先的无关数据都必须保留。
    for (const { file, dev, ino, directory } of owned.reverse()) {
      try {
        const st = fs.lstatSync(file, { bigint: true, throwIfNoEntry: false });
        if (!st) continue;
        if (st.dev !== dev || st.ino !== ino || path.relative(file, fs.realpathSync.native(file))) {
          complete = false;
          continue;
        }
        if (directory) fs.rmdirSync(file);
        else fs.unlinkSync(file);
      } catch {
        complete = false;
      }
    }
    try {
      verifyMarker();
      if (stat(stage)) fs.unlinkSync(stage);
      if (complete) fs.rmdirSync(marker);
    } catch {
      complete = false;
    }
    if (!complete) throw new Error('迁移中断，目标目录留有未完成标记，请保留源数据并核对目标目录', { cause: error });
    throw error;
  }
}
