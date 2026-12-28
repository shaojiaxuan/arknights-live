/**
 * 实时抓包的「提权入口」：
 * - 首选内置原生抓包器 bin/ak-cap.exe：直接调用 Win32 ShellExecuteExW("runas") 锚定主窗前景弹 UAC
 *   （管理员运行态则直接 spawn，全程零 PowerShell、零 Add-Type/csc.exe 编译、零 2 秒预检开销），
 *   支持双抓包后端：
 *     1) Npcap（首选，内核 BPF 过滤，默认非混杂打开）；
 *     2) Windows 原生 ETW（ndiscap.sys / Microsoft-Windows-NDIS-PacketCapture，免装 Npcap 零驱动兜底）。
 * - 仅当内置 ak-cap.exe 缺失而回退 Wireshark dumpcap.exe 时，才走 scripts/live-capture.ps1 兜底。
 *
 * 网卡选择是个坑：机器上常有 Radmin VPN / VMware / Hyper-V / 加速器 这些虚拟网卡，
 * 按「有默认网关」随便挑会挑到它们上面（抓一堆空包）。所以这里：
 *   1. 排掉名字/描述像虚拟网卡的（vpn / tap / tun / vmware / hyper-v / 加速器 …）和 169.254 地址
 *   2. 用 UDP connect 探出「访问外网时实际用的源 IP」，优先选拥有这个 IP 的网卡
 *   3. 同分时优先 OperationalStatus 为 Up 的
 * 界面上仍然给下拉框，用户能手动改。
 */

