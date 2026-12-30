import fs from 'node:fs';
import path from 'node:path';
import type { DatabaseSync } from 'node:sqlite';
import type { LocalHistoryMatchItem } from '../engine/review';
import type { SklandGarrisonSummary, SklandRecordItem } from './skland';

/**
 * 生涯数据库：userData/career.db（Electron 自带 node:sqlite，无原生依赖）。
 *
 * - 抓包 .jsonl 仍是原始数据；local_index 只是它们的摘要索引，可随时重建。
 * - record_favorites 只保存 records 下的文件名，独立于摘要、引擎版本和数据目录绝对路径。
 * - 森空岛接口每次最多返回最近 100 局，skland_records 把每次同步到的战绩累积保存，
 *   超出接口窗口的历史不会再丢失。这部分无法从别处重建。
 */
export const careerDbName = 'career.db';
/** 摘要结构（briefFromReview）或引擎解析结果变化时递增，旧版本的行视为失效并重新解析。 */
export const localIndexVersion = 18;
const schemaVersion = 2;

// Windows 的盘符、UNC、ADS 和保留设备名都不能作为记录名。目录归属和实际文件由主进程核验。
// SQLite NOCASE 仅折叠 ASCII。Windows 键单独规范化，展示仍沿用文件的原始大小写。
function favoriteKey(name: string): string | null {
  if (typeof name !== 'string' || name.length <= 6 || name.length > 255 || !/\.jsonl$/i.test(name)
    || /[<>:"/\\|?*\x00-\x1f\ud800-\udfff]/u.test(name)
    || /^(?:con|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³]) *\./i.test(name)) return null;
  return process.platform === 'win32' ? name.toLowerCase() : name;
}

export type LocalIndexEntry = { sig: string; item: LocalHistoryMatchItem };
type SummaryHead = Omit<SklandGarrisonSummary, 'recent'>;

const legacyLocalCaches = ['career-summary-v2.json', 'career-summary-v3.json'];
const legacySklandCache = 'skland-garrison-cache.json';

export function sklandRecordKey(r: SklandRecordItem): string {
  return r.id || ['t', r.startTs || 0, r.endTs || 0, r.strategyId, r.passRound].join(':');
}

export class CareerStore {
  readonly file: string;
  private db: DatabaseSync;

  constructor(dir: string, opts: { migrateFiles?: boolean; preserveLocalCaches?: boolean } = {}) {
    const { DatabaseSync: Db } = require('node:sqlite') as typeof import('node:sqlite');
    fs.mkdirSync(dir, { recursive: true });
    this.file = path.join(dir, careerDbName);
    this.db = new Db(this.file, { allowExtension: false });
    // 主进程与统计线程各持一个连接：WAL 允许读写并发，busy_timeout 吸收短暂写锁。
    this.db.exec('PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000; PRAGMA trusted_schema=OFF;');
    this.migrate();
    if (opts.migrateFiles) this.migrateFiles(dir, opts.preserveLocalCaches);
  }

  close() {
    try {
      this.db.close();
    } catch {
      /* already closed */
    }
  }

  private migrate() {
    this.db.exec(`
      CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS local_index (
        file TEXT PRIMARY KEY,
        sig TEXT NOT NULL,
        version INTEGER NOT NULL,
        item TEXT NOT NULL
      );
      CREATE TABLE IF NOT EXISTS record_favorites (
        record_key TEXT PRIMARY KEY,
        name TEXT NOT NULL
      ) WITHOUT ROWID;
      CREATE TABLE IF NOT EXISTS skland_records (
        uid TEXT NOT NULL,
        record_key TEXT NOT NULL,
        season_id TEXT NOT NULL,
        ts INTEGER NOT NULL,
        item TEXT NOT NULL,
        first_seen TEXT NOT NULL,
        last_seen TEXT NOT NULL,
        PRIMARY KEY (uid, record_key)
      );
      CREATE INDEX IF NOT EXISTS skland_records_by_season ON skland_records (uid, season_id, ts DESC);
      CREATE TABLE IF NOT EXISTS skland_summary (
        uid TEXT NOT NULL,
        season_id TEXT NOT NULL,
        fetched_at TEXT NOT NULL,
        data TEXT NOT NULL,
        PRIMARY KEY (uid, season_id)
      );
    `);
    this.db.prepare(`
      INSERT INTO meta (key, value) VALUES ('schema', ?)
      ON CONFLICT(key) DO UPDATE SET value = excluded.value
      WHERE CAST(meta.value AS INTEGER) < CAST(excluded.value AS INTEGER)
    `).run(String(schemaVersion));
  }

