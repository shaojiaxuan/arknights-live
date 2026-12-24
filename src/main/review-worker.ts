import fs from 'node:fs';
import { parentPort, workerData } from 'node:worker_threads';
import { loadChessData } from '../engine/chess';
import { readRecord } from '../engine/record';
import { buildMatchReview, summarizeLocalHistory, type MatchReview } from '../engine/review';
import { listCareerRecords } from './career-index';
import { CareerStore } from './career-db';

const { root, dir, assets, cacheDir } = workerData;
const chess = loadChessData(root);
const cache = new Map<string, { sig: string; review: MatchReview }>();
function analyze(file: string) {
  const stat = fs.statSync(file);
  const sig = stat.size + ':' + stat.mtimeMs;
  const hit = cache.get(file);
  if (hit?.sig === sig) return hit.review;
  const rec = readRecord(file);
  if (!rec.frames.length) throw new Error('记录没有可用帧');
  const review = buildMatchReview(rec, chess, assets);
  if (!review.rounds.length) throw new Error('没有可复盘的回合');
  if (cache.size >= 3) cache.delete(cache.keys().next().value!);
  cache.set(file, { sig, review });
  return review;
}
parentPort!.on('message', ({ id, file, kind }) => {
  try {
    const review = analyze(file);
    if (kind === 'history') {
      let briefs = {};
      try {
        const store = new CareerStore(cacheDir);
        briefs = store.localIndex();
        store.close();
      } catch {
        /* optional */
      }
      const data = summarizeLocalHistory(dir, review, chess, { entries: listCareerRecords(dir), briefs });
      parentPort!.postMessage({ id, data });
    } else parentPort!.postMessage({ id, data: kind === 'meta' ? review.meta : review });
  } catch {
    parentPort!.postMessage({ id, error: '读取对局失败，请检查文件是否完整' });
  }
});
