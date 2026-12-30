import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { buildSync } from 'esbuild';
import { computePhaseLayout, resolveOverlayPhase } from '../ui/shared/phase-layout.ts';

// 内存打包实际组件并通过轻量 hooks 桩检查 Preact VNode，无需 Electron、浏览器或写入构建目录。
const root = fileURLToPath(new URL('../', import.meta.url));
const { outputFiles } = buildSync({
  absWorkingDir: root,
  stdin: {
    resolveDir: root,
    loader: 'ts',
    contents: `export { BossPredictWidget } from './ui/overlay/widgets/BossPredictWidget';
               export { BossDamageBarWidget } from './ui/overlay/widgets/BossDamageBarWidget';`,
  },
  bundle: true,
  write: false,
  platform: 'node',
  format: 'cjs',
  tsconfig: 'tsconfig.ui.json',
  external: ['preact/hooks'],
});

let slots = [];
let cursor = 0;
let effects = [];
const hooks = {
  useState(initial) {
    const i = cursor++;
    const state = slots;
    if (!(i in state)) state[i] = typeof initial === 'function' ? initial() : initial;
    return [state[i], next => { state[i] = typeof next === 'function' ? next(state[i]) : next; }];
  },
  useRef: initial => slots[cursor++] ??= { current: initial },
  useMemo: fn => fn(),
  useCallback: fn => fn,
  useEffect(fn, deps) {
    const i = cursor++;
    const state = slots;
    if (deps && state[i] && deps.length === state[i].deps?.length && deps.every((v, n) => v === state[i].deps[n])) return;
    effects.push(() => {
      state[i]?.cleanup?.();
      const cleanup = fn();
      state[i] = { deps, cleanup };
    });
  },
};
const mod = {};
new Function('module', 'require', outputFiles[0].text)(mod, name => {
  assert.equal(name, 'preact/hooks');
  return hooks;
});
const { BossPredictWidget, BossDamageBarWidget } = mod.exports;

function flatten(node) {
  if (Array.isArray(node)) return node.flatMap(flatten);
  if (node == null || typeof node === 'boolean') return [];
  if (typeof node !== 'object') return [String(node)];
  if (typeof node.type === 'function') {
    const savedSlots = slots;
    const savedCursor = cursor;
    const savedEffects = effects;
    slots = [];
    cursor = 0;
    effects = [];
    const child = node.type(node.props);
    slots = savedSlots;
    cursor = savedCursor;
    effects = savedEffects;
    return [node, ...flatten(child)];
  }
  return [node, ...flatten(node.props?.children)];
}
const text = nodes => nodes.filter(x => typeof x === 'string').join('');

// 复盘与实时悬浮窗共用这张卡。现实 10.6 秒与游戏 4.55 秒应各自显示。
function damageCard(patch = {}) {
  slots = [];
  cursor = 0;
  effects = [];
  const row = {
    round: 15, startedAt: 100, endedAt: 10700, partial: false, recent: [],
    defeated: true, bossMaxHp: 30_000_000, dpsSeconds: 4.55,
    players: [{ seat: 1, damage: 24_700_000, source: patch.endedAt === null ? 'reported' : 'settlement' }],
    operators: [{ key: 'unit', seat: 1, name: '测试干员', damage: 455_000 }],
    ...patch,
  };
  const state = { round: 15, phase: row.endedAt == null ? 'battle' : 'result', mySeat: 1,
    syncedAt: 10700, board: [], damage: [row] };
  return flatten(BossDamageBarWidget({ state, assetsBase: '', unlocked: true }));
}
for (const patch of [{}, { endedAt: null, defeated: null }]) {
  const card = damageCard(patch);
  const label = cls => text(flatten(card.find(n => n.props?.class?.split(' ').includes(cls))));
  assert.equal(label('ov-boss-time'), '11s');
  assert.match(card.find(n => n.props?.class?.includes('ov-boss-meta'))?.props.title, /4\.55 游戏秒/);
  assert.equal(label('ov-boss-team-dps'), patch.endedAt === null ? '≈543W/s' : '≈659W/s');
  assert.equal(label('ov-boss-dps'), '543W/s');
  assert.equal(label('ov-callout-dps'), '10.0W/s');
}
assert.doesNotMatch(text(damageCard({ dpsSeconds: 0.5, endedAt: null, defeated: null })), /\/s/, '实时不足一秒暂不显示');
assert.match(text(damageCard({ dpsSeconds: 0.5 })), /\/s/, '短局结算后显示 DPS');
for (const patch of [{ dpsSeconds: null }, { dpsSeconds: undefined }, { partial: true }]) {
  const card = text(damageCard(patch));
  assert.match(card, /11s/);
  assert.doesNotMatch(card, /\/s/);
}

