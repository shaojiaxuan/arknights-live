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

const guideUrl: string = ipcRenderer.sendSync('app:guide-url');
contextBridge.exposeInMainWorld('api', {
  guideUrl,
  studioPrefs: ipcRenderer.sendSync('career:prefs'),
  setStudioPrefs: (patch:unknown)=>ipcRenderer.invoke('career:set-prefs',patch),
  careerFrame: (file:string,ms:number)=>ipcRenderer.invoke('career:frame',file,ms),
  showResult: (file:string)=>ipcRenderer.invoke("career:show-result",file),
  careerIndex: (reset=false)=>ipcRenderer.invoke('career:index',reset),
  onCareerProgress: (cb:(p:any)=>void)=>subscribe('career:progress',cb),
  assetsBase,
  studioSetSource: (source: 'live' | 'replay') => ipcRenderer.invoke('studio:source:set', source),
  studioSetMode: (mode: 'career' | 'replay') => ipcRenderer.invoke('studio:mode:set', mode),
  terrainMap: (levelId: string, stage: string) => ipcRenderer.invoke('maps:get', levelId, stage),
  routeData: () => ipcRenderer.invoke('maps:routes'),
  listFavorites: () => ipcRenderer.invoke('records:favorites'),
  setFavorite: (file: string, favorite: boolean) => ipcRenderer.invoke('records:favorite:set', file, favorite),
  listRecords: () => ipcRenderer.invoke('records:list'),
  openRecord: (file: string) => ipcRenderer.invoke('record:open', file),
  reveal: (file: string) => ipcRenderer.invoke('records:reveal', file),
  recordContextMenu: (file: string) => ipcRenderer.invoke('records:context-menu', file),
  onRecordsChanged: (cb: (payload: any) => void) => subscribe('records:changed', cb),
  appInfo: () => ipcRenderer.invoke('app:info'),
  openAppDir: () => ipcRenderer.invoke('app:open-app-dir'),
  dataLocation: () => ipcRenderer.invoke('data:location'),
  changeDataLocation: (mode: 'migrate' | 'switch' | 'reset') => ipcRenderer.invoke('data:change', mode),
  openDataDir: () => ipcRenderer.invoke('app:open-data-dir'),
  openLogsDir: () => ipcRenderer.invoke('app:open-logs-dir'),
  openAppLink: (target: 'source' | 'issues') => ipcRenderer.invoke('app:open-link', target),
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
  analyzeRecord: (file: string) => ipcRenderer.invoke('review:analyze', file),
  historyStats: (file: string) => ipcRenderer.invoke('review:history-stats', file),
  overlayStart: (hwnd?: string) => ipcRenderer.invoke('overlay:start', hwnd),
  overlayPreview: () => ipcRenderer.invoke('overlay:preview'),
  overlayPreviewStop: () => ipcRenderer.invoke('overlay:preview:stop'),
  overlayStop: () => ipcRenderer.invoke('overlay:stop'),
  overlayStatus: () => ipcRenderer.invoke('overlay:status:get'),
  overlayPrefsGet: () => ipcRenderer.invoke('overlay:prefs:get'),
  overlayPrefsSet: (patch: unknown) => ipcRenderer.invoke('overlay:prefs:set', patch),
  overlayLayoutReset: () => ipcRenderer.invoke('overlay:layout:reset'),
  overlayToggleUnlock: () => ipcRenderer.invoke('overlay:unlock:toggle'),
  overlaySetCalibrating: (on: boolean) => ipcRenderer.invoke('overlay:calibrate:set', on),
  overlayHotkeysSuspend: (on: boolean) => ipcRenderer.invoke('overlay:hotkeys:suspend', Boolean(on)),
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
  updaterState: () => ipcRenderer.invoke('updater:state'),
  updaterRepair: () => ipcRenderer.invoke('updater:repair'),
  updaterCheck: () => ipcRenderer.invoke('updater:check'),
  updaterDownload: () => ipcRenderer.invoke('updater:download'),
  updaterCancel: () => ipcRenderer.invoke('updater:cancel'),
  updaterApply: () => ipcRenderer.invoke('updater:apply'),
  updaterOpenUrl: (url: string) => ipcRenderer.invoke('updater:open-url', url),
  onUpdaterState: (cb: (state: any) => void) => subscribe('updater:state', cb),
  pluginsState: () => ipcRenderer.invoke('plugins:state'),
  getPluginTheme: () => ipcRenderer.invoke('plugins:theme:get'),
  pluginsReload: () => ipcRenderer.invoke('plugins:reload'),
  pluginsSetTheme: (pluginId: string | null) => ipcRenderer.invoke('plugins:theme:set', pluginId),
  pluginsSetVoice: (pluginId: string | null) => ipcRenderer.invoke('plugins:voice:set', pluginId),
  pluginsSetCompute: (kind: string, id: string | null) => ipcRenderer.invoke('plugins:compute:set', kind, id),
  pluginsSetAudio: (patch: { muted?: boolean; volume?: number }, opts?: { deferSave?: boolean }) =>
    ipcRenderer.invoke('plugins:audio:set', patch, opts),
  pluginsOpenDir: (pluginKey?: string) => ipcRenderer.invoke('plugins:open-dir', pluginKey),
  pluginsReadReadme: (pluginKey: string) => ipcRenderer.invoke('plugins:readme', pluginKey),
  pluginsImportFolder: () => ipcRenderer.invoke('plugins:import-folder'),
  pluginsImportZip: () => ipcRenderer.invoke('plugins:import-zip'),
  onPluginsState: (cb: (snap: any) => void) => subscribe('plugins:state', cb),
  onPluginTheme: (cb: (theme: any) => void) => subscribe('plugins:theme', cb),
  onPluginEvent: (cb: (ev: any) => void) => subscribe('plugins:event', cb),
  onLiveStatus: (cb: (p: unknown) => void) => subscribe('live:status', cb),
  onLiveSaved: (cb: (p: any) => void) => subscribe('live:saved', cb),
  ready: () => ipcRenderer.invoke('ui:ready'),
  onFrame: (cb: (payload: any) => void) => subscribe('frame', cb),
  onProgress: (cb: (payload: any) => void) => subscribe('progress', cb),
});

