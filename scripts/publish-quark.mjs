/**
 * 零依赖夸克网盘发版产物自动推送脚本（Node 22+ 内置 fetch + crypto）。
 *
 * 采用夸克网盘 PC 端五段式分片直传 OSS 协议：
 *   1. POST /file/upload/pre      预上传（含秒传探测）
 *   2. POST /file/update/hash     MD5 + SHA1 二次秒传校验
 *   3. POST /file/upload/auth     获取每个分片的 OSS 签名授权
 *   4. PUT  <oss-upload-url>      流式分片直传阿里云 OSS
 *   5. POST <oss-upload-url> + POST /file/upload/finish  合并分片并入库
 *
 * 授权与保活：
 *   - 终端/浏览器一键扫码登录（--login），自动写入本地 .env.release，无需 F12 复制 Cookie；
 *   - 日常执行 --check-auth 或上传时，若服务端通过 Set-Cookie 轮换了新的 __puus/__pus，
 *     自动回写到本地 .env.release（适合 7x24 Linux 主机每日定时保活）；
 *   - 支持 --sync-gh 通过 stdin 安全同步更新 GitHub Actions Secret（QUARK_COOKIE）。
 *
 * 常用命令：
 *   npm run quark:login                                   # 扫码登录并自动保存 QUARK_COOKIE 到 .env.release
 *   npm run publish:quark -- --login --sync-gh            # 扫码登录并同步更新 GitHub Secret QUARK_COOKIE
 *   npm run publish:quark -- --check-auth                 # 校验登录态并自动保存续期后的 __puus
 *   npm run publish:quark:dry                             # 干跑预览待上传文件与目标路径
 *   npm run publish:quark                                 # 上传当前版本本地 release/ 产物
 *   npm run publish:quark -- --dir release/upload         # 上传指定目录中的发版产物（CI 用）
 *   npm run publish:quark -- --tag v0.2.7                 # 自动拉取 GitHub Release 产物并补传夸克
 *   npm run publish:quark -- --files path/to/test.zip     # 上传指定测试文件（快速实测）
 */

import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { encodeQr, renderQrSvg, renderQrTerminal } from './lib/qrcode.mjs';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
export const PROJECT_ROOT = path.resolve(__dirname, '..');

const DEFAULT_API_BASE = 'https://drive-pc.quark.cn/1/clouddrive';
const DEFAULT_UOP_BASE = 'https://uop.quark.cn/cas/ajax';
const DEFAULT_PAN_BASE = 'https://pan.quark.cn';
const DEFAULT_SCAN_PAGE = 'https://su.quark.cn/4_eMHBJ';
const DEFAULT_REFERER = 'https://pan.quark.cn/';
const DEFAULT_UA =
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) quark-cloud-drive/2.5.20 Chrome/100.0.4896.160 Electron/18.3.5.4-b478491100 Safari/537.36 Channel/pckk_other_ch';
const OSS_USER_AGENT = 'aliyun-sdk-js/6.6.1 Chrome 98.0.4758.80 on Windows 10 64-bit';
const QR_CLIENT_ID = '386';
const QR_CLIENT_VER = '1.2';
const QR_CHANNEL = 'pckk@information_ch';
const QR_APP_VER = '3.2.7';
const DEFAULT_PART_SIZE = 4 * 1024 * 1024;
const DEFAULT_TIMEOUT_MS = 60_000;
const DEFAULT_UPLOAD_RETRIES = 3;

const RELEASE_FILE_PATTERNS = [
  /^arknights-live-.*-win-x64\.zip$/i,
  /^arknights-live-.*-patch-win-x64\.zip$/i,
  /^arknights-live-.*-win-x64-setup\.exe$/i,
  /^SHA256SUMS\.txt$/i,
];

export const QUARK_GUIDE_FILE_RE = /^【当前最新v[^】]+】.*\.txt$/;
export const QUARK_VERSION_GUIDE_FILE_RE = /^【下载说明】.*\.txt$/;

export function formatFriendlyQuarkFileName(fileName) {
  const base = path.basename(String(fileName || '').trim());
  if (/^arknights-live-.*-patch-win-x64\.zip$/i.test(base)) {
    return `【增量补丁-仅同底座手动覆盖】${base}`;
  }
  if (/^arknights-live-.*-win-x64\.zip$/i.test(base)) {
    return `【完整包-推荐】${base}`;
  }
  if (/^arknights-live-.*-win-x64-setup\.exe$/i.test(base)) {
    return `【安装向导】${base}`;
  }
  return base;
}

export function buildQuarkGuideFile(version) {
  const ver = String(version || '').trim().replace(/^v/i, '');
  const fileName =
    ver === '0.3.0'
      ? `【当前最新v${ver}】新玩家和v0.2老版请进v${ver}下完整包，后续可软件内一键更新.txt`
      : `【当前最新v${ver}】新玩家进v${ver}下完整包，v0.3.0起老版可在软件内一键更新.txt`;
  const lines = [
    `Arknights Live（卫戍协议实时助手）当前最新版本：v${ver}`,
    '',
    '下载与升级指引：',
    `1. 新玩家 / 首次使用：进入 v${ver} 文件夹，下载 arknights-live-${ver}-win-x64.zip（完整包），解压后双击 arknights-live.exe 即可使用。`,
    '2. v0.2.x 老玩家：因 v0.3.0 新增复盘图标并重设了增量基线，请下载一次完整包解压使用（个人对局记录与设置保存在系统用户目录，不会被覆盖）。',
    `3. v0.3.0 及以上老玩家：推荐直接在软件内「设置 -> 数据与关于 -> 检查更新」一键在线更新（国内直连免梯子）；如需手动覆盖，也可下载同版本的 arknights-live-${ver}-patch-win-x64.zip 解压覆盖旧目录。`,
    '',
    'GitHub Release 与完整更新日志：',
    `https://github.com/c-x-b/arknights-live/releases/tag/v${ver}`,
    '',
  ];
  return { fileName, content: lines.join('\r\n') };
}

export function buildQuarkVersionGuideFile(version) {
  const ver = String(version || '').trim().replace(/^v/i, '');
  const fileName = `【下载说明】新玩家下win-x64.zip完整包，v0.3.0起软件内一键更新（patch为手动补丁）.txt`;
  const lines = [
    `Arknights Live v${ver} 文件说明：`,
    '',
    `1. 完整包（新玩家 / v0.2.x 老版推荐）：arknights-live-${ver}-win-x64.zip`,
    '   解压后直接运行 arknights-live.exe（个人记录与配置保存在系统用户目录，不会被覆盖）。',
    `2. 手动增量补丁（仅适用于已安装 v0.3.0 及以上同底座完整包）：arknights-live-${ver}-patch-win-x64.zip`,
    '   v0.3.0 及以上老玩家更推荐直接在软件内「设置 -> 数据与关于 -> 检查更新」一键在线升级。',
    '3. 校验清单：SHA256SUMS.txt / app-manifest.json（用于核对压缩包完整性）。',
    '',
    'GitHub Release 与完整更新日志：',
    `https://github.com/c-x-b/arknights-live/releases/tag/v${ver}`,
    '',
  ];
  return { fileName, content: lines.join('\r\n') };
}

// ── .env.release 解析与安全回写 ──────────────────────────────────────────────

export function parseEnvFile(text) {
  const out = {};
  for (const rawLine of String(text || '').split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith('#')) continue;
    const eq = line.indexOf('=');
    if (eq <= 0) continue;
    const key = line.slice(0, eq).trim();
    let val = line.slice(eq + 1).trim();
    if ((val.startsWith('"') && val.endsWith('"')) || (val.startsWith("'") && val.endsWith("'"))) {
      val = val.slice(1, -1);
    }
    if (key) out[key] = val;
  }
  return out;
}

export function loadReleaseEnv(projectRoot = PROJECT_ROOT, baseEnv = process.env) {
  const fileEnv = {};
  const envFile = path.join(projectRoot, '.env.release');
  if (fs.existsSync(envFile)) {
    Object.assign(fileEnv, parseEnvFile(fs.readFileSync(envFile, 'utf8')));
  }
  // 进程环境变量优先于 .env.release
  return { ...fileEnv, ...baseEnv };
}

