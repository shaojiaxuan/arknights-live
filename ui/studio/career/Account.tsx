import { useEffect, useState } from 'preact/hooks';
import type { SklandStatus, SklandGarrisonSummary } from '../../../src/main/skland';
import { Row } from './Companion';

declare global {
  interface Window {
    reviewApi?: {
      sklandStatus: () => Promise<SklandStatus>;
      sklandSaveAuth: (cred: string, uid?: string) => Promise<SklandStatus>;
      sklandFetch: (season?: string) => Promise<SklandGarrisonSummary>;
      sklandClearAuth: () => Promise<SklandStatus>;
    };
  }
}
export function Account({
  active,
  update,
}: {
  active: boolean;
  update: (s: SklandGarrisonSummary | null) => void;
}) {
  const [cred, setCred] = useState(''),
    [uid, setUid] = useState(''),
    [season, setSeason] = useState('');
  const [status, setStatus] = useState<SklandStatus>();
  const [busy, setBusy] = useState(false),
    [message, setMessage] = useState('');
  const api = window.reviewApi!;
  function apply(next: SklandStatus) {
    setStatus(next);
    update(next.cached);
  }
  useEffect(() => {
    let alive = true;
    void api
      .sklandStatus()
      .then((s) => {
        if (alive) apply(s);
      })
      .catch(() => {
        if (alive) setMessage('未能读取本机配置。');
      });
    return () => {
      alive = false;
    };
  }, [active]);
  async function run(action: 'save' | 'fetch' | 'clear') {
    if (busy || (action === 'clear' && !confirm('清除本机森空岛凭证？已同步的历史战绩会保留在本机，重新绑定同一角色后继续显示。'))) return;
    setBusy(true);
    setMessage('');
    try {
      if (action === 'save') {
        apply(await api.sklandSaveAuth(cred, uid.trim()));
        setCred('');
        setUid('');
        setMessage('角色已保存，可以同步战绩。');
      } else if (action === 'fetch') {
        const data = await api.sklandFetch(season.trim());
        apply({ ...status!, cached: data });
        setMessage(
          data.synced == null
            ? '已同步 ' + data.recent.length + ' 局。'
            : '本次同步 ' + data.synced + ' 局，新增 ' + (data.added ?? 0) + ' 局，本机累计 ' + data.recent.length + ' 局。',
        );
      } else {
        apply(await api.sklandClearAuth());
        setCred('');
        setUid('');
        setMessage('已清除。');
      }
    } catch {
      setMessage('操作失败，请核对凭证、角色、赛季和网络连接。');
    } finally {
      setBusy(false);
    }
  }
  return (
    <details class="account">
      <summary>
        <span class="setting-title">森空岛战绩同步</span>
        <span class="setting-desc">
          {status?.configured ? status.nickName + ' · ' + status.uid : '未配置，不会联网'}
        </span>
      </summary>
      <Row title="绑定角色" hint="凭证按原版方式明文保存在本机用户目录，请勿分享。UID 留空使用默认角色。">
        <input
          class="st-input"
          type="password"
          autoComplete="off"
          placeholder="森空岛 cred"
          value={cred}
          onInput={(e) => setCred(e.currentTarget.value)}
        />
        <input
          class="st-input"
          placeholder="UID（选填）"
          value={uid}
          onInput={(e) => setUid(e.currentTarget.value)}
        />
        <button class="btn-ghost" disabled={!cred.trim() || busy} onClick={() => run('save')}>
          保存角色
        </button>
      </Row>
      <Row
        title="同步战绩"
        hint={
          status?.cached
            ? status.cached.seasonName +
              ' · 本机累计 ' +
              status.cached.recent.length +
              ' 局 · ' +
              new Date(status.cached.fetchedAt).toLocaleString()
            : '森空岛每次最多返回最近 100 局，同步过的对局会一直保存在本机。'
        }
      >
        <input
          class="st-input"
          value={season}
          placeholder="赛季 ID（默认当前）"
          onInput={(e) => setSeason(e.currentTarget.value)}
        />
        <button class="btn-accent" disabled={!status?.configured || busy} onClick={() => run('fetch')}>
          同步
        </button>
        <button class="btn-ghost" disabled={!status?.configured || busy} onClick={() => run('clear')}>
          清除
        </button>
      </Row>
      {(busy || message) && (
        <div role="status" class="st-live-msg">
          {busy ? '处理中…' : message}
        </div>
      )}
    </details>
  );
}
