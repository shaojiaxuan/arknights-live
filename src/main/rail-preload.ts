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

contextBridge.exposeInMainWorld('railApi', {
  assetsBase,
  ready: () => ipcRenderer.invoke('rail:ready'),
  getPreferences: () => ipcRenderer.invoke('overlay:prefs:get'),
  setPreferences: (patch: unknown, opts?: { deferSave?: boolean }) =>
    ipcRenderer.invoke('overlay:prefs:set', patch, opts),
  toggleUnlock: () => ipcRenderer.invoke('overlay:unlock:toggle'),
  setCalibrating: (on: boolean) => ipcRenderer.invoke('overlay:calibrate:set', Boolean(on)),
  resetLayout: () => ipcRenderer.invoke('overlay:layout:reset'),
  simRun: (req?: unknown) => ipcRenderer.invoke('sim:run', req),
  onFrame: (cb: (payload: unknown) => void) => sub('rail:frame', cb),
  onSimState: (cb: (sim: unknown) => void) => sub('rail:sim', cb),
  onStatus: (cb: (status: unknown) => void) => sub('rail:status', cb),
  onPreferences: (cb: (prefs: unknown) => void) => sub('rail:prefs', cb),
  getPluginTheme: () => ipcRenderer.invoke('plugins:theme:get'),
  onPluginTheme: (cb: (theme: unknown) => void) => sub('rail:plugin-theme', cb),
});