const state = { round: 15, phase: 'prep', mySeat: 2, boss: { name: '假想敌：测试首领' } };
const boss = {
  poolHp: 2_000_000, meanDamage: 500_000, minDamage: 300_000, maxDamage: 700_000,
  killSec: 41.23, kills: 2, seeds: 3, elapsedMs: 125.4, errors: 0, participants: 3, expected: 4,
  units: Array.from({ length: 8 }, (_, i) => ({
    uid: i, name: '干员' + i, damage: i * 10_000,
    deaths: i === 1 ? 3 : 0,
    deadSeeds: i === 1 ? 2 : 0,
    avgDeaths: i === 1 ? 1.0 : 0,
    deathRate: i === 1 ? 67 : 0,
  })),
};
const sim = { status: 'ready', seat: 2, round: 15, isSelf: true, boss, result: null };

function renderWithState(simPatch, statePatch, extra, hookState = []) {
  slots = hookState;
  cursor = 0;
  effects = [];
  const tree = BossPredictWidget({
    state: { ...state, ...statePatch },
    sim: { ...sim, ...simPatch },
    ...extra,
  });
  effects.forEach(fn => fn());
  return flatten(tree);
}
const render = (simPatch, statePatch, extra) => renderWithState(simPatch, statePatch, extra, []);

let clicked = 0;
const nodes = render({}, {}, { hasR14Recap: true, onOpenR14Recap: () => clicked++ });
const body = text(nodes);
for (const fragment of [
  'R15 · 测试首领', '缺快照 3/4', '50.0万', '30.0万–70.0万', '25.0%',
  '41.2s · 2/3', '阵亡风险 1', '干员1', '67%', 'R14 战报',
]) {
  assert.ok(body.includes(fragment), '缺少文案: ' + fragment);
}
const r14Btn = nodes.find(n => n.props?.['data-direct-click'] === '1' && n.props?.children === 'R14 战报');
assert.ok(r14Btn, '应有直点 R14 战报按钮');
r14Btn.props.onClick();
assert.equal(clicked, 1);

// 堆叠条最多 5 段主输出 + 尾部「其他」段、底部单行 Top 3 芯片、排序不改写原数据
assert.equal(nodes.filter(n => n.props?.class?.includes?.('ov-bp-seg ') && !n.props?.class?.includes?.('ov-bp-seg-rest')).length, 5);
assert.equal(nodes.filter(n => n.props?.class?.includes?.('ov-bp-seg-rest')).length, 1);
assert.equal(nodes.filter(n => n.props?.class?.includes?.('ov-bp-chip ')).length, 3);
assert.ok(body.indexOf('干员7') < body.indexOf('干员6'));
assert.equal(boss.units[0].uid, 0, '展示排序不改写 IPC 结果');

// 悬停芯片高亮但不替换底部芯片栏（零抽搐），悬停堆叠条段才切聚焦读数
const hoverState = [];
let hoverNodes = renderWithState({}, {}, {}, hoverState);
const firstChip = hoverNodes.find(n => n.props?.class?.includes?.('ov-bp-chip '));
firstChip.props.onMouseEnter();
hoverNodes = renderWithState({}, {}, {}, hoverState);
assert.equal(hoverNodes.filter(n => n.props?.class?.includes?.('ov-bp-chip ')).length, 3, '悬停芯片不应隐藏芯片栏');
const firstSeg = hoverNodes.find(n => n.props?.class?.includes?.('ov-bp-seg '));
firstSeg.props.onMouseEnter();
hoverNodes = renderWithState({}, {}, {}, hoverState);
assert.ok(hoverNodes.some(n => n.props?.class === 'ov-bp-focus'), '悬停堆叠条段应切换聚焦详情');

