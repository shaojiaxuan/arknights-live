import type { ApplyUpdateResult, UpdateState } from '../../src/main/updater';

export interface UpdaterBannerUiState {
  updateState: UpdateState | null;
  dismissedKey: string;
  showErrorBar: boolean;
  applyError: string;
}

export const INITIAL_UPDATER_UI_STATE: UpdaterBannerUiState = {
  updateState: null,
  dismissedKey: '',
  showErrorBar: false,
  applyError: '',
};

/**
 * 收到主进程 `updater:state` 推送时收敛顶栏状态：
 * - 在 `checking` / `downloading` / `applying` 过渡态期间保留 `showErrorBar` 意图，
 *   避免用户主动点击「立即更新 / 重试」后下载失败时错误条被中间推送提前清零而吞掉；
 * - 后台静默检查默认 `showErrorBar === false`，失败时依然不打扰用户。
 */
export function reduceUpdaterStatePush(prev: UpdaterBannerUiState, next: UpdateState): UpdaterBannerUiState {
  const keepApplyError = next.status === 'ready' || next.status === 'full-required';
  const keepShowError =
    next.status === 'error' ||
    next.status === 'checking' ||
    next.status === 'downloading' ||
    next.status === 'applying';
  return {
    ...prev,
    updateState: next,
    applyError: keepApplyError ? prev.applyError : '',
    showErrorBar: keepShowError ? prev.showErrorBar : false,
  };
}

/** 处理 `updater:download` 返回：失败进入 `error` 态时显式展示顶栏错误条与重试入口，其余状态收起错误条。 */
export function reduceUpdaterDownloadResult(prev: UpdaterBannerUiState, next: UpdateState): UpdaterBannerUiState {
  return {
    ...prev,
    updateState: next,
    showErrorBar: next.status === 'error',
  };
}

/**
 * 处理 `updater:apply` 返回：
 * - 对局监听延后（`res.deferred`）由主进程 `UpdateState.deferredReason` 托管生命周期，
 *   不写死进前端 `applyError`，确保停止监听后主进程清空 `deferredReason` 时前端提示同步消失；
 * - 其余仍停留在 `ready` 的失败（如开发态禁止原地覆盖）写入 `applyError` 就地提示；
 * - 进入 `error` 态（如缺少 `ak-updater.exe` 或拉起失败）时切至顶栏错误条展示。
 */
export function reduceUpdaterApplyResult(
  prev: UpdaterBannerUiState,
  res: ApplyUpdateResult,
  latest: UpdateState | null,
): UpdaterBannerUiState {
  const nextState = latest ?? prev.updateState;
  if (res.ok) {
    return {
      ...prev,
      updateState: nextState,
      applyError: '',
      showErrorBar: false,
    };
  }
  if (res.deferred) {
    return {
      ...prev,
      updateState: nextState,
      applyError: nextState?.deferredReason ? '' : (res.reason || '当前暂无法立即重启更新'),
      showErrorBar: false,
    };
  }
  if (nextState?.status === 'ready') {
    return {
      ...prev,
      updateState: nextState,
      applyError: res.reason || '当前暂无法立即重启更新',
      showErrorBar: false,
    };
  }
  return {
    ...prev,
    updateState: nextState,
    applyError: '',
    showErrorBar: true,
  };
}

export function getUpdateDismissKey(state: UpdateState | null): string {
  return state?.latestVersion ? `${state.repair ? 'repair:' : ''}${state.status}:${state.latestVersion}` : '';
}

export function isUpdateBarVisible(ui: UpdaterBannerUiState): boolean {
  const st = ui.updateState;
  if (!st) return false;
  const { status } = st;
  const isErrorVisible = status === 'error' && ui.showErrorBar;
  const candidate =
    (st.repair && status === 'checking') ||
    status === 'available' ||
    status === 'downloading' ||
    status === 'ready' ||
    status === 'full-required' ||
    status === 'applying' ||
    isErrorVisible;
  if (!candidate) return false;
  const key = getUpdateDismissKey(st);
  if (
    (status === 'available' || status === 'ready' || status === 'full-required') &&
    key &&
    ui.dismissedKey === key
  ) {
    return false;
  }
  return true;
}

/** 缺图提醒、设置与顶栏共用同一操作，避免修复被显示成新版本。 */
export function repairView(state: UpdateState | null, applyError = ''): {
  action: 'repair' | 'cancel' | 'download' | 'apply';
  label?: string;
  hint?: string;
  disabled?: boolean;
} {
  if (!state?.repair) {
    const busy = state && ['checking', 'downloading', 'ready', 'applying'].includes(state.status);
    return busy
      ? { action: 'repair', disabled: true, hint: '请先完成当前更新操作' }
      : { action: 'repair' };
  }
  const { status, filesDone, filesTotal, latestVersion, currentVersion } = state;
  const newer = latestVersion && latestVersion !== currentVersion;
  switch (status) {
    case 'checking':
      return { action: 'cancel', label: '取消', hint: filesTotal ? `正在检查文件 · ${filesDone} / ${filesTotal}` : '正在获取官方文件清单…' };
    case 'downloading':
      return { action: 'cancel', label: '取消', hint: `正在下载修复文件 · ${state.percent}%` };
    case 'available':
      return newer
        ? { action: 'download', label: '更新并修复', hint: `将按最新版 v${latestVersion} 修复，需替换 ${filesTotal} 个文件` }
        : { action: 'download', label: '下载修复文件', hint: '正在准备修复…' };
    case 'ready':
      return {
        action: 'apply', label: newer ? '重启并更新' : '重启并修复',
        hint: applyError || state.deferredReason || (newer ? `重启后完成修复并更新至 v${latestVersion}` :
          filesTotal ? `已准备好 ${filesTotal} 个文件，重启后完成修复` : '重启后修复本地文件清单'),
      };
    case 'applying':
      return { action: 'apply', disabled: true, label: '修复中…', hint: '正在重启并替换文件…' };
    case 'up-to-date':
      return { action: 'repair', label: '重新检查', hint: `已检查 ${filesTotal} 个文件，未发现缺失或损坏` };
    case 'error':
      return { action: 'repair', label: '重试', hint: state.error || '修复失败，请稍后重试' };
    default:
      return { action: 'repair' };
  }
}
