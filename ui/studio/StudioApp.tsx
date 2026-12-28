import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import type {
  LiveStatus,
  OverlayPreferences,
  OverlayRuntimeStatus,
  PlacementViewState,
  SimViewState,
  ViewState,
} from '@shared/types';
import type {
  AppInfo,
  CaptureBackend,
  LiveMeta,
  LiveSummary,
  StudioSource,
  StudioFramePayload,
  LiveWindowsResult,
  NicItem,
  ProgressPayload,
  RecentPacket,
  RecordSummary,
  StudioBridgeApi,
  StudioMode,
  TerrainBundle,
} from './types';
import type { RoundMark, Step } from '../../src/engine/engine';
import type { SimPreferences } from '../../src/main/sim-service';
import type { VideoPreferences } from '../../src/live/video-prefs';
import {
  INITIAL_UPDATER_UI_STATE,
  reduceUpdaterApplyResult,
  reduceUpdaterDownloadResult,
  reduceUpdaterStatePush,
  type UpdaterBannerUiState,
} from '@shared/updater-ui';
import { Career } from './career/Career';
import type { CompanionProps } from './career/Companion';
import { ReplayView } from './components/ReplayView';
import { useStudioPluginRuntime } from './settings/useStudioPluginRuntime';

declare global {
  interface Window {
    api?: StudioBridgeApi;
  }
}

const DEV_MODE_KEY = 'arknights-live:dev-mode';
const CAPTURE_BACKEND_KEY = 'arknights-live:capture-backend';
const CAPTURE_NIC_KEY = 'arknights-live:capture-nic';

function readDevMode(): boolean {
  try {
    return window.localStorage.getItem(DEV_MODE_KEY) === '1';
  } catch {
    return false;
  }
}

function readCaptureBackend(): CaptureBackend {
  try {
    const v = window.localStorage.getItem(CAPTURE_BACKEND_KEY);
    if (v === 'auto' || v === 'npcap' || v === 'etw') return v;
  } catch {
    // ignore
  }
  return 'auto';
}

function readCaptureNic(): string {
  try {
    return window.localStorage.getItem(CAPTURE_NIC_KEY) || '';
  } catch {
    return '';
  }
}

