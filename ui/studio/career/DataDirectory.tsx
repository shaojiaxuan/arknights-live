import { useEffect, useRef, useState } from 'preact/hooks';
import type { DataLocation, DataLocationMode } from '../types';

const choices: Record<DataLocationMode, string> = {
  migrate: '迁移并切换',
  switch: '直接切换',
  reset: '恢复默认目录',
};

export function DataDirectory({ listening }: { listening: boolean }) {
  const [location, setLocation] = useState<DataLocation | null>(null);
  const [error, setError] = useState('');
  const [retry, setRetry] = useState(0);
  const [pending, setPending] = useState<DataLocationMode | 'restart' | null>(null);
  const changing = useRef(false);

  useEffect(() => {
    let current = true;
    async function load() {
      try {
        const value = await window.api!.dataLocation();
        if (current) setLocation(value);
      } catch {
        if (current) setError('无法读取当前数据目录，请重试。');
      }
    }
    void load();
    return () => { current = false; };
  }, [retry]);

  const disabled = !location || location.override || listening || pending !== null;
  async function change(mode: DataLocationMode) {
    if (disabled || changing.current) return;
    changing.current = true;
    setPending(mode);
    setError('');
    try {
      // 目录选择、校验、二次确认和重启由主进程统一处理。取消后仍显示原路径。
      if (await window.api!.changeDataLocation(mode)) {
        setPending('restart');
        return;
      }
    } catch (e) {
      const message = e instanceof Error
        ? e.message.replace(/^Error invoking remote method '[^']+': (?:Error: )?/, '')
        : '';
      setError(message || '无法更换数据目录，请检查目录权限和可用空间。');
    }
    changing.current = false;
    setPending(null);
  }

  return (
    <div class="setting-row data-directory">
      <div class="setting-info">
        <span class="setting-title">本地数据目录{location &&
          (location.override ? ' · 环境变量指定' : location.custom ? ' · 自定义' : ' · 默认')}</span>
        {!location && !error && <span class="setting-desc" role="status">正在读取目录…</span>}
        {location && (
          <>
            <code>{location.root}</code>
            <details class="setting-desc">
              <summary>查看录包、录像与生涯数据库位置</summary>
              <div>录包与录像目录 <code>{location.recordsDir}</code></div>
              <div>生涯数据库目录 <code>{location.careerDir}</code></div>
            </details>
            {location.warning && <span class="settings-error" role="alert">{location.warning}</span>}
            {location.override ? (
              <span class="setting-desc">目录由环境变量指定。移除对应配置并重启后可在此更换。</span>
            ) : (
              <span class="setting-desc">
                迁移时建议选择新建的空目录。应用将复制录包、录像和生涯数据，保留原文件，不覆盖已有文件。
                直接切换和恢复默认目录都不复制数据。确认后将重启应用。
              </span>
            )}
            {listening && <span class="setting-desc">请先停止监听，再更换目录。</span>}
            {pending && <span role="status" class="setting-desc">
              {pending === 'restart' ? '已确认更换目录，正在重启…' : '正在处理目录更换请求…'}
            </span>}
          </>
        )}
        {error && <span role="alert" class="settings-error">{error}</span>}
      </div>
      <div class="setting-control">
        {!location && error && (
          <button type="button" class="btn-ghost" onClick={() => {
            setError('');
            setRetry(n => n + 1);
          }}>重试</button>
        )}
        {location && (Object.keys(choices) as DataLocationMode[]).map(mode => (
          <button key={mode} type="button" class="btn-ghost" data-directory={mode}
            disabled={disabled || (mode === 'reset' && !location.custom && !location.warning)}
            onClick={() => void change(mode)}>
            {choices[mode]}
          </button>
        ))}
      </div>
    </div>
  );
}
