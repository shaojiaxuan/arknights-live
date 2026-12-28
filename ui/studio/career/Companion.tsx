import type { ComponentChildren } from 'preact';
import { repairView } from '@shared/updater-ui';
import { useRef, useState } from 'preact/hooks';
import type { LiveStatus, OverlayPreferences, OverlayRuntimeStatus } from '@shared/types';
import type { SimPreferences } from '../../../src/main/sim-service';
import type { UpdateState } from '../../../src/main/updater';
import type { VideoPreferences, VideoPresetId } from '../../../src/live/video-prefs';
import type { AppExternalLink, AppInfo, CaptureBackend, LiveWindowsResult, NicItem } from '../types';
import { CollapseShortcut } from './CollapseShortcut';
import { ExpandShortcut } from './ExpandShortcut';
import { DataDirectory } from './DataDirectory';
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
  onOpenAppLink: (target: AppExternalLink) => Promise<boolean>;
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
  onRepair: () => void;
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

export function Row({ title, hint, error, children }: { title: string; hint?: string; error?: string; children: ComponentChildren }) {
  return (
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-title">{title}</span>
        {hint && <span class="setting-desc">{hint}</span>}
        {error && <span role="alert" class="settings-error">{error}</span>}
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
  const recommended = interfaces.find(n => n.recommended && n.backend === 'npcap');
  const alternative = npcapReady && !usingNativeEtw && recommended &&
    (!selectedIfName || selectedIfName === recommended.name) &&
    (!listening || props.live?.phase === 'waiting')
    ? interfaces.find(n => n.backend === 'npcap' && n.virtualEgress && n.name !== recommended.name)
    : undefined;
  return (
    <>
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
      {alternative && (
        <Row
          title="检测到虚拟网络出口"
          hint={`若无法识别对局，可${listening ? '停止监听后' : ''}尝试切换到「${alternative.desc || alternative.name}」。`}
        >
          <button type="button" class="st-btn sm" disabled={listening} onClick={() => onSelectIfName(alternative.name)}>
            切换网卡
          </button>
        </Row>
      )}
    </>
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
  const repair = repairView(props.updateState, props.updateApplyError);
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

  const captureWarning = listening && live?.phase === 'playing' && live.captureWarning;
  const statusBadge = captureWarning
    ? { text: '监听异常', cls: 'is-warn' }
    : listening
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
            <strong>⚠ 部分图片资源缺失</strong>
            <div role="status">{repair.hint || '部分头像和图标可能无法显示，可在线补齐。'}</div>
            <div class="st-row-wrap">
              <RepairButton {...props} compact />
              <details>
                <summary style={{ cursor: 'pointer' }}>查看详情</summary>
                <div>缺少图片目录：{appInfo?.assetsHealth?.missingDirs?.join('、') || '未识别'}</div>
                <button class="st-btn sm" onClick={onOpenAppDir}>打开程序目录 ↗</button>
                <button class="st-btn sm" onClick={onOpenLogsDir}>打开日志 ↗</button>
              </details>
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
            class={`st-live-msg ${isLiveError ? 'is-err' : isLiveWaitingAuth || isLiveProxyWarn || captureWarning ? 'is-warn' : ''}`}
            role={isLiveError || captureWarning ? 'alert' : undefined}
          >
            {captureWarning || live.message}
            {live.video?.file ? ' · 录像中' : ''}
            {(isLiveError || isLiveProxyWarn || captureWarning) && (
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

const SETTINGS_TABS = [
  { id: 'general', label: '常规与悬浮窗' },
  { id: 'storage', label: '录像与数据' },
  { id: 'about', label: '更新与关于' },
] as const;
type SettingsTabId = (typeof SETTINGS_TABS)[number]['id'];

/** 3 分页轻导航设置页。children（森空岛战绩同步）保持挂载以确保总览自动读取已同步战绩。 */
export function Settings({ children, ...props }: CompanionProps & { children?: ComponentChildren }) {
  const { prefs, update, appInfo, devFeatures, devMode, liveWinData, overlayStatus, overlayPrefs, videoPrefs, simPrefs } = props;
  const { onOverlayPrefsPatch, onSimPrefsPatch, onVideoPrefsPatch } = props;
  const [activeTab, setActiveTab] = useState<SettingsTabId>('general');
  const tabRefs = useRef<Partial<Record<SettingsTabId, HTMLButtonElement | null>>>({});
  const hasFfmpeg = liveWinData?.encoder !== 'mjpeg-avi';
  const [ffmpegCmdCopied, setFfmpegCmdCopied] = useState(false);
  const [appLinkError, setAppLinkError] = useState('');
  const appLinkReqRef = useRef(0);
  const openAppLink = (target: AppExternalLink) => {
    const reqId = ++appLinkReqRef.current;
    setAppLinkError('');
    void Promise.resolve()
      .then(() => props.onOpenAppLink(target))
      .then((opened) => {
        if (reqId === appLinkReqRef.current && !opened) setAppLinkError('无法打开外部链接，请稍后重试。');
      })
      .catch(() => {
        if (reqId === appLinkReqRef.current) setAppLinkError('无法打开外部链接，请稍后重试。');
      });
  };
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
  const handleTabKeyDown = (e: KeyboardEvent, idx: number) => {
    let nextIdx = -1;
    if (e.key === 'ArrowRight') nextIdx = (idx + 1) % SETTINGS_TABS.length;
    else if (e.key === 'ArrowLeft') nextIdx = (idx - 1 + SETTINGS_TABS.length) % SETTINGS_TABS.length;
    else if (e.key === 'Home') nextIdx = 0;
    else if (e.key === 'End') nextIdx = SETTINGS_TABS.length - 1;
    if (nextIdx < 0) return;
    e.preventDefault();
    const target = SETTINGS_TABS[nextIdx].id;
    setActiveTab(target);
    tabRefs.current[target]?.focus?.();
  };
  const simEnabled = simPrefs?.enabled ?? true;
  const expandHint = overlayPrefs?.expandShortcut === ''
    ? '已禁用；点击右侧录键框按下安全键位或点「默认」恢复 `（反引号）。赛前切换 Ban 位，常规休整期展开/收起全波敌情'
    : '默认 `（反引号）。点击右侧录键框直接按下快捷键录入（符号/功能/导航/小键盘可单按，字母/数字/Tab/Space 需组合修饰键）';
  return (
    <div class="companion settings-tabbed">
      <div class="settings-tabs" role="tablist" aria-label="设置分类">
        {SETTINGS_TABS.map((tab, idx) => {
          const selected = activeTab === tab.id;
          return (
            <button
              key={tab.id}
              ref={(el) => {
                tabRefs.current[tab.id] = el;
              }}
              type="button"
              role="tab"
              id={`settings-tab-${tab.id}`}
              aria-selected={selected}
              aria-controls={`settings-panel-${tab.id}`}
              tabIndex={selected ? 0 : -1}
              data-settings-tab={tab.id}
              class={'settings-tab' + (selected ? ' active' : '')}
              onClick={() => setActiveTab(tab.id)}
              onKeyDown={(e) => handleTabKeyDown(e, idx)}
            >
              {tab.label}
            </button>
          );
        })}
      </div>

      {/* Tab 1: 常规与悬浮窗 */}
      <div
        role="tabpanel"
        id="settings-panel-general"
        aria-labelledby="settings-tab-general"
        data-settings-panel="general"
        class="settings-tabpanel"
        hidden={activeTab !== 'general'}
      >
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
          <Row title="收起悬浮窗" hint="仅保留顶部恢复按钮，监听、录包和对局跟踪继续运行">
            <Toggle label="收起悬浮窗" checked={overlayPrefs?.collapsed ?? false}
              change={(collapsed) => onOverlayPrefsPatch({ collapsed })} />
          </Row>
          <Row title="收起 / 恢复全局快捷键" hint="默认 F7。点击右侧录键框直接按下快捷键录入；被占用时可点顶部恢复按钮或更换组合">
            <CollapseShortcut
              value={overlayPrefs?.collapseShortcut}
              conflictWith={overlayPrefs?.expandShortcut}
              change={(collapseShortcut) => onOverlayPrefsPatch({ collapseShortcut })}
            />
          </Row>
          <Row title="展开敌情 / Ban 位快捷键" hint={expandHint}>
            <ExpandShortcut
              value={overlayPrefs?.expandShortcut}
              conflictWith={overlayPrefs?.collapseShortcut}
              change={(expandShortcut) => onOverlayPrefsPatch({ expandShortcut })}
            />
          </Row>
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
      </div>

      {/* Tab 2: 录像与数据 */}
      <div
        role="tabpanel"
        id="settings-panel-storage"
        aria-labelledby="settings-tab-storage"
        data-settings-panel="storage"
        class="settings-tabpanel"
        hidden={activeTab !== 'storage'}
      >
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
            <h2>数据与目录</h2>
          </div>
          <Row title="生涯统计" hint="重新扫描本地记录并重算摘要，保留原始文件">
            <button class="btn-ghost" data-rebuild onClick={props.rebuild}>
              重建统计
            </button>
          </Row>
          <DataDirectory listening={props.listening} />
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
        </section>
      </div>

      {/* Tab 3: 更新与关于 */}
      <div
        role="tabpanel"
        id="settings-panel-about"
        aria-labelledby="settings-tab-about"
        data-settings-panel="about"
        class="settings-tabpanel"
        hidden={activeTab !== 'about'}
      >
        <section class="card settings-card" data-settings="update">
          <div class="settings-card-head">
            <h2>软件更新与修复</h2>
            <span class="setting-desc" title={appInfo?.spSource}>
              Arknights Live v{appInfo?.version ?? '—'}
              {devFeatures && ' · 开发版'}
              {appInfo?.spCommit && ' · 模拟器 ' + appInfo.spCommit.slice(0, 7)}
            </span>
          </div>
          <UpdateSettingsRow
            state={props.updateState?.repair ? null : props.updateState}
            repairBusy={Boolean(props.updateState?.repair && ['checking', 'downloading', 'ready', 'applying'].includes(props.updateState.status))}
            applyError={props.updateApplyError}
            currentVersion={appInfo?.version}
            onCheck={props.onUpdateCheck}
            onDownload={props.onUpdateDownload}
            onCancel={props.onUpdateCancel}
            onApply={props.onUpdateApply}
            onOpenUrl={props.onUpdateOpenUrl}
            onOpenNotes={props.onOpenUpdateNotes}
          />
          <Row title="修复安装文件" hint={repairView(props.updateState, props.updateApplyError).hint || '检查并补齐缺失或损坏的文件，保留对局记录和设置'}>
            <RepairButton {...props} />
          </Row>
        </section>
        <section class="card settings-card" data-settings="about">
          <div class="settings-card-head">
            <h2>项目与高级</h2>
          </div>
          <Row title="项目与反馈" hint="查看源代码与使用说明，或前往 GitHub 提交问题与建议" error={appLinkError}>
            <button
              type="button"
              class="btn-ghost"
              data-app-link="source"
              title="在系统浏览器中打开"
              onClick={() => openAppLink('source')}
            >
              查看源代码 ↗
            </button>
            <button
              type="button"
              class="btn-ghost"
              data-app-link="issues"
              title="在系统浏览器中打开"
              onClick={() => openAppLink('issues')}
            >
              问题反馈 ↗
            </button>
          </Row>
          {devFeatures && (
            <Row title="开发者模式" hint="显示插件管理、攻略中心、演示预览、悬浮窗预览和原始收包信息">
              <Toggle label="开发者模式" checked={devMode} change={props.onToggleDevMode} />
            </Row>
          )}
          {children}
        </section>
      </div>
    </div>
  );
}

function RepairButton(props: CompanionProps & { compact?: boolean }) {
  const { action, label, disabled } = repairView(props.updateState, props.updateApplyError);
  const click = { repair: props.onRepair, cancel: props.onUpdateCancel, apply: props.onUpdateApply, download: props.onUpdateDownload };
  return (
    <button type="button" data-repair class={props.compact ? 'st-btn primary sm' : action === 'apply' ? 'btn-accent' : 'btn-ghost'}
      disabled={disabled} onClick={click[action]}>
      {label || (props.compact ? '一键修复' : '检查并修复')}
    </button>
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
  repairBusy,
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
  repairBusy: boolean;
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
          disabled={repairBusy || status === 'checking'}
          onClick={onCheck}
        >
          {status === 'checking' ? '检查中…' : '检查更新'}
        </button>
      )}
    </Row>
  );
}