  private tx<T>(fn: () => T): T {
    this.db.exec('BEGIN IMMEDIATE');
    try {
      const out = fn();
      this.db.exec('COMMIT');
      return out;
    } catch (err) {
      this.db.exec('ROLLBACK');
      throw err;
    }
  }

  /** 首次启用数据库时，接管旧的森空岛 JSON 缓存；可重建的生涯摘要 JSON 直接删除。 */
  private migrateFiles(dir: string, preserveLocalCaches = false) {
    const read = (name: string) => {
      const file = path.join(dir, name);
      if (!fs.existsSync(file)) return undefined;
      let data: any;
      try {
        data = JSON.parse(fs.readFileSync(file, 'utf8'));
      } catch {
        data = null;
      }
      return { file, data };
    };
    const sky = read(legacySklandCache);
    if (sky) {
      const s = sky.data as SklandGarrisonSummary | null;
      if (s?.uid && s.seasonId && Array.isArray(s.recent) && s.recent.every(item => item && typeof item === 'object')) {
        this.saveSkland(s);
        fs.rmSync(sky.file, { force: true });
      }
    }
    if (preserveLocalCaches) return;
    // 旧 JSON 摘要都早于当前引擎，不沿用，由统计线程从 .jsonl 重建。
    for (const name of legacyLocalCaches) fs.rmSync(path.join(dir, name), { force: true });
  }

  // ---- 本地对局收藏 ----

  listFavorites(forCleanup = false): string[] {
    const rows = this.db.prepare('SELECT record_key, name FROM record_favorites ORDER BY record_key').all();
    return rows.flatMap(({ record_key, name }) => {
      if (typeof name === 'string' && favoriteKey(name) === record_key) return [name];
      // 显示名损坏时，清理仍须保护有效主键关联的共享抓包。
      return forCleanup && typeof record_key === 'string' && favoriteKey(record_key) ? [record_key] : [];
    });
  }

  isFavorite(name: string): boolean {
    const key = favoriteKey(name);
    // 名称列损坏时仍按有效主键保护，用户再次收藏可修复名称。
    return key !== null && !!this.db.prepare('SELECT 1 FROM record_favorites WHERE record_key = ?').get(key);
  }

  setFavorite(name: string, favorite: boolean): boolean {
    const key = favoriteKey(name);
    if (key === null || typeof favorite !== 'boolean') throw new Error('无效的对局收藏参数');
    if (favorite) {
      this.db.prepare(
        'INSERT INTO record_favorites (record_key, name) VALUES (?, ?) ' +
          'ON CONFLICT(record_key) DO UPDATE SET name = excluded.name WHERE name <> excluded.name',
      ).run(key, name);
    } else {
      this.db.prepare('DELETE FROM record_favorites WHERE record_key = ?').run(key);
    }
    return favorite;
  }

  // ---- 本地抓包摘要 ----

  localIndex(): Record<string, LocalIndexEntry> {
    const out: Record<string, LocalIndexEntry> = {};
    const rows = this.db
      .prepare('SELECT file, sig, item FROM local_index WHERE version = ?')
      .all(localIndexVersion) as Array<{ file: string; sig: string; item: string }>;
    for (const r of rows) {
      try {
        out[r.file] = { sig: r.sig, item: JSON.parse(r.item) };
      } catch {
        /* damaged row: the worker re-parses the file */
      }
    }
    return out;
  }

  putLocal(entries: Array<[string, LocalIndexEntry]>) {
    if (!entries.length) return;
    const put = this.db.prepare(
      'INSERT INTO local_index (file, sig, version, item) VALUES (?, ?, ?, ?) ' +
        'ON CONFLICT(file) DO UPDATE SET sig = excluded.sig, version = excluded.version, item = excluded.item',
    );
    this.tx(() => {
      for (const [file, e] of entries) put.run(file, e.sig, localIndexVersion, JSON.stringify(e.item));
    });
  }

