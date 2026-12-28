// Issue #15 & #16：验证多盟约上限角标展示（悬浮窗/实时叠层）、wire 校验与设置-关于外部链接按钮。
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { buildSync } from 'esbuild';

const require = createRequire(import.meta.url);
const { decodeResult } = require('../dist/main/plugins/compute-wire');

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
    contents: `
      export { formatCapBonds } from './ui/shared/predicted-layers';
      export { CapBoostBadge, CapSplitBadge, LiveLayers } from './ui/shared/SimInsights';
      export { SimPredictWidget } from './ui/overlay/widgets/SimPredictWidget';
      export { Settings } from './ui/studio/career/Companion';
      export { PluginManagerSection } from './ui/studio/settings/PluginManagerSection';
    `,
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
new Function('module', 'require', 'window', 'navigator', outputFiles[0].text)(
  mod,
  (name) => {
    assert.equal(name, 'preact/hooks');
    return hooks;
  },
  { api: {} },
  {},
);
const { formatCapBonds, CapBoostBadge, CapSplitBadge, SimPredictWidget, LiveLayers, Settings, PluginManagerSection } = mod.exports;

function flatten(node) {
  if (Array.isArray(node)) return node.flatMap(flatten);
  if (node == null || typeof node === 'boolean') return [];
  if (typeof node !== 'object') return [String(node)];
  if (node.type === CapSplitBadge || node.type === CapBoostBadge) return [node, ...flatten(node.type(node.props))];
  if (node.type?.name === 'Row') return [node, ...flatten(node.type(node.props))];
  return [node, ...flatten(node.props?.children)];
}
const textOf = (node) => flatten(node).filter((x) => typeof x === 'string').join('');
const settle = () => new Promise((resolve) => setImmediate(resolve));

// 1) formatCapBonds 纯函数覆盖单/空/非正/等值/不等值/三与四盟约边界
assert.equal(formatCapBonds(undefined), null);
assert.equal(formatCapBonds([]), null);
assert.equal(formatCapBonds([{ id: 'docShip', name: '聚合', cap: 20 }]), null);
assert.equal(
  formatCapBonds([
    { id: 'a', name: '甲', cap: 20 },
    { id: 'b', name: '乙', cap: 0 },
    { id: 'c', name: '丙', cap: -5 },
    { id: 'd', name: '丁', cap: Number.NaN },
  ]),
  null,
);
assert.deepEqual(
  formatCapBonds([
    { id: 'docShip', name: '聚合', cap: 20 },
    { id: 'lethaniaShip', name: '莱塔尼亚', cap: 20 },
  ]),
  { short: '20×2', detail: '每盟约分别上限：聚合20、莱塔尼亚20' },
);
assert.deepEqual(
  formatCapBonds([
    { id: 'docShip', name: '聚合', cap: 54 },
    { id: 'lethaniaShip', name: '莱塔尼亚', cap: 9 },
  ]),
  { short: '54+9', detail: '每盟约分别上限：聚合54、莱塔尼亚9' },
);
assert.deepEqual(
  formatCapBonds([
    { id: 'a', name: '甲', cap: 20 },
    { id: 'b', name: '乙', cap: 15 },
    { id: 'c', name: '丙', cap: 10 },
  ]),
  { short: '20+15+10', detail: '每盟约分别上限：甲20、乙15、丙10' },
);
assert.deepEqual(
  formatCapBonds([
    { id: 'a', name: '甲', cap: 20 },
    { id: 'b', name: '乙', cap: 20 },
    { id: 'c', name: '丙', cap: 20 },
    { id: 'd', name: '丁', cap: 20 },
  ]),
  { short: '20×4', detail: '每盟约分别上限：甲20、乙20、丙20、丁20' },
);
assert.deepEqual(
  formatCapBonds([
    { id: 'a', name: '甲', cap: 10 },
    { id: 'b', name: '乙', cap: 20 },
    { id: 'c', name: '丙', cap: 30 },
    { id: 'd', name: '丁', cap: 40 },
  ]),
  { short: '4盟约', detail: '每盟约分别上限：甲10、乙20、丙30、丁40' },
);

