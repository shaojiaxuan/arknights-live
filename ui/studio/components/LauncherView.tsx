import { useMemo, useState } from 'preact/hooks';
import type { LiveStatus, OverlayPreferences, OverlayRuntimeStatus } from '@shared/types';
import type { SimPreferences } from '../../../src/main/sim-service';
import type { VideoPreferences, VideoPresetId } from '../../../src/live/video-prefs';
import type { AppInfo, CaptureBackend, LiveWindowsResult, NicItem, RecordSummary } from '../types';

interface Props {
  appInfo: AppInfo | null;
  devFeatures: boolean;
  records: RecordSummary[];
  activeRecordFile: string | null;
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
  onOverlayPrefsPatch: (patch: Partial<OverlayPreferences>) => void;
  videoPrefs: VideoPreferences | null;
  onVideoPrefsPatch: (patch: Partial<VideoPreferences>) => void;
  simPrefs: SimPreferences | null;
  onSimPrefsPatch: (patch: Partial<SimPreferences>) => void;
  devMode: boolean;
  onToggleDevMode: (on: boolean) => void;
  onOpenReplay: (file?: string) => void;
  onOpenReview: (file?: string) => void;
  onRecordContextMenu: (file: string) => void;
}

function formatSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '';
  if (bytes < 1024) return `${bytes}B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)}KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)}MB`;
}

function formatNicLabel(nic: NicItem): string {
  const friendly = (nic.desc || '').trim() || nic.name;
  return `${nic.recommended ? '★ ' : ''}${friendly}${nic.ip ? ` (${nic.ip})` : ''}${nic.virtual ? ' [虚拟]' : ''}`;
}