export function StudioApp() {
  const api = window.api;
  useStudioPluginRuntime(api);
  const [saved, setSaved] = useState<{ name: string; continuing: boolean }>();
  const [prefs, setPrefs] = useState(api!.studioPrefs);
  const [prefError, setPrefError] = useState('');
  const [actionError, setActionError] = useState('');
  const [rescan, setRescan] = useState(0);
  const lastAttempt = useRef('');
  const starting = useRef(false);
  const listRequest = useRef(0);
  const refreshRecords = useCallback(async () => {
    if (!api) return;
    const seq = ++listRequest.current;
    const list = await api.listRecords();
    if (seq === listRequest.current) setRecords(Array.isArray(list) ? list : []);
  }, [api]);
  const assetsBase = api?.assetsBase || '../assets';

  const [mode, setMode] = useState<StudioMode>('career');
  const [guideRequest, setGuideRequest] = useState<{ file?: string }>();
  const [devMode, setDevMode] = useState<boolean>(readDevMode);
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [records, setRecords] = useState<RecordSummary[]>([]);
  const [activeRecordFile, setActiveRecordFile] = useState<string | null>(null);

  const [liveWinData, setLiveWinData] = useState<LiveWindowsResult | null>(null);
  const [selectedHwnd, setSelectedHwnd] = useState<string>('');
  const [captureBackend, setCaptureBackend] = useState<CaptureBackend>(readCaptureBackend);
  const captureBackendRef = useRef<CaptureBackend>(captureBackend);
  const refreshReqIdRef = useRef<number>(0);
  const [interfaces, setInterfaces] = useState<NicItem[]>([]);
  const [selectedIfName, setSelectedIfName] = useState<string>('');

  const [state, setState] = useState<ViewState | null>(null);
  const [steps, setSteps] = useState<Step[]>([]);
  const [progress, setProgress] = useState<ProgressPayload | null>(null);
  const [t0, setT0] = useState<number>(0);
  const [playing, setPlaying] = useState<boolean>(false);
  const [speed, setSpeed] = useState<number>(1);
  const [skipBattle, setSkipBattle] = useState<boolean>(false);
  const [recent, setRecent] = useState<RecentPacket[]>([]);
  const [marks, setMarks] = useState<RoundMark[]>([]);
  const [viewSource, setViewSource] = useState<StudioSource>('live');
  const [liveMeta, setLiveMeta] = useState<LiveMeta | null>(null);
  const [simTarget, setSimTarget] = useState<StudioFramePayload['simTarget']>({ seat: null, futureRound: null });
  const [listening, setListening] = useState<boolean>(false);
  const [live, setLive] = useState<LiveStatus | null>(null);

  const [sim, setSim] = useState<SimViewState | null>(null);
  const [placement, setPlacement] = useState<PlacementViewState | null>(null);
  const [simPrefs, setSimPrefs] = useState<SimPreferences | null>(null);
  const [videoPrefs, setVideoPrefs] = useState<VideoPreferences | null>(null);
  const [overlayStatus, setOverlayStatus] = useState<OverlayRuntimeStatus | null>(null);
  const [overlayPrefs, setOverlayPrefs] = useState<OverlayPreferences | null>(null);
  const [updateUi, setUpdateUi] = useState<UpdaterBannerUiState>(INITIAL_UPDATER_UI_STATE);

  const [routeData, setRouteData] = useState<unknown>(null);
  const [terrainBundle, setTerrainBundle] = useState<TerrainBundle | null>(null);

  const refreshLiveSources = useCallback(
    async (opts?: { backend?: CaptureBackend; force?: boolean }) => {
      if (!api) return;
      const targetBackend = opts?.backend ?? captureBackendRef.current;
      const reqId = ++refreshReqIdRef.current;
      const [winsRes, nicsRes] = await Promise.allSettled([
        api.liveWindows(),
        api.liveInterfaces(targetBackend, Boolean(opts?.force)),
      ]);
      if (reqId !== refreshReqIdRef.current) return;
      if (winsRes.status === 'fulfilled') {
        setLiveWinData(winsRes.value ?? null);
      }
      if (nicsRes.status === 'fulfilled') {
        const nicList = Array.isArray(nicsRes.value) ? nicsRes.value : [];
        setInterfaces(nicList);
        setSelectedIfName((prev) => {
          if (prev && nicList.some((n) => n.name === prev)) return prev;
          const saved = readCaptureNic();
          if (saved && nicList.some((n) => n.name === saved)) return saved;
          const rec = nicList.find((n) => n.recommended) ?? nicList.find((n) => !n.virtual) ?? nicList[0];
          return rec ? rec.name : '';
        });
      }
    },
    [api],
  );

  const handleSelectCaptureBackend = useCallback(
    (next: CaptureBackend) => {
      captureBackendRef.current = next;
      setCaptureBackend(next);
      setInterfaces([]);
      setSelectedIfName('');
      try {
        window.localStorage.setItem(CAPTURE_BACKEND_KEY, next);
      } catch {
        // ignore
      }
      void refreshLiveSources({ backend: next, force: true });
    },
    [refreshLiveSources],
  );

  const handleSelectNic = useCallback((next: string) => {
    setSelectedIfName(next);
    try {
      window.localStorage.setItem(CAPTURE_NIC_KEY, next);
    } catch {
      // ignore
    }
  }, []);

  const switchMode = useCallback(
    async (next: StudioMode) => {
      setMode(next);
      try {
        await api?.studioSetMode(next);
      } catch {
        // ignore
      }
    },
    [api],
  );

  useEffect(() => {
    if (!api) return;
    let gotOverlayPrefsPush = false;
    let gotUpdaterPush = false;
    const updateLive = (payload: LiveSummary) => {
      setListening(payload.listening);
      setLive(payload.live);
      setLiveMeta(payload.liveMeta ?? null);
    };
    void api.placementGet?.().then((p) => { if (p) setPlacement(p); }).catch(() => {});
    const unsubs: Array<() => void> = [
      api.onFrame((payload) => {
        setState(payload.state);
        setProgress(payload.progress);
        setT0(payload.t0);
        setPlaying(payload.playing);
        setSpeed(payload.speed);
        setSkipBattle(payload.skipBattle);
        setRecent(payload.recent ?? []);
        setMarks(payload.marks ?? []);
        updateLive(payload);
        setViewSource(payload.source);
        setActiveRecordFile(payload.activeRecordFile);
        setSimTarget(payload.simTarget);
        if (payload.history) {
          setSteps(payload.history);
        } else if (payload.reset) {
          setSteps(payload.steps ?? []);
        } else if (payload.steps?.length) {
          setSteps((prev) => [...prev, ...payload.steps]);
        }
      }),
      api.onProgress((p) => setProgress(p)),
      api.onSimState((s) => setSim(s)),
      ...(api.onPlacementState ? [api.onPlacementState((p) => setPlacement(p))] : []),
      api.onOverlayStatus((st) => setOverlayStatus(st)),
      api.onOverlayPrefs((p) => {
        gotOverlayPrefsPush = true;
        setOverlayPrefs(p);
      }),
      ...(api.onUpdaterState
        ? [
            api.onUpdaterState((st) => {
              gotUpdaterPush = true;
              setUpdateUi((prev) => reduceUpdaterStatePush(prev, st));
            }),
          ]
        : []),
      api.onRecordsChanged((payload) => {
        if (Array.isArray(payload.records)) {
          ++listRequest.current;
          setRecords(payload.records);
        } else {
          void refreshRecords();
        }
        if (payload.deleted) {
          setActiveRecordFile((prev) => (prev === payload.deleted ? null : prev));
        }
        if (payload.active !== undefined) setActiveRecordFile(payload.active || null);
      }),
      api.onLiveStatus(updateLive),
      api.onLiveSaved(({ file, continuing }) => {
        void refreshRecords();
        if (file) setSaved({ name: file, continuing: Boolean(continuing) });
      }),
    ];

    void api.appInfo().then((info) => setAppInfo(info));
    void refreshRecords();
    void api.routeData().then((d) => setRouteData(d));
    void api.overlayStatus().then((st) => {
      if (st) setOverlayStatus(st);
    });
    void api.overlayPrefsGet().then((p) => {
      if (p && !gotOverlayPrefsPush) setOverlayPrefs(p);
    }).catch(() => {});
    void api.videoPreferences().then((vp) => {
      if (vp) setVideoPrefs(vp);
    }).catch(() => {});
    void api.simPreferences().then((sp) => {
      if (sp) setSimPrefs(sp);
    }).catch(() => {});
    void api.updaterState?.().then((st) => {
      if (st && !gotUpdaterPush) setUpdateUi((prev) => reduceUpdaterStatePush(prev, st));
    }).catch(() => {});
    void refreshLiveSources();
    void api.ready();

    return () => {
      unsubs.forEach((u) => {
        if (typeof u === 'function') u();
      });
    };
  }, [api, refreshLiveSources, refreshRecords]);

  // 加载当前关卡完整地形包（含底图尺寸、像素格坐标与地形属性）
  const mapStage = state && state.round >= 14 ? 'boss' : 'initial';
  useEffect(() => {
    if (!api || !state?.mapId) {
      setTerrainBundle(null);
      return;
    }
    let alive = true;
    void api.terrainMap(state.mapId, mapStage).then((bundle) => {
      if (!alive) return;
      const b = bundle as TerrainBundle | null;
      setTerrainBundle(b && b.image?.w > 0 && Array.isArray(b.cells) ? b : null);
    });
    return () => {
      alive = false;
    };
  }, [api, state?.mapId, mapStage]);

  // 回放模式下空格播放/暂停
  useEffect(() => {
    if (mode !== 'replay' || !api) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.code !== 'Space' || viewSource !== 'replay') return;
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || tag === 'BUTTON') return;
      e.preventDefault();
      if (playing) void api.pause();
      else void api.play();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [mode, api, playing, viewSource]);

  const handleToggleDevMode = (on: boolean) => {
    setDevMode(on);
    try {
      window.localStorage.setItem(DEV_MODE_KEY, on ? '1' : '0');
    } catch {
      // ignore
    }
  };

  const handleSelectRecord = async (file: string) => {
    if (!api) return;
    if (file === activeRecordFile) await api.studioSetSource('replay');
    else await api.openRecord(file);
  };

  // 不传时间时，同一局接着上次的位置，换局从头开始。
  const handleReplay = async (file: string, ms?: number) => {
    const resume = ms == null && file === activeRecordFile;
    await handleSelectRecord(file);
    await api?.pause();
    if (!resume) await api?.seek(ms ?? 0);
    await switchMode('replay');
  };

  const closeBoard = () => {
    if (viewSource === 'replay') void api?.pause();
    void switchMode('career');
  };

  // 正在回放的记录被删除时，没有可显示的棋盘了。
  const lastRecordFile = useRef<string | null>(null);
  useEffect(() => {
    if (mode === 'replay' && viewSource === 'replay' && lastRecordFile.current && !activeRecordFile) closeBoard();
    lastRecordFile.current = activeRecordFile;
  }, [activeRecordFile]);

  const handleSwitchLive = async () => {
    if (!listening || !api) return;
    await api.studioSetSource('live');
    if (mode !== 'replay') await switchMode('replay');
  };

  const handleLiveStart = async (autoHwnd?: string) => {
    if (!api || listening || starting.current) return;
    starting.current = true;
    setActionError('');
    lastAttempt.current = autoHwnd || liveWinData?.autoHwnd || '';
    try {
      const winItem = (liveWinData?.windows ?? []).find((w) => w.hwnd === selectedHwnd);
      const nic = interfaces.find((n) => n.name === selectedIfName);
      await api.liveStart({
        hwnd: autoHwnd ? undefined : selectedHwnd || undefined,
        title: autoHwnd ? undefined : winItem?.title || undefined,
        ifIndex: nic ? nic.index : undefined,
        ifName: nic ? nic.name : undefined,
        captureBackend,
        recordVideo: Boolean(videoPrefs?.enabled),
      });
    } catch {
      setActionError('启动失败，请刷新游戏窗口与网卡后重试。');
    } finally {
      starting.current = false;
    }
  };

  // Arm once per appearance. Manual stop or cancelled elevation must not restart a listener.
  const auto = useRef({ start: handleLiveStart, listening });
  auto.current = { start: handleLiveStart, listening };
  useEffect(() => {
    if (!api || !prefs.autoStart || !videoPrefs || !appInfo) return;
    let cancelled = false,
      busy = false;
    const check = async () => {
      if (busy || auto.current.listening || starting.current) return;
      busy = true;
      try {
        const data = await api.liveWindows();
        if (cancelled || auto.current.listening) return;
        setLiveWinData(data);
        if (!data.autoHwnd) {
          lastAttempt.current = '';
          return;
        }
        if (
          data.canCapture &&
          data.autoHwnd !== lastAttempt.current &&
          (captureBackendRef.current !== 'npcap' || data.npcapReady) &&
          (captureBackendRef.current !== 'etw' || data.etwReady)
        ) {
          await auto.current.start(data.autoHwnd);
        }
      } catch {
        /* a transient window enumeration error may resolve at the next poll */
      } finally {
        busy = false;
      }
    };
    void check();
    const timer = setInterval(check, 5000);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [api, prefs.autoStart, !!videoPrefs, !!appInfo]);

  const handleOverlayPrefsPatch = async (patch: Partial<OverlayPreferences>) => {
    if (!api) return;
    const updated = await api.overlayPrefsSet(patch);
    if (updated) setOverlayPrefs(updated);
  };

  const handleVideoPrefsPatch = async (patch: Partial<VideoPreferences>) => {
    if (!api) return;
    const updated = await api.setVideoPreferences(patch);
    if (updated) setVideoPrefs(updated);
  };

  const handleSimPrefsPatch = async (patch: Partial<SimPreferences>) => {
    if (!api) return;
    const updated = await api.setSimPreferences(patch);
    if (updated) setSimPrefs(updated);
  };

  const handleUpdateCheck = async () => {
    if (!api?.updaterCheck) return;
    setUpdateUi((prev) => ({ ...prev, applyError: '', dismissedKey: '', showErrorBar: false }));
    try {
      const st = await api.updaterCheck();
      if (st) setUpdateUi((prev) => reduceUpdaterStatePush(prev, st));
    } catch (err) {
      const msg = err instanceof Error ? err.message : '检查更新失败，请稍后重试';
      setUpdateUi((prev) =>
        prev.updateState ? { ...prev, updateState: { ...prev.updateState, status: 'error', error: msg } } : prev,
      );
    }
  };

  const handleUpdateDownload = async (repair = false) => {
    const start = repair ? api?.updaterRepair : api?.updaterDownload;
    if (!start) return;
    setUpdateUi((prev) => ({ ...prev, applyError: '', dismissedKey: '', showErrorBar: true }));
    try {
      const st = await start();
      if (st) setUpdateUi((prev) => reduceUpdaterDownloadResult(prev, st));
    } catch (err) {
      const msg = err instanceof Error ? err.message : '下载更新失败，请稍后重试';
      setUpdateUi((prev) => ({
        ...prev,
        updateState: prev.updateState ? { ...prev.updateState, status: 'error', error: msg } : prev.updateState,
        showErrorBar: true,
      }));
    }
  };

  const handleUpdateCancel = async () => {
    if (!api?.updaterCancel) return;
    setUpdateUi((prev) => ({ ...prev, showErrorBar: false }));
    try {
      const st = await api.updaterCancel();
      if (st) setUpdateUi((prev) => reduceUpdaterStatePush(prev, st));
    } catch {
      /* 忽略取消时的 IPC 异常 */
    }
  };

  const handleUpdateApply = async () => {
    if (!api?.updaterApply) return;
    setUpdateUi((prev) => ({ ...prev, applyError: '', showErrorBar: true }));
    try {
      const res = await api.updaterApply();
      if (res && !res.ok) {
        const latest = await api.updaterState?.().catch(() => null);
        setUpdateUi((prev) => reduceUpdaterApplyResult(prev, res, latest ?? null));
      } else if (res?.ok) {
        setUpdateUi((prev) => reduceUpdaterApplyResult(prev, res, prev.updateState));
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : '启动更新程序失败';
      setUpdateUi((prev) => ({ ...prev, applyError: msg, showErrorBar: prev.updateState?.status === 'error' }));
    }
  };

  const handleUpdateOpenUrl = (url: string) => {
    setUpdateUi((prev) => ({ ...prev, applyError: '' }));
    void api?.updaterOpenUrl?.(url)
      .then((opened) => {
        if (!opened) setUpdateUi((prev) => ({ ...prev, applyError: '无法打开该下载链接，请重新检查更新后再试' }));
      })
      .catch(() => {
        setUpdateUi((prev) => ({ ...prev, applyError: '打开外部下载链接失败，请手动复制或稍后重试' }));
      });
  };

  const devFeatures = Boolean(appInfo?.devFeatures);
  const effectiveDevMode = devFeatures && devMode;

  const companion: CompanionProps = {
    prefs,
    prefError,
    actionError,
    update: (patch) => {
      void api!
        .setStudioPrefs(patch)
        .then((p) => {
          setPrefs(p);
          setPrefError('');
        })
        .catch(() => setPrefError('未能保存设置，请检查数据目录权限。'));
    },
    rebuild: () => {
      void refreshRecords().then(()=>setRescan(n=>n+1));
    },
    appInfo,
    devFeatures,
    liveWinData,
    selectedHwnd,
    onSelectHwnd: setSelectedHwnd,
    captureBackend,
    onSelectCaptureBackend: handleSelectCaptureBackend,
    interfaces,
    selectedIfName,
    onSelectIfName: handleSelectNic,
    onRefreshLiveSources: () => void refreshLiveSources({ force: true }),
    listening,
    live,
    onSwitchLive: () => void handleSwitchLive(),
    onLiveStart: () => void handleLiveStart(),
    onLiveStop: () => void api?.liveStop(),
    onMinimizeToTray: () => void api?.minimizeToTray(),
    onOpenNpcap: () => void api?.openNpcapDownload(),
    onOpenVideoDir: () => void api?.openVideoDir(),
    onOpenAppDir: () => void api?.openAppDir?.(),
    onOpenDataDir: () => void api?.openDataDir(),
    onOpenLogsDir: () => void api?.openLogsDir?.(),
    onOpenAppLink: async (target) => (await api?.openAppLink?.(target)) ?? false,
    overlayStatus,
    overlayPrefs,
    onOverlayPreview: () => void api?.overlayPreview(),
    onOverlayPreviewStop: () => void api?.overlayPreviewStop(),
    onOverlayPrefsPatch: (p) => void handleOverlayPrefsPatch(p),
    videoPrefs,
    onVideoPrefsPatch: (p) => void handleVideoPrefsPatch(p),
    simPrefs,
    onSimPrefsPatch: (p) => void handleSimPrefsPatch(p),
    updateState: updateUi.updateState,
    updateApplyError: updateUi.applyError,
    dismissedUpdateKey: updateUi.dismissedKey,
    showUpdateErrorBar: updateUi.showErrorBar,
    onRepair: () => void handleUpdateDownload(true),
    onUpdateCheck: () => void handleUpdateCheck(),
    onUpdateDownload: () => void handleUpdateDownload(),
    onUpdateCancel: () => void handleUpdateCancel(),
    onUpdateApply: () => void handleUpdateApply(),
    onUpdateOpenUrl: handleUpdateOpenUrl,
    onDismissUpdate: (key) => setUpdateUi((prev) => ({ ...prev, dismissedKey: key })),
    onDismissUpdateError: () => setUpdateUi((prev) => ({ ...prev, showErrorBar: false })),
    devMode: effectiveDevMode,
    onToggleDevMode: handleToggleDevMode,
  };

  return (
    <div class="st-app">
      <div class="st-app-body">
        <Career
          saved={saved}
          rescan={rescan}
          companion={companion}
          records={records}
          guideRequest={guideRequest}
          onReplay={handleReplay}
          boardFile={viewSource === 'replay' ? activeRecordFile : null}
          onCloseBoard={closeBoard}
          board={
            mode === 'replay' && (
              <ReplayView
                key={viewSource === 'replay' ? activeRecordFile : t0}
                viewSource={viewSource}
                initialTarget={simTarget}
                liveMeta={liveMeta}
                onSwitchLive={() => void handleSwitchLive()}
                assetsBase={assetsBase}
                activeRecordFile={viewSource === 'replay' ? activeRecordFile : null}
                state={state}
                steps={steps}
                progress={progress}
                t0={t0}
                playing={playing}
                speed={speed}
                skipBattle={skipBattle}
                recent={recent}
                marks={marks}
                listening={listening}
                sim={sim}
                terrainBundle={terrainBundle}
                routeData={routeData}
                devMode={effectiveDevMode}
                onOpenReview={() => {
                  setGuideRequest({ file: viewSource === 'replay' ? (activeRecordFile ?? undefined) : undefined });
                  closeBoard();
                }}
                previewing={Boolean(overlayStatus?.preview)}
                onOverlayPreview={overlayStatus?.preview ? companion.onOverlayPreviewStop : companion.onOverlayPreview}
                onMark={() => void api?.mark()}
                onPlay={() => void api?.play()}
                onPause={() => void api?.pause()}
                onStep={() => void api?.step()}
                onRestart={() => void api?.restart()}
                onSpeed={(v) => void api?.speed(v)}
                onSkipBattle={(on) => void api?.skipBattle(on)}
                onSeek={(ms) => api?.seek(ms)}
                onSeekAt={(abs) => void api?.seekAt(abs)}
                onSimRun={(req) => void api?.simRun(req)}
                onSimSetView={(req) => void api?.simSetView(req)}
                placement={placement}
                onSolvePlacement={api?.placementSolve ? () => void api.placementSolve?.().then((r) => r && setPlacement(r)) : undefined}
                onClearPlacement={api?.placementClear ? () => void api.placementClear?.().then((r) => setPlacement(r ?? null)) : undefined}
              />
            )
          }
        />
      </div>
    </div>
  );
}
