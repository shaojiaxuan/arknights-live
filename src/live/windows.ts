/**
 * 游戏窗口的枚举与抓帧（内置轻量级 Win32 原生助手 bin/ak-win.exe，仅 ~23 KB，零第三方 DLL）。
 *
 * 相比旧版 88.7 MB 的 @maaxyz/maa-node：
 *   - `ak-win --list` 直接调用 Win32 EnumWindows + DWM Cloaked 过滤，十几毫秒枚举全部可见顶层窗口；
 *   - `ak-win --capture <hwnd>` 常驻进程走 PrintWindow(PW_RENDERFULLCONTENT | PW_CLIENTONLY) 捕获
 *     DirectX / OpenGL / Unity / 模拟器 / Electron 窗口（后台遮挡也可抓、无 WGC 黄框），自动回退 ScreenDC / GDI；
 *   - 二进制管道直接吐标准 24-bit BMP（供 ffmpeg image2pipe 零转码高速直录），
 *     同时内置 Windows GDI+（gdiplus.dll）直接编码 PNG / 缩放 JPEG，运行时零 sharp 原生依赖。
 */

import { ChildProcessByStdio, spawn } from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { Readable, Writable } from 'node:stream';

export const CAPTURE_METHODS = [
  'WGC',
  'PrintWindow',
  'PrintWindowFull',
  'WGCCompat',
  'ScreenDC',
  'GDI',
] as const;

export type CaptureMethod = (typeof CAPTURE_METHODS)[number];

const METHOD_CODE: Record<string, string> = {
  WGC: '4',
  WGCCompat: '5',
  PrintWindow: '0',
  Background: '0',
  FramePool: '0',
  PrintWindowFull: '1',
  ScreenDC: '2',
  DXGI_DesktopDup_Window: '2',
  GDI: '3',
};

const CANONICAL_METHOD: Record<string, CaptureMethod> = {
  WGC: 'WGC',
  WGCCompat: 'WGCCompat',
  PrintWindow: 'PrintWindow',
  Background: 'PrintWindow',
  FramePool: 'PrintWindow',
  PrintWindowFull: 'PrintWindowFull',
  ScreenDC: 'ScreenDC',
  DXGI_DesktopDup_Window: 'ScreenDC',
  GDI: 'GDI',
};

export interface WinInfo {
  /** 窗口句柄（无符号十进制字符串，与 watch-window.ps1 一致） */
  hwnd: string;
  title: string;
  className: string;
  /** 所属进程基名（如 Arknights.exe / MuMuNxDevice.exe），旧版助手未返回时省略 */
  processName?: string;
  /** 内嵌模拟器显示子窗类名（如 MuMu 的 nemuwin），存在时表示真实安卓模拟器实例 */
  displayClass?: string;
  /** 仅用于诊断日志：未识别窗口的最大可见内嵌渲染子窗类名（如雷电/蓝叠等），不参与选窗 */
  childClass?: string;
}

/** 查找内置原生窗口助手 bin/ak-win.exe。 */
export function findWinHelper(preferredExe?: string): string | null {
  const resPath = (process as NodeJS.Process & { resourcesPath?: string }).resourcesPath;
  const candidates = [
    preferredExe,
    resPath ? path.join(resPath, 'bin', 'ak-win.exe') : '',
    path.resolve(__dirname, '..', '..', 'bin', 'ak-win.exe'),
  ].filter((p): p is string => Boolean(p));
  for (const c of candidates) {
    if (fs.existsSync(c)) return c;
  }
  return null;
}

/** 将标准 24-bit/32-bit Windows BMP 解包为顶向下紧凑 RGB（供像素校验或纯 JS 调试）。 */
export function decodeBmpToRgb(bmp: Buffer): { width: number; height: number; rgb: Buffer } | null {
  if (!bmp || bmp.length < 54 || bmp[0] !== 0x42 || bmp[1] !== 0x4d) return null;
  const dataOff = bmp.readUInt32LE(10);
  const width = bmp.readInt32LE(18);
  const rawHeight = bmp.readInt32LE(22);
  const bpp = bmp.readUInt16LE(28);
  const height = Math.abs(rawHeight);
  if (width <= 0 || height <= 0 || (bpp !== 24 && bpp !== 32)) return null;
  const bytesPerPx = bpp >> 3;
  const stride = (width * bytesPerPx + 3) & ~3;
  if (dataOff + stride * height > bmp.length) return null;

  const bottomUp = rawHeight > 0;
  const rgb = Buffer.allocUnsafe(width * height * 3);
  for (let y = 0; y < height; y++) {
    const srcRow = dataOff + (bottomUp ? height - 1 - y : y) * stride;
    let dst = y * width * 3;
    for (let x = 0; x < width; x++) {
      const s = srcRow + x * bytesPerPx;
      rgb[dst++] = bmp[s + 2];
      rgb[dst++] = bmp[s + 1];
      rgb[dst++] = bmp[s];
    }
  }
  return { width, height, rgb };
}

