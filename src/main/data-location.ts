import fs from 'node:fs';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import { localDataPaths, type AppPaths } from './paths';
import { assertDataTarget, assertMigrationSource, migrateLocalData } from './data-migration';

type Location = ReturnType<typeof localDataPaths>;
export type ChangeMode = 'switch' | 'migrate' | 'reset';
type Request = { mode: ChangeMode; target: string; source: Location; realSource?: string };
type Config = { root?: string; pending?: Request };

const same = (a: string, b: string) => !path.relative(a, b);
const within = (parent: string, child: string) => {
  const rel = path.relative(parent, child);
  return !path.isAbsolute(rel) && rel !== '..' && !rel.startsWith('..' + path.sep);
};

// 即使插件目录尚未建立，也按最近存在的祖先解析 junction。
function canonical(dir: string): string {
  if (fs.existsSync(dir)) return fs.realpathSync.native(dir);
  const parent = path.dirname(dir);
  return parent === dir ? dir : path.join(canonical(parent), path.basename(dir));
}

function validateDatabase(dir: string) {
  const file = path.join(dir, 'career.db');
  if (!fs.existsSync(file)) return;
  const { DatabaseSync } = require('node:sqlite') as typeof import('node:sqlite');
  const db = new DatabaseSync(file, { readOnly: true, allowExtension: false });
  try {
    db.exec('PRAGMA trusted_schema=OFF');
    const schema = db.prepare("SELECT value FROM meta WHERE key='schema'").get()?.value;
    if (!['1', '2'].includes(String(schema)) || db.prepare('PRAGMA quick_check(1)').get()?.quick_check !== 'ok')
      throw new Error('目标 career.db 版本不兼容或文件受损');
  } finally { db.close(); }
}

/** 先持久化切换请求，只在下次启动取得单实例锁后、打开任何数据库或录包之前执行。 */
export class DataLocation {
  readonly override: boolean;
  readonly configFile: string;
  private config: Config = {};
  private warning = '';
  private active: Location;

  constructor(private defaults: AppPaths, private userData: string, env: NodeJS.ProcessEnv = process.env) {
    this.active = localDataPaths(defaults, userData);
    this.configFile = path.join(userData, defaults.isPackaged ? 'data-location.json' : 'data-location.dev.json');
    this.override = Boolean(env.AK_RECORDS_DIR?.trim() || env.AK_DATA_DIR?.trim());
  }

  get info() {
    return { ...this.active, custom: Boolean(this.config.root && same(this.active.root, this.config.root)), warning: this.warning, override: this.override };
  }

  private save(config: Config) {
    fs.mkdirSync(this.userData, { recursive: true });
    const temp = this.configFile + '.' + randomUUID();
    try {
      fs.writeFileSync(temp, JSON.stringify(config, null, 2), { flag: 'wx', flush: true });
      fs.renameSync(temp, this.configFile);
      this.config = config;
    } finally { fs.rmSync(temp, { force: true }); }
  }

  private checkTarget(target: string, migrate: boolean) {
    if (!path.isAbsolute(target) || !same(path.resolve(target), target) || !fs.statSync(target).isDirectory())
      throw new Error('请选择已有的本地数据目录');
    const real = fs.realpathSync.native(target);
    const reserved = [this.defaults.pluginsDir, path.join(this.userData, 'plugins'), this.defaults.updatesDir, this.defaults.runtimeRoot];
    for (const dir of reserved) {
      const resolved = canonical(dir);
      if (within(resolved, real) || within(path.join(real, 'records'), resolved)) throw new Error('请勿选择应用、更新或插件目录');
    }
    for (const records of new Set([this.active.recordsDir, this.defaults.recordsDir])) {
      if (fs.existsSync(records) && within(fs.realpathSync.native(records), real))
        throw new Error('不能在录包目录内建立新数据目录');
    }
    assertDataTarget(real, migrate);
    return real;
  }

