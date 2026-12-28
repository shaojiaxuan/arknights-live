/**
 * 独立「插件」一级页面（VS Code 风格左列表 + 右详情，方案 A）：
 * - 左侧：搜索 + 分类筛选 + 「已安装」插件列表（含快捷启停）+ 可折叠「内置」分组；
 * - 右侧：插件详情头部 + 语音插件专属播报控制条（方案 A）+ 安全只读 README.md 渲染 + 权限/兼容元信息 + 异常隔离诊断。
 */
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type {
  ComputePluginKind,
  PluginKind,
  PluginRecord,
  PluginRuntimeSnapshot,
} from '../../../src/main/plugins/types';
import { Toggle } from '../career/Companion';
import { SafeReadme } from './SafeReadme';
import { previewPluginVoiceClip, stopPluginVoicePreview } from './useStudioPluginRuntime';
import './PluginManagerSection.css';

interface NoticeState {
  kind: 'ok' | 'warn' | 'err';
  text: string;
}

type PluginFilter = 'all' | 'theme' | 'voice' | 'compute' | 'error';

interface BuiltinItem {
  id: 'builtin:theme' | 'builtin:sim';
  name: string;
  badge: string;
  icon: string;
  author: string;
  shortDesc: string;
  readme: string;
}

const BUILTIN_ITEMS: readonly BuiltinItem[] = [
  {
    id: 'builtin:theme',
    name: '默认主题（内置）',
    badge: 'BUILTIN',
    icon: '◈',
    author: 'Arknights Live',
    shortDesc: 'Rhodes Tactical HUD 默认石墨暗色与警示黄配色方案。',
    readme: [
      '# 默认主题（Rhodes Tactical HUD）',
      '',
      '软件内置默认视觉方案，采用低饱和石墨底色与高辨识度警示黄强调色，兼顾暗光对局可读性与零插件额外开销。',
      '',
      '- 覆盖范围：Studio 主控台、Game Overlay 悬浮窗、SideRail 外侧窄栏',
      '- 未启用外部主题包，或点击「切回默认主题」时立即三窗热生效',
    ].join('\n'),
  },
  {
    id: 'builtin:sim',
    name: 'stronghold-js 推演核心（内置）',
    badge: 'BUILTIN',
    icon: '⚙',
    author: 'Stronghold-Protocol',
    shortDesc: '内置无头 30Hz 战斗推演核心，零依赖开箱即用，外置引擎失效时自动兜底。',
    readme: [
      '# 内置推演引擎（stronghold-js）',
      '',
      '集成精简版 Stronghold-Protocol 无头 30Hz 推演核心，覆盖 R1–R13 常规胜率/漏怪推演与 R14–R15 Boss 伤害预测。',
      '',
      '- 外置推演插件报错、超时或不兼容时会自动无缝回退至本核心',
      '- 内置引擎始终可用，不依赖外部进程',
    ].join('\n'),
  },
];

const FILTER_TABS: ReadonlyArray<{ id: PluginFilter; label: string }> = [
  { id: 'all', label: '全部' },
  { id: 'theme', label: '主题' },
  { id: 'voice', label: '语音' },
  { id: 'compute', label: '扩展' },
  { id: 'error', label: '异常' },
];

const KIND_META: Record<PluginKind, { label: string; badge: string; icon: string; tone: string }> = {
  theme: { label: '主题皮肤包', badge: 'THEME', icon: '🎨', tone: 'is-theme' },
  voice: { label: '语音 / 音效包', badge: 'VOICE', icon: '🔊', tone: 'is-voice' },
  'sim-backend': { label: '推演引擎扩展', badge: 'SIM', icon: '⚡', tone: 'is-compute' },
  'formation-proposer': { label: '阵型提案扩展', badge: 'FORM', icon: '♟', tone: 'is-compute' },
  'overlay-widget': { label: '悬浮挂件（暂未开放）', badge: 'WIDGET', icon: '◫', tone: 'is-muted' },
  'review-template': { label: '复盘模板（暂未开放）', badge: 'REVIEW', icon: '▤', tone: 'is-muted' },
};

function pluginRowKey(rec: PluginRecord): string {
  return rec.id || `dir:${rec.dirName}`;
}

function isPluginActive(rec: PluginRecord, snap: PluginRuntimeSnapshot | null): boolean {
  if (rec.status !== 'ready' || !rec.manifest) return false;
  if (rec.manifest.kind === 'theme') return snap?.activeThemeId === rec.id;
  if (rec.manifest.kind === 'voice') return snap?.activeVoiceId === rec.id;
  return Boolean(rec.enabled);
}

function summarizeStats(rec: PluginRecord): string {
  const parts: string[] = [];
  if (rec.stats?.tokenCount) parts.push(`${rec.stats.tokenCount} 项 Token`);
  if (rec.stats?.triggerCount) parts.push(`${rec.stats.triggerCount} 条事件 · ${rec.stats.clipCount ?? 0} 段音频`);
  return parts.join(' · ');
}