/** 抽样检查 BMP 画面是否非全黑（防止某些独占 DirectX 窗口在 PrintWindow 下吐黑屏）。 */
function isNonBlankBmp(bmp: Buffer): boolean {
  if (!bmp || bmp.length < 54 || bmp[0] !== 0x42 || bmp[1] !== 0x4d) return false;
  const dataOff = bmp.readUInt32LE(10);
  const width = bmp.readInt32LE(18);
  const height = Math.abs(bmp.readInt32LE(22));
  const bpp = bmp.readUInt16LE(28);
  if (width <= 0 || height <= 0 || (bpp !== 24 && bpp !== 32)) return false;
  const bytesPerPx = bpp >> 3;
  const stride = (width * bytesPerPx + 3) & ~3;
  if (dataOff + stride * height > bmp.length) return false;

  const cols = Math.min(8, width);
  const rows = Math.min(8, height);
  for (let r = 0; r < rows; r++) {
    const y = Math.floor(((r + 0.5) * height) / rows);
    const rowOff = dataOff + y * stride;
    for (let c = 0; c < cols; c++) {
      const x = Math.floor(((c + 0.5) * width) / cols);
      const px = rowOff + x * bytesPerPx;
      if (bmp[px] !== 0 || bmp[px + 1] !== 0 || bmp[px + 2] !== 0) return true;
    }
  }
  return false;
}

