import { Account } from './Account';
import type { SklandGarrisonSummary } from '../../../src/main/skland';
import type { ComponentChildren } from 'preact';
import { useCallback, useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { MatchReview, LocalHistoryMatchItem } from '@engine/review';
import { Companion, Settings, type CompanionProps } from './Companion';
import { PreviewBar } from '../components/PreviewBar';
import { UpdateBar } from '../components/UpdateBar';
import { UpdateNotesModal } from '../components/UpdateNotesModal';
import { GuidePage } from './GuidePage';
import { PluginManagerSection } from '../settings/PluginManagerSection';
import type { RecordSummary } from '../types';
import { Detail, MatchBar } from './Detail';
import { FavoriteButton, FavoriteFeedback, isFavorite, useFavorites } from './Favorites';
import { Overview } from './Overview';
import { BondIcon, Strategy } from './Visuals';
import { withOfficial, localMatch, matchesQuery, resultText, rate, roundSpans, type Match } from './model';
import './tokens.css';
import './base.css';
import './components.css';
import './overview.css';
import './match.css';
import './settings.css';
import './studio-career.css';

const tabs = ['总览', '对局', '插件', '攻略中心', '设置'] as const;
const dayKey = (d: Date) =>
  d.getFullYear() + '-' + String(d.getMonth() + 1).padStart(2, '0') + '-' + String(d.getDate()).padStart(2, '0');
function dateLabel(date: string) {
  if (!date || date === '日期未知') return '未知日期';
  const now = new Date();
  if (date === dayKey(now)) return '今天 · ' + date.slice(5);
  if (date === dayKey(new Date(now.getTime() - 86400000))) return '昨天 · ' + date.slice(5);
  return date;
}
const blank = { mode: '', strategy: '', difficulty: '', favorite: false };
const LIST_KEY = 'arknights-live:match-list';
const narrowQuery = window.matchMedia('(max-width: 1110px)');
function readListOpen() {
  try {
    return window.localStorage.getItem(LIST_KEY) !== '0';
  } catch {
    return true;
  }
}
function ListToggle({ open, onClick }: { open: boolean; onClick: () => void }) {
  const label = open ? '收起对局列表' : '展开对局列表';
  return (
    <button type="button" class="list-toggle" title={label} aria-label={label} aria-expanded={open} onClick={onClick}>
      <svg viewBox="0 0 24 24">
        <path d="M3 4.5h18v15H3zM9 4.5v15" />
        <path d={open ? 'm16.5 9-3 3 3 3' : 'm13.5 9 3 3-3 3'} />
      </svg>
    </button>
  );
}
type Props = {
  saved?: { name: string; continuing: boolean };
  rescan: number;
  companion: CompanionProps;
  records: RecordSummary[];
  guideRequest?: { file?: string };
  onReplay: (file: string, ms?: number) => Promise<void>;
  /** 棋盘回放或实时画面；为空时显示复盘。 */
  board: ComponentChildren;
  /** 棋盘正在回放的记录；实时画面时为空。 */
  boardFile: string | null;
  onCloseBoard: () => void;
};

function useHistory(records: RecordSummary[], rescan: number) {
  const [history, setHistory] = useState<LocalHistoryMatchItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [done, setDone] = useState(0);
  const [failed, setFailed] = useState(false);
  const lastReset = useRef(0),
    initialized = useRef(false);
  useEffect(() => {
    if (!records.length && !initialized.current && !rescan) return;
    initialized.current = true;
    let current = true;
    const reset = rescan !== lastReset.current;
    lastReset.current = rescan;
    setLoading(true);
    setDone(0);
    setFailed(false);
    const unsub = window.api!.onCareerProgress(({ rows, done }) => {
      if (current) {
        setDone(done);
        setHistory(rows);
      }
    });
    void window
      .api!.careerIndex(reset)
      .then((rows) => {
        if (current) setHistory(rows);
      })
      .catch(() => {
        if (current) {
          setHistory([]);
          setFailed(true);
        }
      })
      .finally(() => {
        if (current) setLoading(false);
      });
    return () => {
      current = false;
      unsub();
    };
  }, [records, rescan]);
  const matches = useMemo(() => {
    const index = new Map(history.map((h) => [h.file, h]));
    return records.map((r) => localMatch(r, index.get(r.file))).sort((a, b) => b.date.localeCompare(a.date));
  }, [history, records]);
  return { matches, loading, done, failed };
}
export function Career(props: Props) {
  const { saved, rescan, companion: l, records, guideRequest, onReplay, board, boardFile, onCloseBoard } = props;
  const boardOpen = Boolean(board);
  const [cloud, setCloud] = useState<SklandGarrisonSummary | null>(null);
  const [scope, setScope] = useState('both');
  const [notice, setNotice] = useState('');
  const [updateNotesOpen, setUpdateNotesOpen] = useState(false);
  const handled = useRef('');

  const [page, setPage] = useState<(typeof tabs)[number]>('总览');
  const [panel, setPanel] = useState(''),
    [drawer, setDrawer] = useState(false);
  const [listOpen, setListOpen] = useState(readListOpen);
  const [narrow, setNarrow] = useState(narrowQuery.matches);
  useEffect(() => {
    const change = () => setNarrow(narrowQuery.matches);
    narrowQuery.addEventListener('change', change);
    return () => narrowQuery.removeEventListener('change', change);
  }, []);
  // 看棋盘或窗口较窄时，列表默认收起，展开后临时盖在内容上；其余时候按用户上次的选择。
  const listFloats = boardOpen || narrow;
  const listShown = listFloats ? drawer : listOpen;
  function toggleList() {
    if (listFloats) return setDrawer(!drawer);
    setListOpen(!listOpen);
    try {
      window.localStorage.setItem(LIST_KEY, listOpen ? '0' : '1');
    } catch {
      // ignore
    }
  }
  const [filters, setFilters] = useState(blank),
    [query, setQuery] = useState('');
  const [selected, setSelected] = useState(''),
    [examples, setExamples] = useState<Match[] | null>(null);
  const [detail, setDetail] = useState<MatchReview>(),
    [error, setError] = useState(''),
    [playError, setPlayError] = useState('');
  const main = useRef<HTMLElement>(null);
  const { matches, loading, done, failed } = useHistory(records, rescan);
  const favorites = useFavorites(records);
  const canFilterFavorites = !examples && (!cloud || scope !== 'cloud');
  const [guide, setGuide] = useState<{ file?: string } | undefined>();
  const showGuide = useCallback((request: { file?: string }) => {
    setGuide(request);
    setPage('攻略中心');
    setDrawer(false);
    setPanel('');
  }, []);
  useEffect(() => {
    if (guideRequest) {
      if (guideRequest.file) setExamples(null);
      showGuide(guideRequest);
    }
  }, [guideRequest, showGuide]);
  const all = useMemo(() => {
    if (examples) return examples;
    // Without synced Skland data every scope falls back to local records.
    if (!cloud || scope === 'local') return matches;
    if (scope === 'cloud') return withOfficial([], cloud.recent);
    // Hold back unpaired summaries while their corresponding files are being indexed.
    return loading ? matches : withOfficial(matches, cloud.recent);
  }, [examples, matches, scope, cloud, loading]);

  const filtered = useMemo(
    () =>
      all.filter(
        (m) =>
          (!filters.favorite || isFavorite(m, favorites.files)) &&
          (!filters.mode || m.mode === filters.mode) &&
          (!filters.difficulty || m.difficulty === filters.difficulty) &&
          (!filters.strategy || m.strategy === filters.strategy),
      ),
    [all, filters, favorites.files],
  );
  const counted = useMemo(() => filtered.filter((m) => !m.unavailable), [filtered]);
  const shown = useMemo(() => filtered.filter((m) => matchesQuery(m, query)), [filtered, query]);
  const record = shown.find((m) => m.id === selected) ?? shown[0];
  const file = record?.file;
  const info = records.find((r) => r.file === file);
  const visit = useCallback((id: string) => {
    setSelected(id);
    setQuery('');
    setPage('对局');
    setDrawer(false);
  }, []);
  function openNew(file: string) {
    if (boardOpen) onCloseBoard();
    setExamples(null);
    setScope('both');
    setFilters(blank);
    setNotice('');
    visit(file);
  }
  const canOpen = useRef(false);
  // 与原版一致：停在总览或对局页时都跳到新复盘；攻略编辑、回放、设置中不打断。
  canOpen.current = !boardOpen && (page === '总览' || page === '对局') && !examples && !panel && l.live?.phase !== 'playing';
  useEffect(() => {
    if (!saved) return;
    const rec = records.find((r) => r.file.split(/[\\/]/).pop() === saved.name);
    if (!rec) return;
    const id = rec.file + ':' + rec.mtimeMs;
    if (handled.current === id) return;
    handled.current = id;
    setNotice(rec.file);
    if (l.prefs.autoOpen && saved.continuing && canOpen.current) {
      void window
        .api!.showResult(rec.file)
        .then((ok) => {
          if (ok && handled.current === id && canOpen.current) openNew(rec.file);
        })
        .catch(() => {});
    }
  }, [saved, records]);
  const filter = useCallback(
    (strategy: string) => setFilters((f) => ({ ...f, strategy: f.strategy === strategy ? '' : strategy })),
    [],
  );
  const guideVisible = page === '攻略中心' && !examples;
  const open = page === '对局';
  const [visited, setVisited] = useState(false);
  useEffect(() => {
    if (open) {
      setVisited(true);
      if (record && selected !== record.id) setSelected(record.id);
    }
  }, [open, record?.id, selected]);
  useEffect(() => {
    if (!visited) return;
    setDetail(undefined);
    setError('');
    setPlayError('');
    if (!file) return;
    let current = true;
    const delayed = window.setTimeout(() => {
      window
        .api!.analyzeRecord(file)
        .then((v) => {
          if (current) setDetail(v);
        })
        .catch(() => {
          if (current) setError('无法分析该记录，请检查文件是否完整。');
        });
    }, 70);
    return () => {
      window.clearTimeout(delayed);
      current = false;
    };
  }, [file, info?.size, info?.mtimeMs, visited]);
  const lastViewed = useRef('');
  useEffect(() => {
    if (open && record && record.id !== lastViewed.current) {
      lastViewed.current = record.id;
      main.current?.scrollTo(0, 0);
    }
  }, [record?.id, open]);
  useEffect(() => {
    if (!panel && !drawer) return;
    const close = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setPanel('');
        setDrawer(false);
      }
    };
    window.addEventListener('keydown', close);
    return () => window.removeEventListener('keydown', close);
  }, [panel, drawer]);
  // 棋盘放在对局页里：打开时切到对局，离开对局页就关掉。
  useEffect(() => {
    if (!boardOpen) return;
    setPage('对局');
    setPanel('');
    setDrawer(false);
  }, [boardOpen]);
  useEffect(() => {
    if (boardOpen && page !== '对局') onCloseBoard();
  }, [page]);
  const boardMatch = boardFile ? matches.find((m) => m.file === boardFile) : undefined;
  const opening = useRef('');
  async function play(file: string, ms?: number) {
    if (opening.current === file) return;
    opening.current = file;
    try {
      await onReplay(file, ms);
      setPlayError('');
    } catch {
      setPlayError('回放打开失败，请检查记录文件。');
    } finally {
      if (opening.current === file) opening.current = '';
    }
  }
  function backToReview() {
    // 回放期间可能改过筛选或搜索，确保回到的是刚才那一局。
    if (boardMatch) {
      if (!shown.some((m) => m.id === boardMatch.id)) {
        setFilters(blank);
        setQuery('');
        setScope('both');
      }
      setSelected(boardMatch.id);
    }
    onCloseBoard();
  }
  const current = boardOpen ? boardMatch?.id : record?.id;
  const barFile = boardOpen ? boardFile : file;
  const barReview = barFile && detail?.meta.file === barFile ? detail : undefined;
  // 关掉开发者模式时，收起只在该模式下可用的内容。
  useEffect(() => {
    if (l.devMode) return;
    setExamples(null);
    setPage((p) => (p === '攻略中心' || p === '插件' ? '总览' : p));
  }, [l.devMode]);
  async function toggleExamples() {
    const next = examples ? null : (await import('./demo')).examples;
    setScope('both');
    setFilters(blank);
    setSelected('');
    setQuery('');
    setExamples(next);
    setPanel('');
    setPage('总览');
  }
  const wr = rate(shown);
  const count = Object.values(filters).filter(Boolean).length + Number(scope !== 'both' && !!cloud && !examples);
  const status =
    l.live?.phase === 'error'
      ? '启动失败'
      : l.listening
        ? l.live?.phase === 'playing'
          ? l.live.captureWarning ? '监听异常' : '对局中'
          : '等待开局'
        : l.overlayStatus?.preview
          ? '预览中'
          : l.overlayStatus?.attached
            ? '跟随中'
            : '未启动';
  const empty = (
    <div class="empty-state">
      <h2>{all.length ? '没有符合筛选的对局' : '暂无本地对局'}</h2>
      <p>
        {all.length
          ? '清除筛选或调整搜索条件后再试。'
          : '在实时伴侣中选择游戏窗口并开始使用。对局保存后，可在「对局」中查看回放。'}
      </p>
      {all.length ? (
        <button
          class="btn-ghost"
          onClick={() => {
            setFilters(blank);
            setQuery('');
          }}
        >
          重置筛选
        </button>
      ) : (
        <button
          class="btn-accent"
          onClick={(e) => {
            e.stopPropagation();
            setPanel('quick');
          }}
        >
          打开实时伴侣
        </button>
      )}
    </div>
  );
  return (
    <div class="career">
      <div
        class="app-root"
        onClick={(e) => {
          if (!(e.target as Element).closest('.popover')) setPanel('');
        }}
      >
        <header class="topbar">
          <div class="topbar-left">
            <a class="topbar-brand" onClick={() => setPage('总览')}>
              <span class="brand-mark brand-mark-sm">卫</span>
              <b class="brand-title">Arknights Live</b>
              {l.appInfo?.version && <span class="brand-ver">v{l.appInfo.version}</span>}
            </a>
            <nav class="top-nav">
              {tabs
                .filter((tab) => (tab !== '攻略中心' && tab !== '插件') || l.devMode)
                .map((tab) => (
                  <button
                    data-tab={tab}
                    class={'nav-tab ' + (page === tab ? 'active' : '')}
                    onClick={() => {
                      if (tab === '攻略中心' && !examples && !guide) showGuide({ file });
                      else setPage(tab);
                      setDrawer(false);
                    }}
                  >
                    {tab}
                  </button>
                ))}
            </nav>
          </div>
          <div class="topbar-right">
            {l.devMode && (
              <button class={examples ? 'btn-accent' : 'btn-ghost'} data-demo onClick={toggleExamples}>
                {examples ? '演示数据 · 返回本地' : '演示预览'}
              </button>
            )}
            {(open || page === '总览') && (
              <div class="gf-wrap popover">
                <button class="gf-trigger" onClick={() => setPanel(panel === 'filter' ? '' : 'filter')}>
                  全局筛选 {count > 0 && <span class="gf-badge">{count}</span>} ﹀
                </button>
                {panel === 'filter' && (
                  <div class="gf-menu">
                    {cloud && !examples && (
                      <div class="gf-field">
                        <label class="gf-label">数据来源</label>
                        <select
                          class="gf-select"
                          data-source
                          value={scope}
                          onChange={(e) => {
                            setScope(e.currentTarget.value);
                            setFilters(blank);
                            setQuery('');
                          }}
                        >
                          <option value="both">本地 + 森空岛</option>
                          <option value="local">本地记录</option>
                          <option value="cloud">森空岛结算</option>
                        </select>
                      </div>
                    )}
                    {canFilterFavorites && (
                      <div class="gf-field">
                        <label class="gf-label">本地收藏</label>
                        <div class="segmented">
                          {[false, true].map(favorite => (
                            <button type="button" class={filters.favorite === favorite ? 'active' : ''}
                              disabled={favorite && !favorites.ready}
                              onClick={() => setFilters({ ...filters, favorite })}>
                              {favorite ? '已收藏' : '全部'}
                            </button>
                          ))}
                        </div>
                      </div>
                    )}
                    <div class="gf-field">
                      <label class="gf-label">模式</label>
                      <div class="segmented">
                        {['', '联机', '单人'].map((mode) => (
                          <button
                            class={mode === filters.mode ? 'active' : ''}
                            onClick={() => setFilters({ ...filters, mode })}
                          >
                            {mode || '全部'}
                          </button>
                        ))}
                      </div>
                    </div>
                    {(['difficulty', 'strategy'] as const).map((k, i) => (
                      <div class="gf-field">
                        <label class="gf-label">{i ? '策略' : '难度'}</label>
                        <select
                          class="gf-select"
                          value={filters[k]}
                          onChange={(e) => setFilters({ ...filters, [k]: e.currentTarget.value })}
                        >
                          <option value="">全部</option>
                          {[...new Set(all.map((m) => m[k]).filter(Boolean))].map((s) => (
                            <option>{s}</option>
                          ))}
                        </select>
                      </div>
                    ))}
                    <div class="gf-footer">
                      <button class="btn-ghost" onClick={() => setFilters(blank)}>
                        重置筛选
                      </button>
                      <button class="btn-accent" onClick={() => setPanel('')}>
                        完成
                      </button>
                    </div>
                  </div>
                )}
              </div>
            )}
            <div class="gf-wrap popover">
              <button class="skland-pill" title={l.live?.captureWarning} onClick={() => setPanel(panel === 'quick' ? '' : 'quick')}>
                <i class="skland-dot" style={{ background: l.live?.captureWarning ? '#fbbf24' : l.listening ? 'var(--win)' : 'var(--muted)' }} />
                实时伴侣 · {status} ﹀
              </button>
              {panel === 'quick' && (
                <div class="gf-menu quick">
                  <Companion {...l} />
                </div>
              )}
            </div>
          </div>
        </header>
        <PreviewBar status={l.overlayStatus} onExit={l.onOverlayPreviewStop} />
        <UpdateBar
          state={l.updateState}
          dismissedKey={l.dismissedUpdateKey}
          showError={l.showUpdateErrorBar}
          applyError={l.updateApplyError}
          onDownload={l.onUpdateDownload}
          onCancel={l.onUpdateCancel}
          onApply={l.onUpdateApply}
          onRetry={l.updateState?.repair ? l.onRepair : l.onUpdateDownload}
          onOpenUrl={l.onUpdateOpenUrl}
          onOpenNotes={() => setUpdateNotesOpen(true)}
          onDismiss={l.onDismissUpdate}
          onDismissError={l.onDismissUpdateError}
        />
        <FavoriteFeedback favorites={favorites} />
        <div class="app-body">
          {notice && records.some((r) => r.file === notice) && (
            <div class="notice" role="status">
              {saved?.continuing ? '新对局已保存' : '停止监听时已保存记录'}
              <button class="btn-accent" onClick={() => openNew(notice)}>
                查看复盘
              </button>
              <button class="btn-ghost" onClick={() => setNotice('')}>
                忽略
              </button>
            </div>
          )}
          <section class="view-pane overview-pane" hidden={page !== '总览'}>
            {!loading && !examples && counted.length > 0 && filtered.length > counted.length && (
              <div class="index-note">{filtered.length - counted.length} 份记录未能分析，已从统计中排除</div>
            )}
            {loading && !examples && (
              <div class="index-note">
                后台分析中 · {done} / {records.length}
              </div>
            )}
            {failed && !examples && (
              <div class="index-note">
                统计读取失败{' '}
                <button class="btn-ghost" onClick={l.rebuild}>
                  重试
                </button>
              </div>
            )}
            {counted.length ? (
              <Overview
                profile={examples ? null : (cloud?.career ?? null)}
                player={examples ? undefined : matches.find((m) => m.player)?.player}
                season={examples ? '' : (cloud?.seasonName ?? '')}
                localRounds={examples ? counted.length : counted.filter((m) => m.file && !m.unavailable).length}
                mixed={scope === 'both' && !!cloud && !examples}
                rows={counted}
                current={filters.strategy}
                open={visit}
                filter={filter}
              />
            ) : filtered.length ? (
              <div class="empty-state">
                <h2>{filtered.length} 份本地回放</h2>
                <p>{loading ? '正在分析记录…' : '未能读取统计摘要。'}</p>
                <button class="btn-accent" onClick={() => setPage('对局')}>
                  查看对局
                </button>
              </div>
            ) : (
              empty
            )}
          </section>
          <section class={'view-pane matches-pane' + (listFloats || !listShown ? ' list-off' : '')} hidden={!open}>
            {listFloats && drawer && <div class="shade" onClick={() => setDrawer(false)} />}
            <aside class={'sidebar' + (listFloats ? ' floating' : '')} hidden={!listShown}>
              <div class="filters">
                <ListToggle open onClick={toggleList} />
                <div class="search-box">
                  <svg viewBox="0 0 24 24">
                    <circle cx="11" cy="11" r="7" />
                    <path d="m20 20-3.5-3.5" />
                  </svg>
                  <input
                    placeholder="搜索策略、阵容、盟约或文件名"
                    value={query}
                    onInput={(e) => setQuery(e.currentTarget.value)}
                  />
                </div>
                {canFilterFavorites && (
                  <button type="button" class="favorite-filter" aria-pressed={filters.favorite}
                    disabled={!favorites.ready && !filters.favorite}
                    title={filters.favorite ? '显示全部对局' : '只显示已收藏的本地记录'}
                    onClick={() => setFilters({ ...filters, favorite: !filters.favorite })}>
                    ★ 已收藏
                  </button>
                )}
              </div>
              <div class="list-header">
                <span class="list-header-title">
                  共 <b>{shown.length}</b> 局 · 胜率{' '}
                  <b style={{ color: wr.color }} title={shown.length < 3 ? '样本不足' : undefined}>
                    {wr.value == null ? '0%' : Math.round(wr.value * 100) + '%'}
                  </b>
                </span>
                <span class="count">
                  {wr.wins}胜 {wr.losses}负
                </span>
              </div>
              <div class="match-list">
                {filters.favorite && !shown.length && (
                  <div class="match-list-empty">
                    没有符合条件的收藏
                    <button type="button" class="btn-ghost" onClick={() => setFilters({ ...filters, favorite: false })}>
                      取消收藏筛选
                    </button>
                  </div>
                )}
                {shown.map((m, i) => (
                  <>
                    {shown[i - 1]?.date.slice(0, 10) !== m.date.slice(0, 10) && (
                      <div class="match-date-group">
                        <span class="match-date-label">{dateLabel(m.date.slice(0, 10))}</span>
                      </div>
                    )}
                    <div class="match-entry" key={m.id}>
                      <button
                        data-record={m.file}
                        title={
                          m.file
                            ? m.file.split(/[\\/]/).pop() +
                              (m.fileSize ? ' · ' + (m.fileSize / 1048576).toFixed(2) + ' MB' : '') +
                              ' · 双击回放，右键管理记录'
                            : undefined
                        }
                        class={'match-item ' + m.result + (current === m.id ? ' active' : '')}
                        onClick={() => {
                          setSelected(m.id);
                          setDrawer(false);
                          // 正在看回放时换局，继续停在回放。
                          if (!boardOpen) return;
                          if (boardFile && m.file) void play(m.file);
                          else onCloseBoard();
                        }}
                        onDblClick={() => {
                          if (m.file && !boardOpen) void play(m.file, 0);
                        }}
                        onContextMenu={(e) => {
                          e.preventDefault();
                          if (m.file) void window.api?.recordContextMenu(m.file);
                        }}
                      >
                        <div class="match-card-main">
                          <Strategy name={m.strategy} size={36} />
                          <div class="match-card-body">
                            <div class="match-row-top">
                              <div class="match-title">{m.strategy}</div>
                              <div class="match-right-status">
                                <span class={'match-result ' + m.result}>
                                  {m.interrupted ? '中断保存' : resultText[m.result]}
                                </span>
                                {m.secretFailed && (
                                  <span class="match-secret-miss" title="常规 Boss 已击杀通关，隐秘 Boss 未通过">
                                    隐秘未通过
                                  </span>
                                )}
                                <span class="match-round num">R{m.max || '—'}</span>
                              </div>
                            </div>
                            <div class="match-meta">
                              {[m.mode, m.difficulty, m.date.slice(5)].filter(Boolean).map((n) => (
                                <span class="match-meta-item">{n}</span>
                              ))}
                            </div>
                          </div>
                        </div>
                        <div class="match-row-covs">
                          <div class="match-cov-icons">
                            {m.bonds.slice(0, 4).map((b) => (
                              <BondIcon bond={b} size={22} />
                            ))}
                            {m.bonds.length > 4 && <span class="match-cov-more">+{m.bonds.length - 4}</span>}
                          </div>
                          <div class="match-card-badges">
                            {m.missing && (
                              <span class="tag tag-warn" title={'没有录到 ' + roundSpans(m.missing)}>
                                记录不全
                              </span>
                            )}
                            {m.file && !examples && !m.unavailable && !m.missing && <span class="tag ok">抓包</span>}
                            {m.file && m.unavailable && !loading && <span class="tag tag-warn">待检查</span>}
                            {examples && <span class="match-demo-mini">演示</span>}
                            {!m.file && !examples && <span class="match-summary-only">仅概要</span>}
                          </div>
                        </div>
                      </button>
                      <FavoriteButton compact match={m} favorites={favorites} />
                    </div>
                  </>
                ))}
              </div>
            </aside>
            <div class="match-view">
              <div class="match-top">
                {!listShown && <ListToggle open={false} onClick={toggleList} />}
                {(boardOpen || record) && (
                  <MatchBar
                    match={boardOpen ? boardMatch : record}
                    favorites={favorites}
                    review={barReview}
                    board={boardOpen}
                    dev={l.devMode}
                    synced={!!cloud}
                    onReview={() => boardOpen && backToReview()}
                    onBoard={() => !boardOpen && file && void play(file)}
                    guide={() => file && showGuide({ file })}
                  />
                )}
              </div>
              {playError && <p class="tag tag-warn play-error">{playError}</p>}
              {board}
              <main ref={main} class="main-panel" hidden={boardOpen}>
                {record && (open || visited) ? (
                  <Detail
                    key={record.id}
                    match={record}
                    review={detail?.meta.file === file ? detail : undefined}
                    error={error}
                    replay={(ms) => {
                      if (file) void play(file, ms);
                    }}
                  />
                ) : (
                  empty
                )}
              </main>
            </div>
          </section>
          {guide && l.devFeatures && (
            <GuidePage request={guide} records={records} active={guideVisible} />
          )}
          {examples && page === '攻略中心' && (
            <div class="empty-state">
              <h2>请使用本地对局制作攻略</h2>
              <p>演示数据没有关联的记录文件，无法编辑或导出攻略。</p>
              <button
                class="btn-accent"
                onClick={async () => {
                  await toggleExamples();
                  showGuide(guide ?? {});
                }}
              >
                返回本地并打开攻略中心
              </button>
            </div>
          )}
          {l.devFeatures && (
            <section class="view-pane plugins-pane" hidden={page !== '插件' || !l.devMode}>
              <div class="plugins-container">
                <PluginManagerSection active={page === '插件' && l.devMode} />
              </div>
            </section>
          )}
          <section class="view-pane settings-pane" hidden={page !== '设置'}>
            <div class="settings-container">
              <div class="settings-page-head">
                <h1>设置</h1>
                <span class="settings-page-note">
                  {examples ? '演示期间的设置也会保存到本机' : '改动会自动保存'}
                </span>
              </div>
              {l.prefError && (
                <p role="alert" class="settings-error">
                  {l.prefError}
                </p>
              )}
              <Settings {...l} onOpenUpdateNotes={() => setUpdateNotesOpen(true)}>
                {/* 收起时也保持挂载：它负责把已同步的战绩读进总览。 */}
                {l.devFeatures && (
                  <Account
                    active={page === '设置'}
                    update={setCloud}
                  />
                )}
              </Settings>
              {loading && (
                <p class="index-note">
                  重建统计中 · {done} / {records.length}
                </p>
              )}
            </div>
          </section>
        </div>
      </div>
      <UpdateNotesModal
        open={updateNotesOpen}
        state={l.updateState}
        onClose={() => setUpdateNotesOpen(false)}
        onDownload={l.onUpdateDownload}
        onApply={l.onUpdateApply}
        onOpenUrl={l.onUpdateOpenUrl}
      />
    </div>
  );
}
