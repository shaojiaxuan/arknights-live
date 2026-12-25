import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import type { LiveStatus, OverlayPreferences, OverlayRuntimeStatus } from '@shared/types';
import type { SimPreferences } from '../../../src/main/sim-service';
import type { UpdateState } from '../../../src/main/updater';
import type { VideoPreferences, VideoPresetId } from '../../../src/live/video-prefs';
import type { AppInfo, CaptureBackend, LiveWindowsResult, NicItem } from '../types';
import { resolveUpdateNotesMarkdown } from '../components/UpdateNotesModal';

import type { StudioPrefs } from '../../../src/main/studio-prefs';
export interface CompanionProps {
  prefs: StudioPrefs;
  prefError: string;
  actionError: string;
  update: (patch: Partial<StudioPrefs>) => void;
  rebuild: () => void;
  appInfo: AppInfo | null;
  devFeatures: boolean;
  liveWinData: LiveWindowsResult | null;
  selectedHwnd: string;
  onSelectHwnd: (hwnd: string) => void;
  captureBackend: CaptureBackend;
  onSelectCaptureBackend: (backend: CaptureBackend) => void;
  interfaces: NicItem[];
  selectedIfName: string;
  onSelectIfName: (val: string) => void;
  onRefreshLiveSources: () => void;
  listening: boolean;
  live: LiveStatus | null;
  onSwitchLive: () => void;
  onLiveStart: () => void;
  onLiveStop: () => void;
  onMinimizeToTray: () => void;
  onOpenNpcap: () => void;
  onOpenVideoDir: () => void;
  onOpenAppDir: () => void;
  onOpenDataDir: () => void;
  onOpenLogsDir: () => void;
  overlayStatus: OverlayRuntimeStatus | null;
  overlayPrefs: OverlayPreferences | null;
  onOverlayPreview: () => void;
  onOverlayPreviewStop: () => void;
  onOverlayPrefsPatch: (patch: Partial<OverlayPreferences>) => void;
  videoPrefs: VideoPreferences | null;
  onVideoPrefsPatch: (patch: Partial<VideoPreferences>) => void;
  simPrefs: SimPreferences | null;
  onSimPrefsPatch: (patch: Partial<SimPreferences>) => void;
  updateState: UpdateState | null;
  updateApplyError: string;
  dismissedUpdateKey: string;
  showUpdateErrorBar: boolean;
  onUpdateCheck: () => void;
  onUpdateDownload: () => void;
  onUpdateCancel: () => void;
  onUpdateApply: () => void;
  onUpdateOpenUrl: (url: string) => void;
  onOpenUpdateNotes?: () => void;
  onDismissUpdate: (key: string) => void;
  onDismissUpdateError: () => void;
  devMode: boolean;
  onToggleDevMode: (on: boolean) => void;
}

export function Row({ title, hint, children }: { title: string; hint?: string; children: ComponentChildren }) {
  return (
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-title">{title}</span>
        {hint && <span class="setting-desc">{hint}</span>}
      </div>
      <div class="setting-control">{children}</div>
    </div>
  );
}

export function Toggle({
  label,
  checked,
  change,
}: {
  label: string;
  checked: boolean;
  change: (value: boolean) => void;
}) {
  return (
    <label class="hud-switch">
      <input
        aria-label={label}
        type="checkbox"
        checked={checked}
        onChange={(e) => change(e.currentTarget.checked)}
      />
      <span class="hud-switch-track" />
    </label>
  );
}

function formatNicLabel(nic: NicItem): string {
  const friendly = (nic.desc || '').trim() || nic.name;
  return `${nic.recommended ? '★ ' : ''}${friendly}${nic.ip ? ` (${nic.ip})` : ''}${nic.virtual ? ' [虚拟]' : ''}`;
}

function captureState({ liveWinData, captureBackend, interfaces }: CompanionProps) {
  const npcapReady = liveWinData?.npcapReady ?? true;
  const etwReady = liveWinData?.etwReady ?? false;
  const etwMissing = liveWinData != null && !etwReady;
  const npcapMissing = liveWinData != null && liveWinData.npcapReady === false;
  const etwListActive = interfaces.length > 0 && interfaces.every((n) => n.backend === 'etw');
  const usingNativeEtw =
    captureBackend === 'etw' || (captureBackend === 'auto' && ((npcapMissing && etwReady) || etwListActive));
  return { npcapReady, etwReady, etwMissing, npcapMissing, usingNativeEtw };
}