// 各种推演状态、观战与旧结果隔离
assert.match(text(render({ status: 'running' })), /41\.2s · 2\/3…/);
assert.match(text(render({ status: 'running', boss: undefined })), /正在推演/);
assert.match(text(render({ status: 'error', error: '样本异常' })), /样本异常/);
assert.match(text(render({ status: 'disabled' })), /推演已关闭/);
assert.match(text(render({ seat: 3, isSelf: false }, { viewingSeat: 3 })), /R15 队友 3P · 测试首领.*50\.0万/);
for (const patch of [{ stale: true }, { round: 14 }, { seat: 4 }, { status: 'disabled' }, { isFutureWave: true }]) {
  assert.doesNotMatch(text(render(patch)), /50\.0万|阵亡风险/);
}
assert.doesNotMatch(text(render({}, { viewingSeat: 3 })), /50\.0万/);
assert.match(text(render({ seat: 3, bossSelectedSeat: 3, isSelf: false })), /R15 队友 3P · 测试首领/);
assert.equal(text(render({}, { round: 13 })), '');

const solo = text(render({
  round: 14,
  boss: { ...boss, poolHp: 0, participants: 1, expected: 1, kills: 0, killSec: null, units: [], errors: 1 },
}, { round: 14 }));
assert.match(solo, /单人.*—.*未杀 · 0\/3.*引擎异常 1 次/);
assert.doesNotMatch(solo, /NaN|Infinity|战报|阵亡风险/);
for (const phase of ['prep', 'battle', 'assist', 'waiting', 'result', 'idle']) {
  const layout = computePhaseLayout(resolveOverlayPhase({ ...state, phase }));
  assert.equal(layout.boss_predict.visible, phase === 'prep');
}
console.log('Boss 预测卡紧凑版、阵亡风险、堆叠条/芯片零抽搐、观战隔离与阶段避让通过');

// 多行缩略波形限伤、DPH 时间轴与乘区倍率点击试算（点击自动锁定防收起）
const red = {
  uid: 7, name: '烛煌', skill: '熔点引爆', cause: 'assisted', peak: 420000, count: 3, loss: 1200000,
  base: 210000, sources: ['维多利亚', '奥术'],
  sourceDetails: [
    { label: '维多利亚', mul: 1.6, without: 262500 },
    { label: '奥术', mul: 1.25, without: 336000 },
  ],
  approximate: false, snapshot: {},
  timeline: {
    duration: 24,
    skillTag: 'S3',
    skillWindows: [[6.0, 9.2]],
    points: [
      [0, 0, 0, '', 0],
      [4.5, 420000, 210000, '熔点引爆', 0],
      [7.0, 120000, 60000, 'S3', 1],
      [15.0, 410000, 205000, '熔点引爆', 0],
    ],
  },
};
const yellow = {
  uid: 8, name: '乙', skill: '普攻', cause: 'near', peak: 299999, count: 0, loss: 0,
  base: 250000, sources: ['铃兰 S3 脆弱'], sourceDetails: [{ label: '铃兰 S3 脆弱', mul: 1.2, without: 250000 }],
  approximate: true, snapshot: {},
};
const limits = [red, yellow];

const sparkState = [];
let sparkNodes = renderWithState({ status: 'running', boss: undefined, limits }, {}, {}, sparkState);
const sparkText = text(sparkNodes);
for (const fragment of [
  '正在推演', '烛煌', '熔点引爆', '42.0万', '×3', '维多利亚', '×1.6', '奥术', '×1.25', '30万', '24s',
  '乙', '普攻', '29.9万', '铃兰 S3 脆弱', '×1.2',
]) {
  assert.ok(sparkText.includes(fragment), '限伤波形缺少文案: ' + fragment);
}
assert.equal(sparkNodes.filter(n => n.props?.class?.includes?.('ov-bp-spark-wrap')).length, 2, '外层应展示多行缩略波形');
assert.ok(sparkNodes.some(n => n.props?.class === 'ov-bp-mini-svg'), '带 timeline 的行应渲染迷你 SVG 波形');
assert.ok(sparkNodes.some(n => n.props?.class === 'ov-bp-mini-gauge'), '无 timeline 的行应回退迷你标尺');

