import fs from 'node:fs';
import path from 'node:path';

/** 跨进程互斥。进程意外退出由 SQLite 自动回滚，已对账版本与锁共用本机状态库。 */
export async function withReleaseLock(projectRoot, task) {
  const { DatabaseSync } = await import('node:sqlite');
  const dir = path.join(projectRoot, 'release');
  fs.mkdirSync(dir, { recursive: true });
  if (!fs.lstatSync(dir).isDirectory()) throw new Error('分发目录不能是链接');
  const file = path.join(dir, 'relay.db');
  for (const suffix of ['', '-journal', '-wal', '-shm']) {
    const st = fs.lstatSync(file + suffix, { throwIfNoEntry: false });
    if (st && (!st.isFile() || st.nlink !== 1)) throw new Error('分发状态库不能是链接');
  }
  const db = new DatabaseSync(file, { allowExtension: false });
  try {
    try { db.exec('PRAGMA trusted_schema=OFF; BEGIN IMMEDIATE'); }
    catch (err) {
      if (err.errcode === 5) throw new Error('本机已有分发或保活任务正在运行');
      throw err;
    }
    const result = await task(db);
    db.exec('COMMIT');
    return result;
  } finally { db.close(); }
}
