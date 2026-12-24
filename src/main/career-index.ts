import fs from 'node:fs';
import path from 'node:path';
import { Worker } from 'node:worker_threads';
import type { LocalHistoryMatchItem, MatchReview, LocalHistorySummary } from '../engine/review';

// The original listRecords also counts every frame. Keep it for full exports,
// but listing the Studio sidebar must not parse the entire archive.
export function listCareerRecords(dir: string) {
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  return entries
    .flatMap((entry) => {
      if (!entry.isFile() || !entry.name.endsWith('.jsonl')) return [];
      const file = path.join(dir, entry.name);
      try {
        const { size, mtimeMs } = fs.statSync(file);
        return [
          { file, size, mtimeMs, name: path.basename(file, '.jsonl'), createdAt: new Date(mtimeMs).toISOString() },
        ];
      } catch {
        return [];
      }
    })
    .sort((a, b) => b.mtimeMs - a.mtimeMs);
}

export class CareerIndex {
  private active?: { worker: Worker; resolve: (items: LocalHistoryMatchItem[]) => void };
  stop() {
    if (this.active) {
      this.active.resolve([]);
      void this.active.worker.terminate();
      this.active = undefined;
    }
  }
  scan(
    dir: string,
    root: string,
    cacheDir: string,
    progress: (rows: LocalHistoryMatchItem[], done: number) => void,
    reset = false,
  ) {
    this.stop();
    const files = listCareerRecords(dir);
    return new Promise<LocalHistoryMatchItem[]>((resolve, reject) => {
      const worker = new Worker(path.join(__dirname, 'career-worker.js'), {
        workerData: { files, root, cacheDir, reset },
      });
      this.active = { worker, resolve };
      worker.on('message', ({ rows, done, final }) => {
        if (this.active?.worker !== worker) return;
        if (final) {
          resolve(rows);
          this.active = undefined;
        } else progress(rows, done);
      });
      worker.once('error', reject);
      worker.once('exit', () => {
        if (this.active?.worker === worker) {
          this.active = undefined;
          reject(new Error('统计线程已退出'));
        }
      });
    });
  }
}

type Replies = { review: MatchReview; meta: MatchReview['meta']; history: LocalHistorySummary };
// Keep per-file analysis off Electron's UI / capture event loop, including during guide export.
export class ReviewReader {
  private worker?: Worker;
  private serial = 0;
  private requests = new Map<number, { resolve: (data: any) => void; reject: (err: Error) => void }>();
  constructor(
    private root: string,
    private dir: string,
    private assets: string,
    private cacheDir: string,
  ) {}
  stop() {
    const worker = this.worker;
    this.worker = undefined;
    if (worker) void worker.terminate();
    for (const task of this.requests.values()) task.reject(new Error('分析线程已结束'));
    this.requests.clear();
  }
  read<K extends keyof Replies>(target: string, kind: K): Promise<Replies[K]> {
    const file = path.resolve(target);
    if (path.dirname(file) !== path.resolve(this.dir) || !file.endsWith('.jsonl') || !fs.lstatSync(file).isFile())
      throw new Error('请选择本地对局记录');
    if (!this.worker) {
      const worker = new Worker(path.join(__dirname, 'review-worker.js'), {
        workerData: { root: this.root, dir: this.dir, assets: this.assets, cacheDir: this.cacheDir },
      });
      this.worker = worker;
      worker.on('message', ({ id, data, error }) => {
        const task = this.requests.get(id);
        if (!task) return;
        this.requests.delete(id);
        if (error) task.reject(new Error(error));
        else task.resolve(data);
      });
      const cleanup = () => {
        if (this.worker === worker) this.stop();
      };
      worker.once('error', cleanup);
      worker.once('exit', cleanup);
      worker.unref();
    }
    return new Promise((resolve, reject) => {
      const id = ++this.serial;
      this.requests.set(id, { resolve, reject });
      this.worker!.postMessage({ id, kind, file });
    });
  }
}