// 点击乘区「维多利亚」(×1.6) 试算：自动锁定该行（is-open），单拐直接使用 exact without（26.3万）并转为安全
const vicBtn = sparkNodes.find(n => n.type === 'button' && n.props?.class?.includes?.('ov-bp-buff') && text(flatten(n)).includes('维多利亚'));
assert.ok(vicBtn && vicBtn.props['data-direct-click'] === '1', '可交互乘区按钮必须支持免解锁直点');
vicBtn.props.onClick({ stopPropagation() {} });
sparkNodes = renderWithState({ status: 'running', boss: undefined, limits }, {}, {}, sparkState);
assert.ok(sparkNodes.some(n => n.props?.class?.includes?.('ov-bp-spark-wrap is-open')), '点击乘区后应自动锁定浮层防止收起');
const afterToggle = text(sparkNodes);
assert.ok(afterToggle.includes('26.3万'), '撤去维多利亚后峰值应降至约 26.3万');
assert.ok(afterToggle.includes('安全'), '撤去后低于 90% 限伤线应显示安全');

// 点击 ✕ 关闭按钮：解除锁定并挂上 is-dismissed，直到鼠标移出前不被 :hover 强制顶开
const closeBtn = sparkNodes.find(n => n.type === 'button' && n.props?.class === 'ov-bp-pop-close');
assert.ok(closeBtn, '锁定态应显示关闭按钮 ✕');
closeBtn.props.onClick({ stopPropagation() {} });
sparkNodes = renderWithState({ status: 'running', boss: undefined, limits }, {}, {}, sparkState);
assert.ok(sparkNodes.some(n => n.props?.class?.includes?.('is-dismissed')), '点击 ✕ 后应标记 is-dismissed 立即收起');

// 同实例 R15 -> R13 -> R15 切局不违背 Hooks 顺序且自动清空拆拐与锁定状态
renderWithState({ round: 13 }, { round: 13 }, {}, sparkState);
const nextMatchNodes = renderWithState({ status: 'running', boss: undefined, limits }, { round: 15 }, {}, sparkState);
assert.ok(!nextMatchNodes.some(n => n.props?.class?.includes?.('is-open')), '跨局重进 R15 应清空锁定态');
assert.ok(text(nextMatchNodes).includes('42.0万'), '跨局重进 R15 应恢复未拆拐原峰值');

// 同干员多技能：timeline 中存在更高伤害的其他技能点时，拆拐当前行绝不反向抬升峰值
const crossSkillRow = {
  ...red,
  skill: '普攻',
  peak: 320000,
  base: 240000,
  sourceDetails: [{ label: '奥术', mul: 1.33, without: 240000 }],
  timeline: { ...red.timeline, points: [[0, 0, 0, '', 0], [5, 500000, 300000, '熔点引爆', 0], [8, 320000, 240000, '普攻', 0]] },
};
const crossState = [];
let crossNodes = renderWithState({ status: 'running', boss: undefined, limits: [crossSkillRow] }, {}, {}, crossState);
const crossBtn = crossNodes.find(n => n.type === 'button' && n.props?.class?.includes?.('ov-bp-buff'));
crossBtn.props.onClick({ stopPropagation() {} });
crossNodes = renderWithState({ status: 'running', boss: undefined, limits: [crossSkillRow] }, {}, {}, crossState);
assert.ok(text(crossNodes).includes('24.0万'), '跨技能点不应把当前行拆拐峰值反推高');

// 探针不可用、异常和旧结果隔离
assert.match(text(render({ boss: { ...boss, probeUnavailable: true } })), /不支持限伤检查/);
assert.match(text(render({ boss: { ...boss, probeErrors: 1 } })), /限伤归因不完整/);
for (const patch of [{ stale: true }, { round: 14 }, { seat: 3 }, { status: 'error' }, { isFutureWave: true }]) {
  assert.doesNotMatch(text(render({ ...patch, limits })), /烛煌|维多利亚|熔点引爆/);
}
assert.match(
  text(render({ status: 'running', boss: undefined, bossProgress: { seconds: 12, damage: 310000, remaining: 66 } })),
  /已推演 12 秒 · 累计 31.0万 · 血池剩余 66%/,
);
console.log('Boss 限伤多行缩略波形、DPH 时间轴、乘区倍率点击试算及旧结果隔离通过');