export function upsertEnvFileKey(envFilePath, key, value, { examplePath = null, expectedValue } = {}) {
  const cleanVal = String(value ?? '').replace(/[\r\n]+/g, ' ').trim();
  let content = '';
  const stat = fs.lstatSync(envFilePath, { throwIfNoEntry: false });
  if (stat) {
    if (!stat.isFile()) throw new Error('凭证目标必须是普通文件');
    content = fs.readFileSync(envFilePath, 'utf8');
  } else if (examplePath && fs.existsSync(examplePath)) {
    content = fs.readFileSync(examplePath, 'utf8');
  }

  if (expectedValue !== undefined && (!stat || parseEnvFile(content)[key] !== expectedValue)) {
    return false; // 进程环境可能覆盖了另一账号的本地凭证，或用户已替换会话。
  }
  const eol = content.includes('\r\n') ? '\r\n' : '\n';
  const lines = content ? content.split(/\r?\n/) : [];
  const keyRe = new RegExp(`^\\s*${key.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\s*=`);
  let replaced = false;
  for (let i = 0; i < lines.length; i++) {
    if (keyRe.test(lines[i])) {
      lines[i] = `${key}=${cleanVal}`;
      replaced = true;
    }
  }
  if (!replaced) {
    if (lines.length > 0 && lines[lines.length - 1] !== '') lines.push('');
    lines.push(`${key}=${cleanVal}`);
  }
  const finalText = lines.join(eol).replace(/(?:\r?\n)*$/, eol);
  fs.mkdirSync(path.dirname(envFilePath), { recursive: true });
  // 不在原文件上截断重写。即使进程中断，原凭据与其他发布配置仍可用。
  const tempPath = envFilePath + '.' + crypto.randomUUID() + '.tmp';
  try {
    fs.writeFileSync(tempPath, finalText, { encoding: 'utf8', mode: 0o600, flag: 'wx', flush: true });
    fs.renameSync(tempPath, envFilePath);
    return true;
  } finally {
    fs.rmSync(tempPath, { force: true });
  }
}

export function syncGithubSecret(secretName, secretValue, { projectRoot = PROJECT_ROOT } = {}) {
  const val = String(secretValue || '').trim();
  if (!val) throw new Error(`同步 GitHub Secret ${secretName} 失败：值为空`);
  const res = spawnSync('gh', ['secret', 'set', secretName], {
    cwd: projectRoot,
    input: val,
    encoding: 'utf8',
    stdio: ['pipe', 'pipe', 'pipe'],
  });
  if (res.status !== 0) {
    const detail = (res.stderr || res.stdout || '').trim();
    throw new Error(`同步 GitHub Secret ${secretName} 失败（exit=${res.status}）${detail ? `: ${detail}` : ''}`);
  }
}

// ── 通用工具函数 ─────────────────────────────────────────────────────────────

export function normalizeQuarkPath(rawPath) {
  const cleaned = String(rawPath || '')
    .trim()
    .replace(/\\/g, '/')
    .replace(/\/+/g, '/')
    .replace(/^\/+|\/+$/g, '');
  return cleaned ? `/${cleaned}` : '/';
}

export function splitQuarkPath(rawPath) {
  const norm = normalizeQuarkPath(rawPath);
  return norm === '/' ? [] : norm.slice(1).split('/').filter(Boolean);
}

export function guessMimeType(fileName) {
  const ext = path.extname(String(fileName || '')).toLowerCase();
  if (ext === '.zip') return 'application/zip';
  if (ext === '.exe') return 'application/octet-stream';
  if (ext === '.txt' || ext === '.md') return 'text/plain';
  if (ext === '.json') return 'application/json';
  return 'application/octet-stream';
}

export function formatBytes(bytes) {
  const n = Number(bytes) || 0;
  if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(2)} MB`;
  if (n >= 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${n} B`;
}

export function mergeCookieHeader(cookieHeader, setCookieHeaders, { onlySessionKeys = true } = {}) {
  const pairs = [];
  const indexByName = new Map();
  for (const chunk of String(cookieHeader || '').split(';')) {
    const trimmed = chunk.trim();
    if (!trimmed) continue;
    const eq = trimmed.indexOf('=');
    if (eq <= 0) continue;
    const name = trimmed.slice(0, eq).trim();
    const value = trimmed.slice(eq + 1).trim();
    if (indexByName.has(name)) {
      pairs[indexByName.get(name)][1] = value;
    } else {
      indexByName.set(name, pairs.length);
      pairs.push([name, value]);
    }
  }

  for (const raw of setCookieHeaders || []) {
    const first = String(raw || '').split(';')[0]?.trim();
    if (!first) continue;
    const eq = first.indexOf('=');
    if (eq <= 0) continue;
    const name = first.slice(0, eq).trim();
    const value = first.slice(eq + 1).trim();
    if (!value || value === 'deleted') continue;
    if (onlySessionKeys && name !== '__puus' && name !== '__pus') continue;
    if (indexByName.has(name)) {
      pairs[indexByName.get(name)][1] = value;
    } else {
      indexByName.set(name, pairs.length);
      pairs.push([name, value]);
    }
  }
  return pairs.map(([k, v]) => `${k}=${v}`).join('; ');
}

export function buildOssObjectUrl(uploadUrl, bucket, objKey) {
  const raw = String(uploadUrl || '').trim().replace(/\/+$/, '');
  if (!raw) throw new Error('夸克预上传未返回 upload_url');
  const keyClean = String(objKey || '').replace(/^\/+/, '');
  let parsed;
  try {
    parsed = new URL(raw.includes('://') ? raw : `https://${raw}`);
  } catch {
    throw new Error(`无法解析夸克 upload_url: ${raw}`);
  }
  // 本地 mock 服务器直接使用原 host + port
  if (parsed.hostname === '127.0.0.1' || parsed.hostname === 'localhost') {
    const basePath = parsed.pathname.replace(/\/+$/, '');
    return `${parsed.origin}${basePath}/${keyClean}`;
  }
  const hostPrefix = bucket && !parsed.hostname.startsWith(`${bucket}.`) ? `${bucket}.` : '';
  return `https://${hostPrefix}${parsed.host}/${keyClean}`;
}

export function buildCompleteMultipartXml(etags) {
  const lines = ['<?xml version="1.0" encoding="UTF-8"?>', '<CompleteMultipartUpload>'];
  for (let i = 0; i < etags.length; i++) {
    const rawTag = String(etags[i] || '').trim();
    const quoted = rawTag.startsWith('"') && rawTag.endsWith('"') ? rawTag : `"${rawTag.replace(/^"+|"+$/g, '')}"`;
    lines.push('<Part>', `<PartNumber>${i + 1}</PartNumber>`, `<ETag>${quoted}</ETag>`, '</Part>');
  }
  lines.push('</CompleteMultipartUpload>');
  return lines.join('\n');
}