function CaptureRow({ title, ...props }: CompanionProps & { title: string }) {
  const { captureBackend, onSelectCaptureBackend, interfaces, selectedIfName, onSelectIfName, listening } = props;
  const { npcapReady, etwMissing, usingNativeEtw } = captureState(props);
  return (
    <Row title={title} hint="自动模式优先使用 Npcap，其次使用原生免驱动">
      <select
        class="st-select"
        style={{ width: '112px', flex: '0 0 auto' }}
        value={captureBackend}
        disabled={listening}
        onChange={(e) => onSelectCaptureBackend((e.target as HTMLSelectElement).value as CaptureBackend)}
        title="抓包方式：自动（有 Npcap 优先用 Npcap，无 Npcap 自动走 Windows 原生免驱动）"
      >
        <option value="auto">自动抓包</option>
        <option value="npcap">{npcapReady ? 'Npcap 驱动' : 'Npcap (未装)'}</option>
        <option value="etw" disabled={etwMissing}>
          {etwMissing ? '免驱 (不可用)' : '免驱原生'}
        </option>
      </select>
      <select
        class="st-select"
        value={selectedIfName}
        disabled={listening}
        onChange={(e) => onSelectIfName((e.target as HTMLSelectElement).value)}
        title={
          usingNativeEtw ? 'Windows 原生免驱动默认监听全部网卡，也可限定单张网卡' : '选择用于监听对局的网卡'
        }
      >
        {!interfaces.some((n) => n.name === 'etw:all') && (
          <option value="">{usingNativeEtw ? '全部网卡（推荐）' : '自动选择推荐网卡'}</option>
        )}
        {interfaces.map((nic) => (
          <option key={`${nic.backend ?? 'npcap'}-${nic.index}-${nic.name}`} value={nic.name} title={nic.name}>
            {formatNicLabel(nic)}
          </option>
        ))}
      </select>
    </Row>
  );
}

