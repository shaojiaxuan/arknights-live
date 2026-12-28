import type { Dialog, IpcMain } from 'electron';
import type { ChangeMode, DataLocation } from './data-location';

export function registerDataLocation(ipc: IpcMain, dialog: Dialog, location: DataLocation,
  blocked: () => boolean, restart: () => void) {
  let changing = false;
  ipc.handle('data:location', () => location.info);
  ipc.handle('data:change', async (_e, mode: ChangeMode) => {
    if (changing || blocked()) throw new Error('请先停止监听，等待其他操作结束');
    if (location.override) throw new Error('数据路径已由环境变量指定');
    if (!['switch', 'reset', 'migrate'].includes(mode)) throw new Error('无效的目录操作');
    changing = true;
    try {
      let target = '';
      if (mode !== 'reset') {
        const picked = await dialog.showOpenDialog({
          title: '选择新的数据根目录', properties: ['openDirectory', 'createDirectory'],
        });
        if (picked.canceled || !picked.filePaths.length) return false;
        target = picked.filePaths[0];
      }
      const request = location.prepare(mode, target);
      const confirm = await dialog.showMessageBox({
        type: 'warning', title: '更换本地数据目录', message: '立即重启并更换本地数据目录？',
        detail: ['当前目录　' + request.source.root, '目标目录　' + request.target,
          mode === 'migrate' ? '启动时复制录包、录像和生涯数据库。原文件保留，大量录像可能需要较长时间，请等待启动完成。'
            : '直接使用目标目录中的数据，原目录的对局不会自动合并。'].join('\n'),
        buttons: ['重启并切换', '取消'], defaultId: 1, cancelId: 1, noLink: true,
      });
      if (confirm.response !== 0) return false;
      if (blocked()) throw new Error('监听或更新已开始，已取消切换');
      location.schedule(request);
      try { restart(); } catch (error) { location.cancel(); throw error; }
      return true;
    } finally { changing = false; }
  });
  if (location.info.warning) {
    void dialog.showMessageBox({ type: 'warning', title: '数据目录切换失败', message: location.info.warning });
  }
}
