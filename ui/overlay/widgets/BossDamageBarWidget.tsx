import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { ViewState } from '@shared/types';

export interface OperatorEquipBadge {
  /** 装备全名（用于加载 assets/equipment-icons/<fullName>.png） */
  fullName: string;
  /** 展示名（去重或简写） */
  label: string;
  /** 是否进阶/精锐装备（原始 eq 带 ★） */
  upgraded: boolean;
}

export interface DamageSegInfo {
  segId: string;
  seat: number;
  isSelf: boolean;
  name: string;
  avatar: string;
  equips: OperatorEquipBadge[];
  damage: number;
  dps: number | null;
  seatPct: number;
  teamPct: number;
  poolPct: number | null;
  color: string;
  glow: string;
  isMvp: boolean;
  isExact: boolean;
}

interface Props {
  state: ViewState;
  assetsBase: string;
  unlocked: boolean;
  /** R15 休整期 / 终波结束后滞留展示战报时锁定默认回合，并提供免解锁收起按钮 */
  defaultRound?: number | null;
  /** 终波结束后强制标记为已结算，避免断线收尾场景下误显实时闪烁态 */
  forceSettled?: boolean;
  /** 自动滞留倒计时剩余秒数（非 null 时显示在收起按钮上） */
  dismissCountdownSec?: number | null;
  /** 收起按钮悬浮提示文案 */
  dismissTitle?: string;
  onDismissToPredict?: (() => void) | null;
  hoveredSegId?: string | null;
  onHoverSegId?: (segId: string | null) => void;
}

interface SeatPalette {
  accent: string;
  shades: Array<{ bg: string; glow: string }>;
}

const SELF_PALETTE: SeatPalette = {
  accent: '#f59e0b',
  shades: [
    { bg: 'linear-gradient(180deg, #d97706 0%, #b45309 100%)', glow: 'rgba(245, 158, 11, 0.72)' },
    { bg: 'linear-gradient(180deg, #ca8a04 0%, #a16207 100%)', glow: 'rgba(234, 179, 8, 0.65)' },
    { bg: 'linear-gradient(180deg, #ea580c 0%, #c2410c 100%)', glow: 'rgba(249, 115, 22, 0.65)' },
    { bg: 'linear-gradient(180deg, #b45309 0%, #92400e 100%)', glow: 'rgba(217, 119, 6, 0.6)' },
  ],
};

const OTHER_PALETTES: SeatPalette[] = [
  {
    accent: '#38bdf8',
    shades: [
      { bg: 'linear-gradient(180deg, #0284c7 0%, #0369a1 100%)', glow: 'rgba(56, 189, 248, 0.72)' },
      { bg: 'linear-gradient(180deg, #0891b2 0%, #0e7490 100%)', glow: 'rgba(34, 211, 238, 0.65)' },
      { bg: 'linear-gradient(180deg, #2563eb 0%, #1d4ed8 100%)', glow: 'rgba(96, 165, 250, 0.65)' },
      { bg: 'linear-gradient(180deg, #0369a1 0%, #075985 100%)', glow: 'rgba(56, 189, 248, 0.55)' },
    ],
  },
  {
    accent: '#34d399',
    shades: [
      { bg: 'linear-gradient(180deg, #059669 0%, #047857 100%)', glow: 'rgba(52, 211, 153, 0.72)' },
      { bg: 'linear-gradient(180deg, #0d9488 0%, #0f766e 100%)', glow: 'rgba(45, 212, 191, 0.65)' },
      { bg: 'linear-gradient(180deg, #16a34a 0%, #15803d 100%)', glow: 'rgba(74, 222, 128, 0.65)' },
      { bg: 'linear-gradient(180deg, #047857 0%, #065f46 100%)', glow: 'rgba(52, 211, 153, 0.55)' },
    ],
  },
  {
    accent: '#a78bfa',
    shades: [
      { bg: 'linear-gradient(180deg, #7c3aed 0%, #6d28d9 100%)', glow: 'rgba(167, 139, 250, 0.72)' },
      { bg: 'linear-gradient(180deg, #6366f1 0%, #4f46e5 100%)', glow: 'rgba(129, 140, 248, 0.65)' },
      { bg: 'linear-gradient(180deg, #9333ea 0%, #7e22ce 100%)', glow: 'rgba(192, 132, 252, 0.65)' },
      { bg: 'linear-gradient(180deg, #6d28d9 0%, #5b21b6 100%)', glow: 'rgba(167, 139, 250, 0.55)' },
    ],
  },
];

