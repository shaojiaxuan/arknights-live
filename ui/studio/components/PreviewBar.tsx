import type { OverlayRuntimeStatus } from '@shared/types';

/** 悬浮窗 1080p 预览打开时的提示条，任何页面都能退出。 */
export function PreviewBar({ status, onExit }: { status: OverlayRuntimeStatus | null; onExit: () => void }) {
  if (!status?.preview) return null;
  return (
    <div class="st-preview-bar" role="status">
      悬浮窗预览中
      <button type="button" onClick={onExit}>
        退出预览
      </button>
    </div>
  );
}