function runAkWinEncoder(input: Buffer, args: string[], preferredExe?: string, timeoutMs = 8000): Promise<Buffer> {
  const exe = findWinHelper(preferredExe);
  if (!exe) {
    return Promise.reject(new Error('缺少内置窗口助手 bin/ak-win.exe（源码开发请先运行 npm run build:win）'));
  }
  return new Promise<Buffer>((resolve, reject) => {
    const child = spawn(exe, args, { windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'] });
    const chunks: Buffer[] = [];
    let stderr = '';
    let settled = false;
    const done = (err?: Error, out?: Buffer): void => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (err) reject(err);
      else resolve(out ?? Buffer.alloc(0));
    };
    const timer = setTimeout(() => {
      try { child.kill(); } catch { /* ignore */ }
      done(new Error('GDI+ 图像编码超时'));
    }, timeoutMs);
    timer.unref?.();

    child.stdout.on('data', (b: Buffer) => chunks.push(b));
    child.stderr.on('data', (b: Buffer) => { stderr += b.toString('utf8'); });
    child.on('error', (e) => done(new Error(`无法启动 ak-win.exe：${e.message}`)));
    child.on('close', (code) => {
      if (code !== 0) {
        return done(new Error(`GDI+ 图像编码失败（exit ${code}）：${stderr.trim() || '未知错误'}`));
      }
      const out = Buffer.concat(chunks);
      if (!out.length) return done(new Error('GDI+ 图像编码输出为空'));
      done(undefined, out);
    });
    child.stdin.on('error', () => { /* close 事件会返回完整错误 */ });
    child.stdin.end(input);
  });
}

/** 经内置 ak-win.exe（Windows GDI+）把 BMP/图像编码为 PNG，运行时零 sharp 依赖。 */
export async function bmpToPng(bmp: Buffer, preferredExe?: string): Promise<Buffer> {
  if (!bmp || bmp.length < 54 || bmp[0] !== 0x42 || bmp[1] !== 0x4d) {
    throw new Error('无效的 BMP 帧数据');
  }
  return runAkWinEncoder(bmp, ['--encode-png'], preferredExe);
}

/** 经内置 ak-win.exe（Windows GDI+）把图像缩放并编码为 JPEG（width/height 为 0 时保持原尺寸）。 */
export async function encodeImageToJpeg(
  input: Buffer,
  width: number,
  height: number,
  quality = 82,
  preferredExe?: string,
): Promise<Buffer> {
  if (!input || input.length < 16) throw new Error('无效的输入图像数据');
  const w = Math.max(0, Math.round(width));
  const h = Math.max(0, Math.round(height));
  const q = Math.min(100, Math.max(1, Math.round(quality)));
  return runAkWinEncoder(input, ['--encode-jpeg', String(w), String(h), String(q)], preferredExe);
}

interface EncodePending {
  resolve: (buf: Buffer) => void;
  reject: (err: Error) => void;
  timer: NodeJS.Timeout;
}

/**
 * O(1) 管道分块累加器：
 * 2560×1440 的 24-bit BMP 约 11 MB，Windows 管道会拆成 ~170 个 64KB chunk 送达；
 * 若每次 data 事件都 Buffer.concat([rxBuf, chunk]) 会退化为 O(N^2)（每帧拷 ~950MB 内存，
 * 把 Electron 主进程单核打满到 85%+ 并导致严重掉帧与卡顿）。
 * 改为仅暂存 chunk 引用，收满整帧后再做一次 O(N) 精确拷贝（耗时从 252ms/帧 降至 <4ms/帧）。
 */
class FrameStreamBuffer {
  private chunks: Buffer[] = [];
  private total = 0;

  push(chunk: Buffer): void {
    if (!chunk.length) return;
    this.chunks.push(chunk);
    this.total += chunk.length;
  }

  get length(): number {
    return this.total;
  }

  clear(): void {
    this.chunks = [];
    this.total = 0;
  }

  peek(n: number): Buffer | null {
    if (this.total < n) return null;
    if (this.chunks[0].length >= n) return this.chunks[0].subarray(0, n);
    const head = Buffer.allocUnsafe(n);
    let copied = 0;
    for (const c of this.chunks) {
      const take = Math.min(c.length, n - copied);
      c.copy(head, copied, 0, take);
      copied += take;
      if (copied >= n) break;
    }
    return head;
  }

  take(n: number): Buffer {
    if (this.chunks.length === 1 && this.chunks[0].length === n) {
      const exact = this.chunks[0];
      this.chunks = [];
      this.total = 0;
      return exact;
    }
    const out = Buffer.allocUnsafe(n);
    let offset = 0;
    while (offset < n && this.chunks.length) {
      const head = this.chunks[0];
      const need = n - offset;
      if (head.length <= need) {
        head.copy(out, offset);
        offset += head.length;
        this.chunks.shift();
      } else {
        head.copy(out, offset, 0, need);
        this.chunks[0] = head.subarray(need);
        offset += need;
      }
    }
    this.total -= offset;
    return out;
  }
}

/**
 * 常驻 GDI+ 二进制图像编码器（`ak-win.exe --encode-stream`）。
 * 供无 ffmpeg 时的 MjpegSink 高频缩图编码 JPEG，避免每帧拉起子进程开销。
 */
export class WinImageEncoder {
  private proc: ChildProcessByStdio<Writable, Readable, Readable> | null = null;
  private rx = new FrameStreamBuffer();
  private pending: EncodePending | null = null;
  private chain: Promise<unknown> = Promise.resolve();
  private closed = false;
  private stderr = '';

  constructor(private readonly preferredExe?: string) {}

  private ensureProc(): ChildProcessByStdio<Writable, Readable, Readable> {
    if (this.closed) throw new Error('图像编码器已关闭');
    if (this.proc && this.proc.stdin.writable) return this.proc;
    const exe = findWinHelper(this.preferredExe);
    if (!exe) throw new Error('缺少内置窗口助手 bin/ak-win.exe（源码开发请先运行 npm run build:win）');

    const proc = spawn(exe, ['--encode-stream'], {
      windowsHide: true,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    this.proc = proc;
    this.rx.clear();
    this.stderr = '';

    proc.stdout.on('data', (chunk: Buffer) => {
      this.rx.push(chunk);
      this.tryDispatch();
    });
    proc.stderr.on('data', (chunk: Buffer) => {
      this.stderr = (this.stderr + chunk.toString('utf8')).slice(-1000);
    });
    proc.on('error', (err) => {
      this.failPending(new Error(`图像编码进程异常：${err.message}`));
    });
    proc.on('close', (code) => {
      if (this.proc === proc) this.proc = null;
      if (!this.closed) {
        this.failPending(new Error(`图像编码进程已退出（exit ${code ?? -1}）：${this.stderr.trim() || '未知错误'}`));
      }
    });
    return proc;
  }

  private failPending(err: Error): void {
    const p = this.pending;
    if (!p) return;
    this.pending = null;
    clearTimeout(p.timer);
    p.reject(err);
  }

  private tryDispatch(): void {
    if (!this.pending || this.rx.length < 16) return;
    const hdr = this.rx.peek(16);
    if (!hdr) return;
    if (!hdr.subarray(0, 4).equals(MAGIC)) {
      this.rx.clear();
      this.failPending(new Error('编码流协议帧头错位'));
      return;
    }
    const width = hdr.readUInt32LE(4);
    const height = hdr.readUInt32LE(8);
    const byteLen = hdr.readUInt32LE(12);
    if (this.rx.length < 16 + byteLen) return;

    this.rx.take(16);
    const payload = byteLen > 0 ? this.rx.take(byteLen) : Buffer.alloc(0);

    const p = this.pending;
    this.pending = null;
    clearTimeout(p.timer);
    if (width === 0 || height === 0) {
      p.reject(new Error(payload.toString('utf8') || '图像编码失败'));
      return;
    }
    p.resolve(payload);
  }

  private send(fmt: 'P' | 'J', input: Buffer, width: number, height: number, quality: number, timeoutMs = 6000): Promise<Buffer> {
    const run = async (): Promise<Buffer> => {
      if (!input || input.length < 16) throw new Error('无效的输入图像数据');
      const proc = this.ensureProc();
      const hdr = Buffer.alloc(20);
      hdr.write('AKEN', 0, 'ascii');
      hdr[4] = fmt.charCodeAt(0);
      hdr[5] = Math.min(100, Math.max(1, Math.round(quality)));
      hdr.writeUInt32LE(Math.max(0, Math.round(width)), 8);
      hdr.writeUInt32LE(Math.max(0, Math.round(height)), 12);
      hdr.writeUInt32LE(input.length, 16);

      return new Promise<Buffer>((resolve, reject) => {
        const timer = setTimeout(() => {
          this.failPending(new Error('单帧图像编码超时'));
        }, timeoutMs);
        timer.unref?.();
        this.pending = { resolve, reject, timer };
        proc.stdin.write(hdr, (err) => {
          if (err) return this.failPending(new Error(`发送编码头失败：${err.message}`));
          proc.stdin.write(input, (err2) => {
            if (err2) this.failPending(new Error(`发送图像数据失败：${err2.message}`));
          });
        });
      });
    };
    const next = this.chain.then(run, run);
    this.chain = next.catch(() => {});
    return next;
  }

  encodeJpeg(input: Buffer, width: number, height: number, quality = 82): Promise<Buffer> {
    return this.send('J', input, width, height, quality);
  }

  encodePng(input: Buffer): Promise<Buffer> {
    return this.send('P', input, 0, 0, 100);
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.failPending(new Error('图像编码器已关闭'));
    const proc = this.proc;
    this.proc = null;
    if (!proc) return;
    try {
      if (proc.stdin.writable) {
        const quit = Buffer.alloc(20);
        quit.write('AKEN', 0, 'ascii');
        proc.stdin.write(quit);
        proc.stdin.end();
      }
    } catch { /* ignore */ }
    setTimeout(() => {
      if (proc.exitCode == null) {
        try { proc.kill(); } catch { /* ignore */ }
      }
    }, 500).unref();
  }
}

export async function listWindows(preferredExe?: string): Promise<WinInfo[]> {
  const exe = findWinHelper(preferredExe);
  if (!exe) throw new Error('缺少内置窗口助手 bin/ak-win.exe（源码开发请先运行 npm run build:win）');

  const stdout = await new Promise<string>((resolve, reject) => {
    const child = spawn(exe, ['--list'], { windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
    const chunks: Buffer[] = [];
    let stderr = '';
    let settled = false;
    const done = (err?: Error, text?: string): void => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (err) reject(err);
      else resolve(text ?? '');
    };
    const timer = setTimeout(() => {
      try { child.kill(); } catch { /* ignore */ }
      done(new Error('枚举窗口超时'));
    }, 6000);

    child.stdout.on('data', (b: Buffer) => chunks.push(b));
    child.stderr.on('data', (b: Buffer) => { stderr += b.toString('utf8'); });
    child.on('error', (e) => done(new Error(`无法启动 ak-win.exe：${e.message}`)));
    child.on('close', (code) => {
      if (code !== 0) return done(new Error(`枚举窗口失败（exit ${code}）：${stderr.trim() || '未知错误'}`));
      done(undefined, Buffer.concat(chunks).toString('utf8'));
    });
  });

  const parsed = JSON.parse(stdout || '[]');
  if (!Array.isArray(parsed)) throw new Error('窗口列表返回格式异常');
  return parsed
    .filter((w): w is WinInfo => w && typeof w.hwnd === 'string' && typeof w.title === 'string' && w.title.trim().length > 0)
    .map((w) => {
      const proc = typeof w.processName === 'string' && w.processName.trim() ? w.processName.trim() : undefined;
      const disp = typeof w.displayClass === 'string' && w.displayClass.trim() ? w.displayClass.trim() : undefined;
      const child = typeof w.childClass === 'string' && w.childClass.trim() ? w.childClass.trim() : undefined;
      return {
        hwnd: String(w.hwnd),
        title: String(w.title),
        className: String(w.className ?? ''),
        ...(proc ? { processName: proc } : {}),
        ...(disp ? { displayClass: disp } : {}),
        ...(child ? { childClass: child } : {}),
      };
    })
    .sort((a, b) => a.title.localeCompare(b.title, 'zh-CN'));
}

interface RawFrame {
  width: number;
  height: number;
  bmp: Buffer;
}

interface PendingReq {
  resolve: (frame: RawFrame) => void;
  reject: (err: Error) => void;
  timer: NodeJS.Timeout;
}

const MAGIC = Buffer.from('AKFM', 'ascii');
const msgOf = (e: unknown): string => (e instanceof Error ? e.message : String(e));

export class WindowGrabber {
  private proc: ChildProcessByStdio<Writable, Readable, Readable> | null;
  private rx = new FrameStreamBuffer();
  private pending: PendingReq | null = null;
  private chain: Promise<unknown> = Promise.resolve();
  private closed = false;
  private stderr = '';
  readonly method: string;

  private constructor(proc: ChildProcessByStdio<Writable, Readable, Readable>, method: string) {
    this.proc = proc;
    this.method = method;
    this.attachListeners(proc);
  }

  private attachListeners(proc: ChildProcessByStdio<Writable, Readable, Readable>): void {
    proc.stdout.on('data', (chunk: Buffer) => {
      this.rx.push(chunk);
      this.tryDispatch();
    });
    proc.stderr.on('data', (chunk: Buffer) => {
      this.stderr = (this.stderr + chunk.toString('utf8')).slice(-1000);
    });
    proc.on('error', (err) => {
      this.failPending(new Error(`抓帧进程异常：${err.message}`));
    });
    proc.on('close', (code) => {
      this.proc = null;
      if (!this.closed) {
        this.failPending(new Error(`抓帧进程已退出（exit ${code ?? -1}）：${this.stderr.trim() || '窗口可能已关闭'}`));
      }
    });
  }

  private failPending(err: Error): void {
    const p = this.pending;
    if (!p) return;
    this.pending = null;
    clearTimeout(p.timer);
    p.reject(err);
  }

  private tryDispatch(): void {
    if (!this.pending || this.rx.length < 16) return;
    const hdr = this.rx.peek(16);
    if (!hdr) return;
    if (!hdr.subarray(0, 4).equals(MAGIC)) {
      this.rx.clear();
      this.failPending(new Error('抓帧协议帧头错位'));
      return;
    }
    const width = hdr.readUInt32LE(4);
    const height = hdr.readUInt32LE(8);
    const byteLen = hdr.readUInt32LE(12);
    if (this.rx.length < 16 + byteLen) return;

    this.rx.take(16);
    const payload = byteLen > 0 ? this.rx.take(byteLen) : Buffer.alloc(0);

    const p = this.pending;
    this.pending = null;
    clearTimeout(p.timer);
    if (width === 0 || height === 0) {
      p.reject(new Error(payload.toString('utf8') || '截图失败'));
      return;
    }
    p.resolve({ width, height, bmp: payload });
  }

  private request(cmdByte: string, timeoutMs = 4000): Promise<RawFrame> {
    const run = async (): Promise<RawFrame> => {
      if (this.closed || !this.proc || !this.proc.stdin.writable) {
        throw new Error('抓帧器已关闭');
      }
      return new Promise<RawFrame>((resolve, reject) => {
        const timer = setTimeout(() => {
          this.failPending(new Error('单帧抓取超时'));
        }, timeoutMs);
        timer.unref?.();
        this.pending = { resolve, reject, timer };
        this.proc!.stdin.write(cmdByte, 'ascii', (err) => {
          if (err) this.failPending(new Error(`发送抓帧指令失败：${err.message}`));
        });
      });
    };
    const next = this.chain.then(run, run);
    this.chain = next.catch(() => {});
    return next;
  }

  static async open(
    hwnd: string,
    preferred?: string,
    preferredExe?: string,
    targetFps?: number,
    maxSize?: { width: number; height: number } | null,
  ): Promise<WindowGrabber> {
    const exe = findWinHelper(preferredExe);
    if (!exe) throw new Error('缺少内置窗口助手 bin/ak-win.exe（源码开发请先运行 npm run build:win）');

    const prefCanon = preferred ? CANONICAL_METHOD[preferred] : undefined;
    const order: CaptureMethod[] = prefCanon
      ? [prefCanon, ...CAPTURE_METHODS.filter((m) => m !== prefCanon)]
      : [...CAPTURE_METHODS];

    const cliArgs = ['--capture', String(hwnd), '--method', order[0]];
    if (targetFps && Number.isFinite(targetFps) && targetFps > 0) {
      cliArgs.push('--fps', String(Math.round(targetFps)));
    }
    if (maxSize && maxSize.width > 0 && maxSize.height > 0) {
      cliArgs.push('--size', String(Math.round(maxSize.width)), String(Math.round(maxSize.height)));
    }
    const proc = spawn(exe, cliArgs, {
      windowsHide: true,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    const probe = new WindowGrabber(proc, order[0]);
    const errors: string[] = [];
    let fallbackMethod: CaptureMethod | null = null;

    for (const name of order) {
      const code = METHOD_CODE[name] ?? '0';
      try {
        const frame = await probe.request(code, 3000);
        if (isNonBlankBmp(frame.bmp)) {
          (probe as { method: string }).method = name;
          return probe;
        }
        if (!fallbackMethod) fallbackMethod = name;
        errors.push(`${name}: 画面全黑`);
      } catch (e) {
        errors.push(`${name}: ${msgOf(e)}`);
        // 进程已退出（例如窗口无效/已关闭）就没必要再试其他方式
        if (!probe.proc) break;
      }
    }

    // 窗口当前本身就是纯黑画面（如加载转场）但尺寸合法：回退采用第一个抓出有效尺寸的方式
    if (fallbackMethod && probe.proc) {
      try {
        await probe.request(METHOD_CODE[fallbackMethod] ?? '0', 3000);
        (probe as { method: string }).method = fallbackMethod;
        return probe;
      } catch { /* ignore */ }
    }

    probe.close();
    throw new Error(`无法连接该窗口（${errors.join('；')}）`);
  }

  /** 抓一帧原始 24-bit BMP（供 VideoRecorder 高速直写 ffmpeg / GDI+ 编码管线，免一次 PNG 编解码）。 */
  async grabBmp(): Promise<Buffer> {
    const frame = await this.request('G');
    return frame.bmp;
  }

  /** 抓一帧并直接由 ak-win.exe（GDI+）返回 PNG 字节（零 JS 解包、零 sharp 依赖）。 */
  async grab(): Promise<Buffer> {
    const frame = await this.request('P');
    return frame.bmp;
  }

  /** 挂起底层 WGC 采集会话（空闲等待/局间休息时彻底释放 DWM/GPU 负担，下次抓帧自动恢复）。 */
  async suspend(): Promise<void> {
    if (!this.isAlive()) return;
    try {
      await this.request('S', 2000);
    } catch {
      /* 挂起失败不影响后续正常重连 */
    }
  }

  /** 当前抓帧子进程是否仍然存活可用（窗口关闭或游戏重启后会变为 false）。 */
  isAlive(): boolean {
    return !this.closed && this.proc !== null && this.proc.stdin.writable;
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.failPending(new Error('抓帧器已关闭'));
    const proc = this.proc;
    this.proc = null;
    if (!proc) return;
    try {
      if (proc.stdin.writable) {
        proc.stdin.write('Q');
        proc.stdin.end();
      }
    } catch { /* ignore */ }
    setTimeout(() => {
      if (proc.exitCode == null) {
        try { proc.kill(); } catch { /* ignore */ }
      }
    }, 500).unref();
  }
}