import { ChildProcess, spawn, spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as path from 'node:path';
import { TextDecoder } from 'node:util';
import { DEFAULT_BATTLE_PORTS_SPEC } from '../engine/net';
import { encodeForegroundFlag } from '../engine/collapse-shortcut';

export type CaptureBackend = 'auto' | 'npcap' | 'etw';

export interface IfInfo {
  index: number;
  name: string;
  desc: string;
  /** 该网卡的 IPv4（拿不到为空） */
  ip: string;
  /** 是否像虚拟 / 不可用的网卡 */
  virtual: boolean;
  /** 仅用于显示备选出口，不参与排名。 */
  virtualEgress?: boolean;
  /** 推荐用于抓包 */
  recommended: boolean;
  /** 该接口适用的抓包后端 */
  backend?: 'npcap' | 'etw';
}

export interface CaptureStatus {
  status: 'starting' | 'running' | 'stopping' | 'stopped' | 'error' | 'unknown';
  detail: string;
  pcap: string | null;
  updatedAt: string | null;
  loopback?: 'npcap' | 'raw' | 'off' | 'primary' | null;
  localProxy?: string | null;
  etwStats?: string;
  etwWarmup?: boolean;
  collapseHotkey?: boolean;
  expandHotkey?: boolean;
  hotkeyVk?: boolean;
}

const VIRTUAL_RE =
  /radmin|vpn|\btap\b|tap-?windows|qmtap|\btun\b|wireguard|openvpn|zerotier|tailscale|vmware|virtualbox|hyper-?v|loopback|bluetooth|npcap|wsl|docker|vethernet|网易|加速器|虚拟|回环/i;

export interface CapturerInfo {
  exe: string;
  kind: 'builtin' | 'dumpcap';
}

/** 找 Wireshark 的 dumpcap（作为内置 ak-cap.exe 不可用时的兜底）。 */
export function findDumpcap(): string | null {
  const candidates = [
    'C:\\Program Files\\Wireshark\\dumpcap.exe',
    'C:\\Program Files (x86)\\Wireshark\\dumpcap.exe',
  ];
  for (const c of candidates) if (fs.existsSync(c)) return c;
  const r = spawnSync('where', ['dumpcap'], { encoding: 'utf8', windowsHide: true });
  const line = r.status === 0 ? r.stdout.split(/\r?\n/).find((l) => l.trim()) : null;
  return line ? line.trim() : null;
}

/**
 * 找抓包可执行文件：优先使用内置轻量抓包器 `bin/ak-cap.exe`（免装 Wireshark），
 * 未找到时再回退到系统已安装的 Wireshark `dumpcap.exe`。
 */
export function findCapturer(preferredBuiltinExe?: string): CapturerInfo | null {
  const resPath = (process as NodeJS.Process & { resourcesPath?: string }).resourcesPath;
  const builtinCandidates = [
    preferredBuiltinExe,
    resPath ? path.join(resPath, 'bin', 'ak-cap.exe') : '',
    path.resolve(__dirname, '..', '..', 'bin', 'ak-cap.exe'),
  ].filter((p): p is string => Boolean(p));
  for (const c of builtinCandidates) {
    if (fs.existsSync(c)) return { exe: c, kind: 'builtin' };
  }
  const dumpcap = findDumpcap();
  return dumpcap ? { exe: dumpcap, kind: 'dumpcap' } : null;
}

/** Npcap 驱动是否就位（首选抓包后端，内核 BPF 过滤）。 */
export function npcapPresent(): boolean {
  return ['C:\\Windows\\System32\\Npcap\\wpcap.dll', 'C:\\Windows\\System32\\wpcap.dll'].some((f) => fs.existsSync(f));
}

/** Windows 系统自带的原生 NDIS 抓包驱动（ndiscap.sys，Win7~Win11 出厂内置，免装 Npcap）。 */
export function etwAvailable(): boolean {
  if (process.platform !== 'win32') return false;
  const sysRoot = process.env.SystemRoot || 'C:\\Windows';
  return fs.existsSync(path.join(sysRoot, 'System32', 'drivers', 'ndiscap.sys'));
}

/** 规范化抓包后端参数。 */
export function normalizeCaptureBackend(raw: unknown): CaptureBackend {
  if (raw === 'npcap' || raw === 'etw' || raw === 'auto') return raw;
  return 'auto';
}

/** 起子进程收 stdout：**异步**，不阻塞主进程；监听 close 并用 Buffer[] 拼接避免多字节 UTF-8 截断与 exit 早于 stdout 竞态。 */
function run(cmd: string, args: string[], timeoutMs = 8000): Promise<string> {
  return new Promise((resolve) => {
    const child = spawn(cmd, args, { windowsHide: true });
    const chunks: Buffer[] = [];
    let done = false;
    const finish = (): void => {
      if (done) return;
      done = true;
      resolve(chunks.length ? Buffer.concat(chunks).toString('utf8') : '');
    };
    const timer = setTimeout(() => {
      try {
        child.kill();
      } catch {
        /* 已退出 */
      }
      finish();
    }, timeoutMs);
    child.stdout?.on('data', (b: Buffer) => {
      chunks.push(Buffer.isBuffer(b) ? b : Buffer.from(b));
    });
    child.on('error', () => {
      clearTimeout(timer);
      finish();
    });
    child.on('close', () => {
      clearTimeout(timer);
      finish();
    });
  });
}

/** 跑一段脚本取文本。强制 UTF-8 输出，否则中文网卡名过管道会变乱码。 */
function psText(command: string): Promise<string> {
  return run(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-Command', `[Console]::OutputEncoding=[Text.Encoding]::UTF8; ${command}`],
    8000,
  );
}

interface NetRow {
  ifIndex?: number;
  name: string;
  desc: string;
  type?: string;
  ip: string | null;
  up: boolean;
}

export interface EgressAdapterInfo {
  ip: string;
  name?: string;
  desc?: string;
  type?: string;
  up?: boolean;
}

interface NetInfo {
  egress: string;
  rows: NetRow[];
  admin: boolean | null;
}

/** 进程令牌提权状态在进程生命周期内恒定，缓存一次即可。 */
let cachedElevated: boolean | null = null;
/** 最近一次 UDP 探测到的默认出网源 IPv4（供诊断日志输出）。 */
let lastNetEgress = '';
/** 最近一次探测到的默认出网 IP 所属 Windows 网卡信息（区分直连 / PPPoE 拨号 / VPN 隧道）。 */
let lastEgressInfo: EgressAdapterInfo | null = null;

export function getLastNetEgress(): string {
  return lastNetEgress;
}

export function getLastEgressInfo(): EgressAdapterInfo | null {
  return lastEgressInfo;
}

/**
 * 检测当前进程是否已具备 Windows 管理员权限（结果缓存，不阻塞事件循环）。
 * 优先复用 `readNetInfo()` 顺带返回的值或内置 `ak-cap.exe --is-admin`（零 PowerShell）；
 * 缺失时再回退轻量 PowerShell 检查。
 */
export async function checkProcessElevated(preferredBuiltinExe?: string): Promise<boolean> {
  if (cachedElevated !== null) return cachedElevated;
  if (process.platform !== 'win32') {
    cachedElevated = false;
    return false;
  }
  const cap = findCapturer(preferredBuiltinExe);
  if (cap?.kind === 'builtin') {
    try {
      const out = (await run(cap.exe, ['--is-admin'], 3000)).trim();
      if (out === '1' || out === '0') {
        cachedElevated = out === '1';
        return cachedElevated;
      }
    } catch {
      /* 回退 PowerShell 检测 */
    }
  }
  const script =
    '([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)';
  try {
    const out = (await psText(script)).trim().toLowerCase();
    cachedElevated = out === 'true';
  } catch {
    cachedElevated = false;
  }
  return cachedElevated;
}

function parseNetInfoPayload(rawText: string): NetInfo | null {
  const trimmed = rawText.trim();
  if (!trimmed.startsWith('{')) return null;
  try {
    const j = JSON.parse(trimmed);
    if (!j || typeof j !== 'object' || !('rows' in j)) return null;
    const admin = typeof j.admin === 'boolean' ? j.admin : null;
    if (admin !== null) cachedElevated = admin;
    const egress = typeof j.egress === 'string' ? j.egress : '';
    const rows: NetRow[] = Array.isArray(j.rows) ? j.rows : j.rows ? [j.rows] : [];
    lastNetEgress = egress;
    const egressRow = egress ? rows.find((r) => r?.ip === egress) : undefined;
    lastEgressInfo = egress
      ? {
          ip: egress,
          name: egressRow?.name ? String(egressRow.name) : undefined,
          desc: egressRow?.desc ? String(egressRow.desc) : undefined,
          type: egressRow?.type ? String(egressRow.type) : undefined,
          up: typeof egressRow?.up === 'boolean' ? egressRow.up : undefined,
        }
      : null;
    return { egress, rows, admin };
  } catch {
    return null;
  }
}

/**
 * 网卡与默认出网 IP 探测：
 * - 首选内置 `ak-cap.exe --net-info`（纯 Win32 GetAdaptersAddresses + UDP 探测，零 PowerShell，<5ms）；
 * - 仅在内置抓包器缺失或旧版本不支持 `--net-info` 时，回退 .NET NetworkInterface。
 */
async function readNetInfo(preferredBuiltinExe?: string): Promise<NetInfo> {
  const cap = findCapturer(preferredBuiltinExe);
  if (cap?.kind === 'builtin') {
    try {
      const parsed = parseNetInfoPayload(await run(cap.exe, ['--net-info'], 3000));
      if (parsed) return parsed;
    } catch {
      /* 回退 PowerShell 探测 */
    }
  }
  const script = [
    "$u = try { $c = New-Object System.Net.Sockets.UdpClient; $c.Connect('223.5.5.5', 53);",
    "$c.Client.LocalEndPoint.Address.ToString() } catch { '' };",
    '$adm = try { ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator) } catch { $false };',
    '$rows = [System.Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() | ForEach-Object {',
    '$ips = @($_.GetIPProperties().UnicastAddresses | Where-Object { $_.Address.AddressFamily -eq "InterNetwork" } | ForEach-Object { $_.Address.IPAddressToString });',
    '$ip = if ($u -and ($ips -contains $u)) { $u } elseif ($ips.Count -gt 0) { $ips[0] } else { $null };',
    '[pscustomobject]@{ name = $_.Name; desc = $_.Description; type = $_.NetworkInterfaceType.ToString(); ip = $ip; up = ($_.OperationalStatus -eq "Up") } };',
    '[pscustomobject]@{ egress = $u; admin = $adm; rows = @($rows) } | ConvertTo-Json -Depth 4 -Compress',
  ].join(' ');
  try {
    return parseNetInfoPayload((await psText(script)) || '') ?? { egress: '', rows: [], admin: null };
  } catch {
    return { egress: '', rows: [], admin: null };
  }
}

// 探测路由不一定等于游戏路由。只在本次枚举能唯一匹配时提供备选，不改变推荐。
export function virtualEgressAlternative(list: IfInfo[], net: NetInfo): IfInfo | undefined {
  if (!net.egress || /^(?:0\.|127\.|169\.254\.)/.test(net.egress)) return;
  const rows = net.rows.filter(r => r.ip === net.egress);
  if (rows.length !== 1) return;
  const row = rows[0];
  if (!row.up || !row.name || row.type === 'Ppp' || row.type === 'Loopback') return;
  const matches = list.filter(n => n.backend === 'npcap' && n.ip === net.egress);
  if (matches.length !== 1) return;
  const nic = matches[0];
  if (nic.desc !== row.name || nic.recommended || !nic.virtual || /^wan miniport/i.test(nic.desc)) return;
  return nic;
}

const ifCache = new Map<CaptureBackend, { at: number; list: IfInfo[] }>();
const ifInflight = new Map<CaptureBackend, Promise<IfInfo[]>>();

function buildEtwInterfaces(net: NetInfo): IfInfo[] {
  const list: IfInfo[] = [
    {
      index: 0,
      name: 'etw:all',
      desc: '全部网卡（Windows 原生免驱动）',
      ip: net.egress,
      virtual: false,
      recommended: true,
      backend: 'etw',
    },
  ];
  const egressRow = net.egress ? net.rows.find((r) => r?.ip === net.egress) : undefined;
  const isPppEgress = egressRow?.type === 'Ppp';
  const extras: IfInfo[] = [];
  for (const r of net.rows) {
    const idx = typeof r.ifIndex === 'number' && Number.isInteger(r.ifIndex) && r.ifIndex > 0 ? r.ifIndex : 0;
    if (!idx) continue;
    if (r.type === 'Loopback') continue;
    const ip = r.ip ?? '';
    const text = `${r.name} ${r.desc}`;
    const apipaUnusable =
      ip.startsWith('169.254.') && !(isPppEgress && r.up && /ethernet/i.test(r.type ?? ''));
    extras.push({
      index: idx,
      name: `etw:${idx}`,
      desc: r.name || r.desc || `网卡 #${idx}`,
      ip,
      virtual: VIRTUAL_RE.test(text) || apipaUnusable,
      recommended: false,
      backend: 'etw',
    });
  }
  const score = (i: IfInfo): number => {
    let s = 0;
    if (i.virtual) s += 1000;
    if (!i.ip) s += 300;
    const row = net.rows.find((r) => r.ifIndex === i.index);
    if (!row?.up) s += 100;
    if (net.egress && i.ip === net.egress) s -= 500;
    return s;
  };
  extras.sort((a, b) => score(a) - score(b));
  return [...list, ...extras];
}

/** 列出可抓包网卡（按 CaptureBackend 分槽缓存 5 秒 + 并发去重，杜绝 auto 回退污染 npcap 缓存）。 */
export function listInterfaces(
  force = false,
  preferredBuiltinExe?: string,
  backend: CaptureBackend = 'auto',
): Promise<IfInfo[]> {
  const cacheKey = normalizeCaptureBackend(backend);
  const cap = findCapturer(preferredBuiltinExe);
  const canEtw = etwAvailable() && cap?.kind === 'builtin';
  const reqMode: 'npcap' | 'etw' =
    cacheKey === 'etw' ? 'etw' : cacheKey === 'npcap' ? 'npcap' : npcapPresent() ? 'npcap' : canEtw ? 'etw' : 'npcap';

  const cached = ifCache.get(cacheKey);
  if (!force && cached && Date.now() - cached.at < 5000) return Promise.resolve(cached.list);
  const inflight = ifInflight.get(cacheKey);
  if (inflight) return inflight;

  const task = (async (): Promise<IfInfo[]> => {
    if (!cap) return [];
    if (reqMode === 'etw') {
      if (!canEtw) return [];
      const net = await readNetInfo(preferredBuiltinExe);
      const etwList = buildEtwInterfaces(net);
      const now = Date.now();
      ifCache.set(cacheKey, { at: now, list: etwList });
      if (cacheKey !== 'etw') ifCache.set('etw', { at: now, list: etwList });
      return etwList;
    }

    const out = await run(cap.exe, ['-D']);
    // ak-cap -D / dumpcap -D 的一行：`5. \Device\NPF_{GUID} (以太网)`
    const raw: Array<{ index: number; name: string; desc: string }> = [];
    for (const line of out.split(/\r?\n/)) {
      const m = line.match(/^\s*(\d+)\.\s+(\S+)\s*(?:\((.*)\))?\s*$/);
      if (!m) continue;
      raw.push({ index: Number(m[1]), name: m[2], desc: (m[3] ?? '').trim() });
    }
    if (!raw.length) {
      if (cacheKey === 'auto' && canEtw) {
        const net = await readNetInfo(preferredBuiltinExe);
        const etwList = buildEtwInterfaces(net);
        const now = Date.now();
        ifCache.set('auto', { at: now, list: etwList });
        ifCache.set('etw', { at: now, list: etwList });
        return etwList;
      }
      ifCache.set(cacheKey, { at: Date.now(), list: [] });
      return [];
    }

    const net = await readNetInfo(preferredBuiltinExe);
    const byName = new Map<string, NetRow>();
    for (const r of net.rows) if (r?.name) byName.set(String(r.name), r);
    const egressRow = net.egress ? net.rows.find((r) => r?.ip === net.egress) : undefined;
    const isPppEgress = egressRow?.type === 'Ppp';

    const list: IfInfo[] = raw.map((it) => {
      const row = byName.get(it.desc);
      const ip = row?.ip ?? '';
      const text = `${it.desc} ${it.name} ${row?.desc ?? ''}`;
      // 纯宽带/校园网 PPPoE 桥接拨号时，底层物理有线口常无 DHCP 而拿到 169.254.x，只要链路为 Up 仍应视为有效抓包口
      const apipaUnusable =
        ip.startsWith('169.254.') && !(isPppEgress && row?.up && /ethernet/i.test(row.type ?? ''));
      return {
        ...it,
        ip,
        // 169.254.x 是没拿到地址的链路本地地址，等同不可用
        virtual: VIRTUAL_RE.test(text) || apipaUnusable,
        recommended: false,
        backend: 'npcap',
      };
    });

    const score = (i: IfInfo): number => {
      let s = 0;
      if (i.virtual) s += 1000;
      // Npcap 的 WAN Miniport (IP) 适配器在 Windows 10/11 下常抓不到包，优先走底层物理网卡 + pppoes 过滤
      if (/^wan miniport/i.test(i.desc)) s += 200;
      if (!i.ip) s += 300;
      if (!byName.get(i.desc)?.up) s += 100;
      if (net.egress && i.ip === net.egress) s -= 500;   // 出网口的 IP 最可信
      return s;
    };
    const sorted = list.slice().sort((a, b) => score(a) - score(b));
    if (sorted[0]) sorted[0].recommended = true;
    const alternative = virtualEgressAlternative(sorted, net);
    if (alternative) alternative.virtualEgress = true;
    const now = Date.now();
    ifCache.set(cacheKey, { at: now, list: sorted });
    if (cacheKey === 'auto') ifCache.set('npcap', { at: now, list: sorted });
    return sorted;
  })();

  ifInflight.set(cacheKey, task);
  return task.finally(() => {
    if (ifInflight.get(cacheKey) === task) ifInflight.delete(cacheKey);
  });
}

/** 取推荐网卡。 */
export async function pickInterface(): Promise<IfInfo | null> {
  return (await listInterfaces()).find((i) => i.recommended) ?? null;
}

/**
 * Windows CommandLineToArgvW 兼容的单参数双引号转义。
 * 内层 `\"` 与末尾反斜杠均需按 Win32 规则翻倍，防止尾斜杠吃掉闭合双引号。
 */
export function quoteWinArg(v: string): string {
  const escaped = v.replace(/(\\*)"/g, '$1$1\\"').replace(/(\\+)$/, '$1$1');
  return `"${escaped}"`;
}

/**
 * 构造传给外层 PowerShell `Start-Process -ArgumentList @(...)` 的参数字面量：
 * 外层 PowerShell 会先解析字符串字面量，再由 `Start-Process` 直接用空格拼接各元素传给
 * `ShellExecuteExW`（不会自动补双引号）。因此必须用 PowerShell 单引号包裹带字面双引号的
 * Windows 参数（`'"..."'`），既避免外层剥掉双引号，也杜绝路径里的 `$` / 反引号被误展开。
 */
export function quoteForStartProcess(v: string): string {
  const quoted = quoteWinArg(v);
  return `'${quoted.replace(/'/g, "''")}'`;
}

/** 将端口规格字符串（如 "6000-6009,6100-6109" 或 "6101"）转为 BPF 过滤表达式。 */
export function portsToBpfFilter(portsSpec = DEFAULT_BATTLE_PORTS_SPEC): string {
  const parts: string[] = [];
  for (const raw of String(portsSpec).split(',')) {
    const token = raw.trim();
    if (!token) continue;
    const range = token.match(/^(\d+)\s*-\s*(\d+)$/);
    if (range) {
      const p1 = Number(range[1]);
      const p2 = Number(range[2]);
      if (!Number.isInteger(p1) || !Number.isInteger(p2) || p1 < 1 || p2 > 65535 || p1 > p2) {
        throw new Error(`非法端口区间：${token}`);
      }
      parts.push(`tcp portrange ${p1}-${p2}`);
    } else if (/^\d+$/.test(token)) {
      const p = Number(token);
      if (p < 1 || p > 65535) throw new Error(`非法端口：${token}`);
      parts.push(`tcp port ${p}`);
    } else {
      throw new Error(`无法解析端口参数：${token}`);
    }
  }
  if (!parts.length) throw new Error('端口列表不能为空');
  return parts.join(' or ');
}

export interface StartCaptureOptions {
  /** 会话目录：pcap、status、stop 文件都放这里 */
  dir: string;
  tag: string;
  ifIndex: number;
  ifName?: string;
  ports?: string;
  /** 抓包后端：auto（默认，Npcap 优先自动回退 ETW）/ npcap / etw */
  backend?: CaptureBackend;
  scriptPath: string;
  /** 抓包可执行文件（内置 ak-cap.exe 或兜底 dumpcap.exe） */
  capturerPath?: string;
  /** 兼容旧字段名 */
  dumpcapPath?: string;
  /** 当前进程是否已具备管理员权限；为 true 时直接拉起，免去 UAC 提权 */
  elevated?: boolean;
  /** 触发 UAC 时的父窗口 HWND（十进制/十六进制），让 UAC 稳稳弹在主窗正前方 */
  parentHwnd?: string;
  /** 本地代理回环旁路模式（仅内置 ak-cap.exe 有效，默认 auto） */
  loopback?: 'auto' | 'raw' | 'npcap' | 'off';
  /** 本地代理追踪的游戏进程名（默认 Arknights.exe） */
  proxyProc?: string;
  /** 本地代理追踪的指定 PID（主要用于自动化测试或自定义进程） */
  proxyPid?: number;
}

/** 解码 Windows 子进程输出：优先按严格 UTF-8 解码，遇到中文系统默认 GBK/CP936 字节流自动回退 gb18030，避免报错乱码。 */
export function decodeWindowsText(buf: Buffer): string {
  if (!buf.length) return '';
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(buf);
  } catch {
    try {
      return new TextDecoder('gb18030').decode(buf);
    } catch {
      return buf.toString('utf8');
    }
  }
}

export class LiveCapture {
  private started = false;
  private startedAt = 0;
  private directMode = false;
  private nativeMode = false;
  private launchProc: ChildProcess | null = null;
  private launchStderrChunks: Buffer[] = [];
  private launchStderrBytes = 0;
  /**
   * 进程退出追踪：
   * - 普通态（Start-Process -Verb RunAs）：短命拉起进程，0 = UAC 通过并已拉起，非 0 = 取消/失败；
   * - 直启管理员态（elevated=true）：直接指向常驻 live-capture.ps1，运行中为 done=false。
   */
  private launch: { done: boolean; code: number | null } = { done: false, code: null };

  constructor(private readonly opts: StartCaptureOptions) {}

  get pcapFile(): string {
    return path.join(this.opts.dir, 'battle.pcapng');
  }

  get statusFile(): string {
    return path.join(this.opts.dir, 'live-status.json');
  }

  get logFile(): string {
    return path.join(this.opts.dir, 'live-capture.log');
  }

  /** 提权热键桥事件流（由管理员态 ak-cap.exe 通过事件驱动 RegisterHotKey 写入，绕开 UIPI 对提权游戏全屏热键的阻断）。 */
  get hotkeyFile(): string {
    return path.join(this.opts.dir, 'hotkeys.jsonl');
  }

  /** 仅在游戏或悬浮层位于前台时写此标记，通知提权抓包器动态注册 F8/F9/F10/`（失焦切桌面立刻注销不吞键）。 */
  get fgFlagFile(): string {
    return path.join(this.opts.dir, 'fg-active.flag');
  }

  /** 仅在悬浮层有弹窗/下拉栏/布局解锁态时写此标记，通知提权抓包器临时捕获 Escape。 */
  get escFlagFile(): string {
    return path.join(this.opts.dir, 'esc-capture.flag');
  }

  /** 兼容测试与调用方的静态入口，实际编码逻辑统一由 engine/collapse-shortcut 提供。 */
  static encodeForegroundFlag = encodeForegroundFlag;

  /** 仅在游戏或悬浮层位于前台时写 fg-active.flag，返回当前收起键绑定编号。 */
  setForegroundCapture(
    active: boolean,
    accelerator = 'F7',
    expandAccelerator?: string,
    opts?: { v3?: boolean },
  ): number {
    try {
      if (active) {
        fs.mkdirSync(this.opts.dir, { recursive: true });
        const { flag, collapseBinding } = LiveCapture.encodeForegroundFlag(accelerator, expandAccelerator, opts);
        fs.writeFileSync(this.fgFlagFile, flag, 'utf8');
        return collapseBinding;
      } else {
        fs.rmSync(this.fgFlagFile, { force: true });
      }
    } catch {
      /* 目录已清理或瞬时冲突时忽略 */
    }
    return 0;
  }

  setEscapeCapture(active: boolean): void {
    try {
      if (active) {
        fs.mkdirSync(this.opts.dir, { recursive: true });
        fs.writeFileSync(this.escFlagFile, '1\n', 'utf8');
      } else {
        fs.rmSync(this.escFlagFile, { force: true });
      }
    } catch {
      /* 目录已清理或瞬时冲突时忽略 */
    }
  }

  private get stopFile(): string {
    return path.join(this.opts.dir, 'live.stop');
  }

  /** 启动抓包：内置 ak-cap.exe 走零 PowerShell 原生直启/原生 Win32 UAC；dumpcap 回退走 live-capture.ps1。 */
  start(): void {
    fs.mkdirSync(this.opts.dir, { recursive: true });
    fs.rmSync(this.stopFile, { force: true });
    const capExe = this.opts.capturerPath || this.opts.dumpcapPath || '';
    const isNativeBuiltin = Boolean(capExe && path.basename(capExe).toLowerCase() === 'ak-cap.exe');
    this.directMode = Boolean(this.opts.elevated);
    this.nativeMode = isNativeBuiltin;
    this.startedAt = Date.now();
    this.launch = { done: false, code: null };
    this.launchStderrChunks = [];
    this.launchStderrBytes = 0;

    let child: ChildProcess;
    if (isNativeBuiltin) {
      const portsSpec = this.opts.ports ?? DEFAULT_BATTLE_PORTS_SPEC;
      const bpf = portsToBpfFilter(portsSpec);
      const backend = normalizeCaptureBackend(this.opts.backend);
      const ifaceArg = this.opts.ifName || (backend === 'etw' ? 'etw:all' : String(this.opts.ifIndex));
      const capArgs = [
        '-q',
        '--backend',
        backend,
        '--ports',
        portsSpec,
        '-i',
        ifaceArg,
        '-f',
        bpf,
        '-w',
        this.pcapFile,
        '--stop-file',
        this.stopFile,
        '--status-file',
        this.statusFile,
        '--log-file',
        this.logFile,
        '--tag',
        this.opts.tag,
        '--hotkey-file',
        this.hotkeyFile,
        '--fg-flag-file',
        this.fgFlagFile,
        '--esc-flag-file',
        this.escFlagFile,
        ...(this.opts.loopback ? ['--loopback', this.opts.loopback] : []),
        ...(this.opts.proxyProc ? ['--proxy-proc', this.opts.proxyProc] : []),
        ...(this.opts.proxyPid && this.opts.proxyPid > 0 ? ['--proxy-pid', String(this.opts.proxyPid)] : []),
      ];
      if (this.directMode) {
        child = spawn(capExe, capArgs, {
          windowsHide: true,
          stdio: ['ignore', 'ignore', 'pipe'],
        });
      } else {
        const parent = this.opts.parentHwnd?.trim();
        const elevateArgs = [
          '--elevate',
          ...(parent && /^(?:\d+|0x[0-9a-f]+)$/i.test(parent) ? ['--parent-hwnd', parent] : []),
          ...capArgs,
        ];
        child = spawn(capExe, elevateArgs, {
          windowsHide: true,
          stdio: ['ignore', 'ignore', 'pipe'],
        });
      }
    } else {
      if (!this.opts.scriptPath || !fs.existsSync(this.opts.scriptPath)) {
        throw new Error('缺少内置抓包组件 bin/ak-cap.exe（可能被安全软件误隔离），请检查程序目录或将其加入信任区');
      }
      const args = [
        '-NoProfile',
        '-ExecutionPolicy',
        'Bypass',
        '-File',
        this.opts.scriptPath,
        '-Tag',
        this.opts.tag,
        '-Out',
        this.opts.dir,
        '-IfIndex',
        String(this.opts.ifIndex),
        ...(this.opts.ifName ? ['-InterfaceName', this.opts.ifName] : []),
        '-Ports',
        this.opts.ports ?? DEFAULT_BATTLE_PORTS_SPEC,
        ...(this.opts.capturerPath
          ? ['-Capturer', this.opts.capturerPath]
          : this.opts.dumpcapPath
            ? ['-Capturer', this.opts.dumpcapPath]
            : []),
      ];
      if (this.directMode) {
        child = spawn('powershell.exe', args, {
          windowsHide: true,
          stdio: ['ignore', 'ignore', 'pipe'],
        });
      } else {
        const quoted = args.map(quoteForStartProcess).join(',');
        const command =
          '[Console]::OutputEncoding=[Text.Encoding]::UTF8; ' +
          `try { Start-Process -ErrorAction Stop -FilePath powershell.exe -Verb RunAs -WindowStyle Hidden -ArgumentList @(${quoted}) } ` +
          'catch { $e=$_.Exception; $ie=$e.InnerException; ' +
          "$c=if($ie -and $ie.PSObject.Properties['NativeErrorCode']){$ie.NativeErrorCode}elseif($e.PSObject.Properties['NativeErrorCode']){$e.NativeErrorCode}else{0}; " +
          "if($c -eq 1223){[Console]::Error.WriteLine('UAC_CANCELLED'); exit 1223}; " +
          '[Console]::Error.WriteLine($e.Message); exit 1 }';
        child = spawn('powershell.exe', ['-NoProfile', '-Command', command], {
          windowsHide: true,
          stdio: ['ignore', 'ignore', 'pipe'],
        });
      }
    }
    this.launchProc = child;
    child.stderr?.on('data', (b: Buffer) => {
      if (this.launchStderrBytes >= 4096) return;
      const take = b.subarray(0, 4096 - this.launchStderrBytes);
      this.launchStderrChunks.push(take);
      this.launchStderrBytes += take.length;
    });
    child.on('error', (err) => {
      if (this.launchProc === child) this.launchProc = null;
      if (err?.message && this.launchStderrBytes < 4096) {
        const msgBuf = Buffer.from(`\n${err.message}`, 'utf8');
        this.launchStderrChunks.push(msgBuf);
        this.launchStderrBytes += msgBuf.length;
      }
      this.launch = { done: true, code: -1 };
    });
    child.on('exit', (code) => {
      if (this.launchProc === child) this.launchProc = null;
      // UAC 通过时 Start-Process 立刻返回、这个进程马上退出（0）；
      // 用户点了「否」会以非 0 退出，这样就不用干等到超时。
      // 直启管理员态下，子进程即常驻脚本本身，提前退出说明脚本报错或中止。
      this.launch = { done: true, code: code ?? -1 };
    });
    this.started = true;
  }

  status(): CaptureStatus {
    try {
      const raw = fs.readFileSync(this.statusFile, 'utf8').replace(/^\uFEFF/, '');
      const j = JSON.parse(raw);
      const lb =
        j.loopback === 'npcap' || j.loopback === 'raw' || j.loopback === 'off' || j.loopback === 'primary'
          ? j.loopback
          : null;
      const localProxy = typeof j.localProxy === 'string' && j.localProxy.trim() ? j.localProxy.trim() : null;
      return {
        status: j.status ?? 'unknown',
        detail: j.detail ?? '',
        pcap: j.pcap ?? null,
        updatedAt: j.updatedAt ?? null,
        ...(lb ? { loopback: lb } : {}),
        ...(localProxy ? { localProxy } : {}),
        ...(j.collapseHotkey === true ? { collapseHotkey: true } : {}),
        ...(j.expandHotkey === true ? { expandHotkey: true } : {}),
        ...(j.hotkeyVk === true ? { hotkeyVk: true } : {}),
        ...(j.etwWarmup === true ? { etwWarmup: true } : {}),
        ...(typeof j.etwStats === 'string' && j.etwStats ? { etwStats: j.etwStats.slice(0, 2048) } : {}),
      };
    } catch {
      return { status: 'unknown', detail: '', pcap: null, updatedAt: null };
    }
  }

  private hasAnyRuntimeFile(): boolean {
    return fs.existsSync(this.statusFile) || fs.existsSync(this.logFile);
  }

  private compactLaunchError(): string {
    const text = decodeWindowsText(Buffer.concat(this.launchStderrChunks));
    const line = text
      .split(/\r?\n/)
      .map((s) => s.trim())
      .find((s) => Boolean(s));
    return line ? line.slice(0, 160) : '';
  }

  /**
   * 等状态变成 running。
   * - 提权进程非 0 退出 → UAC 被取消/提权失败，立刻报错（不干等）
   * - 直启管理员态进程提前退出且未写出任何文件 → 立刻报错（附 stderr）
   * - UAC 通过但 15 秒还没有状态文件 → 脚本本身没跑起来（被拦/PowerShell 受限）
   */
  async waitRunning(
    timeoutMs = 60000,
    onStatus?: (st: CaptureStatus) => void,
  ): Promise<CaptureStatus> {
    const began = Date.now();
    let lastDetail = '';
    while (Date.now() - began < timeoutMs) {
      const st = this.status();
      if (st.detail && st.detail !== lastDetail) {
        lastDetail = st.detail;
        onStatus?.(st);
      }
      if (st.status === 'running') return st;
      if (st.status === 'error') throw new Error(st.detail || '抓包启动失败');
      if (st.status === 'stopped') throw new Error(`抓包脚本提前退出：${st.detail || '没有留下原因'}`);

      const noFile = !this.hasAnyRuntimeFile();
      if (this.directMode) {
        if (this.launch.done) {
          // 进程刚退出时再读一次状态文件，防止错过最后一刻落盘的 error detail
          const finalSt = this.status();
          if (finalSt.status === 'running') return finalSt;
          if (finalSt.status === 'error') throw new Error(finalSt.detail || '抓包启动失败');
          if (finalSt.status === 'stopped') throw new Error(`抓包进程提前退出：${finalSt.detail || '没有留下原因'}`);
          const detail = this.compactLaunchError();
          const subject = this.nativeMode ? '抓包进程' : '抓包脚本';
          throw new Error(
            detail
              ? `${subject}启动失败：${detail}`
              : `${subject}提前退出（exit ${this.launch.code ?? -1}），${noFile ? '未写出状态文件' : '未能进入运行态'}`,
          );
        }
      } else {
        if (this.launch.done && this.launch.code !== 0 && noFile) {
          const detail = this.compactLaunchError();
          const isCancel =
            this.launch.code === 1223 || !detail || /UAC_CANCELLED|取消|cancel|1223/i.test(detail);
          throw new Error(isCancel ? '管理员授权被取消，或提权失败' : `管理员提权失败：${detail}`);
        }
        if (this.launch.done && this.launch.code === 0 && noFile && Date.now() - began > 15000) {
          throw new Error(
            this.nativeMode
              ? '抓包进程已提权但未写出状态文件（可能被安全软件拦截）'
              : '提权脚本已启动但没写出状态文件（可能被安全软件拦截或 PowerShell 受限）',
          );
        }
      }
      await new Promise((r) => setTimeout(r, 300));
    }
    if (!this.directMode && !this.launch.done && !this.hasAnyRuntimeFile()) {
      throw new Error('等待管理员授权超时（请查看屏幕或底部任务栏闪烁的盾牌图标，或右键以管理员身份运行本程序）');
    }
    throw new Error('等待抓包启动超时');
  }

  /** 写停止文件并等抓包进程收尾（若抓包脚本从未启动/落盘则快速返回，避免空等 60 秒）。 */
  async stop(timeoutMs = 60000): Promise<CaptureStatus> {
    if (!this.started) return this.status();
    try {
      fs.writeFileSync(this.stopFile, `${new Date().toISOString()}\n`, 'utf8');
    } catch {
      /* 目录可能已被删 */
    }
    const initial = this.status();
    if (initial.status === 'stopped' || initial.status === 'error') return initial;

    if (!this.hasAnyRuntimeFile()) {
      // 1) 普通态拉起进程仍阻塞在 UAC 弹窗上：直接结束拉起进程并立即返回
      if (!this.directMode && this.launchProc && !this.launch.done) {
        try {
          this.launchProc.kill();
        } catch {
          /* ignore */
        }
        this.launchProc = null;
        this.launch = { done: true, code: -1 };
        return this.status();
      }
      // 2) 拉起进程已结束且从未写出任何状态/日志（如 UAC 被取消、15s 未启动、直启已崩）：无需空等
      if (this.launch.done && (this.directMode || this.launch.code !== 0 || Date.now() - this.startedAt > 5000)) {
        return this.status();
      }
      // 3) 刚通过 UAC 尚未落盘的极短窗口：最多短等 2 秒观察是否出现状态文件
      const probeDeadline = Date.now() + Math.min(timeoutMs, 2000);
      while (Date.now() < probeDeadline && !this.hasAnyRuntimeFile()) {
        if (this.launch.done && (this.directMode || this.launch.code !== 0)) {
          return this.status();
        }
        await new Promise((r) => setTimeout(r, 150));
      }
      if (!this.hasAnyRuntimeFile()) {
        if (this.directMode && this.launchProc && !this.launch.done) {
          try {
            this.launchProc.kill();
          } catch {
            /* ignore */
          }
          this.launchProc = null;
        }
        return this.status();
      }
    }

    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      const st = this.status();
      if (st.status === 'stopped' || st.status === 'error') return st;
      if (this.directMode && this.launch.done) return st;
      await new Promise((r) => setTimeout(r, 300));
    }
    return this.status();
  }
}
