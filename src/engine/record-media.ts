import fs from 'node:fs';
import path from 'node:path';

/** 连续监听同秒备用时间戳带序号。未带序号的旧目录用前 19 位。 */
export const STAMP_RE = /^(\d{4}-\d{2}-\d{2}_\d{2}-\d{2}-\d{2}(?:_\d+)?)/;

export function isStrictlyInside(targetPath: string, rootDir: string): boolean {
  const rel = path.relative(rootDir, targetPath);
  return !!rel && rel !== '..' && !rel.startsWith('..' + path.sep) && !path.isAbsolute(rel);
}

/** records 本身可为目录链接，子路径不能指向其他录像、收藏或目录外的文件。 */
export function checkPathUnder(root: string, realRoot: string) {
  return (target: string): boolean => {
    if (!isStrictlyInside(target, root) || !fs.existsSync(target)) return false;
    const expected = path.resolve(realRoot, path.relative(root, target));
    try {
      return !path.relative(expected, fs.realpathSync.native(target));
    } catch {
      return false;
    }
  };
}

function parts(value: unknown): string[] {
  if (typeof value !== 'string' || value.includes('\0')) return [];
  const names = value.split(/[\\/]+/).filter(Boolean);
  return names.some(n => n === '.' || n === '..') ? [] : names;
}

function stamp(value?: string) {
  return value && STAMP_RE.exec(value)?.[1] === value ? value : null;
}

/** 历史 session.json 包含绝对路径。仅读取已知目录布局的尾部，绝不回到原盘查找或清理。 */
export function sessionMedia(root: string, sessionDir: string, meta: {
  recordFile?: unknown; sessionStamp?: unknown; captureDir?: unknown;
  capture?: { pcap?: unknown }; video?: { file?: unknown };
}) {
  const recordFile = parts(meta.recordFile).at(-1) ?? null;
  const sessionStamp = typeof meta.sessionStamp === 'string' ? stamp(meta.sessionStamp) : null;
  const capture = parts(meta.captureDir);
  const pcap = parts(meta.capture?.pcap);
  const captureStamp = sessionStamp
    ?? (capture.at(-2) === 'live' ? stamp(capture.at(-1)) : null)
    ?? (pcap.at(-3) === 'live' && pcap.at(-1) === 'battle.pcapng' ? stamp(pcap.at(-2)) : null);
  const captureDir = captureStamp ? path.join(root, 'live', captureStamp) : null;

  const video = parts(meta.video?.file);
  const name = video.at(-1);
  let videoFile: string | null = null;
  if (name && /\.(?:mp4|avi)$/i.test(name) && !name.includes(':')) {
    const parent = video.at(-2);
    if (video.at(-3) === 'live' && parent && stamp(parent)) videoFile = path.join(root, 'live', parent, name);
    else if (parent === 'videos') videoFile = path.join(root, 'videos', name);
    else if (parent === 'records') videoFile = path.join(root, name);
    else if (video.length === 1 || parent === path.basename(sessionDir)) videoFile = path.join(sessionDir, name);
  }
  return { recordFile, sessionStamp, captureDir, videoFile };
}

/** 视频查看、复盘和逐帧提取共用同一套目录解析。 */
export function findCompanionVideo(recordFile: string): string | null {
  const root = path.dirname(recordFile);
  const base = path.basename(recordFile, path.extname(recordFile));
  try {
    const safePath = checkPathUnder(root, fs.realpathSync.native(root));
    const usable = (file: string) => safePath(file) && fs.lstatSync(file, { throwIfNoEntry: false })?.isFile();
    for (const dir of [root, path.join(root, 'videos')]) {
      for (const ext of ['.mp4', '.avi']) {
        const file = path.join(dir, base + ext);
        if (usable(file)) return file;
      }
    }
    const id = STAMP_RE.exec(base)?.[1];
    if (!id) return null;
    for (const key of new Set([id, id.slice(0, 19)])) {
      const dir = path.join(root, 'live', key);
      const metaPath = path.join(dir, 'session.json');
      if (usable(metaPath)) {
        try {
          const { videoFile } = sessionMedia(root, dir, JSON.parse(fs.readFileSync(metaPath, 'utf8')));
          if (videoFile && usable(videoFile)) return videoFile;
        } catch {
          // 不完整的元数据不影响按标准名称恢复录像。
        }
      }
      for (const name of ['match.mp4', 'match.avi']) {
        const file = path.join(dir, name);
        if (usable(file)) return file;
      }
    }
  } catch {
    // 录像可选，目录不可用时仍可回放记录。
  }
  return null;
}