// 2) SimPredictWidget 与 LiveLayers：纯烬艾雅法拉单/双盟约、精锐、并排 capBoosts 与 warnText
const baseResult = {
  round: 10,
  currentRound: 10,
  isFutureWave: false,
  seat: 1,
  isSelf: true,
  seeds: 4,
  scheduledCount: 20,
  meanLeaks: 0,
  medianLeaks: 0,
  minLeaks: 0,
  maxLeaks: 0,
  clearProb: 1,
  leakProb: 0,
  meanLpr: 0,
  meanKills: 20,
  meanTime: 30,
  topLeaked: [],
  layerGains: [],
  unitStats: [],
  assumptions: [],
  errors: 0,
  elapsedMs: 12,
  actualBattle: null,
};
const eyjaDual = {
  uid: 1,
  name: '纯烬艾雅法拉',
  elite: false,
  avgLayers: 40,
  cap: 40,
  capBonds: [
    { id: 'docShip', name: '聚合', cap: 20 },
    { id: 'lethaniaShip', name: '莱塔尼亚', cap: 20 },
  ],
  trigger: '助杀',
  bonds: [
    { id: 'docShip', name: '聚合', avgLayers: 20 },
    { id: 'lethaniaShip', name: '莱塔尼亚', avgLayers: 20 },
  ],
};
const eyjaElite = {
  ...eyjaDual,
  uid: 2,
  elite: true,
  avgLayers: 80,
  cap: 80,
  capBonds: [
    { id: 'docShip', name: '聚合', cap: 40 },
    { id: 'lethaniaShip', name: '莱塔尼亚', cap: 40 },
  ],
};
const eyjaBoosted = {
  ...eyjaDual,
  uid: 5,
  avgLayers: 63,
  cap: 63,
  baseCap: 29,
  capBonds: [
    { id: 'docShip', name: '聚合', cap: 54 },
    { id: 'lethaniaShip', name: '莱塔尼亚', cap: 9 },
  ],
  capBoosts: [
    { kind: 'bondstackmax', name: 'Mon3tr', charId: 'char_4179_monstr', elite: false, delta: 6, detail: '+30%' },
    { kind: 'command', name: '坚雷·正直教官', charId: 'char_260_durnar', elite: false, delta: 10, detail: 'R10指令' },
    { kind: 'extra', name: '阿米娅', charId: 'char_1037_amiya3', elite: false, delta: 18, detail: '每次+1' },
  ],
  capDetail: '基础29 → 63（受999上限截断）',
};
const eyjaSingle = {
  uid: 3,
  name: '纯烬艾雅法拉',
  elite: false,
  avgLayers: 20,
  cap: 20,
  trigger: '助杀',
  bonds: [{ id: 'lethaniaShip', name: '莱塔尼亚', avgLayers: 20 }],
};
const eyjaWarn = { ...eyjaDual, uid: 4, trigger: '', warnText: '不叠上限', cap: null };

const predNodes = flatten(
  SimPredictWidget({
    state: { round: 10, phase: 'prep', mySeat: 1, predictedLayers: null },
    sim: {
      status: 'ready',
      seat: 1,
      round: 10,
      isSelf: true,
      result: { ...baseResult, unitLayerStats: [eyjaDual, eyjaElite, eyjaBoosted, eyjaSingle, eyjaWarn] },
    },
    assetsBase: '/assets',
    unlocked: false,
    onRerun() {},
    onOpenDetail() {},
  }),
);
const chips = predNodes.filter((n) => typeof n?.props?.class === 'string' && n.props.class.includes('ov-unit-layer-chip'));
assert.equal(chips.length, 5);
assert.match(textOf(chips[0]), /纯烬艾雅法拉40\/4020×2/);
assert.match(chips[0].props.title, /每盟约分别上限：聚合20、莱塔尼亚20/);
assert.match(textOf(chips[1]), /纯烬艾雅法拉★80\/8040×2/);
assert.match(textOf(chips[2]), /纯烬艾雅法拉63\/6354\+9\+34/);
assert.match(chips[2].props.title, /每盟约分别上限：聚合54、莱塔尼亚9/);
assert.match(textOf(chips[3]), /纯烬艾雅法拉20\/20$/);
assert.doesNotMatch(chips[3].props.title, /每盟约分别上限/);
assert.doesNotMatch(textOf(chips[4]), /20×2/);
assert.match(chips[4].props.title, /不叠上限/);

const liveNodes = flatten(
  LiveLayers({
    state: {
      round: 10,
      phase: 'battle',
      mySeat: 1,
      covenantAttribution: { liveBattleUnits: [{ uid: 1, name: '纯烬艾雅法拉', golden: false, stacks: 16 }] },
    },
    result: { ...baseResult, unitLayerStats: [eyjaDual] },
    assetsBase: '/assets',
  }),
);
const liveChip = liveNodes.find((n) => typeof n?.props?.class === 'string' && n.props.class.includes('ov-unit-layer-chip'));
assert.match(textOf(liveChip), /纯烬艾雅法拉16\/4020×2/);
assert.match(liveChip.props.title, /每盟约分别上限：聚合20、莱塔尼亚20/);

