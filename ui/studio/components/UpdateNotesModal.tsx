import { useEffect } from 'preact/hooks';
import type { UpdateState } from '../../../src/main/updater';
import { SimpleMarkdown } from '@shared/SimpleMarkdown';

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '';
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(bytes >= 10 * 1024 * 1024 ? 1 : 2)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${Math.round(bytes)} B`;
}

function formatDate(raw?: string): string {
  if (!raw) return '';
  const d = new Date(raw);
  if (Number.isNaN(d.getTime())) return '';
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

export function resolveUpdateNotesMarkdown(state: UpdateState | null): string {
  if (!state) return '';
  if (state.releaseNotesMarkdown && state.releaseNotesMarkdown.trim()) {
    return state.releaseNotesMarkdown.trim();
  }
  if (state.releaseNotes?.length) {
    return state.releaseNotes.map((line) => `- ${line}`).join('\n');
  }
  return '';
}

export interface UpdateNotesModalProps {
  open: boolean;
  state: UpdateState | null;
  onClose: () => void;
  onDownload: () => void;
  onApply: () => void;
  onOpenUrl: (url: string) => void;
}

/** 进阶更新公告弹窗：完整渲染当前/新版 Markdown 更新说明，并提供直接更新动作。 */
export function UpdateNotesModal({
  open,
  state,
  onClose,
  onDownload,
  onApply,
  onOpenUrl,
}: UpdateNotesModalProps) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  if (!open || !state) return null;
  const md = resolveUpdateNotesMarkdown(state);
  if (!md) return null;

  const ver = state.latestVersion ? `v${state.latestVersion}` : `v${state.currentVersion}`;
  const dateText = formatDate(state.publishedAt);
  const sizeHint = state.status === 'available' && state.bytesTotal > 0 ? formatBytes(state.bytesTotal) : '';
  const statusTag =
    state.status === 'available'
      ? '有新版本'
      : state.status === 'ready'
        ? '更新已就绪'
        : state.status === 'full-required'
          ? '需完整便携包'
          : state.status === 'up-to-date'
            ? '当前最新'
            : '';

  return (
    <div class="st-modal-mask" role="dialog" aria-modal="true" aria-label={`${ver} 更新公告`} onClick={onClose}>
      <div class="st-modal-card st-update-modal" onClick={(e) => e.stopPropagation()}>
        <div class="st-modal-head">
          <div class="st-modal-title-wrap">
            <h3>Arknights Live {ver} 更新公告</h3>
            <div class="st-modal-meta">
              {statusTag && <span class={`st-modal-badge is-${state.status}`}>{statusTag}</span>}
              {dateText && <span>发布于 {dateText}</span>}
              {sizeHint && <span>增量 {sizeHint}</span>}
            </div>
          </div>
          <button type="button" class="st-modal-close" aria-label="关闭" onClick={onClose}>
            ×
          </button>
        </div>

        <div class="st-modal-body">
          <SimpleMarkdown markdown={md} onOpenUrl={onOpenUrl} />
        </div>

        <div class="st-modal-foot">
          {state.status === 'available' && (
            <button
              type="button"
              class="st-update-btn primary"
              onClick={() => {
                onClose();
                onDownload();
              }}
            >
              立即更新
            </button>
          )}
          {state.status === 'ready' && (
            <button
              type="button"
              class="st-update-btn primary"
              onClick={() => {
                onClose();
                onApply();
              }}
            >
              重启并更新
            </button>
          )}
          {state.status === 'full-required' && (
            <>
              {state.portableZip?.url && (
                <button type="button" class="st-update-btn primary" onClick={() => onOpenUrl(state.portableZip!.url)}>
                  国内高速下载 ↗
                </button>
              )}
              {state.portableZip?.fallbackUrl && (
                <button type="button" class="st-update-btn" onClick={() => onOpenUrl(state.portableZip!.fallbackUrl!)}>
                  GitHub ↗
                </button>
              )}
            </>
          )}
          <button type="button" class="st-update-btn" onClick={onClose}>
            关闭
          </button>
        </div>
      </div>
    </div>
  );
}
