/**
 * 对局记录格式（JSONL，一行一条）：
 *   {"type":"header", schema, createdAt, seat, source, app}
 *   {"type":"frame", t, dir, msg, data(base64)}
 *   {"type":"end", t}
 *
 * 记录里存的是**原始 6101 帧**，回放时按 t 顺序喂给实时状态机，
 * 因此回放与真机抓包走的是同一条代码路径。
 */

import * as fs from 'node:fs';
import * as path from 'node:path';
import type { Dir, Frame } from './engine';
import { sanitizeFramesForRecord, sanitizeRecordSource, type SanitizeOptions, type SanitizeStats } from './privacy';

export interface WriteRecordOptions extends SanitizeOptions {
  /** 允许保留原始 header.createdAt（如离线脱敏改写已有记录时）。 */
  createdAt?: string;
  interrupted?: boolean;
}

export interface RecordHeader {
  type: 'header';
  interrupted?: boolean;
  schema: 1;
  createdAt: string;
  seat: number;
  source: string;
  app: string;
  /** 本局对应的游戏数据版本（如 'V3_1' / 'V3_1_1'）；旧录包缺失时由引擎自动识别 */
  gameVersion?: string;
  /** 隐私脱敏级别：'credentials'=已剥离鉴权 Token 与社交帧；'anonymized'=额外匿名化玩家 UID/昵称 */
  privacy?: 'credentials' | 'anonymized';
}

export interface RecordFrameLine {
  type: 'frame';
  t: number;
  dir: Dir;
  msg: number;
  data: string;
}

export interface MatchRecord {
  header: RecordHeader;
  frames: Frame[];
  /** 帧时间跨度（毫秒） */
  duration: number;
  file: string;
}

export function writeRecord(
  file: string,
  seat: number,
  source: string,
  frames: Frame[],
  gameVersion?: string,
  options?: WriteRecordOptions,
): SanitizeStats {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const { frames: sanitized, stats } = sanitizeFramesForRecord(frames, options);
  const lines: string[] = [];
  const header: RecordHeader = {
    type: 'header',
    schema: 1,
    createdAt: options?.createdAt || new Date().toISOString(),
    seat,
    source: sanitizeRecordSource(source),
    app: 'arknights-live/0.1',
    ...(gameVersion ? { gameVersion } : {}),
    ...(options?.interrupted ? { interrupted: true } : {}),
    privacy: options?.anonymizePlayers ? 'anonymized' : 'credentials',
  };
  lines.push(JSON.stringify(header));
  for (const f of sanitized) {
    const line: RecordFrameLine = {
      type: 'frame',
      t: Math.round(f.t),
      dir: f.dir,
      msg: f.msg,
      data: f.data.toString('base64'),
    };
    lines.push(JSON.stringify(line));
  }
  const end = sanitized.length ? sanitized[sanitized.length - 1].t : Date.now();
  lines.push(JSON.stringify({ type: 'end', t: Math.round(end) }));
  fs.writeFileSync(file, lines.join('\n') + '\n', 'utf8');
  return stats;
}

export function readRecord(file: string): MatchRecord {
  const text = fs.readFileSync(file, 'utf8');
  const frames: Frame[] = [];
  let header: RecordHeader | null = null;
  let t0 = Number.POSITIVE_INFINITY;
  let t1 = 0;
  for (const line of text.split('\n')) {
    if (!line.trim()) continue;
    let obj: any;
    try {
      obj = JSON.parse(line);
    } catch {
      continue;
    }
    if (obj.type === 'header') header = obj as RecordHeader;
    else if (obj.type === 'frame') {
      const t = Number(obj.t);
      frames.push({ t, dir: obj.dir, msg: Number(obj.msg), data: Buffer.from(String(obj.data), 'base64') });
      if (t < t0) t0 = t;
      if (t > t1) t1 = t;
    }
  }
  frames.sort((a, b) => a.t - b.t);
  if (!header) {
    header = { type: 'header', schema: 1, createdAt: '', seat: 4, source: path.basename(file), app: 'unknown' };
  }
  return { header, frames, duration: frames.length ? t1 - t0 : 0, file };
}

export interface RecordMeta {
  file: string;
  name: string;
  createdAt: string;
  seat: number;
  frames: number;
  duration: number;
  size: number;
}

/** 扫描目录下的记录，只读头部与末尾，避免整份解析。 */
export function listRecords(dir: string): RecordMeta[] {
  if (!fs.existsSync(dir)) return [];
  const out: RecordMeta[] = [];
  for (const name of fs.readdirSync(dir)) {
    if (!name.endsWith('.jsonl')) continue;
    const file = path.join(dir, name);
    const stat = fs.statSync(file);
    let header: any = {};
    let first = 0;
    let last = 0;
    const text = fs.readFileSync(file, 'utf8').split('\n');
    for (const line of text) {
      if (!line.trim()) continue;
      try {
        const obj = JSON.parse(line);
        if (obj.type === 'header') header = obj;
        if (obj.type === 'frame') {
          if (!first) first = obj.t;
          last = obj.t;
        }
      } catch {
        /* 半行（正在写）忽略 */
      }
    }
    out.push({
      file,
      name: name.replace(/\.jsonl$/, ''),
      createdAt: header.createdAt ?? '',
      seat: header.seat ?? 4,
      frames: text.filter((l) => l.includes('"type":"frame"')).length,
      duration: first && last ? last - first : 0,
      size: stat.size,
    });
  }
  return out.sort((a, b) => (a.createdAt < b.createdAt ? 1 : -1));
}
