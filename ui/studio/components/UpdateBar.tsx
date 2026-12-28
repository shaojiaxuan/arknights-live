import type { UpdateState } from '../../../src/main/updater';
import { getUpdateDismissKey, isUpdateBarVisible, repairView } from '@shared/updater-ui';
import { resolveUpdateNotesMarkdown } from './UpdateNotesModal';

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(bytes >= 10 * 1024 * 1024 ? 1 : 2)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${Math.round(bytes)} B`;
}

export interface UpdateBarProps {
  state: UpdateState | null;
  dismissedKey: string;
  showError: boolean;
  applyError: string;
  onDownload: () => void;
  onCancel: () => void;
  onApply: () => void;
  onRetry: () => void;
  onOpenUrl: (url: string) => void;
  onOpenNotes?: () => void;
  onDismiss: (key: string) => void;
  onDismissError: () => void;
}

/** 顶栏下方非侵入式增量更新提示条；仅在有可用更新、下载中、就绪、需完整包或用户主动操作失败时出现。 */
export function UpdateBar({
  state,
  dismissedKey,
  showError,
  applyError,
  onDownload,
  onCancel,
  onApply,
  onRetry,
  onOpenUrl,
  onOpenNotes,
  onDismiss,
  onDismissError,
}: UpdateBarProps) {
  if (
    !state ||
    !isUpdateBarVisible({
      updateState: state,
      dismissedKey,
      showErrorBar: showError,
      applyError,
    })
  ) {
    return null;
  }
  const { status, latestVersion } = state;
  const isErrorVisible = status === 'error' && showError;
  const currentDismissKey = getUpdateDismissKey(state);

  if (state.repair) {
    const { hint, label, action, disabled } = repairView(state, applyError);
    const click = { repair: onRetry, download: onDownload, cancel: onCancel, apply: onApply };
    return (
      <div class={`st-update-bar is-${status}`} role="status">
        <div class="st-update-bar-main" title={hint}>
          <span class="st-update-dot" />
          <strong>修复安装文件</strong>
          <span class="st-update-note">{hint}</span>
        </div>
        <div class="st-update-bar-actions">
          {!disabled && <button type="button" class="st-update-btn primary" onClick={click[action]}>{label}</button>}
          {isErrorVisible && <button type="button" class="st-update-btn" onClick={onDismissError}>关闭</button>}
          {(status === 'available' || status === 'ready') && (
            <button type="button" class="st-update-btn" onClick={() => onDismiss(currentDismissKey)}>稍后</button>
          )}
        </div>
      </div>
    );
  }

  const verText = latestVersion ? `v${latestVersion}` : '新版本';
  const hasNotes = Boolean(onOpenNotes && resolveUpdateNotesMarkdown(state));
  const notesTitle = state.releaseNotes.length ? state.releaseNotes.join('\n') : undefined;
  const firstNote = state.releaseNotes[0] || '';
  const sizeHint =
    state.bytesTotal > 0
      ? formatBytes(state.bytesTotal)
      : state.filesTotal > 0
        ? `${state.filesTotal} 个文件`
        : '';

  const readyWarn = applyError || state.deferredReason || '';
  const fullWarn = applyError || '';
  const mainTitle =
    status === 'error'
      ? state.error || '更新失败，请重试'
      : status === 'ready'
        ? readyWarn || notesTitle
        : status === 'full-required'
          ? fullWarn || state.fullRequiredReason || notesTitle
          : notesTitle;

  return (
    <div class={`st-update-bar is-${status}`} role={status === 'downloading' ? undefined : 'status'}>
      <div class="st-update-bar-main" title={mainTitle}>
        <span class="st-update-dot" />
        {status === 'available' && (
          <>
            <strong>发现新版本 {verText}</strong>
            {sizeHint && <span class="st-update-meta">增量 {sizeHint}</span>}
            {firstNote && <span class="st-update-note">{firstNote}</span>}
          </>
        )}
        {status === 'downloading' && (
          <>
            <strong>正在下载 {verText}</strong>
            <div
              class="st-update-progress"
              role="progressbar"
              aria-label="更新下载进度"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.max(0, Math.min(100, state.percent))}
            >
              <div class="st-update-progress-fill" style={{ width: `${Math.max(2, Math.min(100, state.percent))}%` }} />
            </div>
            <span class="st-update-meta mono">
              {state.percent}%
              {state.bytesTotal > 0 ? ` · ${formatBytes(state.bytesDone)} / ${formatBytes(state.bytesTotal)}` : ''}
              {state.activeSourceLabel ? ` · ${state.activeSourceLabel}` : ''}
            </span>
          </>
        )}
        {status === 'ready' && (
          <>
            <strong>{verText} 更新已就绪</strong>
            <span class={`st-update-note ${readyWarn ? 'is-warn' : ''}`}>
              {readyWarn || '重启后自动完成增量替换，个人对局记录与配置不会丢失'}
            </span>
          </>
        )}
        {status === 'full-required' && (
          <>
            <strong>{verText} 需要下载完整便携包</strong>
            <span class={`st-update-note ${fullWarn ? 'is-warn' : ''}`}>
              {fullWarn || state.fullRequiredReason || '运行时底座升级，请下载新版完整压缩包'}
            </span>
          </>
        )}
        {status === 'applying' && (
          <>
            <strong>正在启动更新程序并退出…</strong>
            <span class="st-update-note">替换完成后将自动重新打开 Arknights Live</span>
          </>
        )}
        {isErrorVisible && (
          <>
            <strong>更新失败</strong>
            <span class="st-update-note is-warn">{state.error || '请检查网络连接或稍后重试'}</span>
          </>
        )}
      </div>

      <div class="st-update-bar-actions">
        {hasNotes && (status === 'available' || status === 'ready' || status === 'full-required') && (
          <button type="button" class="st-update-btn" onClick={onOpenNotes}>
            更新详情
          </button>
        )}
        {status === 'available' && (
          <>
            <button type="button" class="st-update-btn primary" onClick={onDownload}>
              立即更新
            </button>
            {currentDismissKey && (
              <button type="button" class="st-update-btn" onClick={() => onDismiss(currentDismissKey)}>
                稍后
              </button>
            )}
          </>
        )}
        {status === 'downloading' && (
          <button type="button" class="st-update-btn" onClick={onCancel}>
            取消
          </button>
        )}
        {status === 'ready' && (
          <>
            <button type="button" class="st-update-btn primary" onClick={onApply}>
              重启并更新
            </button>
            {currentDismissKey && (
              <button type="button" class="st-update-btn" onClick={() => onDismiss(currentDismissKey)}>
                稍后
              </button>
            )}
          </>
        )}
        {status === 'full-required' && (
          <>
            {state.portableZip?.url && (
              <button type="button" class="st-update-btn primary" onClick={() => onOpenUrl(state.portableZip!.url)}>
                国内高速下载 ↗
              </button>
            )}
            {state.portableZip?.fallbackUrl && (
              <button
                type="button"
                class="st-update-btn"
                onClick={() => onOpenUrl(state.portableZip!.fallbackUrl!)}
              >
                GitHub ↗
              </button>
            )}
            {currentDismissKey && (
              <button type="button" class="st-update-btn" onClick={() => onDismiss(currentDismissKey)}>
                稍后
              </button>
            )}
          </>
        )}
        {isErrorVisible && (
          <>
            <button type="button" class="st-update-btn primary" onClick={onRetry}>
              重试
            </button>
            <button type="button" class="st-update-btn" onClick={onDismissError}>
              关闭
            </button>
          </>
        )}
      </div>
    </div>
  );
}