/** 顶栏下拉里的实时伴侣：选窗口、启停和状态。 */
export function Companion(props: CompanionProps) {
  const {
    appInfo,
    liveWinData,
    selectedHwnd,
    onSelectHwnd,
    captureBackend,
    onSelectCaptureBackend,
    onRefreshLiveSources,
    listening,
    live,
    onSwitchLive,
    onLiveStart,
    onLiveStop,
    onMinimizeToTray,
    onOpenNpcap,
    onOpenAppDir,
    onOpenLogsDir,
    overlayStatus,
  } = props;

  const windows = liveWinData?.windows ?? [];
  const { npcapReady, etwReady, etwMissing, npcapMissing } = captureState(props);
  const capturerReady = liveWinData?.capturerReady ?? true;
  const captureBlocked =
    liveWinData != null &&
    (!liveWinData.canCapture ||
      (captureBackend === 'npcap' && (!npcapReady || !capturerReady)) ||
      (captureBackend === 'etw' && !etwReady));
  const assetsIncomplete = Boolean(appInfo?.assetsHealth && !appInfo.assetsHealth.ok);
  const overlayRunning = Boolean(overlayStatus && overlayStatus.mode !== 'idle');
  const overlayAttached = Boolean(overlayStatus?.attached);
  const activeCompanion = listening || overlayRunning;

  const isLiveError = live?.phase === 'error';
  const isLiveWaitingAuth =
    listening &&
    live?.phase === 'starting' &&
    Boolean(live?.message && /(?:管理员授权|用户账户控制|盾牌|启动较慢)/.test(live.message));
  const isLiveProxyWarn =
    listening &&
    live?.phase === 'waiting' &&
    Boolean(live?.message && /(?:回环抓包未就绪|未识别到卫戍明文协议|暂未捕获对局数据)/.test(live.message));

  const statusBadge = listening
    ? live?.phase === 'playing'
      ? { text: `对局中 · ${live.frames} 帧`, cls: 'is-live' }
      : isLiveError
        ? { text: '启动异常', cls: 'is-err' }
        : overlayAttached
          ? { text: '跟随中 · 等待开局', cls: 'is-live' }
          : { text: '等待游戏与开局', cls: 'is-warn' }
    : overlayAttached
      ? { text: overlayStatus?.preview ? '预览中' : '悬浮跟随中', cls: 'is-cyan' }
      : isLiveError
        ? { text: '启动失败', cls: 'is-err' }
        : { text: '未启动', cls: '' };

  return (
    <div class="companion">
      <section class="card settings-card">
        <div class="settings-card-head">
          <h2>实时伴侣</h2>
          <span class={`st-pill ${statusBadge.cls}`}>{statusBadge.text}</span>
        </div>
        <Row title="游戏窗口">
          <select
            class="st-select"
            value={selectedHwnd}
            disabled={listening}
            onChange={(e) => onSelectHwnd((e.target as HTMLSelectElement).value)}
            title="选择明日方舟游戏窗口"
          >
            <option value="">自动识别游戏窗口</option>
            {windows.map((w) => (
              <option key={w.hwnd} value={w.hwnd}>
                {w.title}
              </option>
            ))}
          </select>
          <button
            class="st-btn sm"
            disabled={listening}
            onClick={onRefreshLiveSources}
            title="刷新游戏窗口与网卡列表"
          >
            ↻
          </button>
        </Row>
        <CaptureRow {...props} title="抓包方式与网卡" />

        {!capturerReady && (
          <div class="st-npcap" role="alert">
            <div>未检测到内置抓包组件（bin/ak-cap.exe），可能被安全软件误隔离或解压不完整。</div>
            <div class="st-row-wrap">
              <button class="st-btn sm" onClick={onOpenAppDir}>
                打开程序目录 ↗
              </button>
              <button class="st-btn sm" onClick={onOpenLogsDir}>
                打开日志 ↗
              </button>
            </div>
          </div>
        )}

        {capturerReady && etwMissing && captureBackend === 'etw' && !npcapMissing && (
          <div class="st-npcap">
            <div>当前系统缺少原生免驱动抓包组件（ndiscap.sys），请切回自动或 Npcap 模式。</div>
            <div class="st-row-wrap">
              <button class="st-btn primary sm" onClick={() => onSelectCaptureBackend('auto')}>
                切回自动抓包
              </button>
            </div>
          </div>
        )}

        {capturerReady && npcapMissing && etwReady && captureBackend !== 'npcap' && (
          <div class="st-npcap is-info">
            <div>未安装 Npcap，已自动启用 Windows 原生免驱动抓包，可直接开始使用。</div>
            <div class="st-row-wrap">
              <button class="st-link" style={{ color: '#7dd3fc' }} onClick={onOpenNpcap}>
                可选安装 Npcap（降低极高带宽负载）↗
              </button>
            </div>
          </div>
        )}

        {capturerReady && npcapMissing && (!etwReady || captureBackend === 'npcap') && (
          <div class="st-npcap">
            <div>
              {etwReady
                ? '当前手动指定了 Npcap 模式，但本机未检测到 Npcap 驱动。可直接改用免驱动抓包或安装 Npcap。'
                : '未检测到 Npcap 驱动且系统原生抓包组件不可用，请安装 Npcap 后重试。'}
            </div>
            <div class="st-row-wrap">
              {etwReady && (
                <button class="st-btn primary sm" onClick={() => onSelectCaptureBackend('etw')}>
                  切回免驱动抓包
                </button>
              )}
              <button class="st-btn sm" onClick={onOpenNpcap}>
                前往下载 Npcap ↗
              </button>
            </div>
          </div>
        )}

        {assetsIncomplete && (
          <div class="st-npcap" role="alert">
            <div>
              未检测到完整图片素材（resources/assets
              {appInfo?.assetsHealth?.missingDirs?.length
                ? ` 缺少 ${appInfo.assetsHealth.missingDirs.join('、')}`
                : ''}
              ），部分图标与界面素材将无法显示。若刚用增量补丁升级，请保留完整包的 resources/assets
              目录后使用含资源的增量补丁或新版完整便携包覆盖。
            </div>
            <div class="st-row-wrap">
              <button class="st-btn sm" onClick={onOpenAppDir}>
                打开程序目录 ↗
              </button>
              <button class="st-btn sm" onClick={onOpenLogsDir}>
                打开日志 ↗
              </button>
            </div>
          </div>
        )}

        <div class="st-row live-actions">
          {!activeCompanion ? (
            <button
              class="st-btn primary grow"
              onClick={onLiveStart}
              disabled={captureBlocked}
              title="启动对局监听并自动跟随游戏画面"
            >
              ▶ 开始使用
            </button>
          ) : (
            <>
              {listening && (
                <button class="st-btn primary" onClick={onSwitchLive}>
                  查看实时画面
                </button>
              )}
              <button class="st-btn danger grow" onClick={onLiveStop}>
                ■ 停止使用
              </button>
              <button class="st-btn cyan" onClick={onMinimizeToTray} title="将主面板收到右下角系统托盘小图标">
                收进托盘
              </button>
            </>
          )}
        </div>

        {props.actionError && (
          <p role="alert" class="st-live-msg is-err">
            {props.actionError}
          </p>
        )}
        {live?.message && (
          <div
            class={`st-live-msg ${isLiveError ? 'is-err' : isLiveWaitingAuth || isLiveProxyWarn ? 'is-warn' : ''}`}
            role={isLiveError ? 'alert' : undefined}
          >
            {live.message}
            {live.video?.file ? ' · 录像中' : ''}
            {(isLiveError || isLiveProxyWarn) && (
              <>
                {' '}
                <button
                  class="st-link"
                  style={{ color: isLiveError ? '#fecaca' : '#fde68a', textDecoration: 'underline' }}
                  onClick={onOpenLogsDir}
                  title="打开运行日志目录，便于发回日志排查问题"
                >
                  打开日志 ↗
                </button>
              </>
            )}
          </div>
        )}
      </section>
    </div>
  );
}

