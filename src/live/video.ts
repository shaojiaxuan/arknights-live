/**
 * 录像：把窗口帧压成单个视频文件。
 *
 * 两种落地方式，按环境自动选：
 *   1. 有 ffmpeg → H.264 MP4（`-f image2pipe` 直接喂 PNG，体积最小、真视频）
 *   2. 没 ffmpeg → MJPEG-AVI（内置 ak-win.exe / Windows GDI+ 缩放编码 JPEG 后写容器，见 avi.ts）
 *
 * 帧率是「尽力而为」：抓帧慢于设定帧率时按实际节奏写入，同时在 video.jsonl 里记下
 * 每一帧的真实墙钟时间，事后对齐用得到（视频帧号 → 时刻）。
 */

import { spawn, spawnSync, ChildProcessByStdio } from 'node:child_process';
import type { Readable, Writable } from 'node:stream';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { MjpegAvi } from './avi';
import { WinImageEncoder } from './windows';

export interface VideoOptions {
  file: string;
  /** 每帧时间记录（默认与视频同名的 .jsonl） */
  indexFile?: string;
  /** 目标宽高（0 表示保持源窗口分辨率并自动偶数对齐） */
  width: number;
  height: number;
  fps: number;
  /** 目标视频码率（kbps，使用 ffmpeg 时走 VBV 目标码率控制） */
  bitrateKbps?: number;
  quality: number;
}

export interface VideoStats {
  frames: number;
  /** 播放时间轴的帧数，包含掉帧期间保持的画面。 */
  timelineFrames?: number;
  dropped: number;
  errors: number;
  bytes: number;
  ms: number;
  encoder: 'ffmpeg' | 'mjpeg-avi' | 'idle';
}

interface Sink {
  readonly kind: 'ffmpeg' | 'mjpeg-avi';
  add(png: Buffer, slot: number): Promise<void>;
  close(endSlot: number): Promise<void>;
  bytes(): number;
}

/** 找 ffmpeg：先看 PATH，再看 winget 的安装目录（路径带哈希，按前缀扫）。 */
export function findFfmpeg(): string | null {
  const fromPath = spawnSync('ffmpeg', ['-version'], { stdio: 'ignore' });
  if (fromPath.status === 0) return 'ffmpeg';

  const roots = [
    path.join(process.env.LOCALAPPDATA ?? '', 'Microsoft', 'WinGet', 'Packages'),
    'C:\\ffmpeg',
    'C:\\Program Files\\ffmpeg',
  ];
  for (const root of roots) {
    let entries: string[] = [];
    try {
      entries = fs.readdirSync(root);
    } catch {
      continue;
    }
    for (const name of entries) {
      if (!/^Gyan\.FFmpeg/i.test(name) && !/^ffmpeg/i.test(name)) continue;
      const base = path.join(root, name);
      // winget 包里多一层 ffmpeg-<version>-full_build
      const candidates = [path.join(base, 'bin', 'ffmpeg.exe')];
      try {
        for (const sub of fs.readdirSync(base)) candidates.push(path.join(base, sub, 'bin', 'ffmpeg.exe'));
      } catch {
        /* 直接按 bin 找 */
      }
      for (const c of candidates) if (fs.existsSync(c)) return c;
    }
  }
  return null;
}

/** 找 ffprobe（自检用）。 */
export function findFfprobe(): string | null {
  const fromPath = spawnSync('ffprobe', ['-version'], { stdio: 'ignore' });
  if (fromPath.status === 0) return 'ffprobe';
  const ff = findFfmpeg();
  if (!ff || ff === 'ffmpeg') return null;
  const probe = path.join(path.dirname(ff), 'ffprobe.exe');
  return fs.existsSync(probe) ? probe : null;
}

export class FfmpegSink implements Sink {
  readonly kind = 'ffmpeg' as const;
  private proc: ChildProcessByStdio<Writable, null, Readable> | null = null;
  private stderr = '';
  private wrote = 0;
  private readonly outFile: string;

  constructor(private readonly exe: string, private readonly opts: VideoOptions) {
    // 交给外部进程的路径必须是绝对 Windows 路径（相对路径/`/tmp` 这类会被 ffmpeg 判为非法）
    this.outFile = path.resolve(opts.file);
  }