function formatCompat(rec: PluginRecord): string {
  const compat = rec.manifest?.compat;
  if (!compat) return '未限制';
  const parts: string[] = [];
  if (compat.appVersion) parts.push(`App ${compat.appVersion}`);
  if (compat.gameVersions?.length) parts.push(compat.gameVersions.join(', '));
  return parts.join(' · ') || '未限制';
}

export function PluginManagerSection({ active = true }: { active?: boolean } = {}) {
  const api = window.api;
  const [snapshot, setSnapshot] = useState<PluginRuntimeSnapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<NoticeState | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [dragVolume, setDragVolume] = useState<number | null>(null);
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<PluginFilter>('all');
  const [builtinOpen, setBuiltinOpen] = useState(true);
  const [selectedKey, setSelectedKey] = useState<string>('');
  const [readmeEpoch, setReadmeEpoch] = useState(0);
  const [readmeState, setReadmeState] = useState<{
    key: string;
    loading: boolean;
    content: string | null;
    fileName?: string;
    error?: string;
  }>({ key: '', loading: false, content: null });

  const draggingVolumeRef = useRef(false);
  const pendingVolumeRef = useRef<number | null>(null);
  const audioSeqRef = useRef(0);
  const readmeReqRef = useRef(0);
  const lastReadmeFetchRef = useRef<{ key: string; epoch: number }>({ key: '', epoch: -1 });
  const previewingRef = useRef(false);
  const previewVoiceIdRef = useRef<string | null>(null);
  previewingRef.current = previewing;

  useEffect(() => {
    if (!api) return;
    let alive = true;
    let gotPush = false;
    const unsub =
      api.onPluginsState?.((snap) => {
        if (!alive) return;
        gotPush = true;
        setSnapshot(snap);
      }) ?? (() => {});

    void api
      .pluginsState?.()
      .then((snap) => {
        if (alive && !gotPush && snap) setSnapshot(snap);
      })
      .catch(() => {});

    return () => {
      alive = false;
      unsub();
      stopPluginVoicePreview();
    };
  }, [api]);

  useEffect(() => {
    const flushDrag = () => {
      if (!draggingVolumeRef.current) return;
      draggingVolumeRef.current = false;
      const pending = pendingVolumeRef.current;
      pendingVolumeRef.current = null;
      setDragVolume(null);
      if (pending !== null) {
        const seq = ++audioSeqRef.current;
        void api?.pluginsSetAudio?.({ volume: pending }).then((snap) => {
          if (seq === audioSeqRef.current && snap) setSnapshot(snap);
        }).catch(() => {});
      }
    };
    window.addEventListener('pointerup', flushDrag);
    window.addEventListener('pointercancel', flushDrag);
    window.addEventListener('mouseup', flushDrag);
    window.addEventListener('blur', flushDrag);
    return () => {
      window.removeEventListener('pointerup', flushDrag);
      window.removeEventListener('pointercancel', flushDrag);
      window.removeEventListener('mouseup', flushDrag);
      window.removeEventListener('blur', flushDrag);
      flushDrag();
    };
  }, [api]);

  const stopPreviewIfActive = () => {
    previewVoiceIdRef.current = null;
    if (previewingRef.current) {
      previewingRef.current = false;
      stopPluginVoicePreview();
      setPreviewing(false);
    }
  };

  useEffect(() => {
    if (!active) stopPreviewIfActive();
  }, [active]);

  useEffect(() => {
    if (!previewingRef.current) return;
    if (
      snapshot?.audio?.muted ||
      !snapshot?.activeVoice?.sampleClipUrl ||
      (previewVoiceIdRef.current !== null && snapshot.activeVoiceId !== previewVoiceIdRef.current)
    ) {
      stopPreviewIfActive();
    }
  }, [snapshot?.activeVoiceId, snapshot?.activeVoice?.sampleClipUrl, snapshot?.audio?.muted]);

  const plugins = snapshot?.plugins ?? [];

  // 若已选中项被移除，自动回退到首个已安装插件（或保持空态）
  useEffect(() => {
    if (!selectedKey) {
      if (plugins.length > 0) setSelectedKey(pluginRowKey(plugins[0]));
      return;
    }
    if (selectedKey.startsWith('builtin:')) return;
    if (!plugins.some((p) => pluginRowKey(p) === selectedKey)) {
      setSelectedKey(plugins.length > 0 ? pluginRowKey(plugins[0]) : '');
    }
  }, [plugins, selectedKey]);

  const selectedPlugin = useMemo(
    () => (selectedKey && !selectedKey.startsWith('builtin:') ? plugins.find((p) => pluginRowKey(p) === selectedKey) ?? null : null),
    [plugins, selectedKey],
  );
  const selectedBuiltin = useMemo(
    () => (selectedKey.startsWith('builtin:') ? BUILTIN_ITEMS.find((b) => b.id === selectedKey) ?? null : null),
    [selectedKey],
  );

  // 仅在插件页可见且选中已安装插件（或显式重载/导入）时读取 README.md，避免音量拖动/切页回访引起闪烁与重复读盘
  const selectedLookup = selectedPlugin ? selectedPlugin.id || selectedPlugin.dirName : '';
  useEffect(() => {
    if (!selectedLookup || !api?.pluginsReadReadme) {
      lastReadmeFetchRef.current = { key: '', epoch: -1 };
      setReadmeState({ key: '', loading: false, content: null });
      return;
    }
    if (!active) return;
    if (lastReadmeFetchRef.current.key === selectedLookup && lastReadmeFetchRef.current.epoch === readmeEpoch) {
      return;
    }
    let cancelled = false;
    const reqId = ++readmeReqRef.current;
    const lookup = selectedLookup;
    const epoch = readmeEpoch;
    setReadmeState((prev) =>
      prev.key === lookup
        ? { ...prev, loading: false }
        : { key: lookup, loading: true, content: null },
    );
    void api
      .pluginsReadReadme(lookup)
      .then((res) => {
        if (cancelled || reqId !== readmeReqRef.current) return;
        lastReadmeFetchRef.current = { key: lookup, epoch };
        if (res?.ok) {
          setReadmeState({ key: lookup, loading: false, content: res.content, fileName: res.fileName });
        } else {
          setReadmeState({ key: lookup, loading: false, content: null, error: res?.error });
        }
      })
      .catch(() => {
        if (cancelled || reqId !== readmeReqRef.current) return;
        lastReadmeFetchRef.current = { key: lookup, epoch };
        setReadmeState({ key: lookup, loading: false, content: null, error: '无法读取 README.md' });
      });
    return () => {
      cancelled = true;
    };
  }, [api, active, selectedLookup, readmeEpoch]);

  const handleReload = async () => {
    if (!api?.pluginsReload || busy) return;
    stopPreviewIfActive();
    setBusy(true);
    setNotice(null);
    try {
      const snap = await api.pluginsReload();
      setSnapshot(snap);
      setReadmeEpoch((n) => n + 1);
      const readyCount = snap.plugins.filter((p) => p.status === 'ready').length;
      const errCount = snap.plugins.filter((p) => p.status === 'error').length;
      setNotice({
        kind: errCount > 0 ? 'warn' : 'ok',
        text: `已重载插件目录：可用 ${readyCount} 个${errCount > 0 ? `，异常隔离 ${errCount} 个` : ''}。`,
      });
    } catch (err) {
      setNotice({ kind: 'err', text: `重载失败：${err instanceof Error ? err.message : String(err)}` });
    } finally {
      setBusy(false);
    }
  };

  const handleOpenDir = async (pluginKey?: string) => {
    if (!api?.pluginsOpenDir) return;
    try {
      await api.pluginsOpenDir(pluginKey);
    } catch (err) {
      setNotice({ kind: 'err', text: `打开插件目录失败：${err instanceof Error ? err.message : String(err)}` });
    }
  };

  const handleImport = async (kind: 'folder' | 'zip') => {
    const fn = kind === 'folder' ? api?.pluginsImportFolder : api?.pluginsImportZip;
    if (!fn || busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const res = await fn();
      if (res.snapshot) setSnapshot(res.snapshot);
      if (res.canceled) return;
      if (res.ok) {
        if (res.pluginId) setSelectedKey(res.pluginId);
        setReadmeEpoch((n) => n + 1);
        setNotice({
          kind: 'ok',
          text: `已导入插件「${res.name || res.pluginId}」，可直接启用。`,
        });
      } else {
        setNotice({ kind: 'err', text: res.error || '导入插件失败' });
      }
    } catch (err) {
      setNotice({ kind: 'err', text: `导入失败：${err instanceof Error ? err.message : String(err)}` });
    } finally {
      setBusy(false);
    }
  };

  const handleSelectTheme = async (pluginId: string | null) => {
    if (!api?.pluginsSetTheme || busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const res = await api.pluginsSetTheme(pluginId);
      setSnapshot(res.snapshot);
      if (!res.ok) {
        setNotice({ kind: 'err', text: res.error || '切换主题失败，已保持默认主题' });
      } else {
        setNotice({
          kind: 'ok',
          text: pluginId ? `已启用主题「${res.snapshot.activeTheme?.name || pluginId}」，三窗已同步热生效。` : '已恢复默认主题。',
        });
      }
    } catch (err) {
      setNotice({ kind: 'err', text: `切换主题失败：${err instanceof Error ? err.message : String(err)}` });
    } finally {
      setBusy(false);
    }
  };

  const handleSelectVoice = async (pluginId: string | null) => {
    if (!api?.pluginsSetVoice || busy) return;
    stopPreviewIfActive();
    setBusy(true);
    setNotice(null);
    try {
      const res = await api.pluginsSetVoice(pluginId);
      setSnapshot(res.snapshot);
      if (!res.ok) {
        setNotice({ kind: 'err', text: res.error || '切换语音包失败，已自动停用' });
      } else {
        setNotice({
          kind: 'ok',
          text: pluginId ? `已启用语音包「${res.snapshot.activeVoice?.name || pluginId}」。` : '已停用语音播报。',
        });
      }
    } catch (err) {
      setNotice({ kind: 'err', text: `切换语音包失败：${err instanceof Error ? err.message : String(err)}` });
    } finally {
      setBusy(false);
    }
  };

  const handleCompute = async (kind: ComputePluginKind, id: string | null) => {
    if (busy || !api?.pluginsSetCompute) return;
    setBusy(true);
    setNotice(null);
    try {
      const res = await api.pluginsSetCompute(kind, id);
      setSnapshot(res.snapshot);
      if (!res.ok) setNotice({ kind: 'warn', text: res.error || '切换计算插件失败' });
      else setNotice({ kind: 'ok', text: id ? `已启用扩展插件「${id}」。` : '已停用外置扩展，恢复内置核心。' });
    } catch {
      setNotice({ kind: 'err', text: '无法切换计算插件' });
    } finally {
      setBusy(false);
    }
  };

  const handleTogglePlugin = async (rec: PluginRecord) => {
    if (rec.status !== 'ready' || !rec.manifest) return;
    const currentlyActive = isPluginActive(rec, snapshot);
    const kind = rec.manifest.kind;
    if (kind === 'theme') {
      await handleSelectTheme(currentlyActive ? null : rec.id);
    } else if (kind === 'voice') {
      await handleSelectVoice(currentlyActive ? null : rec.id);
    } else if (kind === 'sim-backend' || kind === 'formation-proposer') {
      await handleCompute(kind, currentlyActive ? null : rec.id);
    }
  };

  const handleAudioPatch = async (patch: { muted?: boolean; volume?: number }, opts?: { deferSave?: boolean }) => {
    if (!api?.pluginsSetAudio) return;
    const seq = ++audioSeqRef.current;
    if (patch.muted) stopPreviewIfActive();
    try {
      const snap = await api.pluginsSetAudio(patch, opts);
      if (seq === audioSeqRef.current && !draggingVolumeRef.current) setSnapshot(snap);
    } catch {
      /* ignore */
    }
  };

  const handleVolumeInput = (val: number) => {
    const vol = Math.round(Math.max(0, Math.min(100, val))) / 100;
    draggingVolumeRef.current = true;
    pendingVolumeRef.current = vol;
    setDragVolume(vol);
    void handleAudioPatch({ volume: vol }, { deferSave: true });
  };

  const handleVolumeCommit = (val: number) => {
    const vol = Math.round(Math.max(0, Math.min(100, val))) / 100;
    draggingVolumeRef.current = false;
    pendingVolumeRef.current = null;
    setDragVolume(null);
    void handleAudioPatch({ volume: vol });
  };

  const handlePreviewActiveVoice = () => {
    if (previewingRef.current || previewing) {
      stopPreviewIfActive();
      return;
    }
    const activeVoice = snapshot?.activeVoice;
    if (!activeVoice?.sampleClipUrl) {
      setNotice({ kind: 'warn', text: '当前语音包没有可试听的音频片段。' });
      return;
    }
    setNotice(null);
    previewVoiceIdRef.current = snapshot?.activeVoiceId ?? null;
    previewingRef.current = true;
    setPreviewing(true);
    const ok = previewPluginVoiceClip(activeVoice.sampleClipUrl, activeVoice.volumeScale, {
      onEnded: () => {
        previewVoiceIdRef.current = null;
        previewingRef.current = false;
        setPreviewing(false);
      },
      onError: (reason) => {
        previewVoiceIdRef.current = null;
        previewingRef.current = false;
        setPreviewing(false);
        setNotice({ kind: 'err', text: `试听播放失败：${reason}` });
      },
    });
    if (!ok) {
      previewVoiceIdRef.current = null;
      previewingRef.current = false;
      setPreviewing(false);
      setNotice({ kind: 'err', text: '试听播放失败，请检查音频文件。' });
    }
  };

  const filteredPlugins = useMemo(() => {
    const q = query.trim().toLowerCase();
    return plugins.filter((p) => {
      const kind = p.manifest?.kind;
      if (filter === 'theme' && kind !== 'theme') return false;
      if (filter === 'voice' && kind !== 'voice') return false;
      if (filter === 'compute' && kind !== 'sim-backend' && kind !== 'formation-proposer') return false;
      if (filter === 'error' && p.status !== 'error' && p.status !== 'unsupported') return false;
      if (q) {
        const hay = [p.manifest?.name, p.id, p.dirName, p.manifest?.author, p.manifest?.description]
          .filter(Boolean)
          .join(' ')
          .toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [plugins, filter, query]);

  const activeThemeId = snapshot?.activeThemeId ?? null;
  const activeVoiceId = snapshot?.activeVoiceId ?? null;
  const activeSimPlugin = plugins.find((p) => p.status === 'ready' && p.manifest?.kind === 'sim-backend' && p.enabled) ?? null;
  const audio = snapshot?.audio ?? { muted: false, volume: 0.8 };
  const effectiveVolume = dragVolume ?? audio.volume;
  const volumePct = Math.round(Math.max(0, Math.min(1, effectiveVolume)) * 100);

  if (!api?.pluginsState) {
    return (
      <div class="plg-page" data-page="plugins">
        <div class="empty-state">
          <h2>插件管理暂不可用</h2>
          <p>请在桌面端完整运行环境中打开「插件」页面以管理主题包、语音音效包与扩展引擎。</p>
        </div>
      </div>
    );
  }

  const activeThemeLabel = activeThemeId ? snapshot?.activeTheme?.name || activeThemeId : '默认';
  const activeVoiceLabel = activeVoiceId
    ? audio.muted
      ? '已静音'
      : snapshot?.activeVoice?.name || activeVoiceId
    : '关闭';
  const activeSimLabel = activeSimPlugin ? activeSimPlugin.manifest?.name || activeSimPlugin.id : '内置';

  return (
    <div class="plg-page" data-page="plugins" data-settings="plugins">
      {/* 顶部紧凑工具条 */}
      <header class="plg-topbar">
        <div class="plg-topbar-left">
          <h1>插件</h1>
          <div class="plg-summary-chips">
            <span class="plg-stat-chip">主题 <b>{activeThemeLabel}</b></span>
            <span class="plg-stat-chip">语音 <b>{activeVoiceLabel}</b></span>
            <span class="plg-stat-chip">推演 <b>{activeSimLabel}</b></span>
          </div>
        </div>
        <div class="plg-actions">
          <button type="button" class="btn-ghost" disabled={busy} onClick={() => void handleImport('folder')}>
            + 导入文件夹
          </button>
          <button type="button" class="btn-ghost" disabled={busy} onClick={() => void handleImport('zip')}>
            + 导入 ZIP
          </button>
          <button type="button" class="btn-ghost" disabled={busy} onClick={() => void handleReload()}>
            {busy ? '处理中…' : '↻ 重载'}
          </button>
          <button type="button" class="btn-accent" onClick={() => void handleOpenDir()}>
            插件目录 ↗
          </button>
        </div>
      </header>

      {(snapshot?.fallbackNotice || notice) && (
        <div class="plg-banners">
          {snapshot?.fallbackNotice && (
            <div role="status" class="plg-banner is-warn">
              {snapshot.fallbackNotice}
            </div>
          )}
          {notice && (
            <div role="status" class={`plg-banner is-${notice.kind}`}>
              {notice.text}
            </div>
          )}
        </div>
      )}

      {/* VS Code 风格左列表 + 右详情 */}
      <div class="plg-workspace">
        <aside class="plg-sidebar" aria-label="插件列表">
          <div class="plg-sidebar-head">
            <div class="search-box">
              <svg viewBox="0 0 24 24" aria-hidden="true">
                <circle cx="11" cy="11" r="7" />
                <path d="m20 20-3.5-3.5" />
              </svg>
              <input
                type="text"
                aria-label="搜索插件"
                placeholder="搜索已安装插件名称、作者或描述…"
                value={query}
                onInput={(e) => setQuery((e.currentTarget as HTMLInputElement).value)}
              />
            </div>
            <div class="plg-filter-bar" role="group" aria-label="插件类型筛选">
              {FILTER_TABS.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  data-plugin-filter={t.id}
                  class={'plg-filter-chip' + (filter === t.id ? ' active' : '')}
                  aria-pressed={filter === t.id}
                  onClick={() => setFilter(t.id)}
                >
                  {t.label}
                </button>
              ))}
            </div>
          </div>

          <div class="plg-sidebar-scroll">
            {/* 已安装分组 */}
            <div class="plg-section-bar">
              <span>已安装 ({plugins.length})</span>
              <span class="label-en">INSTALLED</span>
            </div>

            {filteredPlugins.length > 0 ? (
              <div class="plg-rows" data-plugin-group="installed">
                {filteredPlugins.map((rec) => {
                  const key = pluginRowKey(rec);
                  const selected = selectedKey === key;
                  const on = isPluginActive(rec, snapshot);
                  const meta = rec.manifest?.kind ? KIND_META[rec.manifest.kind] : null;
                  const name = rec.manifest?.name || rec.dirName;
                  const desc =
                    rec.status === 'error'
                      ? rec.errors[0] || '插件校验失败'
                      : rec.manifest?.description || summarizeStats(rec) || rec.id;
                  return (
                    <div
                      key={key}
                      role="button"
                      tabIndex={0}
                      data-plugin-item={key}
                      class={'plg-row' + (selected ? ' is-selected' : '') + (rec.status === 'error' ? ' is-error' : '')}
                      onClick={() => setSelectedKey(key)}
                      onKeyDown={(e) => {
                        if (e.target !== e.currentTarget) return;
                        if (e.key === 'Enter' || e.key === ' ') {
                          e.preventDefault();
                          setSelectedKey(key);
                        }
                      }}
                    >
                      <div class={'plg-row-icon ' + (meta?.tone || 'is-err')} aria-hidden="true">
                        {rec.status === 'error' ? '!' : meta?.icon || '❖'}
                      </div>
                      <div class="plg-row-body">
                        <div class="plg-row-top">
                          <span class="plg-row-name">{name}</span>
                          {rec.status === 'error' ? (
                            <span class="plg-badge is-err">异常</span>
                          ) : rec.status === 'unsupported' ? (
                            <span class="plg-badge is-muted">暂未开放</span>
                          ) : on ? (
                            <span class="plg-badge is-active">已启用</span>
                          ) : (
                            <span class="plg-badge">未启用</span>
                          )}
                        </div>
                        <div class="plg-row-desc">{desc}</div>
                        <div class="plg-row-foot">
                          <span class="plg-row-meta">
                            {[rec.manifest?.author, rec.manifest?.version ? `v${rec.manifest.version}` : '']
                              .filter(Boolean)
                              .join(' · ') || rec.dirName}
                          </span>
                          {rec.status === 'ready' && (
                            <button
                              type="button"
                              class={'plg-row-toggle' + (on ? ' is-on' : '')}
                              disabled={busy}
                              data-plugin-toggle={rec.id}
                              onClick={(e) => {
                                e.stopPropagation();
                                void handleTogglePlugin(rec);
                              }}
                            >
                              {on ? '停用' : '启用'}
                            </button>
                          )}
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>
            ) : (
              <div class="plg-list-empty">
                {plugins.length === 0 ? '尚未安装外部插件' : '没有符合条件的已安装插件'}
              </div>
            )}

            {/* 可折叠内置分组 */}
            <button
              type="button"
              class="plg-section-bar is-collapsible"
              aria-expanded={builtinOpen}
              data-plugin-builtin-toggle
              onClick={() => setBuiltinOpen((v) => !v)}
            >
              <span>
                {builtinOpen ? '▾' : '▸'} 内置 ({BUILTIN_ITEMS.length})
              </span>
              <span class="label-en">@BUILTIN</span>
            </button>

            {builtinOpen && (
              <div class="plg-rows" data-plugin-group="builtin">
                {BUILTIN_ITEMS.map((item) => {
                  const selected = selectedKey === item.id;
                  const inUse = item.id === 'builtin:theme' ? activeThemeId === null : activeSimPlugin === null;
                  return (
                    <div
                      key={item.id}
                      role="button"
                      tabIndex={0}
                      data-plugin-item={item.id}
                      class={'plg-row is-builtin' + (selected ? ' is-selected' : '')}
                      onClick={() => setSelectedKey(item.id)}
                      onKeyDown={(e) => {
                        if (e.target !== e.currentTarget) return;
                        if (e.key === 'Enter' || e.key === ' ') {
                          e.preventDefault();
                          setSelectedKey(item.id);
                        }
                      }}
                    >
                      <div class="plg-row-icon is-muted" aria-hidden="true">
                        {item.icon}
                      </div>
                      <div class="plg-row-body">
                        <div class="plg-row-top">
                          <span class="plg-row-name">{item.name}</span>
                          <span class={'plg-badge' + (inUse ? ' is-ok' : ' is-muted')}>
                            {inUse ? '生效中' : '待命'}
                          </span>
                        </div>
                        <div class="plg-row-desc">{item.shortDesc}</div>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </aside>

        {/* 右侧详情区 */}
        <main class="plg-detail" aria-label="插件详情">
          {selectedPlugin ? (() => {
            const rec = selectedPlugin;
            const on = isPluginActive(rec, snapshot);
            const kind = rec.manifest?.kind;
            const meta = kind ? KIND_META[kind] : null;
            const isVoiceReady = rec.status === 'ready' && kind === 'voice';
            const isComputeKind = kind === 'sim-backend' || kind === 'formation-proposer';
            const computeNotice = isComputeKind ? snapshot?.computeNotices?.[kind] : undefined;
            const statsText = summarizeStats(rec);
            return (
              <div class="plg-detail-inner">
                <section class="card plg-detail-head-card">
                  <div class="plg-detail-head">
                    <div class="plg-detail-identity">
                      <div class={'plg-detail-icon ' + (meta?.tone || 'is-err')} aria-hidden="true">
                        {rec.status === 'error' ? '!' : meta?.icon || '❖'}
                      </div>
                      <div class="plg-detail-titles">
                        <div class="plg-item-title-row">
                          <h2>{rec.manifest?.name || rec.dirName}</h2>
                          <span class="plg-badge mono">{rec.id || rec.dirName}</span>
                          {meta && <span class="plg-kind-chip">{meta.badge}</span>}
                          {rec.status === 'error' && <span class="plg-badge is-err">校验失败</span>}
                          {rec.status === 'unsupported' && <span class="plg-badge is-muted">暂未开放</span>}
                          {on && <span class="plg-badge is-active">使用中</span>}
                        </div>
                        <p class="plg-detail-desc">
                          {rec.manifest?.description || (rec.status === 'error' ? '问题插件已自动隔离，不会影响主程序运行。' : '暂无插件简介')}
                        </p>
                        <div class="plg-detail-sub">
                          {[
                            rec.manifest?.author ? `作者：${rec.manifest.author}` : '',
                            rec.manifest?.version ? `版本：v${rec.manifest.version}` : '',
                            statsText,
                          ]
                            .filter(Boolean)
                            .join(' · ')}
                        </div>
                      </div>
                    </div>

                    <div class="plg-detail-actions">
                      {isVoiceReady && on && snapshot?.activeVoice?.sampleClipUrl && (
                        <button type="button" class="btn-ghost" onClick={handlePreviewActiveVoice}>
                          {previewing ? '■ 停止试听' : '▶ 试听'}
                        </button>
                      )}
                      {rec.status === 'ready' && (
                        <button
                          type="button"
                          class={on ? 'btn-ghost' : 'btn-accent'}
                          disabled={busy}
                          data-plugin-detail-toggle={rec.id}
                          onClick={() => void handleTogglePlugin(rec)}
                        >
                          {on ? '停用插件' : isComputeKind ? '检查并启用' : '启用插件'}
                        </button>
                      )}
                      <button
                        type="button"
                        class="btn-ghost"
                        onClick={() => void handleOpenDir(rec.id || rec.dirName)}
                      >
                        打开目录 ↗
                      </button>
                    </div>
                  </div>

                  {/* 方案 A：仅在查看可用语音插件详情时呈现播报静音与主音量控制条 */}
                  {isVoiceReady && (
                    <div class="plg-audio-bar" data-plugin-audio-bar>
                      <div class="plg-audio-item">
                        <span class="setting-title">语音播报静音</span>
                        <Toggle
                          label="语音播报静音"
                          checked={audio.muted}
                          change={(muted) => void handleAudioPatch({ muted })}
                        />
                      </div>
                      <div class="plg-audio-divider" aria-hidden="true" />
                      <div class="plg-audio-item is-volume">
                        <span class="setting-title">播报主音量</span>
                        <div class="plg-volume-row">
                          <input
                            type="range"
                            min={0}
                            max={100}
                            step={5}
                            value={volumePct}
                            aria-label="语音播报主音量"
                            onPointerDown={() => {
                              draggingVolumeRef.current = true;
                            }}
                            onInput={(e) => {
                              const v = Number((e.currentTarget as HTMLInputElement).value);
                              if (Number.isFinite(v)) handleVolumeInput(v);
                            }}
                            onChange={(e) => {
                              const v = Number((e.currentTarget as HTMLInputElement).value);
                              if (Number.isFinite(v)) handleVolumeCommit(v);
                            }}
                          />
                          <span class="mono plg-volume-val">{volumePct}%</span>
                        </div>
                      </div>
                    </div>
                  )}
                </section>

                {(rec.errors.length > 0 || rec.warnings.length > 0 || computeNotice) && (
                  <section
                    class={'plg-diag-card' + (rec.errors.length === 0 ? ' is-warn-only' : '')}
                    role="status"
                  >
                    {rec.errors.length > 0 && (
                      <div class="plg-diag-block is-err">
                        <strong>校验错误（已自动隔离）</strong>
                        <ul>
                          {rec.errors.map((err, i) => (
                            <li key={i}>{err}</li>
                          ))}
                        </ul>
                      </div>
                    )}
                    {computeNotice && (
                      <div class="plg-diag-block is-warn">
                        <strong>扩展状态</strong>
                        <p>{computeNotice}</p>
                      </div>
                    )}
                    {rec.warnings.length > 0 && (
                      <div class="plg-diag-block is-warn">
                        <strong>注意事项</strong>
                        <ul>
                          {rec.warnings.map((w, i) => (
                            <li key={i}>{w}</li>
                          ))}
                        </ul>
                      </div>
                    )}
                  </section>
                )}

                <div class="plg-detail-grid">
                  <section class="card plg-readme-card">
                    <div class="settings-card-head">
                      <h2>{readmeState.content ? (readmeState.fileName || 'README.md') : '插件说明'}</h2>
                      {readmeState.content && <span class="plg-group-sub">安全只读渲染</span>}
                    </div>
                    <div class="plg-card-body">
                      {readmeState.loading ? (
                        <p class="plg-group-sub">正在读取 README.md…</p>
                      ) : readmeState.content ? (
                        <SafeReadme markdown={readmeState.content} />
                      ) : (
                        <div class="plg-readme">
                          <p>{rec.manifest?.description || '该插件未提供 README.md 说明文档。'}</p>
                          {readmeState.error && <p class="plg-item-err">{readmeState.error}</p>}
                        </div>
                      )}
                    </div>
                  </section>

                  <section class="card plg-meta-card">
                    <div class="settings-card-head">
                      <h2>扩展信息</h2>
                    </div>
                    <div class="plg-meta-list">
                      <div class="plg-meta-row">
                        <span class="plg-meta-k">标识 ID</span>
                        <span class="plg-meta-v mono">{rec.id || '—'}</span>
                      </div>
                      <div class="plg-meta-row">
                        <span class="plg-meta-k">类型</span>
                        <span class="plg-meta-v">{meta ? `${meta.label} (${meta.badge})` : '未识别'}</span>
                      </div>
                      <div class="plg-meta-row">
                        <span class="plg-meta-k">目录名</span>
                        <span class="plg-meta-v mono">{rec.dirName}</span>
                      </div>
                      <div class="plg-meta-row">
                        <span class="plg-meta-k">兼容范围</span>
                        <span class="plg-meta-v mono">{formatCompat(rec)}</span>
                      </div>
                      {rec.manifest?.permissions?.length ? (
                        <div class="plg-meta-row">
                          <span class="plg-meta-k">声明权限</span>
                          <div class="plg-perm-chips">
                            {rec.manifest.permissions.map((perm) => (
                              <span key={perm} class="plg-badge mono">{perm}</span>
                            ))}
                          </div>
                        </div>
                      ) : null}
                      {isComputeKind && (
                        <p class="plg-compute-warn">外置扩展运行本机进程代码，请仅授权来源可信的插件。</p>
                      )}
                    </div>
                  </section>
                </div>
              </div>
            );
          })() : selectedBuiltin ? (() => {
            const item = selectedBuiltin;
            const canRestoreTheme = item.id === 'builtin:theme' && activeThemeId !== null;
            const canRestoreSim = item.id === 'builtin:sim' && activeSimPlugin !== null;
            const inUse = !canRestoreTheme && !canRestoreSim;
            return (
              <div class="plg-detail-inner">
                <section class="card plg-detail-head-card">
                  <div class="plg-detail-head">
                    <div class="plg-detail-identity">
                      <div class="plg-detail-icon is-muted" aria-hidden="true">{item.icon}</div>
                      <div class="plg-detail-titles">
                        <div class="plg-item-title-row">
                          <h2>{item.name}</h2>
                          <span class="plg-kind-chip">{item.badge}</span>
                          <span class={'plg-badge' + (inUse ? ' is-ok' : ' is-muted')}>
                            {inUse ? '生效中' : '待命'}
                          </span>
                        </div>
                        <p class="plg-detail-desc">{item.shortDesc}</p>
                        <div class="plg-detail-sub">来源：{item.author}</div>
                      </div>
                    </div>
                    <div class="plg-detail-actions">
                      {canRestoreTheme && (
                        <button
                          type="button"
                          class="btn-accent"
                          disabled={busy}
                          onClick={() => void handleSelectTheme(null)}
                        >
                          切回默认主题
                        </button>
                      )}
                      {canRestoreSim && (
                        <button
                          type="button"
                          class="btn-accent"
                          disabled={busy}
                          onClick={() => void handleCompute('sim-backend', null)}
                        >
                          切回内置引擎
                        </button>
                      )}
                    </div>
                  </div>
                </section>

                <section class="card plg-readme-card">
                  <div class="settings-card-head">
                    <h2>模块说明</h2>
                  </div>
                  <div class="plg-card-body">
                    <SafeReadme markdown={item.readme} />
                  </div>
                </section>
              </div>
            );
          })() : (
            <div class="empty-state plg-welcome">
              <h2>尚未安装外部插件</h2>
              <p>
                支持导入主题皮肤包（三窗热切换）、语音音效包（对局事件播报）与外置推演/阵型扩展。
                插件存放在用户数据目录，与软件增量更新解耦；也可点击左侧「内置」查看默认核心能力。
              </p>
              <div class="plg-actions">
                <button type="button" class="btn-accent" disabled={busy} onClick={() => void handleImport('folder')}>
                  + 导入文件夹
                </button>
                <button type="button" class="btn-ghost" disabled={busy} onClick={() => void handleImport('zip')}>
                  + 导入 ZIP
                </button>
                <button type="button" class="btn-ghost" onClick={() => void handleOpenDir()}>
                  打开插件目录 ↗
                </button>
              </div>
              {snapshot?.pluginsDir && <div class="plg-welcome-dir mono">{snapshot.pluginsDir}</div>}
            </div>
          )}
        </main>
      </div>
    </div>
  );
}