// 仅开发版的本地攻略页面使用此桥接，页面和主界面共用一个窗口。
if (guideUrl) contextBridge.exposeInMainWorld('reviewApi', {
  assetsBase,
  analyze: (file: string) => ipcRenderer.invoke('review:analyze', file),
  terrainMap: (levelId: string, stage: string) => ipcRenderer.invoke('maps:get', levelId, stage),
  routeData: () => ipcRenderer.invoke('maps:routes'),
  loadDraft: (recordName: string) => ipcRenderer.invoke('review:draft:load', recordName),
  saveDraft: (recordName: string, draft: unknown) => ipcRenderer.invoke('review:draft:save', recordName, draft),
  exportGuide: (payload: unknown) => ipcRenderer.invoke('review:export', payload),
  pickExportDir: () => ipcRenderer.invoke('review:pick-dir'),
  openFolder: (dir: string) => ipcRenderer.invoke('review:open-folder', dir),
  videoMeta: (videoFile: string | null) => ipcRenderer.invoke('review:video-meta', videoFile),
  videoFrame: (videoFile: string, absMs: number, fallbackT0?: number) =>
    ipcRenderer.invoke('review:video-frame', videoFile, absMs, fallbackT0),
  pickImage: () => ipcRenderer.invoke('review:pick-image'),
  imageFileUrl: (filePath: string) => ipcRenderer.invoke('review:image-url', filePath),
  savePastedImage: (payload: { recordName?: string; slotId?: string; dataUrl?: string }) =>
    ipcRenderer.invoke('review:save-pasted-image', payload),
  historyStats: (file?: string) => ipcRenderer.invoke('review:history-stats', file),
  sklandStatus: () => ipcRenderer.invoke('review:skland:status'),
  sklandSaveAuth: (cred: string, uid?: string) => ipcRenderer.invoke('review:skland:save-auth', cred, uid),
  sklandClearAuth: () => ipcRenderer.invoke('review:skland:clear-auth'),
  sklandFetch: (seasonId?: string) => ipcRenderer.invoke('review:skland:fetch', seasonId),
});
