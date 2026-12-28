import { useEffect, useRef, useState } from 'preact/hooks';
import type { RecordSummary } from '../types';
import type { Match } from './model';

export function isFavorite(match: Match, files: ReadonlySet<string>) {
  return Boolean(match.file && !match.demo && files.has(match.file));
}

export function useFavorites(records: RecordSummary[]) {
  const [files, setFiles] = useState<Set<string>>(new Set());
  const [ready, setReady] = useState(false);
  const [loadFailed, setLoadFailed] = useState(false);
  const [writeError, setWriteError] = useState('');
  const [retry, setRetry] = useState(0);
  const pending = useRef(new Set<string>());
  const [busy, setBusy] = useState<Set<string>>(new Set());
  // 列表刷新可能由删除、新录包或目录切换触发。按请求顺序读写，旧读取不能覆盖新收藏。
  const queue = useRef(Promise.resolve());
  useEffect(() => {
    let current = true;
    queue.current = queue.current.then(async () => {
      if (!current) return;
      try {
        const list = await window.api!.listFavorites();
        if (current) {
          setFiles(new Set(list));
          setReady(true);
          setLoadFailed(false);
        }
      } catch {
        if (current) {
          setReady(false);
          setLoadFailed(true);
        }
      }
    });
    return () => { current = false; };
  }, [records, retry]);

  function change(file: string, favorite: boolean) {
    if (!ready || pending.current.has(file)) return;
    pending.current.add(file);
    setBusy(new Set(pending.current));
    queue.current = queue.current.then(async () => {
      try {
        const saved = await window.api!.setFavorite(file, favorite);
        setFiles(prev => {
          const next = new Set(prev);
          if (saved) next.add(file);
          else next.delete(file);
          return next;
        });
        setWriteError(prev => prev === file ? '' : prev);
      } catch {
        setWriteError(file);
      } finally {
        pending.current.delete(file);
        setBusy(new Set(pending.current));
      }
    });
  }
  return { files, ready, busy, change, loadFailed, writeError,
    reload: () => setRetry(n => n + 1), dismiss: () => setWriteError('') };
}

export type Favorites = ReturnType<typeof useFavorites>;

export function FavoriteButton({ match, favorites, compact }: {
  match: Match;
  favorites: Favorites;
  compact?: boolean;
}) {
  const file = match.file;
  if (!file || match.demo) return null;
  const active = isFavorite(match, favorites.files);
  const busy = favorites.busy.has(file);
  const label = active ? '取消收藏' : '收藏对局';
  return (
    <button
      type="button"
      class="favorite-button"
      title={active ? '取消收藏' : '收藏后保留本地记录，自动清理将跳过此局'}
      aria-label={label}
      aria-pressed={active}
      disabled={!favorites.ready || busy}
      onClick={() => favorites.change(file, !active)}
    >
      <span aria-hidden="true">{busy ? '…' : active ? '★' : '☆'}</span>
      {!compact && <span class="favorite-label">{active ? '已收藏' : '收藏'}</span>}
    </button>
  );
}

export function FavoriteFeedback({ favorites }: { favorites: Favorites }) {
  const { loadFailed, writeError, reload, dismiss } = favorites;
  if (!loadFailed && !writeError) return null;
  return (
    <div class="favorite-error" role="alert">
      <span>{loadFailed ? '无法读取收藏，请检查数据目录。' :
        `未能保存收藏状态，请检查文件和目录权限。${writeError.split(/[\\/]/).pop()}`}</span>
      <button type="button" class="btn-ghost" onClick={loadFailed ? reload : dismiss}>
        {loadFailed ? '重新读取' : '知道了'}
      </button>
    </div>
  );
}