export async function computeFileHashes(filePath) {
  return new Promise((resolve, reject) => {
    const md5 = crypto.createHash('md5');
    const sha1 = crypto.createHash('sha1');
    const sha256 = crypto.createHash('sha256');
    let size = 0;
    const stream = fs.createReadStream(filePath, { highWaterMark: 1024 * 1024 });
    stream.on('data', (chunk) => {
      size += chunk.length;
      md5.update(chunk);
      sha1.update(chunk);
      sha256.update(chunk);
    });
    stream.on('error', reject);
    stream.on('end', () => {
      resolve({
        size,
        md5: md5.digest('hex'),
        sha1: sha1.digest('hex'),
        sha256: sha256.digest('hex'),
      });
    });
  });
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function unescapeHtmlEntities(str) {
  return String(str || '')
    .replace(/&amp;/g, '&')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'");
}

function isAuthError(status, code, message) {
  if (status === 401 || status === 403 || status === 412) return true;
  if (code === 31001 || code === 31002 || code === 40100) return true;
  return /require\s*login|auth\s*expired|not\s*login|未登录|登录.*过期|Cookie/i.test(String(message || ''));
}

function canOpenBrowser() {
  if (process.platform === 'win32' || process.platform === 'darwin') return true;
  return Boolean(process.env.DISPLAY || process.env.WAYLAND_DISPLAY);
}

function openFileInBrowser(filePath) {
  try {
    if (process.platform === 'win32') {
      const child = spawn('cmd', ['/c', 'start', '', filePath], { detached: true, stdio: 'ignore', windowsHide: true });
      child.unref();
      return true;
    }
    const opener = process.platform === 'darwin' ? 'open' : 'xdg-open';
    const child = spawn(opener, [filePath], { detached: true, stdio: 'ignore' });
    child.unref();
    return true;
  } catch {
    return false;
  }
}

function writeQrHtmlPreview(qrSvg, qrUrl) {
  const htmlPath = path.join(os.tmpdir(), `ak-quark-qr-${process.pid}-${Date.now()}.html`);
  const html = `<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<title>夸克网盘扫码登录 - Arknights Live</title>
<style>
  body { margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center;
         background: #0f172a; color: #e2e8f0; font-family: "Segoe UI", "Microsoft YaHei", sans-serif; }
  .card { background: #1e293b; border: 1px solid #334155; border-radius: 16px; padding: 28px 32px;
          text-align: center; box-shadow: 0 20px 50px rgba(0,0,0,.45); max-width: 380px; }
  h1 { font-size: 18px; margin: 0 0 8px; color: #f8fafc; }
  p { font-size: 13px; color: #94a3b8; margin: 0 0 18px; line-height: 1.6; }
  .qr { background: #fff; padding: 12px; border-radius: 12px; display: inline-block; }
  .qr svg { display: block; width: 260px; height: 260px; }
  .tip { margin-top: 16px; font-size: 12px; color: #64748b; }
</style>
</head>
<body>
  <div class="card">
    <h1>夸克网盘扫码授权</h1>
    <p>打开手机 <strong>夸克 App</strong> → 扫一扫 → 点击确认登录<br>确认后终端会自动保存 Cookie，关闭本页即可</p>
    <div class="qr">${qrSvg}</div>
    <div class="tip">仅本地临时生成，登录完成或超时后自动销毁</div>
  </div>
</body>
</html>`;
  fs.writeFileSync(htmlPath, html, { encoding: 'utf8', mode: 0o600 });
  if (process.platform !== 'win32') {
    try { fs.chmodSync(htmlPath, 0o600); } catch { /* ignore */ }
  }
  return htmlPath;
}

// ── 夸克二维码扫码登录 ───────────────────────────────────────────────────────

export function buildQuarkScanUrl(token, scanPage = DEFAULT_SCAN_PAGE) {
  const u = new URL(scanPage);
  u.searchParams.set('token', token);
  u.searchParams.set('client_id', QR_CLIENT_ID);
  u.searchParams.set('sch', QR_CHANNEL);
  u.searchParams.set('sve', QR_APP_VER);
  u.searchParams.set('ssb', 'weblogin');
  u.searchParams.set('uc_param_str', '');
  u.searchParams.set('uc_biz_str', 'S:custom|OPT:SAREA@0|OPT:IMMERSIVE@1|OPT:BACK_BTN_STYLE@0');
  return u.toString();
}

export async function loginQuarkByQr(opts = {}) {
  const uopBase = String(opts.uopBase || process.env.QUARK_UOP_BASE || DEFAULT_UOP_BASE).replace(/\/+$/, '');
  const panBase = String(opts.panBase || process.env.QUARK_PAN_BASE || DEFAULT_PAN_BASE).replace(/\/+$/, '');
  const apiBase = String(opts.apiBase || process.env.QUARK_API_BASE || DEFAULT_API_BASE).replace(/\/+$/, '');
  const pollIntervalMs = Number(opts.pollIntervalMs) > 0 ? Number(opts.pollIntervalMs) : 2000;
  const timeoutMs = Number(opts.timeoutMs) > 0 ? Number(opts.timeoutMs) : 180_000;
  const openBrowser = opts.openBrowser ?? canOpenBrowser();
  const log = typeof opts.log === 'function' ? opts.log : console.log;

  const requestId = crypto.randomUUID();
  const sys = process.platform === 'darwin' ? 'darwin' : 'win32';
  const makeUopParams = (extra = {}) => {
    const p = new URLSearchParams({
      pr: 'ucpro',
      fr: 'pc',
      sys,
      client_id: QR_CLIENT_ID,
      v: QR_CLIENT_VER,
      request_id: requestId,
      uc_param_str: 'utprfr',
    });
    for (const [k, v] of Object.entries(extra)) p.set(k, String(v));
    return p;
  };

  let jarCookie = '';
  const fetchWithJar = async (urlStr, extraHeaders = {}) => {
    const headers = {
      Accept: 'application/json, text/plain, */*',
      'User-Agent': DEFAULT_UA,
      Referer: DEFAULT_REFERER,
      ...extraHeaders,
    };
    if (jarCookie) headers.Cookie = jarCookie;
    const res = await fetch(urlStr, { method: 'GET', headers, signal: AbortSignal.timeout(30_000) });
    const setCookies = typeof res.headers.getSetCookie === 'function' ? res.headers.getSetCookie() : [];
    if (setCookies.length > 0) {
      jarCookie = mergeCookieHeader(jarCookie, setCookies, { onlySessionKeys: false });
    }
    const text = await res.text();
    let json = null;
    try { json = text ? JSON.parse(text) : null; } catch { /* ignore */ }
    return { res, text, json };
  };

  // 1) 申请扫码 token
  const tokenRes = await fetchWithJar(`${uopBase}/getTokenForQrcodeLogin?${makeUopParams().toString()}`);
  const token = tokenRes.json?.data?.members?.token;
  if (tokenRes.json?.status !== 2000000 || !token) {
    throw new Error(
      `获取夸克扫码 token 失败 [http=${tokenRes.res.status}, status=${tokenRes.json?.status}]: ${tokenRes.json?.message || tokenRes.text.slice(0, 200)}`,
    );
  }

  // 2) 渲染二维码（终端 + 可选本地浏览器矢量预览）
  const qrUrl = buildQuarkScanUrl(token);
  const qr = encodeQr(qrUrl);
  const qrAscii = renderQrTerminal(qr);
  let htmlPath = null;
  try {
    log('\n=== 夸克网盘一键扫码登录 ===');
    log(qrAscii);
    log('请打开手机「夸克 App」→ 扫一扫 → 点击确认登录（3 分钟内有效）');
    if (openBrowser) {
      htmlPath = writeQrHtmlPreview(renderQrSvg(qr), qrUrl);
      if (openFileInBrowser(htmlPath)) {
        log(`已在浏览器打开高清二维码页面（如终端扫描不便可直接扫浏览器窗口）`);
      }
    }

    // 3) 轮询扫码结果
    const deadline = Date.now() + timeoutMs;
    let serviceTicket = '';
    let lastStatus = 0;
    while (Date.now() < deadline) {
      const pollRes = await fetchWithJar(
        `${uopBase}/getServiceTicketByQrcodeToken?${makeUopParams({ token }).toString()}`,
      );
      const st = Number(pollRes.json?.status);
      if (st === 2000000) {
        serviceTicket = String(pollRes.json?.data?.members?.service_ticket || '');
        if (!serviceTicket) throw new Error('扫码确认成功，但未返回 service_ticket');
        log('[OK] 手机端已确认登录，正在兑换网盘会话 Cookie...');
        break;
      }
      if (st === 50004002) {
        throw new Error('登录二维码已过期，请重新运行 npm run quark:login');
      }
      if (st === 50004003 && lastStatus !== st) {
        log('  已扫码，请在手机端点击「确认登录」...');
      }
      lastStatus = st;
      await sleep(pollIntervalMs);
    }
    if (!serviceTicket) {
      throw new Error('扫码登录超时（3 分钟未确认），请重试');
    }

    // 4) 使用 service_ticket 兑换 pan.quark.cn 会话 Cookie
    await fetchWithJar(`${panBase}/account/info?st=${encodeURIComponent(serviceTicket)}&lw=scan`);
    if (!jarCookie.includes('__pus=')) {
      await fetchWithJar(
        `${panBase}/desktop/account/login?st=${encodeURIComponent(serviceTicket)}&fr=pc&pr=ucpro&sys=${sys}`,
      );
    }
    if (!jarCookie) {
      throw new Error('兑换夸克登录态失败：服务端未返回任何会话 Cookie');
    }

    // 5) 调用 drive-pc /config + /member 验证登录有效并补全 __puus
    const client = new QuarkClient({
      cookie: jarCookie,
      apiBase,
      finishDelayMs: 0,
      log,
    });
    const auth = await client.checkAuth();
    return {
      cookie: client.cookie,
      auth,
      qrUrl,
    };
  } finally {
    if (htmlPath) {
      try { fs.rmSync(htmlPath, { force: true }); } catch { /* ignore */ }
    }
  }
}

// 目录通常只返回 MD5。所有已提供的摘要都必须匹配，不能仅凭体积判断同版同源。
function remoteHashes(file) {
  const hashes = [];
  for (const key of ['md5', 'sha1', 'sha256', 'file_md5', 'file_sha1', 'file_sha256', 'hash']) {
    if (file?.[key] == null || file[key] === '') continue;
    const value = String(file[key]).trim().toLowerCase();
    const algo = key === 'hash' ? ({ 32: 'md5', 40: 'sha1', 64: 'sha256' })[value.length] : key.replace('file_', '');
    hashes.push([algo, value]);
  }
  return hashes;
}

function findRemote(list, item) {
  // 兼容旧版英文文件名。两份副本同时存在会使分享页产生歧义，禁止自动删改。
  const friendly = formatFriendlyQuarkFileName(item.rawName);
  const matches = list.filter(f => f.name === item.rawName || f.name === friendly);
  if (matches.length > 1 || matches[0]?.isDir) throw new Error(`夸克目标文件重名冲突：${item.rawName}`);
  return matches[0];
}

async function verifyRemote(client, remote, item) {
  if (!remote.fid) throw new Error(`夸克文件标识缺失：${item.rawName}`);
  if (remote.size !== item.hashes.size) throw new Error(`夸克文件体积不一致：${item.rawName}`);
  let hashes = remote.hashes;
  if (!hashes.length) {
    const { data } = await client.apiRequest('/file/info', { query: { fid: remote.fid } });
    if (!data || String(data.fid) !== remote.fid || (data.size != null && Number(data.size) !== remote.size)) {
      throw new Error(`夸克文件详情无法核实：${item.rawName}`);
    }
    hashes = remoteHashes(data);
  }
  if (!hashes.length) throw new Error(`夸克未提供文件摘要，无法对账：${item.rawName}`);
  for (const [algo, value] of hashes) {
    if (!algo || value !== item.hashes[algo]) throw new Error(`夸克文件摘要不一致：${item.rawName} (${algo || 'hash'})`);
  }
}

// ── 夸克客户端 ───────────────────────────────────────────────────────────────

export class QuarkClient {
  constructor(opts = {}) {
    this.cookie = String(opts.cookie || '').trim();
    if (!this.cookie) {
      throw new Error('缺少 QUARK_COOKIE，请运行 npm run quark:login 扫码登录，或在 .env.release 中配置 Cookie');
    }
    this.fetchFn = opts.fetchFn ?? fetch;
    this.apiBase = String(opts.apiBase || DEFAULT_API_BASE).replace(/\/+$/, '');
    this.referer = String(opts.referer || DEFAULT_REFERER);
    this.userAgent = String(opts.userAgent || DEFAULT_UA);
    this.timeoutMs = Number(opts.timeoutMs) > 0 ? Number(opts.timeoutMs) : DEFAULT_TIMEOUT_MS;
    this.retries = Number(opts.retries) >= 0 ? Number(opts.retries) : DEFAULT_UPLOAD_RETRIES;
    this.finishDelayMs = Number.isFinite(opts.finishDelayMs) ? opts.finishDelayMs : 800;
    this.log = typeof opts.log === 'function' ? opts.log : () => {};
    this.onCookieRotated = typeof opts.onCookieRotated === 'function' ? opts.onCookieRotated : null;
    this.cookieRotated = false;
  }

  async apiRequest(pathname, { method = 'GET', query = null, body = null } = {}) {
    const url = new URL(`${this.apiBase}${pathname}`);
    url.searchParams.set('pr', 'ucpro');
    url.searchParams.set('fr', 'pc');
    url.searchParams.set('uc_param_str', '');
    if (query) {
      for (const [k, v] of Object.entries(query)) {
        if (v !== undefined && v !== null) url.searchParams.set(k, String(v));
      }
    }

    const headers = {
      Cookie: this.cookie,
      Accept: 'application/json, text/plain, */*',
      Referer: this.referer,
      Origin: 'https://pan.quark.cn',
      'User-Agent': this.userAgent,
    };
    let reqBody;
    if (body !== null && body !== undefined) {
      headers['Content-Type'] = 'application/json';
      reqBody = JSON.stringify(body);
    }

    const res = await this.fetchFn(url.href, {
      redirect: 'error',
      method,
      headers,
      body: reqBody,
      signal: AbortSignal.timeout(this.timeoutMs),
    });

    const rawText = await res.text();
    let json = null;
    try {
      json = rawText ? JSON.parse(rawText) : null;
    } catch {
      /* non-JSON response */
    }

    const bizStatus = Number(json?.status ?? res.status);
    const bizCode = Number(json?.code ?? 0);
    const bizMsg = json?.message || rawText.slice(0, 240) || res.statusText;

    const missingConfig = pathname === '/config' && (!json?.data || typeof json.data !== 'object');
    if (!res.ok || !json || typeof json !== 'object' || missingConfig || !Number.isFinite(bizStatus) ||
        bizStatus >= 400 || bizCode !== 0) {
      const hint = isAuthError(res.status, bizCode, bizMsg)
        ? '（夸克 Cookie 可能已过期或触发风控：请运行 npm run quark:login 重新扫码授权；如在 GitHub Actions 触发海外 IP 风控，请在本地或 Linux 主机执行 npm run publish:quark 补传）'
        : '';
      // 服务端正文可能含回显的 Cookie、签名或临时链接，自动发布日志只保留错误类别。
      const conflict = /同名冲突|already\s*exist/i.test(bizMsg) ? '同名冲突' : '';
      const err = new Error(`夸克 API ${method} ${pathname} 失败 [http=${res.status}, status=${bizStatus}, code=${bizCode}] ${conflict}${hint}`);
      err.httpStatus = res.status;
      err.bizCode = bizCode;
      err.isAuth = isAuthError(res.status, bizCode, bizMsg);
      throw err;
    }
    const setCookies = typeof res.headers.getSetCookie === 'function' ? res.headers.getSetCookie() : [];
    if (setCookies.length > 0) {
      const nextCookie = mergeCookieHeader(this.cookie, setCookies);
      if (nextCookie !== this.cookie) {
        this.cookie = nextCookie;
        this.cookieRotated = true;
        this.onCookieRotated?.(nextCookie);
      }
    }

    return json;
  }

  async checkAuth({ requireMember = false } = {}) {
    await this.apiRequest('/config', { method: 'GET' });
    let member = null;
    try {
      const m = await this.apiRequest('/member', {
        method: 'GET',
        query: { fetch_subscribe: 'false', _ch: 'home', fetch_identity: 'false' },
      });
      member = m?.data || null;
      if (requireMember && (!member || typeof member !== 'object')) throw new Error('夸克未返回账户信息');
    } catch (err) {
      if (requireMember || err?.isAuth) throw err;
      /* /member 为附加展示信息，失败不影响主流程 */
    }
    return {
      ok: true,
      memberType: member?.member_type || null,
      totalCapacity: typeof member?.total_capacity === 'number' ? member.total_capacity : null,
      useCapacity: typeof member?.use_capacity === 'number' ? member.use_capacity : null,
    };
  }

  async listDir(pdirFid = '0') {
    const items = [];
    let page = 1;
    const size = 100;
    while (true) {
      const resp = await this.apiRequest('/file/sort', {
        method: 'GET',
        query: {
          pdir_fid: String(pdirFid),
          _page: page,
          _size: size,
          _fetch_total: 1,
          fetch_all_file: 1,
          fetch_risk_file_name: 1,
          _sort: 'file_type:asc,file_name:asc',
        },
      });
      const list = resp?.data?.list;
      if (!Array.isArray(list)) throw new Error('夸克目录响应缺少文件列表');
      for (const f of list) {
        items.push({
          fid: String(f.fid ?? ''),
          name: unescapeHtmlEntities(f.file_name),
          size: f.size == null ? NaN : Number(f.size),
          hashes: remoteHashes(f),
          isDir: !f.file,
          updatedAt: Number(f.updated_at) || 0,
        });
      }
      const total = Number(resp?.metadata?._total ?? items.length);
      if (!Number.isSafeInteger(total) || total < 0) throw new Error('夸克目录总数异常');
      if (items.length >= total) break;
      if (!list.length) throw new Error('夸克目录分页不完整');
      page += 1;
    }
    return items;
  }

  async createDir(pdirFid, dirName) {
    try {
      const resp = await this.apiRequest('/file', {
        method: 'POST',
        body: {
          dir_init_lock: false,
          dir_path: '',
          file_name: dirName,
          pdir_fid: String(pdirFid),
        },
      });
      if (resp?.data?.fid) return String(resp.data.fid);
    } catch (err) {
      if (!/同名冲突|already\s*exist/i.test(String(err.message || ''))) {
        throw err;
      }
    }
    if (this.finishDelayMs > 0) await sleep(Math.min(this.finishDelayMs, 500));
    const list = await this.listDir(pdirFid);
    const found = list.find((it) => it.isDir && it.name === dirName);
    if (!found) throw new Error(`创建夸克目录 "${dirName}" 后未能查到对应 fid`);
    return found.fid;
  }

  async ensureDirPath(remotePath) {
    const segments = splitQuarkPath(remotePath);
    let curFid = '0';
    for (const seg of segments) {
      const list = await this.listDir(curFid);
      const hit = list.find((it) => it.isDir && it.name === seg);
      if (hit) {
        curFid = hit.fid;
      } else {
        this.log(`  [mkdir] 创建目录: ${seg}`);
        curFid = await this.createDir(curFid, seg);
      }
    }
    return curFid;
  }

  async deleteFiles(fids) {
    if (!Array.isArray(fids) || fids.length === 0) return;
    await this.apiRequest('/file/delete', {
      method: 'POST',
      body: {
        action_type: 1,
        exclude_fids: [],
        filelist: fids.map((id) => String(id)),
      },
    });
  }

  async renameFile(fid, fileName) {
    await this.apiRequest('/file/rename', {
      method: 'POST',
      body: {
        fid: String(fid),
        file_name: String(fileName),
      },
    });
  }

  async requestUploadAuth(preData, authMeta) {
    const resp = await this.apiRequest('/file/upload/auth', {
      method: 'POST',
      body: {
        auth_info: preData.auth_info,
        auth_meta: authMeta,
        task_id: preData.task_id,
      },
    });
    const authKey = resp?.data?.auth_key;
    if (!authKey) throw new Error('夸克 /file/upload/auth 未返回 auth_key');
    return String(authKey);
  }

  async uploadPartWithRetry(preData, mimeType, partNumber, partBuf) {
    const ossBaseUrl = buildOssObjectUrl(preData.upload_url, preData.bucket, preData.obj_key);
    let lastErr = null;
    for (let attempt = 0; attempt <= this.retries; attempt++) {
      try {
        const timeStr = new Date().toUTCString();
        const authMeta = [
          'PUT',
          '',
          mimeType,
          timeStr,
          `x-oss-date:${timeStr}`,
          `x-oss-user-agent:${OSS_USER_AGENT}`,
          `/${preData.bucket}/${preData.obj_key}?partNumber=${partNumber}&uploadId=${preData.upload_id}`,
        ].join('\n');

        const authKey = await this.requestUploadAuth(preData, authMeta);
        const putUrl = new URL(ossBaseUrl);
        putUrl.searchParams.set('partNumber', String(partNumber));
        putUrl.searchParams.set('uploadId', String(preData.upload_id));

        const res = await this.fetchFn(putUrl.href, {
          method: 'PUT',
          headers: {
            Authorization: authKey,
            'Content-Type': mimeType,
            Referer: this.referer,
            'x-oss-date': timeStr,
            'x-oss-user-agent': OSS_USER_AGENT,
          },
          body: partBuf,
          signal: AbortSignal.timeout(Math.max(this.timeoutMs, 120_000)),
        });
        if (!res.ok) {
          throw new Error(`OSS 分片 #${partNumber} PUT 失败 [http=${res.status}]`);
        }
        const etag = res.headers.get('etag') || res.headers.get('ETag');
        if (!etag) throw new Error(`OSS 分片 #${partNumber} 未返回 ETag`);
        return etag;
      } catch (err) {
        lastErr = err;
        if (err?.isAuth || attempt >= this.retries) break;
        await sleep(500 * Math.pow(2, attempt));
      }
    }
    throw lastErr;
  }

  async commitMultipart(preData, etags) {
    const xml = buildCompleteMultipartXml(etags);
    const xmlBuf = Buffer.from(xml, 'utf8');
    const contentMd5 = crypto.createHash('md5').update(xmlBuf).digest('base64');
    const callbackJson = JSON.stringify(preData.callback || {});
    const callbackB64 = Buffer.from(callbackJson, 'utf8').toString('base64');
    const timeStr = new Date().toUTCString();
    const authMeta = [
      'POST',
      contentMd5,
      'application/xml',
      timeStr,
      `x-oss-callback:${callbackB64}`,
      `x-oss-date:${timeStr}`,
      `x-oss-user-agent:${OSS_USER_AGENT}`,
      `/${preData.bucket}/${preData.obj_key}?uploadId=${preData.upload_id}`,
    ].join('\n');

    const authKey = await this.requestUploadAuth(preData, authMeta);
    const ossBaseUrl = buildOssObjectUrl(preData.upload_url, preData.bucket, preData.obj_key);
    const postUrl = new URL(ossBaseUrl);
    postUrl.searchParams.set('uploadId', String(preData.upload_id));

    const res = await this.fetchFn(postUrl.href, {
      method: 'POST',
      headers: {
        Authorization: authKey,
        'Content-MD5': contentMd5,
        'Content-Type': 'application/xml',
        Referer: this.referer,
        'x-oss-callback': callbackB64,
        'x-oss-date': timeStr,
        'x-oss-user-agent': OSS_USER_AGENT,
      },
      body: xmlBuf,
      signal: AbortSignal.timeout(this.timeoutMs),
    });
    if (!res.ok) {
      throw new Error(`OSS CompleteMultipartUpload 失败 [http=${res.status}]`);
    }
  }

  async uploadFile(localPath, pdirFid, opts = {}) {
    const resolved = path.resolve(localPath);
    if (!fs.existsSync(resolved)) throw new Error(`待上传文件不存在: ${resolved}`);
    const fileName = opts.remoteName || path.basename(resolved);
    const mimeType = guessMimeType(fileName);
    const { size, md5, sha1, sha256 } = opts.hashes ?? await computeFileHashes(resolved);
    const nowMs = Date.now();

    const preResp = await this.apiRequest('/file/upload/pre', {
      method: 'POST',
      body: {
        ccp_hash_update: true,
        dir_name: '',
        file_name: fileName,
        format_type: mimeType,
        l_created_at: nowMs,
        l_updated_at: nowMs,
        pdir_fid: String(pdirFid),
        size,
      },
    });

    const preData = preResp?.data || {};
    if (preData.finish) {
      return { fileName, size, sha256, mode: 'rapid-pre', parts: 0, fid: preData.fid || null };
    }

    if (!preData.task_id) {
      throw new Error(`夸克 /file/upload/pre 未返回 task_id（${fileName}）`);
    }

    const hashResp = await this.apiRequest('/file/update/hash', {
      method: 'POST',
      body: {
        md5,
        sha1,
        task_id: preData.task_id,
      },
    });
    if (hashResp?.data?.finish) {
      return { fileName, size, sha256, mode: 'rapid-hash', parts: 0, fid: hashResp?.data?.fid || preData.fid || null };
    }

    const partSize = Math.max(1024, Number(preResp?.metadata?.part_size) || DEFAULT_PART_SIZE);
    const totalParts = Math.max(1, Math.ceil(size / partSize));
    const etags = [];

    const fh = await fs.promises.open(resolved, 'r');
    try {
      for (let i = 0; i < totalParts; i++) {
        const offset = i * partSize;
        const len = Math.max(0, Math.min(partSize, size - offset));
        const buf = Buffer.allocUnsafe(len);
        if (len > 0) {
          let readTotal = 0;
          while (readTotal < len) {
            const { bytesRead } = await fh.read(buf, readTotal, len - readTotal, offset + readTotal);
            if (bytesRead <= 0) break;
            readTotal += bytesRead;
          }
          if (readTotal !== len) {
            throw new Error(`读取文件分片失败（期望 ${len} 字节，实际 ${readTotal} 字节）`);
          }
        }
        const etag = await this.uploadPartWithRetry(preData, mimeType, i + 1, buf);
        etags.push(etag);
        if (totalParts > 1) {
          const pct = Math.round(((i + 1) / totalParts) * 100);
          this.log(`    分片 ${i + 1}/${totalParts} (${pct}%)`);
        }
      }
    } finally {
      await fh.close();
    }

    await this.commitMultipart(preData, etags);
    await this.apiRequest('/file/upload/finish', {
      method: 'POST',
      body: {
        obj_key: preData.obj_key,
        task_id: preData.task_id,
      },
    });
    if (this.finishDelayMs > 0) await sleep(this.finishDelayMs);

    return { fileName, size, sha256, mode: 'multipart', parts: totalParts, fid: preData.fid || null };
  }

  async createShareLink(fidList, title, { passcode = '' } = {}) {
    const shareResp = await this.apiRequest('/share', {
      method: 'POST',
      body: {
        fid_list: fidList.map((id) => String(id)),
        title: String(title || 'Arknights Live'),
        url_type: passcode ? 2 : 1,
        passcode: passcode || undefined,
        expired_type: 1, // 1 = 永久有效
      },
    });
    const taskId = shareResp?.data?.task_id;
    let shareId = shareResp?.data?.share_id || null;
    if (!shareId && taskId) {
      for (let i = 0; i < 20; i++) {
        const taskResp = await this.apiRequest('/task', {
          method: 'GET',
          query: { task_id: taskId, retry_index: i },
        });
        const status = Number(taskResp?.data?.status);
        if (status === 2) {
          shareId = taskResp?.data?.share_id || null;
          break;
        }
        await sleep(500);
      }
    }
    if (!shareId) throw new Error('生成夸克分享链接超时，未获取到 share_id');
    const pwdResp = await this.apiRequest('/share/password', {
      method: 'POST',
      body: { share_id: shareId },
    });
    return {
      shareId,
      shareUrl: pwdResp?.data?.share_url || '',
      passcode: pwdResp?.data?.passcode || '',
      title: pwdResp?.data?.title || title,
    };
  }
}

// ── 发版产物收集 ─────────────────────────────────────────────────────────────

export function readProjectVersion(projectRoot = PROJECT_ROOT) {
  const pkgPath = path.join(projectRoot, 'package.json');
  const pkg = JSON.parse(fs.readFileSync(pkgPath, 'utf8'));
  return String(pkg.version || '').trim();
}

export function collectFilesFromDir(dirPath) {
  const resolved = path.resolve(dirPath);
  if (!fs.existsSync(resolved)) throw new Error(`产物目录不存在: ${resolved}`);
  const entries = fs.readdirSync(resolved, { withFileTypes: true });
  const picked = [];
  for (const e of entries) {
    if (!e.isFile()) continue;
    if (RELEASE_FILE_PATTERNS.some((re) => re.test(e.name))) {
      picked.push(path.join(resolved, e.name));
    }
  }
  picked.sort((a, b) => path.basename(a).localeCompare(path.basename(b)));
  return picked;
}

export function collectDefaultReleaseFiles(projectRoot, version) {
  const releaseDir = path.join(projectRoot, 'release');
  const uploadDir = path.join(releaseDir, 'upload');
  if (fs.existsSync(uploadDir)) {
    const fromUpload = collectFilesFromDir(uploadDir);
    if (fromUpload.length > 0) return { files: fromUpload, tempDir: null };
  }
  const candidates = [
    path.join(releaseDir, `arknights-live-${version}-win-x64.zip`),
    path.join(releaseDir, `arknights-live-${version}-patch-win-x64.zip`),
    path.join(releaseDir, `arknights-live-${version}-win-x64-setup.exe`),
    path.join(releaseDir, 'SHA256SUMS.txt'),
  ].filter((p) => fs.existsSync(p));
  return { files: candidates, tempDir: null };
}

function downloadGithubReleaseAssets(tag, projectRoot) {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), `ak-quark-${tag.replace(/[^a-zA-Z0-9._-]/g, '_')}-`));
  const patterns = ['*-win-x64.zip', '*-patch-win-x64.zip', '*-win-x64-setup.exe', 'SHA256SUMS.txt'];
  const args = ['release', 'download', tag, '--dir', tmpDir, '--clobber'];
  for (const p of patterns) args.push('--pattern', p);
  const res = spawnSync('gh', args, { cwd: projectRoot, encoding: 'utf8', stdio: 'inherit' });
  if (res.status !== 0) {
    fs.rmSync(tmpDir, { recursive: true, force: true });
    throw new Error(`从 GitHub Release ${tag} 下载产物失败（exit=${res.status}），请确认已登录 gh CLI 且 tag 存在`);
  }
  return { files: collectFilesFromDir(tmpDir), tempDir: tmpDir };
}

