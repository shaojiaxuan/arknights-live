import fs from 'node:fs';
import path from 'node:path';
import type { IpcMain } from 'electron';
import type { CareerStore } from './career-db';

type FavoritesStore = Pick<CareerStore, 'listFavorites' | 'isFavorite' | 'setFavorite'>;

/** 数据库只保存文件名，渲染进程统一用当前目录中的绝对路径。 */
export function registerRecordFavorites(ipc: IpcMain, root: string, store?: FavoritesStore) {
  const realRoot = fs.realpathSync.native(root);
  const pendingTrash = new Set<string>();
  const key = (file: string) => process.platform === 'win32' ? file.toLowerCase() : file;
  function database() {
    if (!store) throw new Error('生涯数据库不可用，无法确认收藏状态');
    return store;
  }
  function nameOf(file: unknown) {
    if (typeof file !== 'string' || !path.isAbsolute(file) || key(file) !== key(path.join(root, path.basename(file)))
      || !file.endsWith('.jsonl') || !fs.lstatSync(file, { throwIfNoEntry: false })?.isFile()) {
      throw new Error('请选择本地对局记录');
    }
    // 拒绝 Windows 短文件名等路径别名，避免绕过按文件名保存的保护。
    const real = fs.realpathSync.native(file);
    if (path.relative(realRoot, path.dirname(real))
      || key(path.basename(file)) !== key(path.basename(real))) throw new Error('对局记录路径异常');
    return path.basename(real);
  }
  ipc.handle('records:favorites', () => {
    const names = new Set(database().listFavorites().map(key));
    // 以现有列表的大小写为准，外部改名和临时移走的文件不产生幽灵条目。
    return names.size ? fs.readdirSync(root, { withFileTypes: true })
      .filter(entry => entry.isFile() && names.has(key(entry.name)))
      .map(entry => path.join(root, entry.name)) : [];
  });
  ipc.handle('records:favorite:set', (_e, file: unknown, favorite: unknown) => {
    if (typeof favorite !== 'boolean') throw new Error('无效的收藏状态');
    const name = nameOf(file);
    if (pendingTrash.has(key(name))) throw new Error('该记录正在删除');
    return database().setFavorite(name, favorite);
  });

  function canDelete(file: string): boolean {
    try {
      const name = nameOf(file);
      return !pendingTrash.has(key(name)) && !database().isFavorite(name);
    } catch {
      // 数据库被锁定或损坏时也不能误删收藏。
      return false;
    }
  }
  return {
    canDelete,
    names: () => database().listFavorites(true),
    async trash(file: string, move: (file: string) => Promise<void>) {
      if (!canDelete(file)) throw new Error('请先取消收藏并确认文件存在');
      const id = key(nameOf(file));
      pendingTrash.add(id);
      try { await move(file); } finally { pendingTrash.delete(id); }
    },
  };
}
