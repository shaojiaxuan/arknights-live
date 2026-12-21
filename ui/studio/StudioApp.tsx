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
import { LauncherView } from './components/LauncherView';
import { ReplayView } from './components/ReplayView';

declare global {
  interface Window {
    api?: StudioBridgeApi;
  }
}

const DEV_MODE_KEY = 'arknights-live:dev-mode';
const CAPTURE_BACKEND_KEY = 'arknights-live:capture-backend';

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

export function StudioApp() {
  const api = window.api;
  const assetsBase = api?.assetsBase || '../assets';

  const [mode, setMode] = useState<StudioMode>('compact');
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
      api.onOverlayPrefs((p) => setOverlayPrefs(p)),
      api.onRecordsChanged((payload) => {
        if (Array.isArray(payload.records)) {
          setRecords(payload.records);
        } else {
          void api.listRecords().then((list) => setRecords(Array.isArray(list) ? list : []));
        }
        if (payload.deleted) {
          setActiveRecordFile((prev) => (prev === payload.deleted ? null : prev));
        }
        if (payload.active !== undefined) setActiveRecordFile(payload.active || null);
      }),
      api.onLiveStatus(updateLive),
      api.onLiveSaved(() => {
        // 落盘只刷新列表，当前打开路径完全由主进程帧决定。
        void api.listRecords().then((list) => setRecords(Array.isArray(list) ? list : []));
      }),
    ];

    void api.appInfo().then((info) => setAppInfo(info));
    void api.listRecords().then((list) => setRecords(Array.isArray(list) ? list : []));
    void api.routeData().then((d) => setRouteData(d));
    void api.overlayStatus().then((st) => {
      if (st) setOverlayStatus(st);
    });
    void api.overlayPrefsGet().then((p) => {
      if (p) setOverlayPrefs(p);
    });
    void api.videoPreferences().then((vp) => {
      if (vp) setVideoPrefs(vp);
    });
    void api.simPreferences().then((sp) => {
      if (sp) setSimPrefs(sp);
    });
    void refreshLiveSources();
    void api.ready();

    return () => {
      unsubs.forEach((u) => {
        if (typeof u === 'function') u();
      });
    };
  }, [api, refreshLiveSources]);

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

  const handleOpenReplay = async (file?: string) => {
    if (file) await handleSelectRecord(file);
    await switchMode('replay');
  };

  const handleSwitchLive = async () => {
    if (!listening || !api) return;
    await api.studioSetSource('live');
    if (mode === 'compact') await switchMode('replay');
  };

  const handleLiveStart = async () => {
    if (!api) return;
    const winItem = (liveWinData?.windows ?? []).find((w) => w.hwnd === selectedHwnd);
    const nic = interfaces.find((n) => n.name === selectedIfName);
    await api.liveStart({
      hwnd: selectedHwnd || undefined,
      title: winItem?.title || undefined,
      ifIndex: nic ? nic.index : undefined,
      ifName: nic ? nic.name : undefined,
      captureBackend,
      recordVideo: Boolean(videoPrefs?.enabled),
    });
  };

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

  const devFeatures = Boolean(appInfo?.devFeatures);
  const effectiveDevMode = devFeatures && devMode;

  return (
    <div class="st-app">
      {/* 与 Windows 暗色 titleBarOverlay 无缝融合的自定义可拖拽顶栏 */}
      <div class="st-titlebar">
        <div class="st-titlebar-left">
          <span class="st-logo-mini">卫</span>
          <span class="st-titlebar-name">Arknights Live</span>
          <span class="st-titlebar-sub">卫戍协议伴侣</span>
        </div>
        <div class="st-titlebar-right">
          {devFeatures && mode === 'compact' && (
            <button
              class="st-btn sm"
              onClick={() => void api?.openReview()}
              title="打开独立复盘与攻略工作台"
            >
              ✦ 复盘攻略
            </button>
          )}
        </div>
      </div>

      <div class="st-app-body">
        {mode === 'compact' ? (
          <LauncherView
            appInfo={appInfo}
            devFeatures={devFeatures}
            records={records}
            activeRecordFile={activeRecordFile}
            liveWinData={liveWinData}
            selectedHwnd={selectedHwnd}
            onSelectHwnd={setSelectedHwnd}
            captureBackend={captureBackend}
            onSelectCaptureBackend={handleSelectCaptureBackend}
            interfaces={interfaces}
            selectedIfName={selectedIfName}
            onSelectIfName={setSelectedIfName}
            onRefreshLiveSources={() => void refreshLiveSources({ force: true })}
            listening={listening}
            live={live}
            onSwitchLive={() => void handleSwitchLive()}
            onLiveStart={() => void handleLiveStart()}
            onLiveStop={() => void api?.liveStop()}
            onMinimizeToTray={() => void api?.minimizeToTray()}
            onOpenNpcap={() => void api?.openNpcapDownload()}
            onOpenVideoDir={() => void api?.openVideoDir()}
            onOpenAppDir={() => void api?.openAppDir?.()}
            onOpenDataDir={() => void api?.openDataDir()}
            onOpenLogsDir={() => void api?.openLogsDir?.()}
            overlayStatus={overlayStatus}
            overlayPrefs={overlayPrefs}
            onOverlayPreview={() => void api?.overlayPreview()}
            onOverlayPrefsPatch={(p) => void handleOverlayPrefsPatch(p)}
            videoPrefs={videoPrefs}
            onVideoPrefsPatch={(p) => void handleVideoPrefsPatch(p)}
            simPrefs={simPrefs}
            onSimPrefsPatch={(p) => void handleSimPrefsPatch(p)}
            devMode={effectiveDevMode}
            onToggleDevMode={handleToggleDevMode}
            onOpenReplay={(file) => void handleOpenReplay(file)}
            onOpenReview={(file) => void api?.openReview(file)}
            onRecordContextMenu={(file) => void api?.recordContextMenu(file)}
          />
        ) : (
          <ReplayView
            key={viewSource === 'replay' ? activeRecordFile : t0}
            viewSource={viewSource}
            initialTarget={simTarget}
            liveMeta={liveMeta}
            onSwitchLive={() => void handleSwitchLive()}
            assetsBase={assetsBase}
            devFeatures={devFeatures}
            records={records}
            activeRecordFile={viewSource === 'replay' ? activeRecordFile : null}
            onSelectRecord={(file) => void handleSelectRecord(file)}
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
            onBackCompact={() => void switchMode('compact')}
            onOpenReview={() => void api?.openReview(activeRecordFile ?? undefined)}
            onOverlayPreview={() => void api?.overlayPreview()}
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
        )}
      </div>
    </div>
  );
}
