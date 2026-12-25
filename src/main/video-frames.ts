/**
 * 实机录像帧定位与按需抽帧器：
 * 利用录制期间同步落盘的 `match.mp4.frames.jsonl`（每帧精确墙钟 epoch ms），
 * 将任意对局事件/回合时刻反查到最接近的视频帧，并通过 ffmpeg 快速抽取单帧 PNG。
 */
import { spawn, spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { pathToFileURL } from 'node:url';
import { findFfmpeg, findFfprobe } from '../live/video';

export interface VideoFrameRow {
  i: number;
  at: number;
}

export interface VideoIndexInfo {
  videoFile: string;
  mtimeMs: number;
  width: number;
  height: number;
  fps: number;
  frameCount: number;
  durationSec: number;
  firstAt: number | null;
  lastAt: number | null;
  rows: VideoFrameRow[];
}

export interface VideoMetaSummary {
  available: boolean;
  ffmpegReady: boolean;
  videoFile: string;
  width: number;
  height: number;
  fps: number;
  frameCount: number;
  durationSec: number;
  firstAt: number | null;
  lastAt: number | null;
}

export interface ExtractedFrameResult {
  dataUrl: string;
  sec: number;
  frameIndex: number;
  actualAt: number | null;
  errorMs: number | null;
  width: number;
  height: number;
}

const indexCache = new Map<string, VideoIndexInfo>();

function parseRate(raw: string): number {
  const s = String(raw || '').trim();
  if (!s) return 0;
  if (s.includes('/')) {
    const [a, b] = s.split('/').map(Number);
    return b > 0 && Number.isFinite(a / b) ? a / b : 0;
  }
  const n = Number(s);
  return Number.isFinite(n) && n > 0 ? n : 0;
}

function probeVideoStream(videoFile: string): { width: number; height: number; fps: number; nbFrames: number; durationSec: number } {
  const fallback = { width: 0, height: 0, fps: 5, nbFrames: 0, durationSec: 0 };
  // 先读同目录 session.json 的配置作为保底
  try {
    const sessPath = path.join(path.dirname(videoFile), 'session.json');
    if (fs.existsSync(sessPath)) {
      const s = JSON.parse(fs.readFileSync(sessPath, 'utf8'));
      if (s?.videoConfig?.fps > 0) fallback.fps = Number(s.videoConfig.fps);
      if (s?.videoConfig?.width > 0) fallback.width = Number(s.videoConfig.width);
      if (s?.videoConfig?.height > 0) fallback.height = Number(s.videoConfig.height);
      const frames = s?.video?.timelineFrames ?? s?.video?.frames;
      if (frames > 0) fallback.nbFrames = Number(frames);
    }
  } catch { /* ignore */ }

  const ffprobe = findFfprobe();
  if (!ffprobe) return fallback;
  try {
    const r = spawnSync(
      ffprobe,
      [
        '-v', 'error',
        '-select_streams', 'v:0',
        '-show_entries', 'stream=width,height,r_frame_rate,avg_frame_rate,nb_frames,duration',
        '-of', 'json',
        path.resolve(videoFile),
      ],
      { encoding: 'utf8', windowsHide: true, timeout: 6000 },
    );
    if (r.status !== 0 || !r.stdout) return fallback;
    const j = JSON.parse(r.stdout);
    const st = j?.streams?.[0];
    if (!st) return fallback;
    const fps = parseRate(st.avg_frame_rate) || parseRate(st.r_frame_rate) || fallback.fps;
    const width = Number(st.width) || fallback.width;
    const height = Number(st.height) || fallback.height;
    const nbFrames = Number(st.nb_frames) || fallback.nbFrames;
    const durationSec = Number(st.duration) || (nbFrames && fps ? nbFrames / fps : 0);
    return { width, height, fps, nbFrames, durationSec };
  } catch {
    return fallback;
  }
}

export function loadVideoIndex(videoFile: string): VideoIndexInfo | null {
  if (!videoFile || !fs.existsSync(videoFile)) return null;
  const resolved = path.resolve(videoFile);
  let stat: fs.Stats;
  try {
    stat = fs.statSync(resolved);
  } catch {
    return null;
  }
  const cached = indexCache.get(resolved);
  if (cached && cached.mtimeMs === stat.mtimeMs) return cached;

  const probe = probeVideoStream(resolved);
  const rows: VideoFrameRow[] = [];
  const idxPath = `${resolved}.frames.jsonl`;
  if (fs.existsSync(idxPath)) {
    try {
      const lines = fs.readFileSync(idxPath, 'utf8').split('\n');
      for (const line of lines) {
        if (!line.trim()) continue;
        try {
          const o = JSON.parse(line);
          const i = Number(o.i);
          const at = Number(o.at);
          if (Number.isFinite(i) && Number.isFinite(at)) rows.push({ i, at });
        } catch { /* skip malformed line */ }
      }
    } catch { /* ignore */ }
  }

  const frameCount = probe.nbFrames || rows.length;
  const fps = probe.fps > 0 ? probe.fps : 5;
  const durationSec = probe.durationSec || (frameCount > 0 ? frameCount / fps : 0);
  const info: VideoIndexInfo = {
    videoFile: resolved,
    mtimeMs: stat.mtimeMs,
    width: probe.width,
    height: probe.height,
    fps,
    frameCount,
    durationSec,
    firstAt: rows.length ? rows[0].at : null,
    lastAt: rows.length ? rows[rows.length - 1].at : null,
    rows,
  };
  indexCache.set(resolved, info);
  return info;
}

export function getVideoMeta(videoFile: string | null): VideoMetaSummary {
  const ffmpegReady = Boolean(findFfmpeg());
  if (!videoFile) {
    return { available: false, ffmpegReady, videoFile: '', width: 0, height: 0, fps: 0, frameCount: 0, durationSec: 0, firstAt: null, lastAt: null };
  }
  const idx = loadVideoIndex(videoFile);
  if (!idx) {
    return { available: false, ffmpegReady, videoFile, width: 0, height: 0, fps: 0, frameCount: 0, durationSec: 0, firstAt: null, lastAt: null };
  }
  return {
    available: true,
    ffmpegReady,
    videoFile: idx.videoFile,
    width: idx.width,
    height: idx.height,
    fps: Number(idx.fps.toFixed(2)),
    frameCount: idx.frameCount,
    durationSec: Number(idx.durationSec.toFixed(2)),
    firstAt: idx.firstAt,
    lastAt: idx.lastAt,
  };
}

export function mapAbsTimeToVideo(
  info: VideoIndexInfo,
  absMs: number,
  fallbackT0?: number,
): { sec: number; frameIndex: number; actualAt: number | null; errorMs: number | null } {
  const rows = info.rows;
  if (rows.length) {
    let lo = 0;
    let hi = rows.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (rows[mid].at < absMs) lo = mid + 1;
      else hi = mid;
    }
    let best = rows[lo];
    if (lo > 0 && Math.abs(rows[lo - 1].at - absMs) < Math.abs(best.at - absMs)) {
      best = rows[lo - 1];
    }
    const sec = Math.max(0, Math.min(info.durationSec > 0 ? Math.max(0, info.durationSec - 0.05) : 1e9, best.i / info.fps));
    return { sec, frameIndex: best.i, actualAt: best.at, errorMs: Math.round(best.at - absMs) };
  }
  const relSec = fallbackT0 != null ? Math.max(0, (absMs - fallbackT0) / 1000) : Math.max(0, absMs / 1000);
  const clamped = info.durationSec > 0 ? Math.min(Math.max(0, info.durationSec - 0.05), relSec) : relSec;
  return { sec: clamped, frameIndex: Math.round(clamped * info.fps), actualAt: null, errorMs: null };
}