// 3) compute-wire schema：接收正整数 capBonds，拒绝 0/负数/小数/NaN/非法类型
const job = { snapshot: { round: 10, seat: 1, currentRound: 10, isSelf: true, isFutureWave: false }, seeds: 4 };
assert.equal(decodeResult(job, { ...baseResult, unitLayerStats: [eyjaDual] }, 'ext').unitLayerStats[0].capBonds.length, 2);
for (const bad of [
  { id: 'docShip', name: '聚合', cap: 0 },
  { id: 'docShip', name: '聚合', cap: -1 },
  { id: 'docShip', name: '聚合', cap: 1.5 },
  { id: 'docShip', name: '聚合', cap: Number.NaN },
  { id: 123, name: '聚合', cap: 20 },
]) {
  assert.throws(() => decodeResult(job, { ...baseResult, unitLayerStats: [{ ...eyjaDual, capBonds: [bad] }] }, 'ext'));
}

// 4) Settings「数据与关于」：外链按钮、alert 错误提示、同步抛错/reject 与并发竞态保护
const opened = [];
let nextHandler = async (target) => {
  opened.push(target);
  return true;
};
const renderSettings = (children) => {
  cursor = 0;
  return Settings({
    prefs: { autoStart: false, closeToTray: false, autoOpen: false },
    prefError: '',
    actionError: '',
    update() {},
    rebuild() {},
    appInfo: { version: '0.3.2', devFeatures: false },
    devFeatures: false,
    liveWinData: null,
    selectedHwnd: '',
    onSelectHwnd() {},
    captureBackend: 'etw',
    onSelectCaptureBackend() {},
    interfaces: [],
    selectedIfName: '',
    onSelectIfName() {},
    onRefreshLiveSources() {},
    listening: false,
    live: null,
    onSwitchLive() {},
    onLiveStart() {},
    onLiveStop() {},
    onMinimizeToTray() {},
    onOpenNpcap() {},
    onOpenVideoDir() {},
    onOpenAppDir() {},
    onOpenDataDir() {},
    onOpenLogsDir() {},
    onOpenAppLink: (target) => nextHandler(target),
    overlayStatus: null,
    overlayPrefs: null,
    onOverlayPreview() {},
    onOverlayPreviewStop() {},
    onOverlayPrefsPatch() {},
    videoPrefs: null,
    onVideoPrefsPatch() {},
    simPrefs: null,
    onSimPrefsPatch() {},
    updateState: null,
    updateApplyError: '',
    dismissedUpdateKey: '',
    showUpdateErrorBar: false,
    onRepair() {},
    onUpdateCheck() {},
    onUpdateDownload() {},
    onUpdateCancel() {},
    onUpdateApply() {},
    onUpdateOpenUrl() {},
    onDismissUpdate() {},
    onDismissUpdateError() {},
    devMode: false,
    onToggleDevMode() {},
    children,
  });
};

const alertOf = (tree) => flatten(tree).find((n) => n?.props?.role === 'alert' && n.props?.class === 'settings-error');

slots = [];
let tree = flatten(renderSettings());
const srcBtn = tree.find((n) => n?.type === 'button' && n.props?.['data-app-link'] === 'source');
const issueBtn = tree.find((n) => n?.type === 'button' && n.props?.['data-app-link'] === 'issues');
assert.equal(textOf(srcBtn), '查看源代码 ↗');
assert.equal(textOf(issueBtn), '问题反馈 ↗');
srcBtn.props.onClick();
issueBtn.props.onClick();
await settle();
assert.deepEqual(opened, ['source', 'issues']);

nextHandler = async () => false;
srcBtn.props.onClick();
await settle();
assert.match(textOf(alertOf(renderSettings())), /无法打开外部链接/);

nextHandler = async () => true;
tree = flatten(renderSettings());
tree.find((n) => n?.type === 'button' && n.props?.['data-app-link'] === 'issues').props.onClick();
await settle();
assert.equal(alertOf(renderSettings()), undefined);

nextHandler = () => {
  throw new Error('sync boom');
};
tree.find((n) => n?.type === 'button' && n.props?.['data-app-link'] === 'source').props.onClick();
await settle();
assert.match(textOf(alertOf(renderSettings())), /无法打开外部链接/);

