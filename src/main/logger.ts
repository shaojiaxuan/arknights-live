/**
 * 本体运行诊断日志（零外部依赖、按天滚动、超限自动切分、默认保留 7 天）：
 *
 * - 默认目录：`writableRoot/logs/`（打包态 `%APPDATA%\arknights-live\logs\`，开发态仓库 `logs/`）
 * - 文件命名：`app-YYYY-MM-DD.log`（超过单文件上限自动归档为 `app-YYYY-MM-DD.1.log` …）
 * - 隐私约束：绝不记录任何协议原始载荷、账号 Token、玩家 UID 或聊天/社交内容；仅记录状态跳变、
 *   网卡/窗口枚举摘要、抓包进程健康态与异常堆栈，便于用户一键打包发回定位问题。
 */

import * as fs from 'node:fs';
import * as path from 'node:path';

export type LogLevel = 'info' | 'warn' | 'error';

export type LogSink = (level: LogLevel, msg: string, meta?: Record<string, unknown>) => void;

export interface AppLoggerOptions {
  /** 单文件轮转上限（字节），默认 5 MB。 */
  maxBytes?: number;
  /** 日志保留天数（按文件名日期清理旧 `app-YYYY-MM-DD*.log`），默认 7 天。 */
  retainDays?: number;
  /** 可选时钟注入（供单测控制日期与时间）。 */
  now?: () => Date;
  /** 可选重命名函数注入（供单测覆盖受限目录 EPERM 轮转路径）。 */
  renameFile?: (src: string, dst: string) => void;
  /** 轮转被拒绝时的一次性诊断回调（每天每实例仅触发一次，直至轮转恢复成功）。 */
  onRotateError?: (err: unknown, info: { target: string; archive: string }) => void;
}

const DEFAULT_MAX_BYTES = 5 * 1024 * 1024;
const DEFAULT_RETAIN_DAYS = 7;
const LOG_NAME_RE = /^app-(\d{4}-\d{2}-\d{2})(?:\.\d+)?\.log$/;

function pad2(n: number): string {
  return String(n).padStart(2, '0');
}

function pad3(n: number): string {
  return String(n).padStart(3, '0');
}