  /** 第一帧到了才知道是 PNG、BMP 还是 JPEG，据此决定 image2pipe 的解码器。 */
  private spawnFor(first: Buffer, realtime: boolean): void {
    const isPng = first.length > 3 && first[0] === 0x89 && first[1] === 0x50;
    const isBmp = first.length > 1 && first[0] === 0x42 && first[1] === 0x4d;
    const codec = isPng ? 'png' : isBmp ? 'bmp' : 'mjpeg';
    const vf = this.opts.width > 0 && this.opts.height > 0
      ? `scale=${this.opts.width}:${this.opts.height}:force_original_aspect_ratio=decrease:flags=bicubic,pad=ceil(iw/2)*2:ceil(ih/2)*2`
      : 'scale=trunc(iw/2)*2:trunc(ih/2)*2';
    const kbps = this.opts.bitrateKbps && this.opts.bitrateKbps > 0 ? Math.round(this.opts.bitrateKbps) : 0;
    // 采用 VBV 限顶的 CRF 恒定画质编码：卫戍协议大量静态备战/棋盘画面自动大幅降码率省体积，战斗特效时自动抬升但不超上限
    const crf = kbps >= 4500 ? '23' : kbps >= 1800 ? '24' : '26';
    const rateArgs = kbps
      ? ['-crf', crf, '-maxrate', `${kbps}k`, '-bufsize', `${kbps * 2}k`]
      : ['-crf', '24'];
    this.proc = spawn(
      this.exe,
      [
        '-hide_banner',
        '-loglevel', 'error',
        '-y',
        '-f', realtime && codec === 'mjpeg' ? 'mjpeg' : 'image2pipe',
        '-vcodec', codec,
        '-framerate', String(this.opts.fps),
        // 管道没有采集时间戳，按到达时间补帧。避免把多份 1080p BMP 送过管道。
        ...(realtime ? ['-use_wallclock_as_timestamps', '1', '-probesize', '32'] : []),
        '-i', '-',
        '-vf', realtime ? `setpts=PTS-STARTPTS,fps=${this.opts.fps},${vf}` : vf,
        '-c:v', 'libx264',
        '-preset', 'veryfast',
        ...rateArgs,
        '-pix_fmt', 'yuv420p',
        '-movflags', '+faststart',
        this.outFile,
      ],
      { stdio: ['pipe', 'ignore', 'pipe'], windowsHide: true },
    );
    this.proc.stderr.on('data', (b: Buffer) => {
      this.stderr = (this.stderr + b.toString()).slice(-2000);
    });
  }

  async add(png: Buffer, slot?: number): Promise<void> {
    if (!this.proc) this.spawnFor(png, slot !== undefined);
    const proc = this.proc!;
    if (!proc.stdin.writable) throw new Error(`ffmpeg 已退出：${this.stderr.trim() || '未知原因'}`);
    this.wrote += png.length;
    if (!proc.stdin.write(png)) {
      await new Promise<void>((resolve, reject) => {
        const ok = () => {
          proc.stdin.off('error', bad);
          resolve();
        };
        const bad = (e: Error) => {
          proc.stdin.off('drain', ok);
          reject(e);
        };
        proc.stdin.once('drain', ok);
        proc.stdin.once('error', bad);
      });
    }
  }

  bytes(): number {
    try {
      return fs.statSync(this.outFile).size;
    } catch {
      return 0;
    }
  }

  async close(): Promise<void> {
    const proc = this.proc;
    if (!proc) return;
    await new Promise<void>((resolve) => {
      if (proc.exitCode != null) return resolve();
      proc.once('exit', () => resolve());
      try {
        proc.stdin.end();
      } catch {
        resolve();
      }
      // 收尾卡住就强杀，别把会话挂在这里
      setTimeout(() => {
        if (proc.exitCode == null) proc.kill();
      }, 8000).unref();
    });
    if (proc.exitCode && proc.exitCode !== 0) {
      throw new Error(`ffmpeg 退出码 ${proc.exitCode}：${this.stderr.trim().slice(0, 300)}`);
    }
  }
}

export class MjpegSink implements Sink {
  readonly kind = 'mjpeg-avi' as const;
  private avi: MjpegAvi;
  private encoder: WinImageEncoder;
  private readonly targetW: number;
  private readonly targetH: number;

  constructor(private readonly opts: VideoOptions, preferredWinHelper?: string) {
    this.targetW = opts.width > 0 ? opts.width : 1280;
    this.targetH = opts.height > 0 ? opts.height : 720;
    this.avi = new MjpegAvi({ file: opts.file, width: this.targetW, height: this.targetH, fps: opts.fps });
    this.encoder = new WinImageEncoder(preferredWinHelper);
  }