// ── 主流程编排 ───────────────────────────────────────────────────────────────

export async function publishToQuark(opts = {}) {
  const projectRoot = opts.projectRoot || PROJECT_ROOT;
  const envFilePath = opts.envFilePath || path.join(projectRoot, '.env.release');
  const examplePath = path.join(projectRoot, '.env.release.example');
  const env = opts.env || loadReleaseEnv(projectRoot);
  const dry = Boolean(opts.dry);
  const loginOnly = Boolean(opts.login);
  const checkAuthOnly = Boolean(opts.checkAuth);
  const syncGh = Boolean(opts.syncGh);
  const saveEnv = opts.saveEnv ?? true;
  const flat = Boolean(opts.flat);
  const skipExisting = Boolean(opts.skipExisting);
  const verify = opts.verify === true;
  const hasExplicitFiles = Array.isArray(opts.files) && opts.files.length > 0;
  if (verify && (!hasExplicitFiles || flat || loginOnly || checkAuthOnly)) {
    throw new Error('夸克官方包对账需要明确的文件清单和版本目录');
  }
  const friendlyNames = opts.friendlyNames ?? false;
  const updateGuide = opts.updateGuide ?? (!flat && !hasExplicitFiles);
  const createShare = opts.createShare ?? /^(1|true|yes)$/i.test(String(env.QUARK_CREATE_SHARE || ''));
  const log = typeof opts.log === 'function' ? opts.log : console.log;

  let expectedCookie = verify ? String(opts.cookie || env.QUARK_COOKIE || '').trim() : undefined;
  const persistCookieIfNeeded = (newCookie, forceCreate = false) => {
    if (!saveEnv) return false;
    if (!forceCreate && !fs.existsSync(envFilePath)) return false;
    if (!upsertEnvFileKey(envFilePath, 'QUARK_COOKIE', newCookie, { examplePath, expectedValue: expectedCookie })) {
      log('[cookie] 本地凭证不同，已跳过回写');
      return false;
    }
    if (verify) expectedCookie = newCookie;
    return true;
  };

  if (loginOnly) {
    const loginRes = await loginQuarkByQr({
      uopBase: opts.uopBase || env.QUARK_UOP_BASE,
      panBase: opts.panBase || env.QUARK_PAN_BASE,
      apiBase: opts.apiBase || env.QUARK_API_BASE,
      pollIntervalMs: opts.pollIntervalMs,
      timeoutMs: opts.timeoutMs,
      openBrowser: opts.noBrowser ? false : opts.openBrowser,
      log,
    });
    const saved = persistCookieIfNeeded(loginRes.cookie, true);
    const capText =
      loginRes.auth?.totalCapacity && loginRes.auth?.useCapacity != null
        ? `（已用 ${(loginRes.auth.useCapacity / 1024 ** 3).toFixed(2)} GB / ${(loginRes.auth.totalCapacity / 1024 ** 3).toFixed(0)} GB）`
        : '';
    log(`[OK] 夸克扫码登录成功${loginRes.auth?.memberType ? ` [${loginRes.auth.memberType}]` : ''}${capText}`);
    if (saved) log(`[OK] 已安全写入 QUARK_COOKIE 到 ${path.relative(projectRoot, envFilePath) || envFilePath}`);
    if (syncGh) {
      syncGithubSecret('QUARK_COOKIE', loginRes.cookie, { projectRoot });
      log('[OK] 已同步更新 GitHub Actions Secret: QUARK_COOKIE');
    }
    return { mode: 'login', auth: loginRes.auth, saved, syncedGh: syncGh };
  }

  const version = String(
    opts.version || (opts.tag ? String(opts.tag).replace(/^v/i, '') : '') || readProjectVersion(projectRoot),
  ).trim();
  if (verify && !/^\d+\.\d+\.\d+(?:-[a-zA-Z0-9.-]+)?$/.test(version)) throw new Error('夸克官方包版本号无效');
  const baseTargetDir = normalizeQuarkPath(opts.targetDir || env.QUARK_TARGET_DIR || '/Arknights-Live');
  const remoteDir = flat ? baseTargetDir : normalizeQuarkPath(`${baseTargetDir}/v${version}`);
  const permanentShareUrl = String(opts.shareUrl || env.QUARK_SHARE_URL || '').trim();

  const onCookieRotated = (nextCookie) => {
    if (persistCookieIfNeeded(nextCookie, false)) {
      log('[cookie] 检测到夸克会话轮换，已自动回写最新 __puus 到 .env.release');
    }
  };

  if (checkAuthOnly) {
    const client = new QuarkClient({
      fetchFn: opts.fetchFn,
      cookie: opts.cookie || env.QUARK_COOKIE,
      apiBase: opts.apiBase || env.QUARK_API_BASE,
      finishDelayMs: opts.finishDelayMs,
      onCookieRotated,
      log,
    });
    const info = await client.checkAuth();
    const capText =
      info.totalCapacity && info.useCapacity != null
        ? `（已用 ${(info.useCapacity / 1024 ** 3).toFixed(2)} GB / ${(info.totalCapacity / 1024 ** 3).toFixed(0)} GB）`
        : '';
    log(`[OK] 夸克网盘 Cookie 校验通过${info.memberType ? ` [${info.memberType}]` : ''}${capText}`);
    if (syncGh) {
      syncGithubSecret('QUARK_COOKIE', client.cookie, { projectRoot });
      log('[OK] 已同步更新 GitHub Actions Secret: QUARK_COOKIE');
    }
    return { mode: 'check-auth', auth: info, cookieRotated: client.cookieRotated };
  }

  let files = [];
  let tempDir = null;
  try {
    if (Array.isArray(opts.files) && opts.files.length > 0) {
      files = opts.files.map((f) => path.resolve(f));
      for (const f of files) {
        if (!fs.existsSync(f)) throw new Error(`指定文件不存在: ${f}`);
      }
    } else if (opts.dir) {
      files = collectFilesFromDir(opts.dir);
    } else if (opts.tag) {
      if (dry) {
        log(`[DRY] 将通过 gh release download ${opts.tag} 拉取发版产物并上传至 ${remoteDir}`);
        return { mode: 'dry', remoteDir, version, files: [], permanentShareUrl };
      }
      const dl = downloadGithubReleaseAssets(opts.tag, projectRoot);
      files = dl.files;
      tempDir = dl.tempDir;
    } else {
      const def = collectDefaultReleaseFiles(projectRoot, version);
      files = def.files;
      tempDir = def.tempDir;
    }

    if (files.length === 0) {
      throw new Error(
        `未找到可上传的发版产物（版本 v${version}）。可传 --dir release/upload、--tag v${version} 或 --files <文件>`,
      );
    }

    const plan = files.map((f) => {
      const rawName = path.basename(f);
      const name = friendlyNames ? formatFriendlyQuarkFileName(rawName) : rawName;
      return {
        localPath: f,
        rawName,
        name,
        size: fs.statSync(f).size,
      };
    });
    if (verify && new Set(plan.map(item => formatFriendlyQuarkFileName(item.rawName))).size !== plan.length) {
      throw new Error('夸克官方包清单存在重名文件');
    }
    const guideFile = updateGuide && version ? buildQuarkGuideFile(version) : null;
    const versionGuideFile = updateGuide && version && !flat ? buildQuarkVersionGuideFile(version) : null;

    log(`=== 夸克网盘推送计划（v${version}）===`);
    log(`  目标目录 : ${remoteDir}`);
    if (permanentShareUrl && !verify) log(`  永久分享 : ${permanentShareUrl}`);
    for (const item of plan) {
      log(`  - ${item.name} (${formatBytes(item.size)})`);
    }
    if (versionGuideFile) {
      log(`  目录指引 : ${remoteDir}/${versionGuideFile.fileName}`);
    }
    if (guideFile) {
      log(`  根目录指引 : ${baseTargetDir}/${guideFile.fileName}`);
    }

    if (dry) {
      log('[DRY] 预览模式完成，未发起任何网络写入请求。');
      return { mode: 'dry', remoteDir, version, files: plan, guideFile, versionGuideFile, permanentShareUrl };
    }

    const client = new QuarkClient({
      fetchFn: opts.fetchFn,
      cookie: opts.cookie || env.QUARK_COOKIE,
      apiBase: verify ? DEFAULT_API_BASE : opts.apiBase || env.QUARK_API_BASE,
      finishDelayMs: opts.finishDelayMs,
      onCookieRotated: verify ? null : onCookieRotated,
      log,
    });

    await client.checkAuth({ requireMember: verify });
    if (verify) {
      // 完整鉴权前的轮换只在内存中使用。通过后保存最终值，后续轮换逐次比较上次落盘值。
      if (client.cookieRotated) onCookieRotated(client.cookie);
      client.onCookieRotated = onCookieRotated;
    }
    const baseFid = await client.ensureDirPath(baseTargetDir);
    const targetFid = remoteDir === baseTargetDir ? baseFid : await client.ensureDirPath(remoteDir);
    const existingList = await client.listDir(targetFid);
    const existingByName = new Map(existingList.filter((it) => !it.isDir).map((it) => [it.name, it]));

    if (verify) {
      // 先核实所有已存在的产物，遇到冲突立即终止；同版本重跑仅补传缺失文件。
      for (const item of plan) {
        item.hashes = await computeFileHashes(item.localPath);
        if (opts.expectedSha256 && opts.expectedSha256[item.rawName] !== item.hashes.sha256) {
          throw new Error(`本地文件与官方归档摘要不一致：${item.rawName}`);
        }
        if (item.hashes.size !== item.size) throw new Error(`本地文件读取时发生变更：${item.rawName}`);
        item.previous = findRemote(existingList, item);
        if (item.previous) await verifyRemote(client, item.previous, item);
      }
    }

    const results = [];
    for (const item of plan) {
      if (item.previous) {
        log(`  [跳过] ${item.previous.name} 已通过摘要与大小校验`);
        results.push({ fileName: item.previous.name, size: item.size, sha256: item.hashes.sha256,
          mode: 'skipped', parts: 0, fid: item.previous.fid });
        continue;
      }
      const prev = existingByName.get(item.name);
      const altName = item.name !== item.rawName ? item.rawName : formatFriendlyQuarkFileName(item.rawName);
      const altPrev = altName !== item.name ? existingByName.get(altName) : null;

      if (prev) {
        if (skipExisting && prev.size === item.size) {
          log(`  [跳过] ${item.name} 已存在且大小一致 (${formatBytes(item.size)})`);
          results.push({ fileName: item.name, size: item.size, mode: 'skipped', parts: 0, fid: prev.fid });
          continue;
        }
        log(`  [覆盖] 删除远端旧文件 ${item.name} (fid=${prev.fid})`);
        await client.deleteFiles([prev.fid]);
      }
      if (altPrev) {
        log(`  [清理] 删除同文件旧命名 ${altPrev.name} (fid=${altPrev.fid})`);
        await client.deleteFiles([altPrev.fid]);
      }

      log(`  [上传] ${item.name} (${formatBytes(item.size)}) ...`);
      const res = await client.uploadFile(item.localPath, targetFid, { remoteName: item.name, hashes: item.hashes });
      log(`  [完成] ${item.name} -> mode=${res.mode}, parts=${res.parts}, sha256=${res.sha256.slice(0, 12)}...`);
      results.push(res);
    }

    // 完整性校验：回查目录确认每个文件存在且字节数一致
    let verifiedList = await client.listDir(targetFid);
    // 秒传完成后目录可能短暂滞后。仅等待缺失项，不对摘要冲突做覆盖重试。
    for (let n = 0; n < 3; n++) {
      const missing = verify
        ? plan.some(item => !findRemote(verifiedList, item))
        : plan.some(item => !verifiedList.some(it => !it.isDir && it.name === item.name));
      if (!missing) break;
      if (client.finishDelayMs > 0) await sleep(client.finishDelayMs * (n + 1));
      verifiedList = await client.listDir(targetFid);
    }
    const verifiedByName = new Map(verifiedList.filter((it) => !it.isDir).map((it) => [it.name, it]));
    for (const item of plan) {
      const remote = verify ? findRemote(verifiedList, item) : verifiedByName.get(item.name);
      if (!remote) {
        throw new Error(`上传后回查失败：远端目录 ${remoteDir} 中未找到 ${item.name}`);
      }
      if (verify) await verifyRemote(client, remote, item);
      else if (remote.size !== item.size) {
        throw new Error(`上传后体积校验不一致：${item.name} 本地=${item.size} vs 远端=${remote.size}`);
      }
    }
    log(`[OK] 已完成 ${results.length} 个文件推送与${verify ? '摘要、体积' : '体积'}回查（${remoteDir}）`);

    let uploadedVersionGuide = null;
    if (versionGuideFile && targetFid !== baseFid) {
      const dirGuides = verifiedList.filter(it => !it.isDir && QUARK_VERSION_GUIDE_FILE_RE.test(it.name));
      const curDirGuide = dirGuides.find(it => it.name === versionGuideFile.fileName);
      const expectedBytes = Buffer.byteLength(versionGuideFile.content);
      if (verify && curDirGuide) {
        if (curDirGuide.size !== expectedBytes) throw new Error('同版夸克目录指引文件体积冲突');
        uploadedVersionGuide = { fileName: curDirGuide.name, mode: 'skipped', fid: curDirGuide.fid };
      } else {
        if (curDirGuide) await client.deleteFiles([curDirGuide.fid]);
        const vGuideTmp = fs.mkdtempSync(path.join(verify ? projectRoot : os.tmpdir(), '.ak-quark-vguide-'));
        try {
          const vGuidePath = path.join(vGuideTmp, versionGuideFile.fileName);
          fs.writeFileSync(vGuidePath, versionGuideFile.content, 'utf8');
          uploadedVersionGuide = await client.uploadFile(vGuidePath, targetFid, { remoteName: versionGuideFile.fileName });
          log(`[OK] 已更新目录指引文件：${remoteDir}/${versionGuideFile.fileName}`);
        } finally {
          fs.rmSync(vGuideTmp, { recursive: true, force: true });
        }
      }
      const staleDirGuides = dirGuides.filter(it => it !== curDirGuide);
      if (staleDirGuides.length) await client.deleteFiles(staleDirGuides.map(it => it.fid));
    }

    let uploadedGuide = null;
    if (guideFile) {
      const rootItems = await client.listDir(baseFid);
      const guides = rootItems.filter(it => !it.isDir && QUARK_GUIDE_FILE_RE.test(it.name));
      const current = guides.find(it => it.name === guideFile.fileName);
      const newer = guides.some(it => {
        const tag = /^【当前最新v(\d+\.\d+\.\d+)】/.exec(it.name)?.[1];
        return tag && tag.localeCompare(version, 'en', { numeric: true }) > 0;
      });
      if (verify && newer) throw new Error('夸克已有更新版本，拒绝回退下载指引');
      if (verify && current) {
        if (current.size !== Buffer.byteLength(guideFile.content)) throw new Error('同版夸克指引文件体积冲突');
        uploadedGuide = { fileName: current.name, mode: 'skipped', fid: current.fid };
      } else {
        // 保留旧版指引直至新版上传完成。普通独立发布仍支持覆盖同名指引。
        if (current) await client.deleteFiles([current.fid]);
        const guideTmpDir = fs.mkdtempSync(path.join(verify ? projectRoot : os.tmpdir(), '.ak-quark-guide-'));
        try {
          const guideLocalPath = path.join(guideTmpDir, guideFile.fileName);
          fs.writeFileSync(guideLocalPath, guideFile.content, 'utf8');
          uploadedGuide = await client.uploadFile(guideLocalPath, baseFid, { remoteName: guideFile.fileName });
          log(`[OK] 已更新根目录指引文件：${baseTargetDir}/${guideFile.fileName}`);
        } finally {
          fs.rmSync(guideTmpDir, { recursive: true, force: true });
        }
      }
      const stale = guides.filter(it => it !== current);
      if (stale.length) await client.deleteFiles(stale.map(it => it.fid));
    }

    let createdShare = null;
    if (createShare) {
      createdShare = await client.createShareLink([targetFid], `Arknights Live v${version}`);
      log(`[OK] 本版本分享链接: ${createdShare.shareUrl}${createdShare.passcode ? ` (提取码: ${createdShare.passcode})` : ''}`);
    }

    if (syncGh && client.cookieRotated) {
      syncGithubSecret('QUARK_COOKIE', client.cookie, { projectRoot });
      log('[OK] 会话已轮换，已顺带同步更新 GitHub Actions Secret: QUARK_COOKIE');
    }

    return {
      mode: 'uploaded',
      remoteDir,
      targetFid,
      version,
      results,
      ...(verify ? { verifiedFiles: plan.map(item => item.rawName) } : {}),
      guideFile: uploadedGuide,
      versionGuideFile: uploadedVersionGuide,
      permanentShareUrl,
      createdShare,
      cookieRotated: client.cookieRotated,
    };
  } finally {
    if (tempDir) {
      try {
        fs.rmSync(tempDir, { recursive: true, force: true });
      } catch {
        /* ignore */
      }
    }
  }
}

