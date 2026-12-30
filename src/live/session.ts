/**
 * 监听会话：提权被动抓包（可选同步录像）→ 实时喂帧 → 战斗服协议自动判定开局/结束 → 自动保存每局记录。
 *
 * 默认采用**持续监听模式**（`continuous = true`）：
 *   一次 UAC 启动抓包器后一直保持监听，每局结束自动保存 `.jsonl`（与可选 `match.mp4`），
 *   随即重置单局状态回到 `waiting` 继续等待下一局，直到用户手动点击「停止监听」。
 *
 * 数据流（完全旁路被动嗅探，不修改 hosts、不装根证书、不注入进程）：
 *   ak-cap / dumpcap 写 battle.pcapng（提权进程，整次监听保持运行）
 *        ↑ 我们只读不写，增量读新块
 *   → FlowTracker 重组战斗服 TCP 流（默认 6100-6109）→ Frame[] + FlowEvent[]
 *   → BattleLifecycleDetector 判定开局（5/6/300/业务帧/双向心跳）与结束（302 result / FIN+RST / 流量超时）
 *   → 交给主进程的 LiveEngine 和界面
 */

import { EventEmitter } from 'node:events';
import * as fs from 'node:fs';
import * as path from 'node:path';
import {
  CaptureBackend,
  LiveCapture,
  checkProcessElevated,
  etwAvailable,
  findCapturer,
  listInterfaces,
  normalizeCaptureBackend,
  npcapPresent,
} from './capture';
import { MatchHealth, countTcp, tcpCounts } from './capture-health';
import { encodeForegroundFlag, isLegacyExpandSupported } from '../engine/collapse-shortcut';
import { PcapngTail } from './pcapng-tail';
import { FlowEvent, FlowTracker } from './flows';
import { BattleLifecycleDetector, LifecycleOptions } from './lifecycle';
import { VideoRecorder, findFfmpeg, VideoStats } from './video';
import { listWindows, WindowGrabber } from './windows';
import { pickAutoGameWindow } from '../main/overlay-geometry';
import { extractPrematchBanFrames, framesFromPackets, framesFromPcapng } from '../engine/convert';
import { readPcapng, type PcapPacket } from '../engine/pcapng';
import { writeRecord } from '../engine/record';
import { DEFAULT_BATTLE_PORTS, DEFAULT_ROOM_PORTS, formatBattlePorts, isLoopbackIp, l3Of, parseBattlePorts, PortSpec, tcpOf } from '../engine/net';
import { ProxyFlowRouter } from '../engine/proxy-flow';
import { parseRoomBanPool } from '../engine/parsers';
import { detectSeat } from '../engine/engine';
import type { Frame } from '../engine/engine';

export type LivePhase = 'idle' | 'starting' | 'waiting' | 'playing' | 'finishing' | 'saved' | 'error';

export interface LiveStatus {
  captureWarning?: string;
  phase: LivePhase;
  message: string;
  /** 当前对局（或监听会话）目录 */
  dir: string | null;
  window: { title: string; hwnd: string; method: string } | null;
  video: (VideoStats & { file: string | null }) | null;
  capture: { status: string; pcap: string | null; detail: string } | null;
  frames: number;
  gaps: number;
  match: { startedAt: string | null; endedAt: string | null; midJoin?: boolean } | null;
  /** 本机座位（识别出来才有） */
  seat?: number | null;
  record: string | null;
  /** 本次持续监听会话已累计保存的对局数 */
  savedCount?: number;
  /** 是否持续监听（一局结束后保持等待下一局） */
  continuous?: boolean;
  /** 本次监听是否开启录像 */
  recordVideo?: boolean;
  error: string | null;
}

export interface StartOptions {
  hwnd?: string;
  title?: string;
  captureMethod?: string;
  /** 未手动指定 hwnd（选择「自动识别游戏窗口」）时的窗口查找回调；缺省使用 listWindows + isAutoGameWindow */
  resolveWindow?: () => Promise<{ hwnd: string; title?: string } | null>;
  /** 是否同步录制游戏画面；默认 false（关闭录像） */
  recordVideo?: boolean;
  /** 是否持续监听（一局结束后自动保存并继续等待下一局）；默认 true */
  continuous?: boolean;
  fps?: number;
  bitrateKbps?: number;
  quality?: number;
  width?: number;
  height?: number;
  preset?: string;
  seat?: number;
  /** 抓包网卡序号（ak-cap / dumpcap -D 的第几项）；不传就自动挑 */
  ifIndex?: number;
  ifName?: string;
  /** 抓包后端：auto（优先 Npcap，缺失/失败自动回退 Windows 原生 ETW）/ npcap / etw */
  captureBackend?: CaptureBackend;
  /** 战斗服端口（支持单个、逗号列表或区间，如 "6100-6109"）；默认 6100-6109 */
  ports?: PortSpec;
  /** 房间服端口（赛前 Ban 位识别，默认 6000-6009；传 false 可关闭） */
  roomPorts?: PortSpec | false;
  /** 录像：默认只在「开局 → 结束」期间录，可强制全程（仅 recordVideo=true 时生效） */
  recordLobby?: boolean;
  /** 可选覆盖对局生命周期超时参数（主要用于测试） */
  lifecycle?: LifecycleOptions;
  /** 对局结束后按策略/盟约/通关情况生成语义文件名（不含扩展名） */
  nameForRecord?: (frames: Frame[], seat: number, stamp: string, interrupted: boolean) => string | null;
  /** 对局结束后识别游戏数据版本写入记录头（如 V3_1_1） */
  versionForRecord?: (frames: Frame[]) => string | undefined;
  /** 可选运行日志回调（记录网卡/抓包进程/首批包与生命周期事件，绝不含原始包体）。 */
  onLog?: (level: 'info' | 'warn' | 'error', msg: string, meta?: Record<string, unknown>) => void;
  /** 运行中轮询抓包进程健康态的间隔毫秒（默认 1500ms，单测可缩短）。 */
  captureHealthIntervalMs?: number;
  /** 触发 UAC 提权时的父窗口 HWND（十进制），让 UAC 锚定在主控窗正前方。 */
  parentHwnd?: string;
  dataDir: string;      // <项目>/data
  recordsDir: string;   // <项目>/records
  scriptDir: string;    // <项目>/scripts
}

