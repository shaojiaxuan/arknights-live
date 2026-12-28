import { contextBridge, ipcRenderer } from 'electron';

const assetsBase: string = (() => {
  try {
    const v = ipcRenderer.sendSync('app:assets-url');
    return typeof v === 'string' && v ? v : '../../../assets';
  } catch {
    return '../../../assets';
  }
})();

function sub<T>(channel: string, cb: (payload: T) => void): () => void {
  const fn = (_e: Electron.IpcRendererEvent, payload: T) => cb(payload);
  ipcRenderer.on(channel, fn);
  return () => {
    ipcRenderer.removeListener(channel, fn);
  };
}

contextBridge.exposeInMainWorld('overlayApi', {
  assetsBase,
  ready: () => ipcRenderer.invoke('overlay:ready'),
  getPreferences: () => ipcRenderer.invoke('overlay:prefs:get'),
  setPreferences: (patch: unknown, opts?: { deferSave?: boolean }) =>
    ipcRenderer.invoke('overlay:prefs:set', patch, opts),
  resetLayout: () => ipcRenderer.invoke('overlay:layout:reset'),
  setCalibrating: (on: boolean) => ipcRenderer.invoke('overlay:calibrate:set', Boolean(on)),
  toggleUnlock: () => ipcRenderer.invoke('overlay:unlock:toggle'),
  toggleWidgetsHidden: () => ipcRenderer.invoke('overlay:widgets-hidden:toggle'),
  setHoverInteractive: (on: boolean) => ipcRenderer.invoke('overlay:hover-interactive', Boolean(on)),
  setDrawerOpen: (on: boolean) => ipcRenderer.invoke('overlay:drawer:state', Boolean(on)),
  openModal: (tab: string | null) => ipcRenderer.invoke('overlay:modal:open', tab),
  openStudio: () => ipcRenderer.invoke('overlay:open-studio'),
  addMark: (note?: string) => ipcRenderer.invoke('mark:add', note),
  routeData: () => ipcRenderer.invoke('maps:routes'),
  terrainMap: (levelId: string, stage: string) => ipcRenderer.invoke('maps:get', levelId, stage),
  simRun: (req?: unknown) => ipcRenderer.invoke('sim:run', req),
  placementGet: () => ipcRenderer.invoke('placement:get'),
  placementSolve: (req?: { seeds?: number; k?: number }) => ipcRenderer.invoke('placement:solve', req),
  placementClear: () => ipcRenderer.invoke('placement:clear'),
  onPlacementState: (cb: (state: unknown) => void) => sub('overlay:placement', cb),
  onFrame: (cb: (payload: unknown) => void) => sub('overlay:frame', cb),
  onSimState: (cb: (sim: unknown) => void) => sub('overlay:sim', cb),
  onStatus: (cb: (status: unknown) => void) => sub('overlay:status', cb),
  onPreferences: (cb: (prefs: unknown) => void) => sub('overlay:prefs', cb),
  onCursor: (cb: (pos: { x: number; y: number; inside: boolean }) => void) => sub('overlay:cursor', cb),
  onModal: (cb: (payload: { tab: string | null }) => void) => sub('overlay:modal', cb),
  onWavePlanToggle: (cb: () => void) => sub('overlay:wave-plan:toggle', cb),
  onDrawerToggle: (cb: () => void) => sub('overlay:drawer:toggle', cb),
  onEscape: (cb: () => void) => sub('overlay:escape', cb),
  getPluginTheme: () => ipcRenderer.invoke('plugins:theme:get'),
  onPluginTheme: (cb: (theme: unknown) => void) => sub('overlay:plugin-theme', cb),
});
