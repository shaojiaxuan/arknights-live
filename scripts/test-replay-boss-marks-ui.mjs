// 验证回放时间轴 R14/R15 Boss 关开战节点渲染、分段宽度标签自适应、激活态与点击跳转。
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { buildSync } from 'esbuild';

const root = fileURLToPath(new URL('../', import.meta.url));
const { outputFiles } = buildSync({
  absWorkingDir: root,
  bundle: true,
  write: false,
  platform: 'node',
  format: 'cjs',
  tsconfig: 'tsconfig.ui.json',
  loader: { '.css': 'empty' },
  external: ['preact/hooks'],
  stdin: {
    resolveDir: root,
    loader: 'ts',
    contents: `export { ReplayView } from './ui/studio/components/ReplayView';`,
  },
});

let slots = [];
let cursor = 0;
const hooks = {
  useState(initial) {
    const i = cursor++;
    if (!(i in slots)) slots[i] = typeof initial === 'function' ? initial() : initial;
    return [slots[i], (next) => { slots[i] = typeof next === 'function' ? next(slots[i]) : next; }];
  },
  useRef: (initial) => (slots[cursor++] ??= { current: initial }),
  useEffect() {},
  useMemo: (fn) => fn(),
};
const mod = {};
new Function('module', 'require', 'window', outputFiles[0].text)(
  mod,
  (name) => {
    assert.equal(name, 'preact/hooks');
    return hooks;
  },
  {},
);
const { ReplayView } = mod.exports;

function flatten(node) {
  if (Array.isArray(node)) return node.flatMap(flatten);
  if (node == null || typeof node === 'boolean') return [];
  if (typeof node !== 'object') return [String(node)];
  return [node, ...flatten(node.props?.children)];
}
const textOf = (node) => flatten(node).filter((x) => typeof x === 'string').join('');

const t0 = 1_000_000;
const duration = 100_000;
// R14 休整 10% (10s), R14-开战 3.5% (3.5s -> 窄段显示「开战」), R15 休整 10% (10s), R15-开战 6.5% (6.5s -> 宽段显示「R15-开战」)
const marks = [
  { id: '13', round: 13, t: t0 + 0, kind: 'round', label: 'R13', title: '第 13 回合' },
  { id: '14', round: 14, t: t0 + 70_000, kind: 'round', label: 'R14', title: '第 14 回合 · 休整期' },
  { id: '14:battle', round: 14, t: t0 + 80_000, kind: 'battle', label: 'R14-开战', title: '第 14 回合 · Boss开战' },
  { id: '15', round: 15, t: t0 + 83_500, kind: 'round', label: 'R15', title: '第 15 回合 · 休整期' },
  { id: '15:battle', round: 15, t: t0 + 93_500, kind: 'battle', label: 'R15-开战', title: '第 15 回合 · Boss开战' },
];

const seekCalls = [];
function renderAt(relMs, opts = {}) {
  const curMarks = opts.marks ?? marks;
  slots = [];
  cursor = 0;
  return flatten(
    ReplayView({
      assetsBase: '',
      activeRecordFile: 'test.jsonl',
      state: {
        round: opts.round ?? (relMs >= 83_500 ? 15 : 14),
        phase: opts.phase ?? ((relMs >= 80_000 && relMs < 83_500) || relMs >= 93_500 ? 'battle' : 'prep'),
        mySeat: 1,
        covenants: [],
        bench: [],
        beq: [],
        shop: [],
        shopSlots: 4,
        board: [],
        players: [],
        damage: [],
      },
      steps: [],
      progress: { t: relMs, duration, cursor: 100, total: 200, packets: 100 },
      t0,
      playing: false,
      speed: 1,
      skipBattle: true,
      recent: [],
      marks: curMarks,
      listening: opts.listening ?? false,
      viewSource: opts.viewSource ?? 'replay',
      initialTarget: { seat: null, futureRound: null },
      liveMeta: null,
      onSwitchLive: () => {},
      sim: null,
      terrainBundle: null,
      routeData: null,
      devMode: false,
      onOpenReview: () => {},
      previewing: false,
      onOverlayPreview: () => {},
      onMark: () => {},
      onPlay: () => {},
      onPause: () => {},
      onStep: () => {},
      onRestart: () => {},
      onSpeed: () => {},
      onSkipBattle: () => {},
      onSeek: () => undefined,
      onSeekAt: (abs) => seekCalls.push(abs),
      onSimRun: () => {},
      onSimSetView: () => {},
    }),
  );
}