function formatDay(d: Date): string {
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

function formatTimestamp(d: Date): string {
  return `${formatDay(d)} ${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}.${pad3(d.getMilliseconds())}`;
}

function serializeMeta(meta?: Record<string, unknown>): string {
  if (!meta) return '';
  const clean: Record<string, unknown> = {};
  let hasAny = false;
  for (const [k, v] of Object.entries(meta)) {
    if (v === undefined) continue;
    clean[k] = v;
    hasAny = true;
  }
  if (!hasAny) return '';
  try {
    return ' ' + JSON.stringify(clean);
  } catch {
    return '';
  }
}

export class AppLogger {
  readonly logsDir: string;
  private readonly maxBytes: number;
  private readonly retainDays: number;
  private readonly now: () => Date;
  private readonly renameFile: (src: string, dst: string) => void;
  private readonly onRotateError?: (err: unknown, info: { target: string; archive: string }) => void;
  private dirReady = false;
  private lastCleanupDay = '';
  private rotateErrorDay = '';

  constructor(logsDir: string, opts: AppLoggerOptions = {}) {
    this.logsDir = path.resolve(logsDir);
    this.maxBytes = Math.max(1024, opts.maxBytes ?? DEFAULT_MAX_BYTES);
    this.retainDays = Math.max(1, opts.retainDays ?? DEFAULT_RETAIN_DAYS);
    this.now = opts.now ?? (() => new Date());
    this.renameFile = opts.renameFile ?? ((src, dst) => fs.renameSync(src, dst));
    this.onRotateError = opts.onRotateError;
  }

  /** 返回当前日期对应的主日志文件路径（用于定位或展示）。 */
  currentFile(): string {
    return path.join(this.logsDir, `app-${formatDay(this.now())}.log`);
  }

  ensureDir(): string {
    if (!this.dirReady) {
      fs.mkdirSync(this.logsDir, { recursive: true });
      this.dirReady = true;
    }
    return this.logsDir;
  }

  info(scope: string, message: string, meta?: Record<string, unknown>): void {
    this.write('info', scope, message, meta);
  }

  warn(scope: string, message: string, meta?: Record<string, unknown>): void {
    this.write('warn', scope, message, meta);
  }

  error(scope: string, message: string, meta?: Record<string, unknown>): void {
    this.write('error', scope, message, meta);
  }

  /** 创建绑定固定 scope 的轻量回调，可直接传给 OverlayController / LiveSession。 */
  scoped(scope: string): LogSink {
    return (level, message, meta) => this.write(level, scope, message, meta);
  }

  /** 将抓包脚本的 `live-capture.log` 尾部摘要镜像写入本体日志，用户只需发 1 份日志即可排障。 */
  mirrorFileTail(scope: string, filePath: string, maxLines = 40): number {
    if (!filePath) return 0;
    try {
      if (!fs.existsSync(filePath)) return 0;
      const raw = fs.readFileSync(filePath, 'utf8').replace(/^\uFEFF/, '');
      const lines = raw
        .split(/\r?\n/)
        .map((l) => l.trim())
        .filter(Boolean);
      if (!lines.length) return 0;
      const tail = lines.slice(-maxLines);
      this.info(scope, `mirror ${path.basename(filePath)} (${tail.length}/${lines.length} lines)`);
      for (const line of tail) {
        this.write('info', `${scope}:file`, line);
      }
      return tail.length;
    } catch {
      return 0;
    }
  }

  write(level: LogLevel, scope: string, message: string, meta?: Record<string, unknown>): void {
    try {
      this.ensureDir();
      const d = this.now();
      const day = formatDay(d);
      if (day !== this.lastCleanupDay) {
        this.lastCleanupDay = day;
        this.cleanupOldLogs(d);
      }
      const target = path.join(this.logsDir, `app-${day}.log`);
      const tag = level.toUpperCase().padEnd(5);
      const line = `[${formatTimestamp(d)}] [${tag}] [${scope}] ${String(message).replace(/\r?\n/g, ' | ')}${serializeMeta(meta)}\n`;
      const rotateNotice = this.rotateIfNeeded(target, day, d, Buffer.byteLength(line, 'utf8'));
      fs.appendFileSync(target, rotateNotice ? rotateNotice + line : line, 'utf8');
    } catch {
      /* 写日志绝不反向影响主程序运行 */
    }
  }

  private rotateIfNeeded(target: string, day: string, d: Date, incomingBytes: number): string {
    let size = 0;
    try {
      size = fs.statSync(target).size;
    } catch {
      return '';
    }
    if (size + incomingBytes <= this.maxBytes) return '';
    let seq = 1;
    let archive = path.join(this.logsDir, `app-${day}.${seq}.log`);
    while (fs.existsSync(archive) && seq < 99) {
      seq++;
      archive = path.join(this.logsDir, `app-${day}.${seq}.log`);
    }
    try {
      this.renameFile(target, archive);
      if (this.rotateErrorDay === day) this.rotateErrorDay = '';
      return '';
    } catch (err) {
      /* 并发/占用/受限目录拒绝重命名时保持应用可用，但当日仅输出一次诊断提示，避免静默无限增长或循环写日志 */
      if (this.rotateErrorDay === day) return '';
      this.rotateErrorDay = day;
      try {
        this.onRotateError?.(err, { target, archive });
      } catch {
        /* ignore */
      }
      const code = typeof (err as NodeJS.ErrnoException)?.code === 'string'
        ? (err as NodeJS.ErrnoException).code
        : 'UNKNOWN';
      const detail = err instanceof Error ? err.message : String(err);
      return `[${formatTimestamp(d)}] [WARN ] [logger] log rotation skipped (${code})${serializeMeta({
        file: path.basename(target),
        archive: path.basename(archive),
        bytes: size,
        error: detail.slice(0, 200),
      })}\n`;
    }
  }

  private cleanupOldLogs(today: Date): void {
    const cutoffMs = Date.UTC(today.getFullYear(), today.getMonth(), today.getDate()) - (this.retainDays - 1) * 86400_000;
    try {
      for (const name of fs.readdirSync(this.logsDir)) {
        const m = LOG_NAME_RE.exec(name);
        if (!m) continue;
        const [y, mo, da] = m[1].split('-').map(Number);
        const fileUtc = Date.UTC(y, mo - 1, da);
        if (Number.isFinite(fileUtc) && fileUtc < cutoffMs) {
          try {
            fs.rmSync(path.join(this.logsDir, name), { force: true });
          } catch {
            /* ignore */
          }
        }
      }
    } catch {
      /* ignore */
    }
  }
}

export function createAppLogger(logsDir: string, opts?: AppLoggerOptions): AppLogger {
  return new AppLogger(logsDir, opts);
}