/** 单页设置，四个分区。children 是最底部默认收起的森空岛战绩同步。 */
export function Settings({ children, ...props }: CompanionProps & { children?: ComponentChildren }) {
  const { prefs, update, appInfo, devFeatures, devMode, liveWinData, overlayStatus, overlayPrefs, videoPrefs, simPrefs } = props;
  const { onOverlayPrefsPatch, onSimPrefsPatch, onVideoPrefsPatch } = props;
  const hasFfmpeg = liveWinData?.encoder !== 'mjpeg-avi';
  const [ffmpegCmdCopied, setFfmpegCmdCopied] = useState(false);
  const copyFfmpegCmd = () => {
    const cmd = 'winget install Gyan.FFmpeg';
    const done = () => {
      setFfmpegCmdCopied(true);
      setTimeout(() => setFfmpegCmdCopied(false), 2000);
    };
    if (navigator.clipboard?.writeText) {
      void navigator.clipboard.writeText(cmd).then(done).catch(() => {});
    }
  };
  const simEnabled = simPrefs?.enabled ?? true;
  return (
    <div class="companion">
      <section class="card settings-card" data-settings="capture">
        <div class="settings-card-head">
          <h2>抓包与监听</h2>
        </div>
        <CaptureRow {...props} title="抓包方式与默认网卡" />
        <Row title="检测到游戏时自动开始" hint="自动识别游戏窗口，手动停止后本次不会重启。可能出现系统授权提示">
          <Toggle label="检测到游戏时自动开始" checked={prefs.autoStart} change={(autoStart) => update({ autoStart })} />
        </Row>
        <Row title="开始监听后自动收进托盘" hint="监听成功后主窗口收到右下角托盘，方便直接切回游戏">
          <Toggle
            label="开始监听后自动收进托盘"
            checked={prefs.hideOnStart}
            change={(hideOnStart) => update({ hideOnStart })}
          />
        </Row>
      </section>
      <section class="card settings-card" data-settings="overlay">
        <div class="settings-card-head">
          <h2>悬浮窗与战前推演</h2>
          {devMode && (
            <button class="btn-ghost" onClick={overlayStatus?.preview ? props.onOverlayPreviewStop : props.onOverlayPreview}>
              {overlayStatus?.preview ? '退出预览' : '预览悬浮窗'}
            </button>
          )}
        </div>
        <Row title="窗口化外侧栏" hint="游戏窗口旁显示对局信息，全屏时使用顶栏">
          <Toggle
            label="窗口化外侧栏"
            checked={overlayPrefs?.railEnabled ?? true}
            change={(railEnabled) => onOverlayPrefsPatch({ railEnabled })}
          />
        </Row>
        <Row title="重置悬浮窗布局" hint="组件找不到或位置错乱时使用。会恢复默认位置和棋盘校准，并重新显示已隐藏的组件">
          <button
            class="btn-ghost"
            onClick={() => {
              if (window.confirm('重置悬浮组件位置和棋盘校准，并重新显示已隐藏的组件？'))
                void window.api?.overlayLayoutReset();
            }}
          >
            重置布局
          </button>
        </Row>
        <Row title="启用战前推演" hint="在战斗开始前模拟本轮战况">
          <Toggle label="启用战前推演" checked={simEnabled} change={(enabled) => onSimPrefsPatch({ enabled })} />
        </Row>
        {simEnabled && (
          <Row title="推演次数" hint="次数越多，结果越稳定，计算耗时也越长">
            <div class="segmented">
              {[6, 10, 20].map((n) => (
                <button
                  key={n}
                  class={(simPrefs?.seeds ?? 10) === n ? 'active' : ''}
                  onClick={() => onSimPrefsPatch({ seeds: n })}
                >
                  {n} 遍
                </button>
              ))}
            </div>
          </Row>
        )}
      </section>
      <section class="card settings-card" data-settings="review">
        <div class="settings-card-head">
          <h2>录像与复盘</h2>
          <button class="btn-ghost" onClick={props.onOpenVideoDir}>
            录像目录 ↗
          </button>
        </div>
        <Row
          title="同步录制游戏画面"
          hint="主要用于调试与排错，日常游玩无需开启（关闭后仍完整保存对局记录，可用棋盘回放）"
        >
          <Toggle
            label="同步录制游戏画面"
            checked={videoPrefs?.enabled ?? false}
            change={(enabled) => onVideoPrefsPatch({ enabled })}
          />
        </Row>
        {videoPrefs?.enabled && (
          <div class="setting-sub">
            <Row title="录像画质" hint="越清晰，占用的硬盘和性能越多">
              <select
                class="st-select"
                value={videoPrefs.preset}
                onChange={(e) =>
                  onVideoPrefsPatch({ preset: (e.target as HTMLSelectElement).value as VideoPresetId })
                }
              >
                {hasFfmpeg ? (
                  <>
                    <option value="standard">标准（推荐）· 1280×720 · 20fps · 动态码率 ≤2.5M</option>
                    <option value="high">高画质 · 1920×1080 · 30fps · 动态码率 ≤5M</option>
                    <option value="dev">轻量 · 960×540 · 5fps · 动态码率 ≤1M</option>
                    <option value="custom">自定义参数…</option>
                  </>
                ) : (
                  <>
                    <option value="standard">标准（推荐）· 1280×720 · 20fps（AVI，单局约 1–2 GB）</option>
                    <option value="high">高画质 · 1920×1080 · 30fps（AVI，单局约 3–6 GB）</option>
                    <option value="dev">轻量 · 960×540 · 5fps（AVI，体积最小）</option>
                    <option value="custom">自定义参数…</option>
                  </>
                )}
              </select>
            </Row>
            <Row title="采集方式" hint="一般用窗口直采。切换窗口时鼠标卡顿，可改用屏幕截取">
              <select
                class="st-select"
                value={videoPrefs.captureMethod ?? 'auto'}
                onChange={(e) =>
                  onVideoPrefsPatch({
                    captureMethod: (e.target as HTMLSelectElement).value as 'auto' | 'ScreenDC',
                  })
                }
                title="WGC 窗口直采防遮挡；如遇 N 卡高刷屏切窗鼠标卡顿可切为屏幕区域截取"
              >
                <option value="auto">窗口直采 WGC（防遮挡，推荐）</option>
                <option value="ScreenDC">屏幕区域截取（不卡鼠标，会被前置窗遮挡）</option>
              </select>
            </Row>
            {videoPrefs.preset === 'custom' && (
              <div class="st-cfg-grid video-option">
                <label class="st-cfg-field">
                  宽度(0=原始)
                  <input
                    class="st-input"
                    type="number"
                    min={0}
                    max={3840}
                    step={16}
                    value={videoPrefs.width}
                    onChange={(e) =>
                      onVideoPrefsPatch({
                        preset: 'custom',
                        width: Number((e.target as HTMLInputElement).value),
                      })
                    }
                  />
                </label>
                <label class="st-cfg-field">
                  高度(0=原始)
                  <input
                    class="st-input"
                    type="number"
                    min={0}
                    max={2160}
                    step={16}
                    value={videoPrefs.height}
                    onChange={(e) =>
                      onVideoPrefsPatch({
                        preset: 'custom',
                        height: Number((e.target as HTMLInputElement).value),
                      })
                    }
                  />
                </label>
                <label class="st-cfg-field">
                  帧率 / 码率(kbps)
                  <div style={{ display: 'flex', gap: '4px' }}>
                    <input
                      class="st-input"
                      type="number"
                      min={1}
                      max={60}
                      value={videoPrefs.fps}
                      onChange={(e) =>
                        onVideoPrefsPatch({
                          preset: 'custom',
                          fps: Number((e.target as HTMLInputElement).value),
                        })
                      }
                    />
                    <input
                      class="st-input"
                      type="number"
                      min={500}
                      max={25000}
                      step={500}
                      value={videoPrefs.bitrateKbps}
                      onChange={(e) =>
                        onVideoPrefsPatch({
                          preset: 'custom',
                          bitrateKbps: Number((e.target as HTMLInputElement).value),
                        })
                      }
                    />
                  </div>
                </label>
              </div>
            )}
            {!hasFfmpeg && (
              <div class="st-live-msg is-warn st-ffmpeg-tip">
                <div>
                  未检测到 FFmpeg，当前将回退为 AVI (MJPEG) 格式，无帧间压缩且体积较大（高画质单局可达数 GB），建议优先选「标准」或「轻量」。如需 MP4 小体积录制，可在 Windows 终端运行以下命令安装，完成后重启本软件即可自动识别：
                </div>
                <div class="st-ffmpeg-cmd-row">
                  <code class="mono">winget install Gyan.FFmpeg</code>
                  <button type="button" class="btn-ghost" onClick={copyFfmpegCmd}>
                    {ffmpegCmdCopied ? '已复制 ✓' : '复制命令'}
                  </button>
                </div>
              </div>
            )}
          </div>
        )}
        <Row title="一局结束后自动弹出复盘" hint="正在回放、编辑攻略或已开新局时不打断。关闭时只在主界面提示">
          <Toggle label="一局结束后自动弹出复盘" checked={prefs.autoOpen} change={(autoOpen) => update({ autoOpen })} />
        </Row>
      </section>
      <section class="card settings-card" data-settings="data">
        <div class="settings-card-head">
          <h2>数据与关于</h2>
          <span class="setting-desc" title={appInfo?.spSource}>
            Arknights Live v{appInfo?.version ?? '—'}
            {devFeatures && ' · 开发版'}
            {appInfo?.spCommit && ' · 模拟器 ' + appInfo.spCommit.slice(0, 7)}
          </span>
        </div>
        <UpdateSettingsRow
          state={props.updateState}
          applyError={props.updateApplyError}
          currentVersion={appInfo?.version}
          onCheck={props.onUpdateCheck}
          onDownload={props.onUpdateDownload}
          onCancel={props.onUpdateCancel}
          onApply={props.onUpdateApply}
          onOpenUrl={props.onUpdateOpenUrl}
          onOpenNotes={props.onOpenUpdateNotes}
        />
        <Row title="生涯统计" hint="重新扫描本地记录并重算摘要，保留原始文件">
          <button class="btn-ghost" data-rebuild onClick={props.rebuild}>
            重建统计
          </button>
        </Row>
        <Row title="本地文件" hint="查看对局记录、程序文件与运行日志">
          <button class="btn-ghost" onClick={props.onOpenDataDir}>
            数据目录 ↗
          </button>
          <button class="btn-ghost" onClick={props.onOpenAppDir}>
            程序目录 ↗
          </button>
          <button class="btn-ghost" onClick={props.onOpenLogsDir}>
            日志目录 ↗
          </button>
        </Row>
        {devFeatures && (
          <Row title="开发者模式" hint="显示攻略中心、演示预览、悬浮窗预览和原始收包信息">
            <Toggle label="开发者模式" checked={devMode} change={props.onToggleDevMode} />
          </Row>
        )}
        {children}
      </section>
    </div>
  );
}

function formatUpdateBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '';
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(bytes >= 10 * 1024 * 1024 ? 1 : 2)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${Math.round(bytes)} B`;
}

function UpdateSettingsRow({
  state,
  applyError,
  currentVersion,
  onCheck,
  onDownload,
  onCancel,
  onApply,
  onOpenUrl,
  onOpenNotes,
}: {
  state: UpdateState | null;
  applyError: string;
  currentVersion?: string;
  onCheck: () => void;
  onDownload: () => void;
  onCancel: () => void;
  onApply: () => void;
  onOpenUrl: (url: string) => void;
  onOpenNotes?: () => void;
}) {
  const status = state?.status ?? 'idle';
  const hasNotes = Boolean(onOpenNotes && resolveUpdateNotesMarkdown(state));
  const ver = state?.latestVersion ? `v${state.latestVersion}` : '新版本';
  const cur = currentVersion ? `v${currentVersion}` : state?.currentVersion ? `v${state.currentVersion}` : '当前版本';
  const sizeHint = state && state.bytesTotal > 0 ? formatUpdateBytes(state.bytesTotal) : '';
  const checkedClock = state?.checkedAt
    ? new Date(state.checkedAt).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
    : '';

  let hint = `${cur} · 支持腾讯云 COS + Cloudflare R2 在线增量更新`;
  if (status === 'checking') {
    hint = '正在检查新版本…';
  } else if (status === 'up-to-date') {
    hint = `已是最新版本（${cur}）${checkedClock ? ` · ${checkedClock} 已检查` : ''}`;
  } else if (status === 'available') {
    const firstNote = state?.releaseNotes?.[0] ? ` · ${state.releaseNotes[0]}` : '';
    hint = `发现新版本 ${ver}${sizeHint ? `（增量 ${sizeHint}）` : ''}${firstNote}`;
  } else if (status === 'downloading') {
    const done = state && state.bytesTotal > 0 ? ` · ${formatUpdateBytes(state.bytesDone)} / ${sizeHint}` : '';
    const src = state?.activeSourceLabel ? ` · ${state.activeSourceLabel}` : '';
    hint = `正在下载 ${ver}（${state?.percent ?? 0}%${done}${src}）`;
  } else if (status === 'ready') {
    hint = applyError || state?.deferredReason || `${ver} 已下载就绪，重启后自动完成增量替换`;
  } else if (status === 'full-required') {
    hint = applyError || `${ver}：${state?.fullRequiredReason || '需要下载新版完整便携包'}`;
  } else if (status === 'applying') {
    hint = '正在启动更新程序并退出…';
  } else if (status === 'error') {
    hint = state?.error ? `检查/下载失败：${state.error}` : '检查更新失败，请稍后重试';
  }

  return (
    <Row title="软件更新" hint={hint}>
      {status === 'available' && (
        <button type="button" class="btn-accent" data-update-download onClick={onDownload}>
          立即更新
        </button>
      )}
      {status === 'downloading' && (
        <button type="button" class="btn-ghost" data-update-cancel onClick={onCancel}>
          取消下载
        </button>
      )}
      {status === 'ready' && (
        <button type="button" class="btn-accent" data-update-apply onClick={onApply}>
          重启并更新
        </button>
      )}
      {status === 'full-required' && (
        <>
          {state?.portableZip?.url && (
            <button type="button" class="btn-accent" onClick={() => onOpenUrl(state.portableZip!.url)}>
              国内高速下载 ↗
            </button>
          )}
          {state?.portableZip?.fallbackUrl && (
            <button type="button" class="btn-ghost" onClick={() => onOpenUrl(state.portableZip!.fallbackUrl!)}>
              GitHub ↗
            </button>
          )}
        </>
      )}
      {hasNotes && status !== 'downloading' && status !== 'applying' && (
        <button type="button" class="btn-ghost" data-update-notes onClick={onOpenNotes}>
          更新公告
        </button>
      )}
      {status !== 'downloading' && status !== 'applying' && (
        <button
          type="button"
          class="btn-ghost"
          data-update-check
          disabled={status === 'checking'}
          onClick={onCheck}
        >
          {status === 'checking' ? '检查中…' : '检查更新'}
        </button>
      )}
    </Row>
  );
}
