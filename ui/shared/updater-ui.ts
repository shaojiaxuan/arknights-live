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
  return state?.latestVersion ? `${state.status}:${state.latestVersion}` : '';
}

export function isUpdateBarVisible(ui: UpdaterBannerUiState): boolean {
  const st = ui.updateState;
  if (!st) return false;
  const { status } = st;
  const isErrorVisible = status === 'error' && ui.showErrorBar;
  const candidate =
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
