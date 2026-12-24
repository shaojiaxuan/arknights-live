import { parentPort, workerData } from 'node:worker_threads';
import { loadChessData } from '../engine/chess';
import { readRecord } from '../engine/record';
import { buildMatchReview, briefFromReview, type LocalHistoryMatchItem } from '../engine/review';
import type { listCareerRecords } from './career-index';
import { CareerStore, type LocalIndexEntry } from './career-db';

const { files, root, cacheDir, reset } = workerData as {
  files: ReturnType<typeof listCareerRecords>;
  root: string;
  cacheDir: string;
  reset: boolean;
};
type Cache = Record<string, LocalIndexEntry>;
let store: CareerStore | undefined;
try {
  store = new CareerStore(cacheDir);
} catch {
  /* read-only user directory: index in memory only */
}
let cache: Cache = {};
if (store && !reset)
  try {
    cache = store.localIndex();
  } catch {
    /* rebuild */
  }
const fresh: Cache = {};
let pending: Array<[string, LocalIndexEntry]> = [];
const rows: LocalHistoryMatchItem[] = [];
const queue = files.filter(({ file, size, mtimeMs }) => {
  const hit = cache[file];
  if (
    !hit ||
    hit.sig !== mtimeMs + ':' + size ||
    hit.item?.file !== file ||
    !Array.isArray(hit.item.bondDetails) ||
    !Array.isArray(hit.item.lineup)
  )
    return true;
  fresh[file] = hit;
  rows.push(hit.item);
  return false;
});
let done = rows.length;
const send = (final = false) => parentPort!.postMessage({ rows, done, final });
function checkpoint() {
  try {
    store?.putLocal(pending);
    pending = [];
  } catch {
    /* database busy or read-only: keep the in-memory result */
  }
}
if (queue.length) {
  if (done) send();
  const chess = loadChessData(root);
  for (const { file, size, mtimeMs } of queue) {
    try {
      const rec = readRecord(file);
      if (!rec.frames.length) throw new Error('empty');
      const rev = buildMatchReview(rec, chess);
      if (!rev.rounds.length) throw new Error('missing rounds');
      const brief = briefFromReview(rev);
      const item = { ...brief, sameBuild: false };
      rows.push(item);
      fresh[file] = { sig: mtimeMs + ':' + size, item };
      pending.push([file, fresh[file]]);
    } catch {
      /* damaged files stay available in the sidebar for management */
    }
    done++;
    if (done === 1 || done % 5 === 0) {
      checkpoint();
      send();
    }
  }
}
checkpoint();
try {
  if (reset) store?.clearLocal();
  if (reset) store?.putLocal(Object.entries(fresh));
  // 记录文件被删除或损坏后，对应摘要一并移除。
  store?.pruneLocal(Object.keys(fresh));
} catch {
  /* keep the in-memory result */
}
store?.close();
send(true);