/** 通过 ffmpeg 快速单帧抽取（输入前 -ss 精准秒级定位），返回 PNG DataURL */
export async function extractVideoFrame(
  videoFile: string,
  absMs: number,
  fallbackT0?: number,
): Promise<ExtractedFrameResult> {
  const ffmpeg = findFfmpeg();
  if (!ffmpeg) throw new Error('未检测到 ffmpeg，无法从录像抽帧');
  const info = loadVideoIndex(videoFile);
  if (!info) throw new Error('找不到对应的实机录像文件');

  const mapped = mapAbsTimeToVideo(info, absMs, fallbackT0);
  const buf = await new Promise<Buffer>((resolve, reject) => {
    const proc = spawn(
      ffmpeg,
      [
        '-hide_banner',
        '-loglevel', 'error',
        '-ss', mapped.sec.toFixed(3),
        '-i', info.videoFile,
        '-frames:v', '1',
        '-vcodec', 'png',
        '-f', 'image2pipe',
        '-',
      ],
      { stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true },
    );
    const chunks: Buffer[] = [];
    let errText = '';
    const timer = setTimeout(() => {
      try { proc.kill(); } catch { /* ignore */ }
      reject(new Error('ffmpeg 抽帧超时'));
    }, 10000);
    proc.stdout.on('data', (c: Buffer) => chunks.push(c));
    proc.stderr.on('data', (c: Buffer) => { errText = (errText + c.toString()).slice(-1000); });
    proc.on('error', (e) => { clearTimeout(timer); reject(e); });
    proc.on('exit', (code) => {
      clearTimeout(timer);
      const out = Buffer.concat(chunks);
      if (code === 0 && out.length > 64) resolve(out);
      else reject(new Error(errText.trim() || `抽帧失败（exit ${code}，size ${out.length}）`));
    });
  });

  return {
    dataUrl: `data:image/png;base64,${buf.toString('base64')}`,
    sec: Number(mapped.sec.toFixed(2)),
    frameIndex: mapped.frameIndex,
    actualAt: mapped.actualAt,
    errorMs: mapped.errorMs,
    width: info.width,
    height: info.height,
  };
}

export function localImageToFileUrl(filePath: string): string | null {
  if (!filePath || !fs.existsSync(filePath)) return null;
  return pathToFileURL(path.resolve(filePath)).href;
}