// 1) 在 R14-开战 位置渲染：校验按钮文案、样式类、激活态与点击跳转
const nodes = renderAt(80_000);
const chips = nodes.filter((n) => n.type === 'button' && String(n.props?.class ?? '').includes('st-r-chip'));
assert.deepEqual(
  chips.map((c) => textOf(c)),
  ['R13', 'R14', 'R14-开战', 'R15', 'R15-开战'],
);
const r14Chip = chips[1];
const r14BattleChip = chips[2];
const r15BattleChip = chips[4];
assert.match(r14Chip.props.class, /\bboss\b/);
assert.doesNotMatch(r14Chip.props.class, /\bbattle\b/);
assert.doesNotMatch(r14Chip.props.class, /\bactive\b/);
assert.match(r14BattleChip.props.class, /\bboss\b/);
assert.match(r14BattleChip.props.class, /\bbattle\b/);
assert.match(r14BattleChip.props.class, /\bactive\b/);
assert.match(r14BattleChip.props.title, /第 14 回合 · Boss开战/);
assert.match(r15BattleChip.props.class, /\bboss\b.*\bbattle\b/);
assert.doesNotMatch(r15BattleChip.props.class, /\bactive\b/);

r14BattleChip.props.onClick();
r15BattleChip.props.onClick();
assert.deepEqual(seekCalls, [t0 + 80_000, t0 + 93_500]);

// 2) 校验进度条分段样式与窄/宽段文字自适应
const segs = nodes.filter((n) => n.type === 'div' && String(n.props?.class ?? '').includes('st-seg '));
assert.equal(segs.length, 5);
assert.match(segs[2].props.class, /\bbattle\b.*\bcur\b/);
assert.equal(textOf(segs[2]), '开战', '3.5% 窄段应显示简短的「开战」避免截断');
assert.match(segs[4].props.class, /\bbattle\b/);
assert.equal(textOf(segs[4]), 'R15-开战', '6.5% 宽段应显示完整的「R15-开战」');

// 3) 在 R14 休整位置渲染（含休整期末尾距离开战仅 200ms）：激活态应落在 R14 而非提前高亮 R14-开战
for (const relMs of [70_000, 79_800]) {
  const prepNodes = renderAt(relMs, { round: 14, phase: 'prep' });
  const prepChips = prepNodes.filter((n) => n.type === 'button' && String(n.props?.class ?? '').includes('st-r-chip'));
  assert.match(prepChips[1].props.class, /\bactive\b/);
  assert.doesNotMatch(prepChips[2].props.class, /\bactive\b/);
}

// 4) 极窄段 (< 2.8%) 应隐藏进度条内文本防止溢出；实时视图下按钮应禁用
const narrowMarks = [
  { id: '14', round: 14, t: t0 + 80_000, kind: 'round', label: 'R14', title: '第 14 回合 · 休整期' },
  { id: '14:battle', round: 14, t: t0 + 98_500, kind: 'battle', label: 'R14-开战', title: '第 14 回合 · Boss开战' },
];
const narrowNodes = renderAt(98_500, { marks: narrowMarks, round: 14, phase: 'battle', listening: true, viewSource: 'live' });
const narrowSegs = narrowNodes.filter((n) => n.type === 'div' && String(n.props?.class ?? '').includes('st-seg '));
assert.equal(textOf(narrowSegs[1]), '', '1.5% 极窄段不应渲染内联标签');
const disabledChips = narrowNodes.filter((n) => n.type === 'button' && String(n.props?.class ?? '').includes('st-r-chip'));
assert(disabledChips.every((c) => c.props.disabled === true), '实时监听模式下回放快跳按钮应禁用');

console.log('PASS replay Boss R14/R15 battle timeline UI render, adaptive segment labels, active state, prep guard & seekAt');