function formatStamp(d: Date): string {
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}_${p(d.getHours())}-${p(d.getMinutes())}-${p(d.getSeconds())}`;
}

export class LiveSession extends EventEmitter {
  private status: LiveStatus = {
    phase: 'idle',
    message: '未监听',
    dir: null,
    window: null,
    video: null,
    capture: null,
    frames: 0,
    gaps: 0,
    match: null,
    record: null,
    savedCount: 0,
    continuous: true,
    recordVideo: false,
    error: null,
  };
  private grabber: WindowGrabber | null = null;
  private capture: LiveCapture | null = null;
  private video: VideoRecorder | null = null;
  private timer: NodeJS.Timeout | null = null;
  private hotkeyTimer: NodeJS.Timeout | null = null;
  private hotkeyOffset = 0;
  private hotkeyPartial = '';
  private captureHotkeysReady = false;
  private captureCollapseReady = false;
  private captureExpandReady = false;
  private captureHotkeyVkReady = false;
  private collapseBinding = 0;
  private expandBinding = 0;
  private tail: PcapngTail | null = null;
  private flows = new FlowTracker(DEFAULT_BATTLE_PORTS);
  private roomFlows: FlowTracker | null = new FlowTracker(DEFAULT_ROOM_PORTS);
  private proxyFlows = new ProxyFlowRouter(DEFAULT_BATTLE_PORTS, DEFAULT_ROOM_PORTS);
  private lifecycle = new BattleLifecycleDetector();
  private opts: StartOptions | null = null;
  private continuous = true;
  private recordVideo = false;
  /** 用户未显式指定窗口（选择「自动识别游戏窗口」），允许启动时与每局开局时动态查找/重连游戏窗口 */
  private autoWindow = false;
  private videoStarting = false;
  /** 整次监听会话的根抓包时间戳与目录（battle.pcapng 所在目录） */
  private stamp = '';
  private captureDir = '';
  private tag = '';
  /** 当前单局的时间戳、目录与原始抓包缓存 */
  private matchCount = 0;
  private matchStamp = '';
  private matchDir = '';
  private lastStampUsed = '';
  private waitingPackets: Array<{ flow: string; pkt: PcapPacket }> = [];
  private matchPackets: PcapPacket[] = [];
  /** 上一局已结算但游戏仍停留在结算画面未断开的旧 TCP 四元组，waiting 态下忽略其残余心跳/尾包 */
  private endedFlowKeys = new Set<string>();
  private frameBuffer: Frame[] = [];
  private roomFrameBuffer: Array<{ flow: string; frame: Frame }> = [];
  /** 赛前阶段捕获的去重 Ban 位帧（房间服 s2c:802，仅 waiting 态维护，进战斗后冻结进 matchPrematchFrames） */
  private prematchFrames: Frame[] = [];
  private prematchFlow = '';
  private prematchBanSig = '';
  private prematchUpdatedAt = 0;
  private prematchClosedAt = 0;
  private matchPrematchFrames: Frame[] = [];
  private savedCount = 0;
  private lastSavedFile: string | null = null;
  private matchFinalizing = false;
  private matchFinalizeTask: Promise<void> | null = null;
  private stopping = false;
  private finishTask: Promise<LiveStatus> | null = null;
  private captureAbortError: string | null = null;
  private lastCaptureHealthAt = 0;
  private loggedFirstBattlePkt = false;
  private loggedFirstRoomPkt = false;
  private loggedFirstFrame = false;
  private loggedEtwStats = false;
  private etwSnapshot?: string;
  private usingEtw = false;
  private health?: MatchHealth;
  // Session totals before ACK filtering. Proxy frames are included in MatchHealth, not port totals.
  private directTcp = { battle: tcpCounts(), room: tcpCounts() };
  private detectedLocalProxy: string | null = null;
  private detectedLoopbackKind: string | null = null;
  private warnedProxyLoopbackOff = false;
  private loggedUnrecognizedProxy = false;

  constructor(private readonly captureScript: string, private readonly preferredCapturerExe?: string) {
    super();
  }

  private log(level: 'info' | 'warn' | 'error', msg: string, meta?: Record<string, unknown>): void {
    this.opts?.onLog?.(level, msg, meta);
  }

  /** 返回当前会话抓包脚本日志路径（供主进程在异常或结束时镜像进本体日志）。 */
  captureLogFile(): string | null {
    return this.capture?.logFile ?? (this.captureDir ? path.join(this.captureDir, 'live-capture.log') : null);
  }

  private pcapSizeBytes(): number {
    const f = this.capture?.pcapFile ?? (this.captureDir ? path.join(this.captureDir, 'battle.pcapng') : '');
    if (!f) return 0;
    try {
      return fs.statSync(f).size;
    } catch {
      return 0;
    }
  }

  get current(): LiveStatus {
    if (this.video) {
      const v = this.video.stats();
      this.status.video = { ...v, file: this.status.video?.file ?? null };
    }
    return { ...this.status };
  }

  private emitStatus(message?: string, phase?: LivePhase): void {
    if (phase) this.status.phase = phase;
    if (this.status.phase !== 'playing') delete this.status.captureWarning;
    if (message) this.status.message = message;
    this.emit('status', this.current);
  }

  /** 生成与上次不重名且保持 YYYY-MM-DD_HH-MM-SS 格式的时间戳（便于复盘按前缀关联同局录像）。 */
  private allocateMatchStamp(): string {
    const baseMs = Date.now();
    for (let offsetSec = 0; offsetSec < 60; offsetSec++) {
      const candidate = formatStamp(new Date(baseMs + offsetSec * 1000));
      const candidateDir = this.opts ? path.join(this.opts.recordsDir, 'live', candidate) : '';
      if (candidate !== this.lastStampUsed && (!candidateDir || !fs.existsSync(candidateDir))) {
        this.lastStampUsed = candidate;
        return candidate;
      }
    }
    const fallback = `${formatStamp(new Date(baseMs))}_${this.matchCount + 1}`;
    this.lastStampUsed = fallback;
    return fallback;
  }

  async start(opts: StartOptions): Promise<LiveStatus> {
    if (this.status.phase !== 'idle' && this.status.phase !== 'error') {
      throw new Error(`当前已有会话（${this.status.phase}）`);
    }
    this.opts = opts;
    this.continuous = opts.continuous !== false;
    this.recordVideo = Boolean(opts.recordVideo);
    this.stopping = false;
    this.finishTask = null;
    this.captureAbortError = null;
    this.lastCaptureHealthAt = 0;
    this.loggedFirstBattlePkt = false;
    this.loggedFirstRoomPkt = false;
    this.loggedFirstFrame = false;
    this.loggedEtwStats = false;
    this.etwSnapshot = undefined;
    this.health = undefined;
    this.directTcp = { battle: tcpCounts(), room: tcpCounts() };
    this.detectedLocalProxy = null;
    this.detectedLoopbackKind = null;
    this.warnedProxyLoopbackOff = false;
    this.loggedUnrecognizedProxy = false;
    this.matchFinalizing = false;
    this.matchFinalizeTask = null;
    this.videoStarting = false;
    this.hotkeyOffset = 0;
    this.hotkeyPartial = '';
    this.matchCount = 0;
    this.savedCount = 0;
    this.lastSavedFile = null;
    this.waitingPackets = [];
    this.matchPackets = [];
    this.endedFlowKeys.clear();
    this.frameBuffer = [];
    this.roomFrameBuffer = [];
    this.clearPrematchState();
    this.matchPrematchFrames = [];
    this.lastStampUsed = '';

    this.stamp = this.allocateMatchStamp();
    this.tag = `live-${this.stamp}`;
    this.captureDir = path.join(opts.recordsDir, 'live', this.stamp);
    this.matchStamp = this.stamp;
    this.matchDir = this.captureDir;
    fs.mkdirSync(this.captureDir, { recursive: true });

    const hwnd = (opts.hwnd ?? '').trim();
    const title = (opts.title ?? '').trim();
    this.autoWindow = !hwnd;
    this.status = {
      phase: 'starting',
      message: this.recordVideo ? (hwnd ? '正在连接游戏窗口…' : '正在自动识别游戏窗口…') : '正在准备抓包…',
      dir: this.captureDir,
      window: hwnd ? { title, hwnd, method: this.recordVideo ? '' : 'disabled' } : null,
      video: null,
      capture: null,
      frames: 0,
      gaps: 0,
      match: null,
      record: null,
      savedCount: 0,
      continuous: this.continuous,
      recordVideo: this.recordVideo,
      error: null,
    };
    this.emitStatus();

    // 1) 仅开启录像时才打开窗口抓帧器；选择「自动识别游戏窗口」时优先立即匹配，若游戏尚未启动或最小化则延后至开局时自动吸附
    //    非全程录像模式下探测通过后立即 suspend() 释放 WGC 会话，避免等待开局期间空跑 DWM 采集影响桌面流畅度。
    if (this.recordVideo) {
      const targetFps = opts.fps ?? 20;
      const targetSize = this.targetGrabSize();
      if (!this.autoWindow) {
        this.grabber = await WindowGrabber.open(hwnd, opts.captureMethod, undefined, targetFps, targetSize);
        this.status.window = { title, hwnd, method: this.grabber.method };
        if (!opts.recordLobby && typeof this.grabber.suspend === 'function') {
          await this.grabber.suspend();
        }
        this.emitStatus(`窗口已连接（${this.grabber.method}）`);
      } else {
        const res = await this.tryAttachAutoWindow();
        if (res.status === 'attached') {
          if (!opts.recordLobby && this.grabber && typeof this.grabber.suspend === 'function') {
            await this.grabber.suspend();
          }
          this.emitStatus(`已自动识别游戏窗口：${this.status.window!.title}（${this.grabber!.method}）`);
        } else if (res.status === 'busy') {
          this.emitStatus(`已发现窗口「${res.title}」，暂不可抓帧（可能最小化中），将在开局时自动重试录像…`);
        } else {
          this.emitStatus('暂未检测到游戏窗口，将在游戏启动/开局时自动识别并录像…');
        }
      }
    }

    // 2) 提权被动抓包：内置 ak-cap.exe（Npcap 优先 + Windows 原生 ETW 免驱动自动兜底；未编时回退 dumpcap.exe）
    const builtinExe =
      this.preferredCapturerExe && this.preferredCapturerExe.toLowerCase().endsWith('.exe')
        ? this.preferredCapturerExe
        : undefined;
    const rawCapturer = typeof findCapturer === 'function' ? findCapturer(builtinExe) : null;
    const capturer =
      rawCapturer?.kind === 'dumpcap' && (!this.captureScript || !fs.existsSync(this.captureScript))
        ? null
        : rawCapturer;
    if (typeof findCapturer === 'function' && !capturer) {
      throw new Error('缺少内置抓包组件 bin/ak-cap.exe（可能被安全软件误隔离），请检查程序目录或将其加入信任区');
    }
    const hasNpcap = npcapPresent();
    const hasEtw = typeof etwAvailable === 'function' && etwAvailable() && capturer?.kind === 'builtin';
    const reqBackend: CaptureBackend =
      typeof normalizeCaptureBackend === 'function'
        ? normalizeCaptureBackend(opts.captureBackend)
        : opts.captureBackend === 'npcap' || opts.captureBackend === 'etw'
          ? opts.captureBackend
          : 'auto';

    if (reqBackend === 'etw' && !hasEtw) {
      throw new Error('Windows 原生免驱动抓包不可用（缺少内置 ak-cap.exe 或系统 ndiscap.sys 组件），请改用 Npcap 模式');
    }
    if (reqBackend === 'npcap' && !hasNpcap) {
      throw new Error('缺少 Npcap 驱动：请前往 https://npcap.com/ 下载并安装官方 Npcap，或将抓包模式切换为「Windows 原生（免 Npcap）」');
    }
    if (reqBackend === 'auto' && !hasNpcap && !hasEtw) {
      throw new Error('缺少 Npcap 驱动且系统原生抓包不可用：请前往 https://npcap.com/ 下载并安装官方 Npcap（约 1 MB，无需安装 Wireshark；装完重启一次）');
    }

    const effectiveBackend: CaptureBackend =
      reqBackend === 'etw' ? 'etw' : reqBackend === 'npcap' ? 'npcap' : hasNpcap ? 'auto' : 'etw';
    const ifaces = await listInterfaces(true, builtinExe, effectiveBackend);
    const fellBackToEtw =
      effectiveBackend === 'auto' && ifaces.length > 0 && ifaces.every((i) => i.backend === 'etw');
    const resolvedBackend: CaptureBackend = fellBackToEtw ? 'etw' : effectiveBackend;
    const isEtwMode = resolvedBackend === 'etw';
    const compatibleIfName =
      opts.ifName &&
      (isEtwMode ? /^etw:/i.test(opts.ifName) : !/^etw:/i.test(opts.ifName))
        ? opts.ifName
        : undefined;
    let iface = compatibleIfName
      ? ifaces.find((i) => i.name.toLowerCase() === compatibleIfName.toLowerCase())
      : (!isEtwMode && opts.ifIndex != null && opts.ifIndex > 0 && !opts.ifName
          ? ifaces.find((i) => i.index === opts.ifIndex)
          : null) ??
        ifaces.find((i) => i.recommended) ??
        ifaces[0] ??
        null;
    if (!iface && isEtwMode) {
      iface = {
        index: 0,
        name: 'etw:all',
        desc: '全部网卡（Windows 原生免驱动）',
        ip: '',
        virtual: false,
        recommended: true,
        backend: 'etw',
      };
    }
    if (!iface && compatibleIfName) throw new Error('所选网卡已不可用，请刷新网卡列表后重新选择');
    if (!iface) throw new Error('找不到可抓包的网卡（抓包器未枚举到可用接口）');
    const battlePorts = parseBattlePorts(opts.ports);
    const roomPorts = opts.roomPorts === false ? null : parseBattlePorts(opts.roomPorts ?? DEFAULT_ROOM_PORTS);
    const capturePorts = roomPorts ? new Set<number>([...roomPorts, ...battlePorts]) : battlePorts;
    const portsSpec = formatBattlePorts(capturePorts);
    this.flows = new FlowTracker(battlePorts);
    this.roomFlows = roomPorts ? new FlowTracker(roomPorts) : null;
    this.proxyFlows = new ProxyFlowRouter(battlePorts, roomPorts ?? DEFAULT_ROOM_PORTS);
    this.lifecycle = new BattleLifecycleDetector(opts.lifecycle);
    const elevated = typeof checkProcessElevated === 'function' ? await checkProcessElevated(builtinExe) : false;
    this.captureHotkeysReady = false;
    this.captureCollapseReady = false;
    this.captureExpandReady = false;
    this.captureHotkeyVkReady = false;
    this.collapseBinding = 0;
    this.expandBinding = 0;
    this.capture = new LiveCapture({
      dir: this.captureDir,
      tag: this.tag,
      ifIndex: iface.index,
      ifName: iface.name,
      ports: portsSpec,
      backend: resolvedBackend,
      scriptPath: this.captureScript,
      capturerPath: capturer?.exe,
      elevated,
      parentHwnd: opts.parentHwnd,
    });
    const ifLabel = `${iface.desc || iface.index}${iface.ip ? ` / ${iface.ip}` : ''}`;
    this.log('info', 'capture starting', {
      tag: this.tag,
      backend: resolvedBackend,
      requestedBackend: reqBackend,
      fellBackToEtw,
      ifIndex: iface.index,
      ifDesc: iface.desc,
      ifIp: iface.ip,
      ifVirtual: iface.virtual,
      ifRecommended: iface.recommended,
      ports: portsSpec,
      elevated,
      capturer: capturer?.kind ?? 'unknown',
      autoWindow: this.autoWindow,
      recordVideo: this.recordVideo,
      continuous: this.continuous,
    });
    this.emitStatus(
      elevated
        ? `正在启动抓包（已管理员权限 · ${isEtwMode ? 'Windows 原生免驱动' : `网卡：${ifLabel}`}）…`
        : `正在请求管理员权限抓包（${isEtwMode ? 'Windows 原生免驱动' : `网卡：${ifLabel}`}）…`,
    );
    this.capture.start();
    // UAC 可能缩在任务栏闪盾牌或被游戏窗口遮挡：12 秒后换一句明确提示，别让界面看着像卡死
    const hint = setTimeout(() => {
      if (this.status.phase === 'starting') {
        this.log('warn', 'capture start slow (>12s)', { elevated, status: this.capture?.status().status });
        this.emitStatus(
          elevated
            ? '抓包进程启动较慢，正在等待就绪（如持续超时请检查安全软件是否拦截）…'
            : '等待管理员授权：请查看屏幕或底部任务栏闪烁的「盾牌」图标并点「是」（或以管理员身份运行本程序）',
        );
      }
    }, 12000);
    let runningDetail = '';
    try {
      const runningSt = await this.capture.waitRunning(60000, (st) => {
        if (this.status.phase === 'starting' && st.detail) {
          this.log('info', 'capture status', { status: st.status, detail: st.detail });
          this.emitStatus(`抓包准备中：${st.detail}`);
        }
      });
      runningDetail = runningSt.detail || '';
      this.captureCollapseReady = runningSt.collapseHotkey === true;
      this.captureExpandReady = runningSt.expandHotkey === true;
      this.captureHotkeyVkReady = runningSt.hotkeyVk === true;
      this.detectedLoopbackKind = runningSt.loopback ?? null;
      this.detectedLocalProxy = runningSt.localProxy ?? null;
      const actualBackend = /backend=etw\b/i.test(runningDetail)
        ? 'etw'
        : /backend=npcap\b/i.test(runningDetail)
          ? 'npcap'
          : isEtwMode
            ? 'etw'
            : 'npcap';
      this.usingEtw = actualBackend === 'etw';
      this.log('info', 'capture running', {
        backend: actualBackend,
        loopback: this.detectedLoopbackKind,
        localProxy: this.detectedLocalProxy,
        detail: runningDetail,
        pcap: this.capture.pcapFile,
      });
    } finally {
      clearTimeout(hint);
    }
    const usedEtw = /backend=etw\b/i.test(runningDetail) || isEtwMode;
    const autoFallbackEtw = (usedEtw && !isEtwMode) || fellBackToEtw;
    this.lastCaptureHealthAt = Date.now();
    this.status.capture = { status: 'running', pcap: this.capture.pcapFile, detail: runningDetail };

    // 3) 增量读 pcapng，纯战斗服 TCP 协议驱动实时状态与开局/结束
    this.tail = new PcapngTail(this.capture.pcapFile);
    this.timer = setInterval(() => this.pump(), 250);
    this.timer.unref?.();

    // 3b) 增量消费提权抓包器写入的热键事件，在 emitStatus('waiting') 前就绪，确保热键交接零盲区
    if (typeof this.capture.hotkeyFile === 'string') {
      this.hotkeyOffset = 0;
      this.hotkeyPartial = '';
      this.hotkeyTimer = setInterval(() => this.drainHotkeys(), 35);
      this.hotkeyTimer.unref?.();
      this.captureHotkeysReady = true;
    }

    const modeNote = this.continuous ? '等待对局开始（持续监听中）' : '等待对局开始';
    const startLabel = autoFallbackEtw
      ? '已自动切换 Windows 原生免驱动'
      : usedEtw
        ? iface.name === 'etw:all'
          ? 'Windows 原生免驱动 · 全部网卡'
          : `Windows 原生免驱动 · ${iface.desc || '全部网卡'}`
        : ifLabel;
    this.emitStatus(`抓包已启动（${startLabel}），${modeNote}`, 'waiting');

    if (this.recordVideo && opts.recordLobby) await this.startVideo();
    return this.current;
  }

  /** 当前会话是否存在运行中的提权热键桥（仅在 ak-cap.exe 已进入 running 且尚未完全退出前为 true）。 */
  hasElevatedHotkeys(): boolean {
    return Boolean(this.capture && this.captureHotkeysReady && typeof this.capture.setEscapeCapture === 'function');
  }

  /** 旧版 ak-cap 和 dumpcap 回退脚本由 Electron 单独托管收起键。 */
  hasElevatedCollapse(): boolean {
    return this.hasElevatedHotkeys() && this.captureCollapseReady;
  }

  /** 支持自定义展开敌情 / Ban 位快捷键的提权桥能力位。 */
  hasElevatedExpand(): boolean {
    return this.hasElevatedHotkeys() && this.captureExpandReady;
  }

  /** 支持全保守白名单 VK（非仅 F 键）收起+展开双键的提权桥能力位（ak-cap >= 0.4.5）。 */
  hasElevatedHotkeyVk(): boolean {
    return this.hasElevatedHotkeys() && this.captureHotkeyVkReady;
  }

  /** 仅游戏或悬浮层在前台时注册，失焦、进入预览或停止时释放。 */
  setForegroundCapture(active: boolean, accelerator = 'F7', expandAccelerator?: string): void {
    if (!this.capture || typeof this.capture.setForegroundCapture !== 'function') return;
    const on = Boolean(active) && !this.stopping;
    if (!on) {
      this.collapseBinding = 0;
      this.expandBinding = 0;
      this.capture.setForegroundCapture(false);
      return;
    }
    const useV3 = this.hasElevatedHotkeyVk();
    const effCollapse = this.hasElevatedCollapse() || useV3 ? accelerator : '';
    const rawExpand = expandAccelerator ?? '`';
    const effExpand = useV3
      ? rawExpand
      : this.hasElevatedExpand()
        ? (isLegacyExpandSupported(rawExpand) ? rawExpand : '')
        : undefined;
    const encoded = encodeForegroundFlag(effCollapse, effExpand, useV3 ? { v3: true } : undefined);
    this.collapseBinding = this.capture.setForegroundCapture(true, effCollapse, effExpand, useV3 ? { v3: true } : undefined);
    this.expandBinding = useV3 || this.hasElevatedExpand() ? encoded.expandBinding : 0;
  }

  /** 通知提权热键桥动态注册/注销 Escape（仅在悬浮层展开下拉栏/弹窗/解锁态时开启）。 */
  setEscapeCapture(active: boolean): void {
    if (!this.capture || typeof this.capture.setEscapeCapture !== 'function') return;
    this.capture.setEscapeCapture(Boolean(active) && !this.stopping);
  }

  private drainHotkeys(): void {
    if (!this.capture || this.stopping || typeof this.capture.hotkeyFile !== 'string') return;
    const file = this.capture.hotkeyFile;
    let size = 0;
    try {
      size = fs.statSync(file).size;
    } catch {
      return;
    }
    if (size < this.hotkeyOffset) {
      this.hotkeyOffset = 0;
      this.hotkeyPartial = '';
    }
    if (size <= this.hotkeyOffset) return;
    const toRead = Math.min(size - this.hotkeyOffset, 65536);
    let fd = -1;
    try {
      fd = fs.openSync(file, 'r');
      const buf = Buffer.allocUnsafe(toRead);
      const n = fs.readSync(fd, buf, 0, toRead, this.hotkeyOffset);
      if (n <= 0) return;
      this.hotkeyOffset += n;
      const text = this.hotkeyPartial + buf.subarray(0, n).toString('utf8');
      const lines = text.split(/\r?\n/);
      this.hotkeyPartial = lines.pop() ?? '';
      for (const raw of lines) {
        const line = raw.trim();
        if (!line) continue;
        try {
          const ev = JSON.parse(line) as { k?: string; fg?: string; t?: number; binding?: number };
          if (ev.k === 'Collapse' && (!this.collapseBinding || ev.binding !== this.collapseBinding)) continue;
          if (ev.k === '`' && (this.captureExpandReady || this.captureHotkeyVkReady) && (!this.expandBinding || ev.binding !== this.expandBinding)) continue;
          if (typeof ev.k === 'string' && ev.k) {
            this.emit('hotkey', {
              key: ev.k,
              fg: typeof ev.fg === 'string' ? ev.fg : String(ev.fg ?? ''),
              t: typeof ev.t === 'number' ? ev.t : Date.now(),
            });
          }
        } catch {
          /* ignore malformed line */
        }
      }
    } catch {
      /* 文件正被追加写入，下一拍再读 */
    } finally {
      if (fd >= 0) {
        try { fs.closeSync(fd); } catch { /* ignore */ }
      }
    }
  }

  private clearPrematchState(): void {
    this.prematchFrames = [];
    this.prematchFlow = '';
    this.prematchBanSig = '';
    this.prematchUpdatedAt = 0;
    this.prematchClosedAt = 0;
  }

  /** 从 battle.pcapng 读取所有新增包，按端口分轨重组房间服（赛前 Ban 位）与战斗服流。 */
  private drainPcap(flowEvents: FlowEvent[], tickFlows?: Set<string>, roomEvents?: FlowEvent[]): boolean {
    if (!this.tail) return false;
    let hadBattleTraffic = false;
    const isWaiting = this.lifecycle.phase === 'waiting';
    let latestWaitingTs = 0;
    try {
      for (const pkt of this.tail.readNew()) {
        const ip = l3Of(pkt.linktype, pkt.data);
        const tcp = tcpOf(ip);
        if (!tcp) continue;
        const toBattle = this.flows.ports.has(tcp.dport);
        const fromBattle = this.flows.ports.has(tcp.sport);
        if (toBattle || fromBattle) {
          countTcp(this.directTcp.battle, toBattle, tcp.payload.length);
        } else if (this.roomFlows && (this.roomFlows.ports.has(tcp.dport) || this.roomFlows.ports.has(tcp.sport))) {
          countTcp(this.directTcp.room, this.roomFlows.ports.has(tcp.dport), tcp.payload.length);
        }
        // 保留负载包与 SYN/FIN/RST 控制包，供序列号对齐和连接断开检测
        if (!tcp.payload.length && (tcp.flags & 0x07) === 0) continue;

        if (!toBattle && !fromBattle) {
          let handledRoomPort = false;
          // 房间服分轨（6000-6009）：仅在 waiting 态抽取赛前 Ban 位帧，完全不触碰战斗服状态机
          if (this.roomFlows) {
            const toRoom = this.roomFlows.ports.has(tcp.dport);
            const fromRoom = this.roomFlows.ports.has(tcp.sport);
            if (toRoom || fromRoom) {
              handledRoomPort = true;
              if (isWaiting) {
                const roomCanonical =
                  toRoom && !fromRoom
                    ? `${tcp.src}:${tcp.sport}->${tcp.dst}:${tcp.dport}`
                    : `${tcp.dst}:${tcp.dport}->${tcp.src}:${tcp.sport}`;
                if (!this.loggedFirstRoomPkt) {
                  this.loggedFirstRoomPkt = true;
                  this.log('info', 'first room tcp packet', {
                    linktype: pkt.linktype,
                    dport: toRoom ? tcp.dport : tcp.sport,
                    payloadLen: tcp.payload.length,
                    pcapBytes: this.pcapSizeBytes(),
                  });
                }
                const tmp: Frame[] = [];
                this.roomFlows.push(
                  {
                    ts: pkt.ts,
                    src: tcp.src,
                    sport: tcp.sport,
                    dst: tcp.dst,
                    dport: tcp.dport,
                    seq: tcp.seq,
                    flags: tcp.flags,
                    payload: tcp.payload,
                  },
                  tmp,
                  roomEvents,
                );
                for (const rf of tmp) {
                  if (rf.dir === 's2c' && rf.msg === 802) {
                    this.roomFrameBuffer.push({ flow: roomCanonical, frame: rf });
                  }
                }
              }
            }
          }

          // 本地代理回环分轨（127.0.0.1 <-> 127.0.0.1，如 UU 加速器 127.0.0.1:1111）：按协议内容自动认流分轨
          if (!handledRoomPort && isLoopbackIp(tcp.src) && isLoopbackIp(tcp.dst)) {
            const fwdKey = `${tcp.src}:${tcp.sport}->${tcp.dst}:${tcp.dport}`;
            const revKey = `${tcp.dst}:${tcp.dport}->${tcp.src}:${tcp.sport}`;
            if (isWaiting && (this.endedFlowKeys.has(fwdKey) || this.endedFlowKeys.has(revKey))) {
              const isFreshSyn = (tcp.flags & 0x12) === 0x02;
              const isClose = (tcp.flags & 0x05) !== 0;
              if (isFreshSyn) {
                this.endedFlowKeys.delete(fwdKey);
                this.endedFlowKeys.delete(revKey);
              } else {
                if (isClose) {
                  this.endedFlowKeys.delete(fwdKey);
                  this.endedFlowKeys.delete(revKey);
                }
                continue;
              }
            }

            const res = this.proxyFlows.push(
              {
                ts: pkt.ts,
                src: tcp.src,
                sport: tcp.sport,
                dst: tcp.dst,
                dport: tcp.dport,
                seq: tcp.seq,
                flags: tcp.flags,
                payload: tcp.payload,
              },
              pkt,
            );
            if (res.classified) {
              this.log('info', 'local proxy flow classified', res.classified);
            }
            if (isWaiting && res.roomFrames.length) {
              if (!this.loggedFirstRoomPkt) {
                this.loggedFirstRoomPkt = true;
                this.log('info', 'first room tcp packet', {
                  linktype: pkt.linktype,
                  viaProxy: true,
                  flow: res.canonicalFlow,
                  payloadLen: tcp.payload.length,
                  pcapBytes: this.pcapSizeBytes(),
                });
              }
              for (const rf of res.roomFrames) {
                if (rf.frame.dir === 's2c' && rf.frame.msg === 802) {
                  this.roomFrameBuffer.push(rf);
                }
              }
            }
            if (isWaiting && roomEvents && res.roomEvents.length) {
              roomEvents.push(...res.roomEvents);
            }
            if (res.battleEvents.length) {
              flowEvents.push(...res.battleEvents);
            }
            if (res.battleFrames.length) {
              this.frameBuffer.push(...res.battleFrames);
            }
            if (res.battlePackets.length || res.role === 'battle') {
              hadBattleTraffic = true;
              if (!this.loggedFirstBattlePkt) {
                this.loggedFirstBattlePkt = true;
                this.log('info', 'first battle tcp packet', {
                  linktype: pkt.linktype,
                  viaProxy: true,
                  flow: res.canonicalFlow,
                  payloadLen: tcp.payload.length,
                  flags: tcp.flags,
                  pcapBytes: this.pcapSizeBytes(),
                });
              }
              if (res.canonicalFlow) tickFlows?.add(res.canonicalFlow);
              for (const bp of res.battlePackets) {
                if (isWaiting) {
                  this.waitingPackets.push(bp);
                  if (bp.pkt.ts > latestWaitingTs) latestWaitingTs = bp.pkt.ts;
                } else {
                  this.matchPackets.push(bp.pkt);
                }
              }
            }
            const totalGaps = this.flows.gaps + this.proxyFlows.gaps;
            if (totalGaps !== this.status.gaps) this.status.gaps = totalGaps;
          }
          continue;
        }
        const canonical =
          toBattle && !fromBattle
            ? `${tcp.src}:${tcp.sport}->${tcp.dst}:${tcp.dport}`
            : `${tcp.dst}:${tcp.dport}->${tcp.src}:${tcp.sport}`;

        // 持续监听回到 waiting 态时，跳过上一局已结算的旧连接残余包（结算界面会持续发心跳直到退回大厅）
        if (isWaiting && canonical && this.endedFlowKeys.has(canonical)) {
          const isSyn = (tcp.flags & 0x02) !== 0;
          const isClose = (tcp.flags & 0x05) !== 0;
          if (isSyn) {
            // 极端情况同端口重新握手，视为新连接放行
            this.endedFlowKeys.delete(canonical);
          } else {
            if (isClose) this.endedFlowKeys.delete(canonical);
            continue;
          }
        }

        const before = this.flows.gaps;
        const matched = this.flows.push(
          {
            ts: pkt.ts,
            src: tcp.src,
            sport: tcp.sport,
            dst: tcp.dst,
            dport: tcp.dport,
            seq: tcp.seq,
            flags: tcp.flags,
            payload: tcp.payload,
          },
          this.frameBuffer,
          flowEvents,
        );
        if (matched) {
          hadBattleTraffic = true;
          if (!this.loggedFirstBattlePkt) {
            this.loggedFirstBattlePkt = true;
            this.log('info', 'first battle tcp packet', {
              linktype: pkt.linktype,
              dport: toBattle ? tcp.dport : tcp.sport,
              payloadLen: tcp.payload.length,
              flags: tcp.flags,
              pcapBytes: this.pcapSizeBytes(),
            });
          }
          if (canonical) tickFlows?.add(canonical);
          const copy: PcapPacket = { ts: pkt.ts, linktype: pkt.linktype, data: Buffer.from(pkt.data) };
          if (isWaiting) {
            this.waitingPackets.push({ flow: canonical, pkt: copy });
            if (pkt.ts > latestWaitingTs) latestWaitingTs = pkt.ts;
          } else {
            this.matchPackets.push(copy);
          }
        }
        if (this.flows.gaps !== before) this.status.gaps = this.flows.gaps + this.proxyFlows.gaps;
      }
    } catch {
      /* 文件正在写，下次再来 */
    }
    if (isWaiting && latestWaitingTs > 0 && this.waitingPackets.length > 32) {
      const cutoff = latestWaitingTs - 15;
      this.waitingPackets = this.waitingPackets.filter((entry) => entry.pkt.ts >= cutoff);
    }
    return hadBattleTraffic;
  }

  /** 每 250ms：读新包 → 分轨处理赛前 Ban 位与战斗帧 → 推进对局生命周期 → 定期核查抓包进程健康态。 */
  private pump(): void {
    if (!this.tail || !this.opts || this.matchFinalizing || this.stopping) return;
    const flowEvents: FlowEvent[] = [];
    const roomEvents: FlowEvent[] = [];
    const tickFlows = new Set<string>();
    const hadBattleTraffic = this.drainPcap(flowEvents, tickFlows, roomEvents);

    let batch: Frame[] = [];
    if (this.frameBuffer.length) {
      batch = this.frameBuffer;
      this.frameBuffer = [];
      if (!this.loggedFirstFrame) {
        this.loggedFirstFrame = true;
        const f0 = batch[0];
        this.log('info', 'first decoded battle frame', {
          dir: f0.dir,
          msg: f0.msg,
          len: f0.data.length,
          batchLen: batch.length,
        });
      }
    }

    const now = Date.now();
    const healthInterval = this.opts.captureHealthIntervalMs ?? 1500;
    if (
      this.capture &&
      typeof this.capture.status === 'function' &&
      now - this.lastCaptureHealthAt >= healthInterval
    ) {
      this.lastCaptureHealthAt = now;
      const cst = this.capture.status();
      if (cst.etwStats) this.etwSnapshot = cst.etwStats;
      if (cst.status === 'running' && cst.etwStats && !cst.etwWarmup && !this.loggedEtwStats) {
        this.loggedEtwStats = true;
        const pcapBytes = this.pcapSizeBytes();
        const empty = this.status.phase === 'waiting' && !this.loggedFirstRoomPkt && !this.loggedFirstBattlePkt &&
          pcapBytes === 48;
        this.log(empty ? 'warn' : 'info', 'ETW capture health', { stats: cst.etwStats, pcapBytes });
        if (empty && !this.detectedLocalProxy && !cst.localProxy) {
          this.emitStatus('暂未捕获对局数据。若已进入卫戍对局，请检查网卡或切换到 Npcap 驱动。尚未开局可继续等待。');
        }
      }
      if (cst.loopback && !this.detectedLoopbackKind) {
        this.detectedLoopbackKind = cst.loopback;
      }
      if (cst.localProxy && cst.localProxy !== this.detectedLocalProxy) {
        this.detectedLocalProxy = cst.localProxy;
        const lbKind = cst.loopback ?? this.detectedLoopbackKind ?? 'unknown';
        this.log('info', 'local proxy detected', { localProxy: cst.localProxy, loopback: lbKind });
        if (lbKind === 'off' && !this.warnedProxyLoopbackOff && this.status.phase === 'waiting') {
          this.warnedProxyLoopbackOff = true;
          this.emitStatus(
            `检测到游戏正在走本机代理（${cst.localProxy}），但当前环境回环抓包未就绪，可能无法捕获对局（请查看日志）`,
          );
        }
      }
      if (cst.status === 'error' || cst.status === 'stopped') {
        const detail = cst.detail?.trim() || (cst.status === 'error' ? '抓包进程异常退出' : '抓包进程已意外停止');
        this.captureAbortError = `抓包进程中途退出：${detail}`;
        this.status.capture = { status: cst.status, pcap: cst.pcap ?? this.capture.pcapFile, detail: cst.detail };
        this.log('error', 'capture exited unexpectedly mid-session', {
          captureStatus: cst.status,
          detail: cst.detail,
          pcapBytes: this.pcapSizeBytes(),
          frames: this.status.frames,
        });
        void this.finish();
        return;
      }
    }
    const wasWaiting = this.lifecycle.phase === 'waiting';

    // 先处理赛前房间服 Ban 位（仅 waiting 态有效），这样若同拍恰好开局也能带着 prematchFrames 进场
    if (wasWaiting) {
      this.processPrematchRoomFrames(roomEvents, now);
    } else if (this.roomFrameBuffer.length) {
      this.roomFrameBuffer = [];
    }

    if (
      !this.loggedUnrecognizedProxy &&
      !this.loggedFirstBattlePkt &&
      this.status.phase === 'waiting' &&
      this.proxyFlows.unrecognizedFlowCount > 0
    ) {
      // 游戏登录/反作弊等非卫戍二进制长连接也会经由加速器端口，此处仅静默落日志，避免等待期误弹告警；
      // 若最终整局 0 帧收尾或回环抓包未就绪，仍会在对应路径给出明确提示。
      this.loggedUnrecognizedProxy = true;
      this.log('info', 'ignored non-stronghold local proxy stream', {
        localProxy: this.detectedLocalProxy,
        loopback: this.detectedLoopbackKind,
        samples: this.proxyFlows.unrecognizedSamples,
      });
    }

    const actions = this.lifecycle.ingest({
      frames: batch,
      flowEvents,
      hadBattleTraffic,
      activeFlowCount: this.flows.activeFlowCount + this.proxyFlows.activeBattleFlowCount,
      now,
    });

    // 若本 tick 触发了开局，必须先发 match-start 让主进程重置引擎，再发出本批开局帧，避免跨局污染
    let startedThisTick = false;
    for (const action of actions) {
      if (action.type === 'start') {
        startedThisTick = true;
        this.onMatchStart(action.midJoin, action.detail, tickFlows);
      }
    }

    if (batch.length) {
      // 仍在 waiting 态的残余尾包（例如上一局迟到的 302 result）不推给引擎，防止破坏上一局定格画面
      if (!wasWaiting || startedThisTick) {
        this.status.frames += batch.length;
        this.emit('frames', batch);
      }
    }

    if (this.status.phase === 'playing') this.checkMatchHealth(batch, now);

    // waiting 态下没有活跃连接时，丢弃可能来自上一局的残留控制包
    if (
      this.lifecycle.phase === 'waiting' &&
      this.flows.activeFlowCount === 0 &&
      this.proxyFlows.activeBattleFlowCount === 0 &&
      this.waitingPackets.length
    ) {
      this.waitingPackets = [];
    }

    for (const action of actions) {
      // 结算包可立即确认整局结束；主动退局需等重连宽限期过后再通知。
      if ((action.type === 'ending' && action.reason === 'result') ||
          (action.type === 'end' && action.reason === 'flow-closed')) {
        this.emit('match-settled');
      }
      if (action.type === 'ending' || action.type === 'cancel-ending') {
        if (this.status.phase === 'playing') this.emitStatus(action.detail);
      } else if (action.type === 'end') {
        this.onMatchEnd(action.detail);
      }
    }
  }

  /** 从房间服 s2c:802 帧提取赛前 Ban 位，并在取消匹配/退房超时后自动清退。 */
  private processPrematchRoomFrames(roomEvents: readonly FlowEvent[], now: number): void {
    const roomBatch = this.roomFrameBuffer;
    this.roomFrameBuffer = [];
    for (const entry of roomBatch) {
      const parsed = parseRoomBanPool(entry.frame.data);
      if (!parsed || !parsed.sets.length) continue;
      const sig = parsed.sets.map((s) => `${s.index}:${s.bannedBonds.join(',')}`).join('|');
      this.prematchUpdatedAt = now;
      this.prematchClosedAt = 0;
      const flowChanged = Boolean(this.prematchFlow && this.prematchFlow !== entry.flow);
      this.prematchFlow = entry.flow;
      if (sig !== this.prematchBanSig || flowChanged) {
        this.prematchBanSig = sig;
        this.prematchFrames = [entry.frame];
        this.emit('prematch', { frames: [entry.frame], state: parsed.state });
        if (this.status.phase === 'waiting') {
          this.emitStatus('赛前已识别本局 Ban 位，等待进入对局…');
        }
      }
    }

    if (this.prematchFrames.length) {
      const closedPrematch =
        this.prematchFlow &&
        roomEvents.some((e) => e.flow === this.prematchFlow && (e.kind === 'fin' || e.kind === 'rst'));
      if (closedPrematch && !this.prematchClosedAt) {
        this.prematchClosedAt = now;
      }
      const closeTimedOut = this.prematchClosedAt > 0 && now - this.prematchClosedAt >= 15_000;
      const idleTimedOut = this.prematchUpdatedAt > 0 && now - this.prematchUpdatedAt >= 5 * 60_000;
      if (closeTimedOut || idleTimedOut) {
        this.clearPrematchState();
        this.emit('prematch-clear');
        if (this.status.phase === 'waiting') {
          const modeNote = this.continuous ? '等待对局开始（持续监听中）' : '等待对局开始';
          this.emitStatus(modeNote);
        }
      }
    }
  }

  private targetGrabSize(): { width: number; height: number } | null {
    const w = this.opts?.width ?? 1280;
    const h = this.opts?.height ?? 720;
    return w > 0 && h > 0 ? { width: w, height: h } : null;
  }

  private isGrabberAlive(): boolean {
    if (!this.grabber) return false;
    return typeof this.grabber.isAlive === 'function' ? this.grabber.isAlive() : true;
  }

  private async resolveAutoWindow(): Promise<{ hwnd: string; title: string } | null> {
    try {
      if (this.opts?.resolveWindow) {
        const hit = await this.opts.resolveWindow();
        if (hit?.hwnd && hit.hwnd.trim()) {
          return { hwnd: hit.hwnd.trim(), title: (hit.title ?? '').trim() || '明日方舟' };
        }
      } else if (typeof listWindows === 'function') {
        const wins = await listWindows();
        const hit = pickAutoGameWindow(wins);
        if (hit?.hwnd) {
          return { hwnd: hit.hwnd.trim(), title: hit.title.trim() || '明日方舟' };
        }
      }
    } catch {
      // 窗口枚举偶发异常时不阻塞监听与抓包
    }
    return null;
  }

  private async tryAttachAutoWindow(): Promise<
    | { status: 'attached' }
    | { status: 'not-found' }
    | { status: 'busy'; title: string; error: string }
  > {
    if (this.isGrabberAlive()) return { status: 'attached' };
    if (this.grabber) {
      this.grabber.close();
      this.grabber = null;
    }
    const found = await this.resolveAutoWindow();
    if (!found) {
      this.status.window = null;
      return { status: 'not-found' };
    }
    try {
      const opened = await WindowGrabber.open(
        found.hwnd,
        this.opts?.captureMethod,
        undefined,
        this.opts?.fps ?? 20,
        this.targetGrabSize(),
      );
      if (this.stopping) {
        opened.close();
        return { status: 'not-found' };
      }
      this.grabber = opened;
      this.status.window = { title: found.title, hwnd: found.hwnd, method: opened.method };
      return { status: 'attached' };
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      this.status.window = null;
      return { status: 'busy', title: found.title, error: msg };
    }
  }

  private async startVideo(): Promise<void> {
    if (!this.recordVideo || this.video || this.videoStarting || !this.opts || this.stopping || this.matchFinalizing) {
      return;
    }
    this.videoStarting = true;
    try {
      if (!this.isGrabberAlive()) {
        if (this.grabber) {
          this.grabber.close();
          this.grabber = null;
        }
        if (this.autoWindow) {
          const res = await this.tryAttachAutoWindow();
          if (res.status !== 'attached') {
            const reason =
              res.status === 'busy'
                ? `窗口「${res.title}」暂不可抓帧（${res.error}）`
                : '未自动识别到游戏窗口';
            if (!this.stopping && !this.matchFinalizing) {
              this.emitStatus(`${reason}，本局仅保存对局记录（未录像）`);
            }
            return;
          }
        } else {
          const hwnd = (this.opts.hwnd ?? '').trim();
          const title = (this.opts.title ?? '').trim();
          if (!hwnd) return;
          const opened = await WindowGrabber.open(
            hwnd,
            this.opts.captureMethod,
            undefined,
            this.opts.fps ?? 20,
            this.targetGrabSize(),
          );
          if (this.stopping) {
            opened.close();
            return;
          }
          this.grabber = opened;
          this.status.window = { title, hwnd, method: opened.method };
        }
      }
      if (
        this.stopping ||
        this.matchFinalizing ||
        (!this.opts.recordLobby && this.lifecycle.phase === 'waiting') ||
        !this.grabber
      ) {
        return;
      }
      const dir = this.matchDir || this.status.dir;
      if (!dir) return;
      fs.mkdirSync(dir, { recursive: true });
      const ext = findFfmpeg() ? 'mp4' : 'avi';
      const file = path.join(dir, `match.${ext}`);
      this.status.video = { frames: 0, dropped: 0, errors: 0, bytes: 0, ms: 0, encoder: 'idle', file };
      const width = this.opts.width ?? 1280;
      const height = this.opts.height ?? 720;
      const fps = this.opts.fps ?? 20;
      const bitrateKbps = this.opts.bitrateKbps ?? 2500;
      const quality = this.opts.quality ?? 80;
      const v = new VideoRecorder(
        {
          file,
          width,
          height,
          fps,
          bitrateKbps,
          quality,
        },
        () => (typeof this.grabber!.grabBmp === 'function' ? this.grabber!.grabBmp() : this.grabber!.grab()),
      );
      await v.start();
      // 若录像异步启动期间本局已收尾或已停止，立即收掉录像句柄
      if (this.stopping || this.matchFinalizing || (!this.opts.recordLobby && this.lifecycle.phase === 'waiting')) {
        await v.stop();
        return;
      }
      this.video = v;
      this.status.video.encoder = v.encoder;
      const resLabel = width > 0 && height > 0 ? `${height}p` : '原画';
      const rateLabel = `${(bitrateKbps / 1000).toFixed(1).replace(/\.0$/, '')}Mbps`;
      this.emitStatus(`录像中（${v.encoder === 'ffmpeg' ? `H.264 ${resLabel} ${fps}fps ${rateLabel}` : `MJPEG ${resLabel} ${fps}fps`}）`);
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      this.status.video = null;
      if (!this.stopping && !this.matchFinalizing) {
        this.emitStatus(`录像启动失败（${msg}），对局记录继续中`);
      }
    } finally {
      this.videoStarting = false;
    }
  }

  private reportHealth(reason: string, warn = false): void {
    this.log(warn ? 'warn' : 'info', 'capture diagnostics', {
      reason, matchIndex: this.matchCount, matchFrames: this.health && { ...this.health.frames },
      sessionDirectTcp: { battle: { ...this.directTcp.battle }, room: { ...this.directTcp.room } },
      sessionEtw: this.etwSnapshot,
    });
  }

  private checkMatchHealth(batch: readonly Frame[], now: number): void {
    const reason = this.health?.sample(batch, now);
    if (!reason) return;
    const warning = reason === 'one-way' || reason === 'persistent';
    this.reportHealth(reason, warning);
    if (reason === 'one-way') {
      this.status.captureWarning = '监听异常：近期仅解析到上行数据，无法同步棋盘和战况。' +
        (this.usingEtw ? '建议切换到 Npcap 并选择实际联网的网卡。' : '请检查所选网卡或切换到 Windows 免驱模式。');
      this.emitStatus();
    } else if (reason === 'recovered') {
      delete this.status.captureWarning;
      this.emitStatus();
    }
  }

  private onMatchStart(midJoin = false, detail = '对局开始', activeStartFlows?: ReadonlySet<string>): void {
    if (this.status.phase === 'playing' || this.status.phase === 'finishing' || this.stopping) return;
    this.matchCount += 1;
    this.health = new MatchHealth(Date.now());
    if (this.matchCount === 1) {
      this.matchStamp = this.stamp;
      this.matchDir = this.captureDir;
    } else {
      this.matchStamp = this.allocateMatchStamp();
      this.matchDir = path.join(this.opts!.recordsDir, 'live', this.matchStamp);
      fs.mkdirSync(this.matchDir, { recursive: true });
    }
    const keep =
      activeStartFlows && activeStartFlows.size > 0
        ? this.waitingPackets.filter((e) => activeStartFlows.has(e.flow))
        : this.waitingPackets;
    this.matchPackets = keep.map((e) => e.pkt);
    this.waitingPackets = [];
    const prematchFresh =
      !midJoin &&
      this.prematchFrames.length > 0 &&
      Date.now() - this.prematchUpdatedAt <= 5 * 60_000;
    this.matchPrematchFrames = prematchFresh ? this.prematchFrames.slice() : [];
    this.clearPrematchState();
    this.status.dir = this.matchDir;
    this.status.frames = 0;
    this.status.gaps = 0;
    this.status.seat = null;
    this.status.record = null;
    this.status.video = null;
    this.status.match = {
      startedAt: new Date().toISOString(),
      endedAt: null,
      ...(midJoin ? { midJoin: true } : {}),
    };

    this.log('info', 'match start', {
      matchIndex: this.matchCount,
      midJoin,
      detail,
      prematchFrames: this.matchPrematchFrames.length,
      pcapBytes: this.pcapSizeBytes(),
    });
    // 先通知主进程重置单局引擎/伤害窗/打点（携带赛前 Ban 位帧供无缝衔接），再发状态和开局帧
    this.emit('match-start', {
      matchIndex: this.matchCount,
      stamp: this.matchStamp,
      dir: this.matchDir,
      midJoin,
      prematchFrames: this.matchPrematchFrames,
    });
    this.emitStatus(detail, 'playing');
    if (this.recordVideo) void this.startVideo();
  }

  private onMatchEnd(detail = '对局结束，正在收尾'): void {
    if (this.matchFinalizing || this.stopping) return;
    this.reportHealth('match-end');
    this.health = undefined;
    this.log('info', 'match end', {
      matchIndex: this.matchCount,
      detail,
      frames: this.status.frames,
      gaps: this.status.gaps,
      pcapBytes: this.pcapSizeBytes(),
    });
    if (this.status.match) this.status.match.endedAt = new Date().toISOString();
    if (!this.continuous) {
      if (this.status.phase === 'finishing' || this.status.phase === 'saved') return;
      this.emitStatus(detail, 'finishing');
      void this.finish();
      return;
    }
    this.matchFinalizing = true;
    this.emitStatus(detail, 'finishing');
    this.matchFinalizeTask = this.finalizeCurrentMatch().finally(() => {
      this.matchFinalizing = false;
      this.matchFinalizeTask = null;
    });
  }

  /** 将指定包集合（或兜底 pcap 文件）重组为权威 .jsonl 记录并写入 session.json。 */
  private saveMatchRecord(
    packets: readonly PcapPacket[],
    dir: string,
    stamp: string,
    fallbackPcap?: string | null,
    interrupted = false,
  ): { file: string; frames: number; gaps: number; seat: number } | null {
    if (!this.opts) return null;
    const battlePorts = this.flows.ports ?? DEFAULT_BATTLE_PORTS;
    let res = packets.length
      ? framesFromPackets(packets, battlePorts, { includeLoopbackProxy: true })
      : { frames: [] as Frame[], flows: [] as string[], gaps: 0 };
    if (!res.frames.length && fallbackPcap && fs.existsSync(fallbackPcap) && fs.statSync(fallbackPcap).size > 0) {
      res = framesFromPcapng(fallbackPcap, battlePorts, { includeLoopbackProxy: true });
    }
    const { frames, gaps } = res;
    if (!frames.length) return null;
    // 仅有心跳（c2s:1 / s2c:2）而无任何对局业务帧时，不落盘空的「未开局.jsonl」
    const hasGameplayFrame = frames.some((f) => f.msg !== 1 && f.msg !== 2);
    if (!hasGameplayFrame) return null;

    // 座位以帧里识别出来的为准：左边第 N 位不等于 4，写死会让回放选错人
    const seat = detectSeat(frames) ?? this.opts.seat ?? 4;
    let base = `${stamp}_live`;
    if (this.opts.nameForRecord) {
      try {
        const suggested = this.opts.nameForRecord(frames, seat, stamp, interrupted);
        if (suggested && suggested.trim()) base = suggested.trim();
      } catch {
        /* 命名回退到默认时间戳 */
      }
    }
    let out = path.join(this.opts.recordsDir, `${base}.jsonl`);
    let seq = 2;
    while (fs.existsSync(out)) {
      out = path.join(this.opts.recordsDir, `${base}_${seq++}.jsonl`);
    }
    let gameVersion: string | undefined;
    if (this.opts.versionForRecord) {
      try {
        gameVersion = this.opts.versionForRecord(frames);
      } catch {
        /* 忽略 */
      }
    }
    const pcapName = this.status.capture?.pcap ? path.basename(this.status.capture.pcap) : 'battle.pcapng';
    let prematch = this.matchPrematchFrames;
    if (!prematch.length && fallbackPcap && fs.existsSync(fallbackPcap) && fs.statSync(fallbackPcap).size > 0 && this.roomFlows) {
      try {
        prematch = extractPrematchBanFrames(readPcapng(fs.readFileSync(fallbackPcap)), this.roomFlows.ports, frames[0].t);
      } catch {
        prematch = [];
      }
    }
    const firstBattleTs = frames[0].t;
    const validPrematch = prematch.filter((pf) => pf.t <= firstBattleTs + 2000);
    const outFrames = validPrematch.length
      ? [...validPrematch, ...frames].sort((a, b) => a.t - b.t || (a.msg === 802 ? -1 : b.msg === 802 ? 1 : 0))
      : frames;
    writeRecord(out, seat, pcapName, outFrames, gameVersion, { interrupted });
    this.status.seat = seat;
    this.status.record = out;
    this.status.frames = outFrames.length;
    this.savedCount += 1;
    this.lastSavedFile = out;
    this.status.savedCount = this.savedCount;
    this.writeSessionMeta(dir, stamp, outFrames.length, gaps);
    return { file: out, frames: outFrames.length, gaps, seat };
  }

  /** 持续监听模式下收尾刚结束的一局：停本局录像 → 保存记录 → 保持抓包并回到 waiting 等下一局。 */
  private async finalizeCurrentMatch(): Promise<void> {
    try {
      if (this.video) {
        const stats = await this.video.stop();
        this.status.video = { ...stats, file: this.status.video?.file ?? null };
        this.video = null;
      }
      // 局间等待期间立即挂起 WGC 采集会话，避免后台空占 DWM/GPU 影响桌面鼠标流畅度
      if (this.grabber && typeof this.grabber.suspend === 'function') {
        await this.grabber.suspend();
      }
      // 落盘前再捞一次 pcapng 尾部，接住刚刚刷盘的最后几个包
      this.drainPcap([]);

      const dir = this.matchDir || this.captureDir;
      const stamp = this.matchStamp || this.stamp;
      const packets = this.matchPackets;
      const saved = this.saveMatchRecord(packets, dir, stamp);

      // 记下刚结束这一局使用过的 TCP 连接，回到 waiting 后忽略其结算界面残余心跳；
      // 并且下一局关闭纯心跳中途入局，必须看到真实开局/回合业务帧才开始新局
      for (const fk of this.flows.seenFlowKeys) this.endedFlowKeys.add(fk);
      for (const fk of this.proxyFlows.seenBattleFlowKeys) this.endedFlowKeys.add(fk);
      this.flows.reset();
      this.roomFlows?.reset();
      this.proxyFlows.reset();
      this.lifecycle = new BattleLifecycleDetector({ ...this.opts?.lifecycle, allowHeartbeatStart: false });
      this.matchPackets = [];
      this.waitingPackets = [];
      this.frameBuffer = [];
      this.roomFrameBuffer = [];
      this.clearPrematchState();
      this.matchPrematchFrames = [];

      if (saved) {
        this.emit('saved', {
          file: saved.file,
          frames: saved.frames,
          gaps: saved.gaps,
          dir,
          matchIndex: this.matchCount,
          continuing: !this.stopping,
        });
      }

      if (this.stopping) return;

      this.status.dir = this.captureDir;
      this.status.match = null;
      this.status.video = null;
      this.status.frames = 0;
      this.status.gaps = 0;
      this.status.seat = null;
      this.status.record = this.lastSavedFile;
      this.status.savedCount = this.savedCount;

      const msg = saved
        ? `已保存 ${path.basename(saved.file)}（本次已存 ${this.savedCount} 局），继续等待下一局…`
        : '本局未捕获有效战斗帧，继续等待下一局…';
      this.status.phase = 'waiting';
      this.status.message = msg;
      this.emit('match-end', {
        matchIndex: this.matchCount,
        saved: saved?.file ?? null,
        savedCount: this.savedCount,
      });
      this.emitStatus(msg, 'waiting');
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      this.status.error = msg;
      for (const fk of this.flows.seenFlowKeys) this.endedFlowKeys.add(fk);
      for (const fk of this.proxyFlows.seenBattleFlowKeys) this.endedFlowKeys.add(fk);
      this.flows.reset();
      this.roomFlows?.reset();
      this.proxyFlows.reset();
      this.lifecycle = new BattleLifecycleDetector({ ...this.opts?.lifecycle, allowHeartbeatStart: false });
      this.matchPackets = [];
      this.waitingPackets = [];
      this.frameBuffer = [];
      this.roomFrameBuffer = [];
      this.clearPrematchState();
      this.matchPrematchFrames = [];
      if (!this.stopping) {
        this.status.dir = this.captureDir;
        this.status.match = null;
        this.status.video = null;
        this.status.frames = 0;
        this.status.gaps = 0;
        this.status.seat = null;
        this.status.phase = 'waiting';
        this.status.message = `本局保存失败（${msg}），继续等待下一局…`;
        this.emit('match-end', {
          matchIndex: this.matchCount,
          saved: null,
          savedCount: this.savedCount,
        });
        this.emitStatus(this.status.message, 'waiting');
      }
    }
  }

  /** 手动停止：如果正在打一局，把进行中的这局也存下来，然后关闭抓包与抓帧器。 */
  async stop(): Promise<LiveStatus> {
    if (this.status.phase === 'idle') return this.current;
    if (this.finishTask) return this.finishTask;
    this.stopping = true;
    this.emitStatus('正在停止…', 'finishing');
    await this.finish();
    return this.current;
  }

  private finish(): Promise<LiveStatus> {
    if (!this.finishTask) {
      this.finishTask = this.finishOnce().then((st) => {
        this.emit('finished', st);
        return st;
      });
    }
    return this.finishTask;
  }

  private async finishOnce(): Promise<LiveStatus> {
    this.stopping = true;
    try {
      if (this.timer) {
        clearInterval(this.timer);
        this.timer = null;
      }
      if (this.hotkeyTimer) {
        clearInterval(this.hotkeyTimer);
        this.hotkeyTimer = null;
      }
      this.capture?.setForegroundCapture?.(false);
      this.capture?.setEscapeCapture?.(false);
      if (this.matchFinalizeTask) {
        await this.matchFinalizeTask;
      }
      if (this.video) {
        const stats = await this.video.stop();
        this.status.video = { ...stats, file: this.status.video?.file ?? null };
        this.video = null;
      }
      // 局间等待期间立即挂起 WGC 采集会话，避免后台空占 DWM/GPU 影响桌面鼠标流畅度
      if (this.grabber && typeof this.grabber.suspend === 'function') {
        await this.grabber.suspend();
      }
      if (this.capture) {
        const st = await this.capture.stop();
        if (st.etwStats) this.etwSnapshot = st.etwStats;
        this.status.capture = { status: st.status, pcap: st.pcap, detail: st.detail };
      }
      this.grabber?.close();
      this.grabber = null;

      // 抓包器已刷盘退出，再读完残留字节
      this.drainPcap([]);
      this.health?.sample(this.frameBuffer, Date.now());
      this.reportHealth('session-stop');

      const dir = this.matchDir || this.captureDir;
      const stamp = this.matchStamp || this.stamp;
      const pcap = this.status.capture?.pcap ?? (this.captureDir ? path.join(this.captureDir, 'battle.pcapng') : null);
      const hasInFlightMatch = this.matchPackets.length > 0 || this.lifecycle.phase === 'playing' || this.lifecycle.phase === 'ending';

      if (hasInFlightMatch || (!this.continuous && this.savedCount === 0)) {
        const fallback = this.savedCount === 0 ? pcap : null;
        const saved = this.saveMatchRecord(this.matchPackets, dir, stamp, fallback, this.lifecycle.phase === 'playing');
        this.matchPackets = [];
        if (saved) {
          this.emit('saved', {
            file: saved.file,
            frames: saved.frames,
            gaps: saved.gaps,
            dir,
            matchIndex: Math.max(1, this.matchCount),
            continuing: false,
          });
          const suffix = this.savedCount > 1 ? `（本次共保存 ${this.savedCount} 局）` : '';
          this.emitStatus(`已保存记录：${path.basename(saved.file)}（${saved.frames} 帧）${suffix}`, 'saved');
          return this.current;
        }
        if (this.savedCount > 0) {
          this.status.record = this.lastSavedFile;
          this.emitStatus(`已停止监听（本次共保存 ${this.savedCount} 局）`, 'saved');
          return this.current;
        }
        if (this.captureAbortError) {
          this.status.error = this.captureAbortError;
          this.emitStatus(this.captureAbortError, 'error');
          return this.current;
        }
        const battlePorts = this.flows.ports ?? DEFAULT_BATTLE_PORTS;
        if (pcap && fs.existsSync(pcap) && fs.statSync(pcap).size > 0) {
          this.emitStatus(
            this.detectedLocalProxy
              ? `检测到本机代理（${this.detectedLocalProxy}），但未解出有效战斗帧（请查看日志）`
              : `抓到的战斗包里没有有效战斗帧（端口 ${formatBattlePorts(battlePorts)}）`,
            'error',
          );
        } else {
          this.emitStatus('没有抓到战斗流量，未生成记录', 'error');
        }
        return this.current;
      }

      if (this.captureAbortError) {
        this.status.error = this.captureAbortError;
        this.emitStatus(this.captureAbortError, 'error');
        return this.current;
      }

      if (this.savedCount > 0) {
        this.status.record = this.lastSavedFile;
        this.log('info', 'session stopped', {
          savedCount: this.savedCount,
          pcapBytes: this.pcapSizeBytes(),
          gaps: this.flows.gaps + this.proxyFlows.gaps,
          resets: this.flows.resets + this.proxyFlows.resets,
          localProxy: this.detectedLocalProxy,
        });
        this.emitStatus(`已停止监听（本次共保存 ${this.savedCount} 局）`, 'saved');
        return this.current;
      }

      // 持续监听模式下尚未开局就手动点了停止：属于正常退出，不报红错
      this.log('info', 'session stopped idle', {
        pcapBytes: this.pcapSizeBytes(),
        gaps: this.flows.gaps + this.proxyFlows.gaps,
        resets: this.flows.resets + this.proxyFlows.resets,
        localProxy: this.detectedLocalProxy,
      });
      this.emitStatus('已停止监听', 'idle');
      return this.current;
    } catch (e) {
      this.status.error = e instanceof Error ? e.message : String(e);
      this.emitStatus(`收尾失败：${this.status.error}`, 'error');
      return this.current;
    } finally {
      this.captureHotkeysReady = false;
    }
  }

  private writeSessionMeta(dir: string, stamp: string, frames: number, gaps: number): void {
    fs.mkdirSync(dir, { recursive: true });
    const meta = {
      schemaVersion: 1,
      kind: 'live',
      stamp,
      sessionStamp: this.stamp,
      captureDir: this.captureDir,
      matchIndex: Math.max(1, this.matchCount),
      continuous: this.continuous,
      recordVideo: this.recordVideo,
      window: this.status.window,
      capture: this.status.capture,
      video: this.status.video,
      videoConfig: this.opts && this.recordVideo ? {
        preset: this.opts.preset ?? 'standard',
        width: this.opts.width ?? 1280,
        height: this.opts.height ?? 720,
        fps: this.opts.fps ?? 20,
        bitrateKbps: this.opts.bitrateKbps ?? 2500,
        quality: this.opts.quality ?? 80,
      } : null,
      recordFile: this.status.record ? path.basename(this.status.record) : null,
      match: this.status.match,
      frames,
      gaps,
      createdAt: new Date().toISOString(),
    };
    try {
      fs.writeFileSync(path.join(dir, 'session.json'), JSON.stringify(meta, null, 2), 'utf8');
    } catch {
      /* 写不进就算了，不影响记录 */
    }
  }
}