export function LauncherView(props: Props) {
  const {
    appInfo,
    devFeatures,
    records,
    activeRecordFile,
    liveWinData,
    selectedHwnd,
    onSelectHwnd,
    captureBackend,
    onSelectCaptureBackend,
    interfaces,
    selectedIfName,
    onSelectIfName,
    onRefreshLiveSources,
    listening,
    live,
    onSwitchLive,
    onLiveStart,
    onLiveStop,
    onMinimizeToTray,
    onOpenNpcap,
    onOpenVideoDir,
    onOpenAppDir,
    onOpenDataDir,
    onOpenLogsDir,
    overlayStatus,
    overlayPrefs,
    onOverlayPreview,
    onOverlayPrefsPatch,
    videoPrefs,
    onVideoPrefsPatch,
    simPrefs,
    onSimPrefsPatch,
    devMode,
    onToggleDevMode,
    onOpenReplay,
    onOpenReview,
    onRecordContextMenu,
  } = props;

  const [search, setSearch] = useState('');
  // 推演与录像设置默认展开
  const [settingsOpen, setSettingsOpen] = useState(true);

  const filteredRecords = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return records;
    return records.filter((r) => r.name.toLowerCase().includes(q) || r.file.toLowerCase().includes(q));
  }, [records, search]);

  const windows = liveWinData?.windows ?? [];
  const npcapReady = liveWinData?.npcapReady ?? true;
  const etwReady = liveWinData?.etwReady ?? false;
  const etwMissing = liveWinData != null && !etwReady;
  const capturerReady = liveWinData?.capturerReady ?? true;
  const npcapMissing = liveWinData != null && liveWinData.npcapReady === false;
  const etwListActive = interfaces.length > 0 && interfaces.every((n) => n.backend === 'etw');
  const usingNativeEtw =
    captureBackend === 'etw' || (captureBackend === 'auto' && ((npcapMissing && etwReady) || etwListActive));
  const captureBlocked =
    liveWinData != null &&
    (!liveWinData.canCapture ||
      (captureBackend === 'npcap' && (!npcapReady || !capturerReady)) ||
      (captureBackend === 'etw' && !etwReady));
  const assetsIncomplete = Boolean(appInfo?.assetsHealth && !appInfo.assetsHealth.ok);
  const hasFfmpeg = liveWinData?.encoder !== 'mjpeg-avi';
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
      ? { text: overlayStatus?.targetTitle?.includes('预览') ? '预览中' : '悬浮跟随中', cls: 'is-cyan' }
      : isLiveError
        ? { text: '启动失败', cls: 'is-err' }
        : { text: '未启动', cls: '' };

  return (
    <div class="st-launcher">
      <div class="st-l-body">
        {/* 1. 实时伴侣控制（一键开始使用：同时启动监听 + 自动跟随游戏弹出侧栏/悬浮菜单 + 收进右下角托盘） */}
        <section class="st-card st-l-shrink">
          <div class="st-card-head">
            <span class="st-card-title">实时对局伴侣</span>
            <span class={`st-pill ${statusBadge.cls}`}>{statusBadge.text}</span>
          </div>

          <div class="st-row">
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
          </div>

          <div class="st-row">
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
              title={usingNativeEtw ? 'Windows 原生免驱动默认监听全部网卡，也可限定单张网卡' : '选择用于监听对局的网卡'}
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
          </div>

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
                未检测到完整图片素材（resources/assets{appInfo?.assetsHealth?.missingDirs?.length ? ` 缺少 ${appInfo.assetsHealth.missingDirs.join('、')}` : ''}），敌情与干员头像将无法显示。若刚用增量补丁升级，请保留完整包的 resources/assets 目录后再合并覆盖补丁。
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

          <div class="st-row">
            {!activeCompanion ? (
              <button
                class="st-btn primary grow"
                onClick={onLiveStart}
                disabled={captureBlocked}
                title="启动对局监听并自动跟随游戏画面，启动成功后自动收到右下角托盘"
              >
                ▶ 开始使用
              </button>
            ) : (
              <>
                {listening && (
                  <button class="st-btn primary" onClick={onSwitchLive}>查看实时画面</button>
                )}
                <button class="st-btn danger grow" onClick={onLiveStop}>
                  ■ 停止使用
                </button>
                <button
                  class="st-btn cyan"
                  onClick={onMinimizeToTray}
                  title="将主面板收到右下角系统托盘小图标"
                >
                  收进托盘
                </button>
              </>
            )}
          </div>

          <div class="st-row st-compact-pref-row">
            <label class="st-check" style={{ fontSize: '11.5px' }}>
              <input
                type="checkbox"
                checked={overlayPrefs?.railEnabled ?? true}
                onChange={(e) => onOverlayPrefsPatch({ railEnabled: (e.target as HTMLInputElement).checked })}
              />
              窗口化外侧栏
            </label>
            <div class="st-opacity-ctl">
              <span style={{ fontSize: '11px', color: '#94a3b8', whiteSpace: 'nowrap' }}>
                透明度 {Math.round((overlayPrefs?.opacity ?? 1) * 100)}%
              </span>
              <input
                type="range"
                min={50}
                max={100}
                step={2}
                value={Math.round((overlayPrefs?.opacity ?? 1) * 100)}
                style={{ width: '82px', accentColor: '#f59e0b' }}
                onInput={(e) =>
                  onOverlayPrefsPatch({ opacity: Number((e.target as HTMLInputElement).value) / 100 })
                }
              />
              {devFeatures && (
                <button
                  class="st-link"
                  onClick={onOverlayPreview}
                  title="开发调试：按 1920×1080 预览悬浮窗与窄侧栏"
                >
                  预览
                </button>
              )}
            </div>
          </div>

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

        {/* 2. 推演与录像设置（默认展开） */}
        <section class="st-card st-l-shrink">
          <div class="st-card-head">
            <span class="st-card-title">推演与录像设置</span>
            <div class="st-row-wrap">
              <span class="st-pill">
                推演 {simPrefs?.enabled === false ? '关' : `${simPrefs?.seeds ?? 10}遍`} · 录像{' '}
                {videoPrefs?.enabled ? '开' : '关'}
              </span>
              <button class="st-link" onClick={() => setSettingsOpen((v) => !v)}>
                {settingsOpen ? '收起 ▲' : '展开 ▼'}
              </button>
            </div>
          </div>

          {settingsOpen && (
            <>
              <div class="st-row">
                <label class="st-check">
                  <input
                    type="checkbox"
                    checked={simPrefs?.enabled ?? true}
                    onChange={(e) => onSimPrefsPatch({ enabled: (e.target as HTMLInputElement).checked })}
                  />
                  启用战前模拟器推演
                </label>
                <div class="st-row-wrap">
                  {[6, 10, 20].map((n) => (
                    <button
                      key={n}
                      class={`st-btn sm ${(simPrefs?.seeds ?? 10) === n ? 'active' : ''}`}
                      onClick={() => onSimPrefsPatch({ seeds: n })}
                    >
                      {n}遍
                    </button>
                  ))}
                </div>
              </div>

              <div class="st-row">
                <label class="st-check">
                  <input
                    type="checkbox"
                    checked={videoPrefs?.enabled ?? false}
                    onChange={(e) => onVideoPrefsPatch({ enabled: (e.target as HTMLInputElement).checked })}
                  />
                  监听时同步录制游戏画面
                </label>
                <button class="st-link" onClick={onOpenVideoDir}>
                  录像目录 ↗
                </button>
              </div>

              {videoPrefs?.enabled && (
                <>
                  <div class="st-row">
                    <select
                      class="st-select"
                      value={videoPrefs.preset}
                      onChange={(e) =>
                        onVideoPrefsPatch({ preset: (e.target as HTMLSelectElement).value as VideoPresetId })
                      }
                    >
                      <option value="standard">标准（推荐）· 1280×720 · 20fps · 动态码率 ≤2.5M</option>
                      <option value="high">高画质 · 1920×1080 · 30fps · 动态码率 ≤5M</option>
                      <option value="dev">轻量 · 960×540 · 5fps · 动态码率 ≤1M</option>
                      <option value="custom">自定义参数…</option>
                    </select>
                  </div>

                  <div class="st-row">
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
                      <option value="auto">采集：窗口直采 WGC（防遮挡，推荐）</option>
                      <option value="ScreenDC">采集：屏幕区域截取（不卡鼠标，会被前置窗遮挡）</option>
                    </select>
                  </div>

                  {videoPrefs.preset === 'custom' && (
                    <div class="st-cfg-grid">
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
                            onVideoPrefsPatch({ preset: 'custom', width: Number((e.target as HTMLInputElement).value) })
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
                            onVideoPrefsPatch({ preset: 'custom', height: Number((e.target as HTMLInputElement).value) })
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
                              onVideoPrefsPatch({ preset: 'custom', fps: Number((e.target as HTMLInputElement).value) })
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
                    <div class="st-live-msg" style={{ color: '#fde68a' }}>
                      未检测到 ffmpeg，将自动回退为 AVI (MJPEG) 格式保存。
                    </div>
                  )}
                </>
              )}
            </>
          )}
        </section>

        {/* 3. 历史对局（自适应占满剩余空间，点击任意记录直接展开完整回放大窗） */}
        <section class="st-card st-rec-card">
          <div class="st-card-head">
            <span class="st-card-title">历史对局 · {records.length} 场</span>
            <span style={{ fontSize: '11px', color: '#64748b' }}>{listening ? '点击查看回放（不中断监听）' : '点击记录展开回放'}</span>
          </div>

          <input
            class="st-input"
            type="search"
            placeholder="搜索对局名 / Boss / 阵容…"
            value={search}
            onInput={(e) => setSearch((e.target as HTMLInputElement).value)}
          />

          <div class="st-rec-list">
            {filteredRecords.length === 0 ? (
              <div class="st-live-msg" style={{ textAlign: 'center' }}>
                {records.length === 0 ? '暂无对局记录，点击「开始使用」后会自动保存' : '无匹配记录'}
              </div>
            ) : (
              filteredRecords.map((rec) => (
                <div
                  key={rec.file}
                  class={`st-rec-item ${activeRecordFile === rec.file ? 'active' : ''}`}
                  onClick={() => onOpenReplay(rec.file)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    onRecordContextMenu(rec.file);
                  }}
                  title={`${rec.name}（点击展开完整回放，右键管理记录）`}
                >
                  <span class="st-rec-name">{rec.name}</span>
                  <span style={{ fontSize: '10.5px', color: '#94a3b8', flexShrink: 0 }}>
                    {formatSize(rec.size)}
                  </span>
                  {devFeatures && (
                    <button
                      class="st-btn sm"
                      onClick={(e) => {
                        e.stopPropagation();
                        onOpenReview(rec.file);
                      }}
                      title="在复盘与攻略工作台中打开"
                    >
                      复盘
                    </button>
                  )}
                </div>
              ))
            )}
          </div>
        </section>
      </div>

      {/* 底部状态与数据目录 */}
      <footer class="st-l-foot">
        <div class="st-row-wrap">
          <span>v{appInfo?.version ?? '—'}</span>
          {appInfo?.spCommit && (
            <span title={`模拟器来源：${appInfo.spSource ?? 'builtin'}`}>
              · sim {appInfo.spCommit.slice(0, 7)}
            </span>
          )}
          {devFeatures && <span class="st-dev-tag">DEV</span>}
        </div>
        <div class="st-row-wrap">
          {devFeatures && (
            <label class="st-check" style={{ fontSize: '11px', color: '#94a3b8' }}>
              <input
                type="checkbox"
                checked={devMode}
                onChange={(e) => onToggleDevMode((e.target as HTMLInputElement).checked)}
              />
              开发者
            </label>
          )}
          <button class="st-link" onClick={onOpenLogsDir} title="打开本体运行日志目录（排查问题时可将最新 .log 发给开发者）">
            日志目录 ↗
          </button>
          <button class="st-link" onClick={onOpenDataDir}>
            数据目录 ↗
          </button>
        </div>
      </footer>
    </div>
  );
}