  async add(frame: Buffer, slot?: number): Promise<void> {
    const jpeg = await this.encoder.encodeJpeg(frame, this.targetW, this.targetH, this.opts.quality);
    if (!this.avi.addJpeg(jpeg, slot)) throw new Error('AVI 未写入视频帧');
  }

  bytes(): number {
    return this.avi.bytes;
  }

  async close(endSlot = this.avi.frameCount): Promise<void> {
    this.encoder.close();
    try {
      this.avi.holdUntil(endSlot);
    } finally {
      this.avi.close();
    }
  }
}

export class VideoRecorder {
  private sink: Sink | null = null;
  private timer: NodeJS.Timeout | null = null;
  private index: fs.WriteStream | null = null;
  private busy = false;
  private stopping = false;
  private frames = 0;
  private clockStart = 0;
  private nextSlot = 0;
  private dropped = 0;
  private errors = 0;
  private startedAt = 0;
  private lastError = '';
  private queue: Promise<void> = Promise.resolve();

  constructor(
    private readonly opts: VideoOptions,
    private readonly grab: () => Promise<Buffer>,
  ) {}

  get encoder(): 'ffmpeg' | 'mjpeg-avi' | 'idle' {
    return this.sink?.kind ?? 'idle';
  }

  async start(): Promise<void> {
    if (this.sink) return;
    fs.mkdirSync(path.dirname(this.opts.file), { recursive: true });
    const ffmpeg = findFfmpeg();
    this.sink = ffmpeg ? new FfmpegSink(ffmpeg, this.opts) : new MjpegSink(this.opts);
    this.index = fs.createWriteStream(this.opts.indexFile ?? `${this.opts.file}.frames.jsonl`, { flags: 'w' });
    this.startedAt = Date.now();
    this.clockStart = performance.now();
    this.frames = this.nextSlot = this.errors = this.dropped = 0;
    this.lastError = '';
    this.stopping = false;
    const interval = Math.max(16, Math.round(1000 / Math.max(1, this.opts.fps)));
    this.timer = setInterval(() => this.tick(), interval);
    this.timer.unref?.();
    this.tick();
  }

  private tick(): void {
    if (!this.sink || this.stopping) return;
    if (this.busy) {
      this.dropped += 1;   // 上一帧还没压完，这一拍放弃
      return;
    }
    // i 是播放时间轴上的帧号，frames 只统计真正采集成功的画面。
    // 用单调时钟决定帧号，避免系统校时导致补入大量空帧。
    const elapsed = performance.now() - this.clockStart;
    const slot = this.frames ? Math.round(elapsed * this.opts.fps / 1000) : 0;
    if (slot < this.nextSlot) return;
    this.busy = true;
    const at = Date.now();
    this.queue = (async () => {
      try {
        const png = await this.grab();
        await this.sink!.add(png, slot);
        this.nextSlot = slot + 1;
        this.frames++;
        this.index?.write(`${JSON.stringify({ i: slot, at })}\n`);
      } catch (e) {
        this.errors += 1;
        this.lastError = e instanceof Error ? e.message : String(e);
      } finally {
        this.busy = false;
      }
    })();
  }

  async stop(): Promise<VideoStats> {
    const ms = this.startedAt ? Math.round(performance.now() - this.clockStart) : 0;
    this.stopping = true;
    if (this.timer) {
      clearInterval(this.timer);
      this.timer = null;
    }
    await this.queue.catch(() => {});
    const sink = this.sink;
    this.sink = null;
    const timelineFrames = this.frames ? Math.max(this.nextSlot, Math.round(ms * this.opts.fps / 1000)) : 0;
    if (sink) await sink.close(timelineFrames).catch((e) => {
      this.errors++;
      this.lastError = e instanceof Error ? e.message : String(e);
    });
    const bytes = sink?.bytes() ?? 0;
    await new Promise<void>((resolve) => {
      if (!this.index) return resolve();
      this.index.end(() => resolve());
    });
    this.index = null;
    return {
      frames: this.frames,
      timelineFrames,
      dropped: this.dropped,
      errors: this.errors,
      bytes,
      ms,
      encoder: sink?.kind ?? 'idle',
    };
  }

  stats(): VideoStats {
    return {
      frames: this.frames,
      dropped: this.dropped,
      errors: this.errors,
      bytes: this.sink?.bytes() ?? 0,
      ms: this.startedAt ? Date.now() - this.startedAt : 0,
      encoder: this.sink?.kind ?? 'idle',
    };
  }

  get lastErrorMessage(): string {
    return this.lastError;
  }
}