const OTHER_SHADE = {
  bg: 'linear-gradient(180deg, #475569 0%, #334155 100%)',
  glow: 'rgba(148, 163, 184, 0.6)',
};

function avatarUrl(assetsBase: string, av: string): string {
  return `${assetsBase}/operator-avatars/${encodeURIComponent(av)}.png`;
}

function equipIconUrl(assetsBase: string, fullName: string): string {
  return `${assetsBase}/equipment-icons/${encodeURIComponent(fullName)}.png`;
}

function fmtDamage(n: number | null | undefined): string {
  if (n == null || !Number.isFinite(n)) return '待同步';
  if (n >= 1e6) return `${Math.round(n / 1e4)}W`;
  if (n >= 1e4) return `${(n / 1e4).toFixed(1)}W`;
  return String(Math.round(n));
}

function fmtShort(n: number): string {
  if (n >= 1e4) return `${Math.round(n / 1e4)}W`;
  return String(Math.round(n));
}

function fmtExact(n: number): string {
  return Math.round(n).toLocaleString('en-US');
}

function fmtDps(n: number | null | undefined): string | null {
  if (n == null || !Number.isFinite(n) || n <= 0) return null;
  if (n >= 1e6) return `${Math.round(n / 1e4)}W/s`;
  if (n >= 1e4) return `${(n / 1e4).toFixed(1)}W/s`;
  return `${Math.round(n).toLocaleString('en-US')}/s`;
}

function fmtDuration(sec: number | null): string | null {
  if (sec == null || !Number.isFinite(sec) || sec < 0) return null;
  const total = Math.max(0, Math.round(sec));
  return `${total}s`;
}

function buildEquipBadges(eq: string[] | undefined, eqn: string[] | undefined): OperatorEquipBadge[] {
  const names = eqn && eqn.length ? eqn : eq ?? [];
  const shortList = eq ?? [];
  const out: OperatorEquipBadge[] = [];
  for (let i = 0; i < names.length; i++) {
    const rawFull = (names[i] || '').replace(/★/g, '').trim();
    const rawShort = shortList[i] || rawFull;
    if (!rawFull) continue;
    const upgraded = rawShort.includes('★') || (names[i] || '').includes('★');
    out.push({ fullName: rawFull, label: rawFull, upgraded });
  }
  return out;
}

function resolveUnitEquips(
  state: ViewState,
  seat: number,
  chess: number | null,
  avatar: string,
  name: string,
  unitId?: number | null,
): OperatorEquipBadge[] {
  const player = state.players?.find((p) => p.seat === seat);
  const candidates =
    player && (player.board.length || player.lineup.length)
      ? (player.board.length ? player.board : player.lineup)
      : state.mySeat === seat
        ? state.board
        : [];
  if (!candidates.length) return [];

  // 优先按实体 unitId 精确匹配（场上存在多个相同干员时各自保留对应装备），再回退棋子号与头像/干员名
  if (unitId != null) {
    const exact = candidates.find((u) => u.id === unitId);
    if (exact) return buildEquipBadges(exact.eq, exact.eqn);
  }
  const byChess = chess != null ? candidates.filter((u) => u.c === chess) : [];
  const matched =
    byChess.length > 0
      ? byChess
      : candidates.filter((u) => (avatar && u.av === avatar) || (name && u.n === name));
  if (!matched.length) return [];

  const best = [...matched].sort(
    (a, b) =>
      (b.eqn?.length ?? b.eq?.length ?? 0) - (a.eqn?.length ?? a.eq?.length ?? 0) ||
      (b.star ? 1 : 0) - (a.star ? 1 : 0),
  )[0];
  return buildEquipBadges(best.eq, best.eqn);
}