  private validate(mode: ChangeMode, target: string, onStartup = false) {
    if (this.override) throw new Error('环境变量已指定数据路径，无法更改');
    if (mode === 'reset') {
      const original = localDataPaths(this.defaults, this.userData);
      assertDataTarget(original.careerDir, false);
      if (onStartup) validateDatabase(original.careerDir);
      if (original.root !== original.careerDir && fs.existsSync(original.recordsDir)) {
        if (!fs.statSync(original.recordsDir).isDirectory()) throw new Error('默认录包目录不可用');
        fs.accessSync(original.recordsDir, fs.constants.W_OK);
      }
      return original.root;
    }
    if (mode !== 'migrate' && mode !== 'switch') throw new Error('未知的数据目录操作');
    const real = this.checkTarget(target, mode === 'migrate');
    if (same(real, fs.realpathSync.native(this.active.root))) throw new Error('请选择不同的目录');
    if (mode === 'migrate') {
      if (within(canonical(this.active.recordsDir), canonical(this.defaults.pluginsDir)))
        throw new Error('录包目录内包含插件目录，无法迁移');
      assertMigrationSource(this.active, real);
    } else if (onStartup) validateDatabase(real);
    return real;
  }

  private sourceIdentity() {
    return JSON.stringify([this.active.recordsDir, this.active.careerDir].map(dir => fs.realpathSync.native(dir)));
  }

  prepare(mode: ChangeMode, target: string) {
    const realSource = mode === 'migrate' ? this.sourceIdentity() : undefined;
    return { mode, target: this.validate(mode, target), source: this.active, realSource };
  }

  schedule(change: Request) {
    const pending = this.prepare(change.mode, change.target);
    if (pending.realSource !== change.realSource || !same(pending.target, change.target)) throw new Error('目录已变更，请重新选择');
    this.save({ root: this.info.custom ? this.active.root : undefined, pending });
  }

  cancel() { this.save({ root: this.config.root }); }

  start() {
    if (this.override || !fs.existsSync(this.configFile)) return this.info;
    try {
      const raw = JSON.parse(fs.readFileSync(this.configFile, 'utf8'));
      if (!raw || typeof raw !== 'object' || Array.isArray(raw)) throw new Error('目录配置损坏');
      if (raw.root !== undefined && (typeof raw.root !== 'string' || !path.isAbsolute(raw.root))) throw new Error('目录配置损坏');
      this.config = raw;
      const { root, pending } = this.config;
      if (root !== undefined) {
        try {
          const real = this.checkTarget(root, false);
          if (!same(real, root) || !fs.existsSync(path.join(real, 'records'))) throw new Error('自定义目录缺失或已重定向');
          this.active = localDataPaths(this.defaults, this.userData, real);
        } catch (error) {
          // 旧盘已离线时仍允许显式恢复默认。
          if (pending?.mode !== 'reset') throw error;
        }
      }
      if (pending) {
        const { mode, target, source } = pending;
        if (mode !== 'reset' && (!same(source.recordsDir, this.active.recordsDir) || !same(source.careerDir, this.active.careerDir)))
          throw new Error('源目录发生变化，已取消切换');
        if (mode === 'migrate' && pending.realSource !== this.sourceIdentity())
          throw new Error('源目录的真实路径已变更，已停止复制');
        const next = this.validate(mode, target, true);
        if (mode !== 'reset' && !same(next, target)) throw new Error('目标已重定向');
        if (mode === 'migrate') {
          if (!fs.existsSync(this.active.recordsDir)) throw new Error('源录包目录不可用，未执行迁移');
          validateDatabase(this.active.careerDir);
          migrateLocalData(this.active, next);
        }
        const newRoot = mode === 'reset' ? undefined : next;
        const location = localDataPaths(this.defaults, this.userData, newRoot);
        fs.mkdirSync(location.recordsDir, { recursive: true });
        this.save({ root: newRoot });
        this.active = location;
      }
    } catch (err) {
      this.warning = '数据目录未能启用，当前使用 ' + this.active.root + '。' + String(err);
      if (this.config.root && !this.info.custom)
        this.warning += ' 这是临时回退，原目录可用后重启会恢复，期间新增记录需单独保留。';
      if (this.config.pending) {
        try { this.cancel(); } catch { this.warning += ' 无法撤销请求，请检查用户配置目录权限。'; }
      }
    }
    return this.info;
  }
}
