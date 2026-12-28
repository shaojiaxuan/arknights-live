/**
 * 受控静态资源协议 `ak-plugin://<plugin-id>/<rel-path>`。
 *
 * - 仅允许访问当前已启用的主题包图片或当前已启用的语音包音频（最小权限原则）；
 * - 逐级防符号链接与 realpath containment 校验；
 * - 通过已校验的文件描述符（fd）打开并二次 fstat，消除路径重开 TOCTOU；
 * - 完整支持 HTTP Range（206 Partial Content），保证 Chromium <audio> 播放与重播稳定。
 */
import * as fs from 'node:fs';
import { Readable } from 'node:stream';
import {
  MAX_ASSET_FILE_BYTES,
  parsePluginAssetUrl,
  resolveSafePluginFile,
} from './security';
import { PLUGIN_PROTOCOL_SCHEME } from './types';

export interface PluginAssetScope {
  pluginDir: string;
  allowedMime: Readonly<Record<string, string>>;
}

export interface PluginAssetResolver {
  resolveActivePluginAssetScope(pluginId: string): PluginAssetScope | null;
}

export interface PluginProtocolResponse {
  status: number;
  headers: Record<string, string>;
  body: Buffer | Readable | null;
}

function parseByteRange(header: string, totalSize: number): { start: number; end: number } | null {
  const m = /^bytes=(\d{0,16})-(\d{0,16})$/i.exec(header.trim());
  if (!m) return null;
  const startStr = m[1];
  const endStr = m[2];
  if (!startStr && !endStr) return null;

  let start: number;
  let end: number;
  if (!startStr) {
    const suffixLen = Number(endStr);
    if (!Number.isSafeInteger(suffixLen) || suffixLen <= 0) return null;
    start = Math.max(0, totalSize - suffixLen);
    end = totalSize - 1;
  } else {
    start = Number(startStr);
    end = endStr ? Number(endStr) : totalSize - 1;
    if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end)) return null;
  }
  if (start < 0 || start >= totalSize || end < start) return null;
  return { start, end: Math.min(end, totalSize - 1) };
}