function CrownIcon({ size = 11 }: { size?: number }) {
  return (
    <svg
      class="ov-dmg-crown"
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      aria-hidden="true"
    >
      <path
        d="M2.2 12.2L1.5 5.2L5.1 7.6L8 3.2L10.9 7.6L14.5 5.2L13.8 12.2H2.2Z"
        fill="#fde047"
        stroke="#78350f"
        stroke-width="1"
        stroke-linejoin="round"
      />
    </svg>
  );
}

export function BossDamageBarWidget({
  state,
  assetsBase,
  defaultRound = null,
  forceSettled = false,
  dismissCountdownSec = null,
  dismissTitle = '收起战报，切回 R15 预测卡（随时可再切回；悬停面板可暂停倒计时）',
  onDismissToPredict = null,
  hoveredSegId = null,
  onHoverSegId,
}: Props) {
  const availableRounds = state.damage
    .filter((d) => (d.round === 14 || d.round === 15) && (d.startedAt != null || d.operators.length > 0 || d.players.some((p) => p.damage != null)))
    .map((d) => d.round);

  const initialRound = defaultRound ?? (state.round >= 14 ? state.round : 14);
  const [selectedRound, setSelectedRound] = useState<number>(initialRound);
  const rowsRef = useRef<HTMLDivElement | null>(null);
  const [trackPxWidth, setTrackPxWidth] = useState<number>(300);
  // 缓存每回合战斗期观测到的干员装备，避免 R15 休整换装后污染 R14 战报快照
  const equipCacheRef = useRef<Map<string, OperatorEquipBadge[]>>(new Map());

  // 跨局进入常规回合（R1–R13）时清空上一局的 Boss 装备缓存，避免连续监听串局
  useEffect(() => {
    if (state.round > 0 && state.round < 14) {
      equipCacheRef.current.clear();
    }
  }, [state.round]);

  useEffect(() => {
    if (defaultRound != null) {
      setSelectedRound(defaultRound);
    } else if (state.round === 14 || state.round === 15) {
      setSelectedRound(state.round);
    }
  }, [state.round, defaultRound]);

  // 动态量测轨道实际像素宽度，确保段内头像/文字分级在任意分辨率下零裁剪
  useEffect(() => {
    const el = rowsRef.current;
    if (!el) return;
    const measure = () => {
      const w = el.clientWidth;
      if (w > 40) setTrackPxWidth(Math.max(120, w - 16));
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const roundEntry =
    state.damage.find((d) => d.round === selectedRound) ??
    state.damage.find((d) => d.round === state.round) ??
    state.damage[state.damage.length - 1] ??
    null;

  const activeRound = roundEntry?.round ?? selectedRound;
  const players = useMemo(
    () => [...(roundEntry?.players ?? [])].sort((a, b) => (b.damage ?? 0) - (a.damage ?? 0)),
    [roundEntry],
  );
  const allOps = roundEntry?.operators ?? [];
  const maxVal = Math.max(1, ...players.map((p) => p.damage ?? 0));
  const teamTotal = Math.max(1, players.reduce((s, p) => s + (p.damage ?? 0), 0));
  const bossMaxHp =
    (state.boss && state.boss.round === activeRound && state.boss.maxHp ? state.boss.maxHp : null) ??
    roundEntry?.bossMaxHp ??
    null;
  const bossHpPct =
    state.boss && state.boss.round === activeRound && state.boss.maxHp && state.boss.hp != null && state.boss.maxHp > 0
      ? Math.max(0, Math.min(100, Math.round((state.boss.hp / state.boss.maxHp) * 100)))
      : null;

  const isSettled =
    forceSettled ||
    roundEntry?.endedAt != null ||
    roundEntry?.defeated != null ||
    players.some((p) => p.source === 'settlement') ||
    (state.round > activeRound);

  // 本场 Boss 战已持续秒数：结算/切回合后定格，战斗中仅用录包/事件时间戳（兼容回放）
  const durationSec = useMemo(() => {
    if (!roundEntry || roundEntry.startedAt == null) return null;
    const lastEvAt = roundEntry.recent.length ? roundEntry.recent[roundEntry.recent.length - 1].at : null;
    let endTs: number | null = roundEntry.endedAt;
    if (endTs == null) {
      const bossDead = roundEntry.defeated === true || bossHpPct === 0;
      if (bossDead && lastEvAt != null) {
        endTs = lastEvAt;
      } else if (activeRound === state.round && state.phase !== 'prep') {
        const candidates = [lastEvAt, state.syncedAt].filter((v): v is number => v != null && Number.isFinite(v));
        endTs = candidates.length ? Math.max(...candidates) : null;
      } else {
        endTs = lastEvAt;
      }
    }
    if (endTs == null) return null;
    const sec = (endTs - roundEntry.startedAt) / 1000;
    return sec >= 0 ? sec : null;
  }, [roundEntry, bossHpPct, activeRound, state.round, state.phase, state.syncedAt]);

  // 顶栏保留现实耗时；全队、玩家、干员统一使用引擎估算的游戏时间。
  const gameSec = roundEntry?.dpsSeconds;
  const elapsedSec = !roundEntry?.partial && gameSec != null && Number.isFinite(gameSec) && gameSec > 0
    && (gameSec >= 1 || isSettled) ? gameSec : null;

  // 全队 DPS 优先基于 Boss 实时掉血，结算后/历史回合兜底用已汇总伤害
  const teamDps = useMemo(() => {
    if (elapsedSec == null) return null;
    if (
      state.boss &&
      state.boss.round === activeRound &&
      state.boss.maxHp &&
      state.boss.hp != null &&
      state.boss.maxHp > 0
    ) {
      const dealt = Math.max(0, state.boss.maxHp - state.boss.hp);
      if (dealt > 0) return dealt / elapsedSec;
    }
    if (roundEntry?.defeated === true && bossMaxHp && bossMaxHp > 0) {
      return bossMaxHp / elapsedSec;
    }
    const sum = players.reduce((s, p) => s + (p.damage ?? 0), 0);
    return sum > 0 ? sum / elapsedSec : null;
  }, [elapsedSec, state.boss, activeRound, roundEntry?.defeated, bossMaxHp, players]);

  const seatPaletteMap = useMemo(() => {
    const map = new Map<number, SeatPalette>();
    const otherSeats = players
      .map((p) => p.seat)
      .filter((s) => state.mySeat == null || s !== state.mySeat)
      .sort((a, b) => a - b);
    if (state.mySeat != null) map.set(state.mySeat, SELF_PALETTE);
    otherSeats.forEach((seat, idx) => {
      map.set(seat, OTHER_PALETTES[idx % OTHER_PALETTES.length]);
    });
    return map;
  }, [players, state.mySeat]);

  const mvpOp = useMemo(() => {
    let best: (typeof allOps)[number] | null = null;
    for (const o of allOps) {
      if (o.damage > 0 && o.seat != null && (!best || o.damage > best.damage)) {
        best = o;
      }
    }
    return best;
  }, [allOps]);

  const mvpSegId = mvpOp ? `${mvpOp.seat}:${mvpOp.key}` : null;

  // 每帧实时构建所有段数据（含装备快照与最新 DPS），彻底避免悬停快照冻结
  const { playerRows, segLookup } = useMemo(() => {
    const lookup = new Map<string, DamageSegInfo>();
    const isLiveThisRound = state.round === activeRound && (state.phase === 'battle' || state.phase === 'result');

    const rows = players.map((p) => {
      const isSelf = state.mySeat != null && p.seat === state.mySeat;
      const palette = seatPaletteMap.get(p.seat) ?? OTHER_PALETTES[0];
      const total = p.damage;
      const totalSafe = Math.max(1, total ?? 0);
      const isExact = p.source === 'settlement';
      const ops = allOps
        .filter((o) => o.seat === p.seat && o.damage > 0)
        .sort((a, b) => b.damage - a.damage)
        .slice(0, 5);
      const knownSum = ops.reduce((s, o) => s + o.damage, 0);
      const otherDmg = total != null && total > knownSum ? total - knownSum : 0;

      const nameTotals = new Map<string, number>();
      for (const o of ops) nameTotals.set(o.name, (nameTotals.get(o.name) ?? 0) + 1);
      const nameOrdinal = new Map<string, number>();

      const segs: Array<DamageSegInfo & { bg: string; widthPct: number }> = ops.map((o, idx) => {
        const shade = palette.shades[idx % palette.shades.length];
        const segId = `${p.seat}:${o.key}`;
        const cacheKey = `${activeRound}:${segId}`;
        const liveEquips = resolveUnitEquips(state, p.seat, o.chess, o.avatar || '', o.name, o.unitId);
        if (isLiveThisRound && liveEquips.length > 0) {
          equipCacheRef.current.set(cacheKey, liveEquips);
        }
        const equips = equipCacheRef.current.get(cacheKey) ?? liveEquips;
        const dupTotal = nameTotals.get(o.name) ?? 1;
        const ord = (nameOrdinal.get(o.name) ?? 0) + 1;
        nameOrdinal.set(o.name, ord);
        const displayName = dupTotal > 1 ? `${o.name}#${ord}` : o.name;

        const info: DamageSegInfo & { bg: string; widthPct: number } = {
          segId,
          seat: p.seat,
          isSelf,
          name: displayName,
          avatar: o.avatar || '',
          equips,
          damage: o.damage,
          dps: elapsedSec != null ? o.damage / elapsedSec : null,
          seatPct: Math.round((o.damage / totalSafe) * 1000) / 10,
          teamPct: Math.round((o.damage / teamTotal) * 1000) / 10,
          poolPct: bossMaxHp && bossMaxHp > 0 ? Math.round((o.damage / bossMaxHp) * 1000) / 10 : null,
          color: palette.accent,
          glow: shade.glow,
          bg: shade.bg,
          widthPct: Math.max(1.2, Math.min(100, (o.damage / maxVal) * 100)),
          isMvp: segId === mvpSegId,
          isExact,
        };
        lookup.set(segId, info);
        return info;
      });

      if (otherDmg > 0) {
        const segId = `${p.seat}:other`;
        const info: DamageSegInfo & { bg: string; widthPct: number } = {
          segId,
          seat: p.seat,
          isSelf,
          name: '其他干员/召唤',
          avatar: '',
          equips: [],
          damage: otherDmg,
          dps: elapsedSec != null ? otherDmg / elapsedSec : null,
          seatPct: Math.round((otherDmg / totalSafe) * 1000) / 10,
          teamPct: Math.round((otherDmg / teamTotal) * 1000) / 10,
          poolPct: bossMaxHp && bossMaxHp > 0 ? Math.round((otherDmg / bossMaxHp) * 1000) / 10 : null,
          color: '#94a3b8',
          glow: OTHER_SHADE.glow,
          bg: OTHER_SHADE.bg,
          widthPct: Math.max(1.2, Math.min(100, (otherDmg / maxVal) * 100)),
          isMvp: false,
          isExact,
        };
        lookup.set(segId, info);
        segs.push(info);
      }

      const playerDps = elapsedSec != null && total != null && total > 0 ? total / elapsedSec : null;
      return { player: p, isSelf, palette, total, playerDps, isExact, segs };
    });
    return { playerRows: rows, segLookup: lookup };
  }, [players, allOps, state, activeRound, seatPaletteMap, maxVal, teamTotal, bossMaxHp, mvpSegId, elapsedSec]);

  const activeSeg = hoveredSegId ? segLookup.get(hoveredSegId) ?? null : null;
  const mvpInfo = mvpSegId ? segLookup.get(mvpSegId) ?? null : null;
  const footerSeg = activeSeg ?? mvpInfo;
  const bossTitle =
    state.boss && state.boss.round === activeRound && state.boss.name
      ? `R${activeRound} ${state.boss.name}`
      : `R${activeRound} Boss 战报`;
  const durationText = fmtDuration(durationSec);
  const teamDpsText = fmtDps(teamDps);

  return (
    <div class="ov-card ov-boss-dmg-card ov-card-pad">
      {/* 顶栏：Boss 名 + 战斗时长 + 全队 DPS + 余血/结算标 + 免解锁直点切换 */}
      <div class="ov-row ov-boss-head">
        <span class="ov-title ov-boss-title">
          <span class={`ov-live-pulse ${isSettled ? 'is-settled' : ''}`} />
          <span class="ov-boss-title-txt">{bossTitle}</span>
        </span>
        <div class="ov-boss-head-right">
          {availableRounds.length > 1 && availableRounds.map((r) => (
            <button
              key={r}
              type="button"
              data-direct-click="1"
              class={`ov-btn ov-boss-rbtn ${activeRound === r ? 'is-on' : ''}`}
              onClick={() => setSelectedRound(r)}
            >
              R{r}
            </button>
          ))}
          {(durationText || teamDpsText) && (
            <span class="mono ov-boss-meta" title={elapsedSec != null
              ? `显示现实耗时，DPS 从开始出怪算起，含首领和部件的登场等待，约 ${elapsedSec.toFixed(2)} 游戏秒`
              : '本场战斗的现实耗时'}>
              {durationText && <span class="ov-boss-time">{durationText}</span>}
              {durationText && teamDpsText && <span class="ov-boss-meta-sep">·</span>}
              {teamDpsText && <span class="ov-boss-team-dps">≈{teamDpsText}</span>}
            </span>
          )}
          <span class={`mono ov-boss-hp-tag ${roundEntry?.defeated || (isSettled && bossHpPct === 0) ? 'is-defeated' : isSettled ? 'is-settled' : ''}`}>
            {bossHpPct != null
              ? `余 ${bossHpPct}%`
              : roundEntry?.defeated === true
                ? '已击杀'
                : isSettled
                  ? '已结算'
                  : '同步中'}
          </span>
          {onDismissToPredict && (
            <button
              type="button"
              data-direct-click="1"
              class="ov-btn ov-boss-rbtn ov-boss-close-btn mono"
              title={dismissTitle}
              onClick={onDismissToPredict}
            >
              {dismissCountdownSec != null && dismissCountdownSec > 0 ? `收起 ${dismissCountdownSec}s` : '收起'}
            </button>
          )}
        </div>
      </div>

      {bossHpPct != null && (
        <div class="ov-boss-hp-track">
          <div class="ov-boss-hp-fill" style={{ width: `${bossHpPct}%` }} />
        </div>
      )}

      {/* 4 位玩家堆叠横条：条长定高低，段内头像+短名锁干员 */}
      <div class="ov-boss-rows" ref={rowsRef}>
        {playerRows.length ? (
          playerRows.map(({ player: p, isSelf, total, playerDps, isExact, segs }, rankIdx) => {
            const prefix = !isExact && total != null ? '≥' : '';
            const rowHasHover = activeSeg?.seat === p.seat;
            const bossSharePct = bossMaxHp != null && bossMaxHp > 0 && total != null
              ? Math.max(0, Math.round(total / bossMaxHp * 1000) / 10) : null;
            const playerDpsText = fmtDps(playerDps);

            return (
              <div
                key={p.seat}
                class={`ov-boss-player ${isSelf ? 'is-self' : ''} ${rankIdx === 0 ? 'is-lead' : ''} ${rowHasHover ? 'is-hover' : ''}`}
              >
                <div class="ov-row ov-boss-prow">
                  <span class="ov-boss-seat">
                    <span class={`ov-rank-dot rank-${rankIdx + 1}`}>{rankIdx + 1}</span>
                    <span class={`ov-boss-seat-lbl ${isSelf ? 'is-self' : ''}`}>
                      {p.seat}P{isSelf ? ' 我' : ''}
                    </span>
                  </span>
                  <span class="ov-boss-nums">
                    {playerDpsText && <span class="mono ov-boss-dps">{playerDpsText}</span>}
                    {bossSharePct != null ? (
                      <span class="mono ov-boss-stat">
                        <span class="ov-boss-share">{prefix}{bossSharePct.toFixed(1)}%</span>
                        <span class="ov-boss-total">({fmtDamage(total)})</span>
                      </span>
                    ) : (
                      <span class={`mono ov-boss-total ${total != null ? '' : 'is-pending'}`}>
                        {prefix}{fmtDamage(total)}
                      </span>
                    )}
                  </span>
                </div>

                <div class={`ov-dmg-track ${activeSeg ? 'has-active' : ''}`}>
                  {segs.map((seg) => {
                    const isHover = activeSeg?.segId === seg.segId;
                    const pxW = (seg.widthPct / 100) * trackPxWidth;
                    const hasAv = Boolean(seg.avatar);
                    const namePx = seg.name.length * 10.5;
                    const minNamePx = Math.min(namePx, hasAv ? 22 : 32);
                    const crownPx = seg.isMvp ? 13 : 0;
                    const avPx = hasAv ? 20 : 0;
                    // 优先显示干员名（超长名按 ellipsis 省略，不回退成无名纯伤害数值），仅超宽主导段再附带简写伤害
                    const showFull = pxW >= Math.max(avPx + crownPx + namePx + 42, 96);
                    const showName = !showFull && pxW >= avPx + minNamePx + 10;
                    const showCrown =
                      seg.isMvp && (showFull || (showName && pxW >= avPx + crownPx + minNamePx + 10));
                    const showAvOnly = !showFull && !showName && hasAv && pxW >= 22;
                    const showMiniAv = !showFull && !showName && !showAvOnly && hasAv && pxW >= 15;
                    const compact = showAvOnly || showMiniAv || (!hasAv && !showFull && !showName);

                    return (
                      <div
                        key={seg.segId}
                        class={[
                          'ov-dmg-seg',
                          seg.isMvp ? 'is-mvp' : '',
                          isHover ? 'is-active' : '',
                          compact ? 'is-compact' : '',
                        ]
                          .filter(Boolean)
                          .join(' ')}
                        style={{
                          width: `${seg.widthPct.toFixed(2)}%`,
                          background: seg.bg,
                          '--seg-color': seg.color,
                          '--seg-glow': seg.glow,
                        } as Record<string, string>}
                        data-dmg-seg={seg.segId}
                        onMouseEnter={() => onHoverSegId?.(seg.segId)}
                        onMouseLeave={() => onHoverSegId?.(null)}
                      >
                        {hasAv && (showFull || showName || showAvOnly || showMiniAv) && (
                          <img
                            class={`ov-seg-av ${showMiniAv ? 'is-xs' : ''}`}
                            src={avatarUrl(assetsBase, seg.avatar)}
                            alt={seg.name}
                            onError={(ev) => {
                              (ev.currentTarget as HTMLImageElement).style.display = 'none';
                            }}
                          />
                        )}
                        {showCrown && <CrownIcon size={11} />}
                        {(showFull || showName) && <span class="ov-seg-name">{seg.name}</span>}
                        {showFull && (
                          <span class="mono ov-seg-val">{fmtShort(seg.damage)}</span>
                        )}
                      </div>
                    );
                  })}
                </div>
              </div>
            );
          })
        ) : (
          <div class="ov-muted" style={{ fontSize: '12px', padding: '4px 0' }}>
            等待 Boss 战斗伤害同步…
          </div>
        )}
      </div>

      {/* 极简底部焦点栏：常驻 MVP / 悬停实时追踪 + 干员穿戴装备图标芯片 */}
      {footerSeg && (
        <div
          class={`ov-dmg-callout ${activeSeg ? 'is-hovering' : 'is-mvp-bar'}`}
          style={{ '--callout-accent': activeSeg ? activeSeg.color : '#f59e0b' } as Record<string, string>}
        >
          <div class="ov-callout-main">
            {footerSeg.avatar ? (
              <img
                class="ov-callout-av"
                src={avatarUrl(assetsBase, footerSeg.avatar)}
                alt={footerSeg.name}
                onError={(ev) => {
                  (ev.currentTarget as HTMLImageElement).style.display = 'none';
                }}
              />
            ) : (
              <span class="ov-callout-dot" style={{ background: footerSeg.color }} />
            )}
            <div class="ov-callout-body">
              <div class="ov-row">
                <span class="ov-callout-title">
                  {!activeSeg && (
                    <span class="ov-mvp-pill">
                      <CrownIcon size={10} />
                      MVP
                    </span>
                  )}
                  <span>
                    {footerSeg.seat}P{footerSeg.isSelf ? ' 我' : ''} · {footerSeg.name}
                  </span>
                </span>
                <span
                  class="mono ov-callout-dmg"
                  style={{ color: activeSeg ? activeSeg.color : '#fde68a' }}
                >
                  {fmtDamage(footerSeg.damage)}
                </span>
              </div>
              <div class="ov-row ov-callout-sub mono">
                {activeSeg ? (
                  <>
                    <span class="ov-callout-sub-left">
                      {fmtDps(activeSeg.dps) && (
                        <>
                          <span class="ov-callout-dps">{fmtDps(activeSeg.dps)}</span>
                          <span class="ov-callout-sep">·</span>
                        </>
                      )}
                      <span>{fmtExact(activeSeg.damage)}</span>
                    </span>
                    <span class="ov-callout-sub-right">
                      本位 {activeSeg.seatPct}% · 全队 {activeSeg.teamPct}%
                    </span>
                  </>
                ) : (
                  <>
                    <span class="ov-callout-sub-left">
                      {fmtDps(footerSeg.dps) ? (
                        <span class="ov-callout-dps">{fmtDps(footerSeg.dps)}</span>
                      ) : (
                        <span>全场最高</span>
                      )}
                    </span>
                    <span class="ov-callout-sub-right">
                      全队 {footerSeg.teamPct}%
                      {footerSeg.poolPct != null ? ` · Boss总血量 ${footerSeg.poolPct}%` : ''}
                    </span>
                  </>
                )}
              </div>
            </div>
          </div>

          {footerSeg.equips.length > 0 && (
            <div class="ov-callout-equips">
              {footerSeg.equips.slice(0, 3).map((eq, idx) => (
                <span key={`${eq.fullName}-${idx}`} class={`ov-eq-chip ${eq.upgraded ? 'is-upgraded' : ''}`}>
                  <img
                    class="ov-eq-icon"
                    src={equipIconUrl(assetsBase, eq.fullName)}
                    alt={eq.label}
                    onError={(e) => {
                      (e.currentTarget as HTMLImageElement).style.display = 'none';
                    }}
                  />
                  <span class="ov-eq-name">
                    {eq.label}
                    {eq.upgraded ? '★' : ''}
                  </span>
                </span>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
