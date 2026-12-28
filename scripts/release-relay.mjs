import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { setTimeout as sleep } from 'node:timers/promises';
import { distribute } from './distribute.mjs';

export function parseRelayArgs(args) {
  const opts = { dry: false, interval: 900 };
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (['--once', '--watch'].includes(arg) && !opts.mode) opts.mode = arg.slice(2);
    else if (arg === '--dry') opts.dry = true;
    else if (arg === '--interval' && /^\d+$/.test(args[i + 1])) opts.interval = Number(args[++i]);
    else throw new Error('无效中继参数');
  }
  if (!opts.mode || opts.interval < 60 || opts.interval > 86400)
    throw new Error('请指定 --once 或 --watch，可选 --interval 60..86400 和 --dry');
  return opts;
}

export async function relay({ mode, interval, dry }, { run = distribute, log = console.log, signal } = {}) {
  if (!['watch', 'once'].includes(mode)) throw new Error('未指定中继模式');
  while (!signal?.aborted) {
    try {
      const result = await run({ dry, auto: true, log });
      log(new Date().toISOString() + ' ' + result.tag + ' ' + result.mode);
      if (mode === 'once') return result;
    } catch (error) {
      if (mode === 'once') throw error;
      log(new Date().toISOString() + ' 中继未完成，下轮重试。' + error.message);
    }
    if (signal?.aborted) return;
    try { await sleep(interval * 1000, undefined, { signal }); }
    catch (error) { if (!signal?.aborted) throw error; }
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const stop = new AbortController();
  for (const name of ['SIGTERM', 'SIGINT']) process.on(name, () => stop.abort());
  try { await relay(parseRelayArgs(process.argv.slice(2)), { signal: stop.signal }); }
  catch (error) { console.error(error.message); process.exitCode = 1; }
}
