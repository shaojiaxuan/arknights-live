import { contextBridge, ipcRenderer, type IpcRendererEvent } from 'electron';

const assetsBase: string = (() => {
  try {
    const v = ipcRenderer.sendSync('app:assets-url');
    return typeof v === 'string' && v ? v : '../assets';
  } catch {
    return '../assets';
  }
})();

function subscribe<T>(channel: string, cb: (payload: T) => void): () => void {
  const listener = (_e: IpcRendererEvent, payload: T) => cb(payload);
  ipcRenderer.on(channel, listener);
  return () => {
    ipcRenderer.removeListener(channel, listener);
  };
}

contextBridge.exposeInMainWorld('api', {
  assetsBase,
  studioSetSource: (source: 'live' | 'replay') => ipcRenderer.invoke('studio:source:set', source),
  studioSetMode: (mode: 'compact' | 'replay') => ipcRenderer.invoke('studio:mode:set', mode),
  terrainMap: (levelId: string, stage: string) => ipcRenderer.invoke('maps:get', levelId, stage),
  routeData: () => ipcRenderer.invoke('maps:routes'),
  listRecords: () => ipcRenderer.invoke('records:list'),
  openRecord: (file: string) => ipcRenderer.invoke('record:open', file),
  reveal: (file: string) => ipcRenderer.invoke('records:reveal', file),
  recordContextMenu: (file: string) => ipcRenderer.invoke('records:context-menu', file),
  onRecordsChanged: (cb: (payload: any) => void) => subscribe('records:changed', cb),
  appInfo: () => ipcRenderer.invoke('app:info'),
  openAppDir: () => ipcRenderer.invoke('app:open-app-dir'),
  openDataDir: () => ipcRenderer.invoke('app:open-data-dir'),
  openLogsDir: () => ipcRenderer.invoke('app:open-logs-dir'),
  minimizeToTray: () => ipcRenderer.invoke('window:minimize-to-tray'),
  play: () => ipcRenderer.invoke('replay:play'),
  pause: () => ipcRenderer.invoke('replay:pause'),
  step: () => ipcRenderer.invoke('replay:step'),
  speed: (v: number) => ipcRenderer.invoke('replay:speed', v),
  seek: (ms: number) => ipcRenderer.invoke('replay:seek', ms),
  seekAt: (abs: number) => ipcRenderer.invoke('replay:seekAt', abs),
  skipBattle: (on: boolean) => ipcRenderer.invoke('replay:skipbattle', on),
  restart: () => ipcRenderer.invoke('replay:restart'),
  liveWindows: () => ipcRenderer.invoke('live:windows'),
  liveInterfaces: (backend?: string, force?: boolean) => ipcRenderer.invoke('live:interfaces', backend, force),
  openNpcapDownload: () => ipcRenderer.invoke('live:open-npcap'),
  openVideoDir: () => ipcRenderer.invoke('live:open-video-dir'),
  liveStart: (opts: any) => ipcRenderer.invoke('live:start', opts),
  liveStop: () => ipcRenderer.invoke('live:stop'),
  videoPreferences: () => ipcRenderer.invoke('live:video-prefs:get'),
  setVideoPreferences: (change: unknown) => ipcRenderer.invoke('live:video-prefs:set', change),
  mark: (note?: string) => ipcRenderer.invoke('mark:add', note),
  openReview: (file?: string) => ipcRenderer.invoke('review:open', file),
  overlayStart: (hwnd?: string) => ipcRenderer.invoke('overlay:start', hwnd),
  overlayPreview: () => ipcRenderer.invoke('overlay:preview'),
  overlayStop: () => ipcRenderer.invoke('overlay:stop'),
  overlayStatus: () => ipcRenderer.invoke('overlay:status:get'),
  overlayPrefsGet: () => ipcRenderer.invoke('overlay:prefs:get'),
  overlayPrefsSet: (patch: unknown) => ipcRenderer.invoke('overlay:prefs:set', patch),
  overlayLayoutReset: () => ipcRenderer.invoke('overlay:layout:reset'),
  overlayToggleUnlock: () => ipcRenderer.invoke('overlay:unlock:toggle'),
  overlaySetCalibrating: (on: boolean) => ipcRenderer.invoke('overlay:calibrate:set', on),
  onOverlayStatus: (cb: (status: unknown) => void) => subscribe('overlay:status', cb),
  onOverlayPrefs: (cb: (prefs: unknown) => void) => subscribe('overlay:prefs', cb),
  simGet: () => ipcRenderer.invoke('sim:get'),
  placementGet: () => ipcRenderer.invoke('placement:get'),
  placementSolve: (req?: { seeds?: number; k?: number }) => ipcRenderer.invoke('placement:solve', req),
  placementClear: () => ipcRenderer.invoke('placement:clear'),
  onPlacementState: (cb: (state: any) => void) => subscribe('placement:state', cb),
  simRun: (req?: { seat?: number; targetRound?: number; seeds?: number; force?: boolean }) =>
    ipcRenderer.invoke('sim:run', req),
  simSetView: (req: { seat?: number | null; futureRound?: number | null; run?: boolean }) =>
    ipcRenderer.invoke('sim:view', req),
  simPreferences: () => ipcRenderer.invoke('sim:prefs:get'),
  setSimPreferences: (change: { enabled?: boolean; seeds?: number }) =>
    ipcRenderer.invoke('sim:prefs:set', change),
  onSimState: (cb: (state: any) => void) => subscribe('sim:state', cb),
  onLiveStatus: (cb: (p: unknown) => void) => subscribe('live:status', cb),
  onLiveSaved: (cb: (p: any) => void) => subscribe('live:saved', cb),
  ready: () => ipcRenderer.invoke('ui:ready'),
  onFrame: (cb: (payload: any) => void) => subscribe('frame', cb),
  onProgress: (cb: (payload: any) => void) => subscribe('progress', cb),
});