/** 纯逻辑解析与文件响应构造（方便单测直接覆盖 200 / 206 / 400 / 403 / 404 / 405 / 416）。 */
export function resolvePluginProtocolRequest(
  rawUrl: string,
  resolver: PluginAssetResolver,
  opts: { method?: string; rangeHeader?: string | null } = {},
): PluginProtocolResponse {
  const method = (opts.method || 'GET').toUpperCase();
  if (method !== 'GET' && method !== 'HEAD') {
    return { status: 405, headers: { 'Content-Type': 'text/plain; charset=utf-8' }, body: Buffer.from('Method Not Allowed') };
  }

  const parsed = parsePluginAssetUrl(rawUrl);
  if (!parsed) {
    return { status: 400, headers: { 'Content-Type': 'text/plain; charset=utf-8' }, body: Buffer.from('Invalid plugin asset URL') };
  }

  const scope = resolver.resolveActivePluginAssetScope(parsed.pluginId);
  if (!scope) {
    return { status: 404, headers: { 'Content-Type': 'text/plain; charset=utf-8' }, body: Buffer.from('Plugin not active') };
  }

  const checked = resolveSafePluginFile(scope.pluginDir, parsed.relPath, {
    allowedExtensions: scope.allowedMime,
    maxBytes: MAX_ASSET_FILE_BYTES,
  });
  if (!checked.ok) {
    const status = checked.error.includes('不存在') ? 404 : 403;
    return { status, headers: { 'Content-Type': 'text/plain; charset=utf-8' }, body: Buffer.from(checked.error) };
  }

  const mime = scope.allowedMime[checked.ext] || 'application/octet-stream';
  let fd: number | null = null;
  try {
    fd = fs.openSync(checked.realPath, 'r');
    const st = fs.fstatSync(fd);
    if (!st.isFile() || st.size > MAX_ASSET_FILE_BYTES) {
      fs.closeSync(fd);
      fd = null;
      return { status: 403, headers: { 'Content-Type': 'text/plain; charset=utf-8' }, body: Buffer.from('Invalid asset file') };
    }

    const totalSize = st.size;
    const baseHeaders: Record<string, string> = {
      'Content-Type': mime,
      'Accept-Ranges': 'bytes',
      'Cache-Control': 'no-store',
      'X-Content-Type-Options': 'nosniff',
    };

    if (opts.rangeHeader) {
      if (totalSize === 0) {
        fs.closeSync(fd);
        fd = null;
        return {
          status: 416,
          headers: { ...baseHeaders, 'Content-Range': 'bytes */0' },
          body: null,
        };
      }
      const range = parseByteRange(opts.rangeHeader, totalSize);
      if (!range) {
        fs.closeSync(fd);
        fd = null;
        return {
          status: 416,
          headers: { ...baseHeaders, 'Content-Range': `bytes */${totalSize}` },
          body: null,
        };
      }
      const chunkLen = range.end - range.start + 1;
      if (method === 'HEAD') {
        fs.closeSync(fd);
        fd = null;
        return {
          status: 206,
          headers: {
            ...baseHeaders,
            'Content-Range': `bytes ${range.start}-${range.end}/${totalSize}`,
            'Content-Length': String(chunkLen),
          },
          body: null,
        };
      }
      const stream = fs.createReadStream('', { fd, autoClose: true, start: range.start, end: range.end });
      fd = null;
      return {
        status: 206,
        headers: {
          ...baseHeaders,
          'Content-Range': `bytes ${range.start}-${range.end}/${totalSize}`,
          'Content-Length': String(chunkLen),
        },
        body: stream,
      };
    }

    if (method === 'HEAD') {
      fs.closeSync(fd);
      fd = null;
      return {
        status: 200,
        headers: {
          ...baseHeaders,
          'Content-Length': String(totalSize),
        },
        body: null,
      };
    }

    const stream = fs.createReadStream('', { fd, autoClose: true });
    fd = null;
    return {
      status: 200,
      headers: {
        ...baseHeaders,
        'Content-Length': String(totalSize),
      },
      body: stream,
    };
  } catch {
    if (fd !== null) {
      try {
        fs.closeSync(fd);
      } catch {
        /* ignore */
      }
    }
    return { status: 404, headers: { 'Content-Type': 'text/plain; charset=utf-8' }, body: Buffer.from('Asset unreadable') };
  }
}

/** 必须在 app.whenReady() 之前调用，注册 ak-plugin:// 自定义协议特性。 */
export function registerPluginProtocolScheme(electronProtocol: typeof import('electron').protocol | undefined): void {
  if (!electronProtocol || typeof electronProtocol.registerSchemesAsPrivileged !== 'function') return;
  electronProtocol.registerSchemesAsPrivileged([
    {
      scheme: PLUGIN_PROTOCOL_SCHEME,
      privileges: {
        standard: true,
        secure: true,
        supportFetchAPI: true,
        stream: true,
      },
    },
  ]);
}

/** 在 app.whenReady() 中挂载 ak-plugin:// 请求处理器。 */
export function installPluginProtocolHandler(
  electronProtocol: typeof import('electron').protocol | undefined,
  resolver: PluginAssetResolver,
): void {
  if (!electronProtocol || typeof electronProtocol.handle !== 'function') return;
  electronProtocol.handle(PLUGIN_PROTOCOL_SCHEME, (request: Request) => {
    try {
      const res = resolvePluginProtocolRequest(request.url, resolver, {
        method: request.method,
        rangeHeader: request.headers.get('range'),
      });
      if (!res.body) {
        return new Response(null, { status: res.status, headers: res.headers });
      }
      if (Buffer.isBuffer(res.body)) {
        return new Response(new Uint8Array(res.body), { status: res.status, headers: res.headers });
      }
      const webStream = Readable.toWeb(res.body) as ReadableStream<Uint8Array>;
      return new Response(webStream, { status: res.status, headers: res.headers });
    } catch {
      return new Response('Internal plugin protocol error', {
        status: 500,
        headers: { 'Content-Type': 'text/plain; charset=utf-8' },
      });
    }
  });
}