// ── CLI 入口 ─────────────────────────────────────────────────────────────────

export function parseCliArgs(argv) {
  const opts = {
    dry: false,
    login: false,
    checkAuth: false,
    syncGh: false,
    noBrowser: false,
    saveEnv: true,
    flat: false,
    skipExisting: false,
    friendlyNames: undefined,
    updateGuide: undefined,
    createShare: undefined,
    dir: '',
    tag: '',
    version: '',
    targetDir: '',
    files: [],
    help: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--dry') opts.dry = true;
    else if (arg === '--login') opts.login = true;
    else if (arg === '--check-auth') opts.checkAuth = true;
    else if (arg === '--sync-gh') opts.syncGh = true;
    else if (arg === '--no-browser') opts.noBrowser = true;
    else if (arg === '--no-save-env') opts.saveEnv = false;
    else if (arg === '--flat') opts.flat = true;
    else if (arg === '--skip-existing') opts.skipExisting = true;
    else if (arg === '--raw-names') opts.friendlyNames = false;
    else if (arg === '--no-guide') opts.updateGuide = false;
    else if (arg === '--create-share') opts.createShare = true;
    else if (arg === '--no-share') opts.createShare = false;
    else if (arg === '--help' || arg === '-h') opts.help = true;
    else if (arg === '--dir' && argv[i + 1]) opts.dir = argv[++i];
    else if (arg === '--tag' && argv[i + 1]) opts.tag = argv[++i];
    else if (arg === '--version' && argv[i + 1]) opts.version = argv[++i];
    else if (arg === '--target-dir' && argv[i + 1]) opts.targetDir = argv[++i];
    else if (arg === '--files' && argv[i + 1]) {
      const raw = argv[++i];
      for (const p of raw.split(',').map((s) => s.trim()).filter(Boolean)) opts.files.push(p);
    } else if (arg === '--file' && argv[i + 1]) {
      opts.files.push(argv[++i]);
    } else {
      throw new Error(`未知参数: ${arg}（运行 --help 查看帮助）`);
    }
  }
  return opts;
}

