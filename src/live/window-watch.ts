import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';

export interface WindowSample {
  exists: boolean; visible: boolean; minimized: boolean; foreground: string;
  /** 前台切到非目标窗时的诊断元信息（仅含类名与进程基名，不含标题） */
  fgClass?: string;
  fgProc?: string;
  x: number; y: number; width: number; height: number;
  client?: { x: number; y: number; width: number; height: number };
  /** 模拟器内嵌渲染子窗生效时标记来源类名（如 nemuwin），常规窗口省略 */
  clientSource?: string;
  cursor?: { x: number; y: number };
  altDown?: boolean;
  f8Pressed?: boolean;
  f9Pressed?: boolean;
  f10Pressed?: boolean;
  waveTogglePressed?: boolean;
  escPressed?: boolean;
  sidebarFrame?: { outer: { x: number; y: number; width: number; height: number }; visible: { x: number; y: number; width: number; height: number } };
}
export type WatchWindow = (hwnd: string, sample: (data: WindowSample) => void, error: (message: string) => void, sidebarHwnd?: string) => () => void;

/**
 * 单个后台进程持续读窗口位置与光标坐标；不抓帧，不发送输入，也不轮询键盘。
 * - 首选内置原生 `bin/ak-win.exe --watch <hwnd> [--sidebar <hwnd>]`（零 PowerShell、零 Add-Type/csc.exe）；
 * - 仅在传入 `.ps1` 脚本路径时兼容旧版 PowerShell 探针（开发/回退用途）。
 */
export function watchWindow(helperOrScript: string, hwnd: string, sample: (data: WindowSample) => void, error: (message: string) => void, sidebarHwnd?: string): () => void {
  if (!/^(?:\d+|0x[0-9a-f]+)$/i.test(hwnd)) throw new Error('无效的游戏窗口句柄');
  if (sidebarHwnd !== undefined && !/^\d+$/.test(sidebarHwnd)) throw new Error('Invalid sidebar handle');
  const isNativeExe = /\.exe$/i.test(helperOrScript);
  const child = isNativeExe
    ? spawn(
        helperOrScript,
        ['--watch', hwnd, ...(sidebarHwnd ? ['--sidebar', sidebarHwnd] : [])],
        { windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] },
      )
    : spawn(
        'powershell.exe',
        [
          '-NoProfile',
          '-ExecutionPolicy',
          'Bypass',
          '-File',
          helperOrScript,
          '-WindowHandle',
          hwnd,
          ...(sidebarHwnd ? ['-SidebarHandle', sidebarHwnd] : []),
        ],
        { windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] },
      );
  const lines = createInterface({ input: child.stdout });
  let stopped = false;
  let detail = '';
  const fail = (message: string): void => {
    if (stopped) return;
    stop();
    error(message);
  };
  const watchdog = setInterval(() => { if (Date.now() - lastSample > 10000) fail('读取游戏窗口超时'); }, 2000);
  let lastSample = Date.now();
  function stop(): void {
    if (stopped) return;
    stopped = true;
    clearInterval(watchdog);
    lines.close();
    child.kill();
  }
  child.stderr.on('data', (chunk: Buffer) => { detail = (detail + chunk.toString('utf8')).slice(-2000); });
  child.on('error', (e) => fail(`窗口跟随启动失败：${e.message}`));
  child.on('close', (code) => fail(`窗口跟随已停止（${code ?? '?'}）${detail.trim() ? '：' + detail.trim() : ''}`));
  lines.on('line', (line) => {
    if (stopped) return;
    try {
      const data: WindowSample = JSON.parse(line);
      if (typeof data.exists !== 'boolean' || (data.exists &&
        (![data.x, data.y, data.width, data.height].every(Number.isFinite) || typeof data.foreground !== 'string' ||
        typeof data.visible !== 'boolean' || typeof data.minimized !== 'boolean'))) throw new Error('invalid sample');
      lastSample = Date.now();
      sample(data);
      if (!data.exists) stop();
    } catch { fail('读取游戏窗口位置失败'); }
  });
  return stop;
}