nextHandler = async () => {
  throw new Error('async boom');
};
tree.find((n) => n?.type === 'button' && n.props?.['data-app-link'] === 'issues').props.onClick();
await settle();
assert.match(textOf(alertOf(renderSettings())), /无法打开外部链接/);

// 并发竞态：先点 A（慢失败），再点 B（快成功），A 迟到结算不得覆盖 B 的成功状态
let resolveA;
let resolveB;
nextHandler = (target) => new Promise((resolve) => {
  if (target === 'source') resolveA = resolve;
  else resolveB = resolve;
});
tree = flatten(renderSettings());
tree.find((n) => n?.type === 'button' && n.props?.['data-app-link'] === 'source').props.onClick();
tree.find((n) => n?.type === 'button' && n.props?.['data-app-link'] === 'issues').props.onClick();
await settle();
resolveB(true);
await settle();
assert.equal(alertOf(renderSettings()), undefined);
resolveA(false);
await settle();
assert.equal(alertOf(renderSettings()), undefined, '旧请求失败不得覆盖最新成功请求');

// 5) REQ-039: Settings 3 分页切换、键盘导航、分区归属与 Account children 保持挂载
slots = [];
const mockAccount = { type: 'account-sentinel', props: { 'data-account': '1' } };
let sTree = flatten(renderSettings(mockAccount));
const getTabs = (t) => t.filter((n) => n?.type === 'button' && n.props?.role === 'tab');
const getPanel = (t, id) => t.find((n) => n?.props?.role === 'tabpanel' && n.props?.['data-settings-panel'] === id);
const getSectionPanel = (t, sec) =>
  ['general', 'storage', 'about'].find((id) => flatten(getPanel(t, id)).some((n) => n?.props?.['data-settings'] === sec));

assert.deepEqual(getTabs(sTree).map((b) => textOf(b)), ['常规与悬浮窗', '录像与数据', '更新与关于']);
assert.equal(sTree.filter((n) => n?.type === PluginManagerSection).length, 0, '设置页不再包含 PluginManagerSection');
assert.equal(getSectionPanel(sTree, 'capture'), 'general');
assert.equal(getSectionPanel(sTree, 'overlay'), 'general');
assert.equal(getSectionPanel(sTree, 'review'), 'storage');
assert.equal(getSectionPanel(sTree, 'data'), 'storage');
assert.equal(getSectionPanel(sTree, 'update'), 'about');
assert.equal(getSectionPanel(sTree, 'about'), 'about');
assert.ok(flatten(getPanel(sTree, 'about')).some((n) => n?.type === 'account-sentinel'), 'Account 应挂载于更新与关于 Tab 下');
assert.equal(getPanel(sTree, 'general').props.hidden, false);
assert.equal(getPanel(sTree, 'storage').props.hidden, true);
assert.equal(getPanel(sTree, 'about').props.hidden, true);

getTabs(sTree)[1].props.onClick();
sTree = flatten(renderSettings(mockAccount));
assert.equal(getTabs(sTree)[1].props['aria-selected'], true);
assert.equal(getPanel(sTree, 'general').props.hidden, true);
assert.equal(getPanel(sTree, 'storage').props.hidden, false);
assert.equal(getPanel(sTree, 'about').props.hidden, true);

getTabs(sTree)[1].props.onKeyDown({ key: 'ArrowRight', preventDefault() {} });
sTree = flatten(renderSettings(mockAccount));
assert.equal(getTabs(sTree)[2].props['aria-selected'], true);
assert.equal(getPanel(sTree, 'about').props.hidden, false);

getTabs(sTree)[2].props.onKeyDown({ key: 'Home', preventDefault() {} });
sTree = flatten(renderSettings(mockAccount));
assert.equal(getTabs(sTree)[0].props['aria-selected'], true);
assert.equal(getPanel(sTree, 'general').props.hidden, false);

getTabs(sTree)[0].props.onKeyDown({ key: 'End', preventDefault() {} });
sTree = flatten(renderSettings(mockAccount));
assert.equal(getTabs(sTree)[2].props['aria-selected'], true);
assert.equal(getPanel(sTree, 'about').props.hidden, false);

getTabs(sTree)[2].props.onKeyDown({ key: 'ArrowLeft', preventDefault() {} });
sTree = flatten(renderSettings(mockAccount));
assert.equal(getTabs(sTree)[1].props['aria-selected'], true);
assert.equal(getPanel(sTree, 'storage').props.hidden, false);

console.log('PASS Issue #15 & #16 UI + REQ-039 设置 3 分页导航: 多盟约分计角标、实时叠层、wire 校验与设置外链按钮');