function printHelp() {
  console.log(`用法：npm run publish:quark -- [选项]

选项：
  --login               夸克一键扫码登录（终端+可选浏览器二维码），自动保存 Cookie 到 .env.release
  --no-browser          配合 --login 使用，仅在终端打印二维码（适合 Linux SSH）
  --sync-gh             配合 --login / --check-auth 使用，自动通过 gh secret set 同步 QUARK_COOKIE
  --check-auth          校验登录态与容量，若服务端轮换了 __puus 自动回写 .env.release（适合定时保活）
  --no-save-env         禁止自动回写 .env.release
  --dry                 干跑预览待上传文件与目标目录，不发起写入请求
  --dir <path>          从指定目录收集发版产物（如 release/upload）
  --tag <vX.Y.Z>        通过 gh CLI 下载指定 GitHub Release 产物后推送夸克
  --files <a,b>         指定一个或多个本地文件（逗号分隔，可重复 --file）
  --version <X.Y.Z>     覆盖版本子目录名（默认取 package.json 或 --tag）
  --target-dir <path>   覆盖远端根目录（默认读取 QUARK_TARGET_DIR 或 /Arknights-Live）
  --flat                直接上传到目标目录，不自动创建 vX.Y.Z 子目录
  --raw-names           保留原始英文文件名，不自动添加中文分类前缀
  --no-guide            不自动更新根目录指引 .txt 文件
  --skip-existing       若远端同名文件体积一致则跳过（默认覆盖重传）
  --create-share        上传完成后额外生成该版本目录的永久公开分享链接
  -h, --help            显示此帮助

环境变量 / .env.release：
  QUARK_COOKIE          夸克网盘完整 Cookie（可用 npm run quark:login 一键扫码生成）
  QUARK_TARGET_DIR      远端永久分享根目录（默认 /Arknights-Live）
  QUARK_SHARE_URL       永久分享目录链接（仅用于汇总输出与 Release Notes 联动）
  QUARK_CREATE_SHARE    设为 1 时默认生成单版本分享链接`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === __filename) {
  (async () => {
    const opts = parseCliArgs(process.argv.slice(2));
    if (opts.help) {
      printHelp();
      return;
    }
    await publishToQuark(opts);
  })().catch((err) => {
    console.error(`[publish-quark] 错误: ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  });
}
