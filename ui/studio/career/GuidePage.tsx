import { useEffect, useRef, useState } from 'preact/hooks';
import type { RecordSummary } from '../types';

type GuideFrame = Window & {
  syncGuide?: (records: RecordSummary[], requested?: string) => void;
};

export function GuidePage({
  records,
  request,
  active,
}: {
  records: RecordSummary[];
  request: { file?: string };
  active: boolean;
}) {
  const [editor, setEditor] = useState<Pick<GuideFrame, 'syncGuide'>>();
  const [failed, setFailed] = useState(false);
  const delivered = useRef<typeof request | undefined>(undefined);
  useEffect(() => {
    if (!editor || !active) return;
    const file = delivered.current === request ? undefined : request.file;
    editor.syncGuide?.(records, file);
    delivered.current = request;
  }, [active, editor, request, records]);

  return (
    <section class="view-pane guide-pane" hidden={!active}>
      {failed ? (
        <div class="empty-state">
          <h2>攻略中心加载失败</h2>
          <p>请检查开发版的 renderer 目录是否完整。</p>
          <button class="btn-ghost" onClick={() => setFailed(false)}>
            重新加载
          </button>
        </div>
      ) : (
        <iframe
          title="流派攻略编辑与预览"
          src={window.api?.guideUrl}
          onLoad={(event) => {
            const child = event.currentTarget.contentWindow as GuideFrame | null;
            if (!child?.syncGuide) setFailed(true);
            else {
              // Reloading the embedded document reuses the same WindowProxy.
              delivered.current = undefined;
              setEditor({ syncGuide: child.syncGuide });
            }
          }}
        />
      )}
    </section>
  );
}