  /** 删除已不存在的记录文件对应的摘要。 */
  pruneLocal(keep: Iterable<string>) {
    const alive = new Set(keep);
    const files = (this.db.prepare('SELECT file FROM local_index').all() as Array<{ file: string }>).map((r) => r.file);
    const del = this.db.prepare('DELETE FROM local_index WHERE file = ?');
    const gone = files.filter((f) => !alive.has(f));
    if (gone.length) this.tx(() => gone.forEach((f) => del.run(f)));
  }

  clearLocal() {
    this.db.exec('DELETE FROM local_index');
  }

  // ---- 森空岛战绩 ----

  /** 保存一次同步结果：战绩按 (uid, 记录) 去重累积，赛季概要覆盖为最新。返回本次新增的局数。 */
  saveSkland(summary: SklandGarrisonSummary): number {
    const now = summary.fetchedAt || new Date().toISOString();
    const { recent, ...head } = summary;
    const has = this.db.prepare('SELECT 1 AS hit FROM skland_records WHERE uid = ? AND record_key = ?');
    const put = this.db.prepare(
      'INSERT INTO skland_records (uid, record_key, season_id, ts, item, first_seen, last_seen) VALUES (?, ?, ?, ?, ?, ?, ?) ' +
        'ON CONFLICT(uid, record_key) DO UPDATE SET season_id = excluded.season_id, ts = excluded.ts, item = excluded.item, last_seen = excluded.last_seen',
    );
    return this.tx(() => {
      let added = 0;
      for (const r of recent) {
        const key = sklandRecordKey(r);
        if (!has.get(summary.uid, key)) added++;
        put.run(summary.uid, key, summary.seasonId, r.ts || 0, JSON.stringify(r), now, now);
      }
      this.db
        .prepare(
          'INSERT INTO skland_summary (uid, season_id, fetched_at, data) VALUES (?, ?, ?, ?) ' +
            'ON CONFLICT(uid, season_id) DO UPDATE SET fetched_at = excluded.fetched_at, data = excluded.data',
        )
        .run(summary.uid, summary.seasonId, now, JSON.stringify(head));
      return added;
    });
  }

  /** 该角色最近一次同步的赛季概要，recent 换成本机累积的全部战绩，胜场等统计按全量重算。 */
  sklandHistory(uid: string, seasonId?: string): SklandGarrisonSummary | null {
    if (!uid) return null;
    const row = (
      seasonId
        ? this.db.prepare('SELECT season_id, data FROM skland_summary WHERE uid = ? AND season_id = ?').get(uid, seasonId)
        : this.db
            .prepare('SELECT season_id, data FROM skland_summary WHERE uid = ? ORDER BY fetched_at DESC LIMIT 1')
            .get(uid)
    ) as { season_id: string; data: string } | undefined;
    if (!row) return null;
    let head: SummaryHead;
    try {
      head = JSON.parse(row.data);
    } catch {
      return null;
    }
    const recent: SklandRecordItem[] = [];
    const rows = this.db
      .prepare('SELECT item FROM skland_records WHERE uid = ? AND season_id = ? ORDER BY ts DESC')
      .all(uid, row.season_id) as Array<{ item: string }>;
    for (const r of rows) {
      try {
        recent.push(JSON.parse(r.item));
      } catch {
        /* skip damaged row */
      }
    }
    const wins = recent.filter((r) => r.success).length;
    let bestBondName = '',
      bestBondLayer = 0;
    for (const r of recent)
      for (const b of r.bonds)
        if (b.active && b.layer != null && b.layer > bestBondLayer) {
          bestBondLayer = b.layer;
          bestBondName = b.name;
        }
    return {
      ...head,
      uid,
      seasonId: row.season_id,
      totalGames: recent.length,
      wins,
      winRate: recent.length ? Math.round((wins / recent.length) * 100) : 0,
      bestBondName,
      bestBondLayer,
      recent,
    };
  }
}
