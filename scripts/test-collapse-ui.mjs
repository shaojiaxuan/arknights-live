// REQ-033：编译真实组件，模拟桥接推送，检查收起时剩余的直点区域和设置项。
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { buildSync } from 'esbuild';

const root = fileURLToPath(new URL('../', import.meta.url));
const { outputFiles } = buildSync({
  absWorkingDir: root, bundle: true, write: false, platform: 'node', format: 'cjs',
  tsconfig: 'tsconfig.ui.json', loader: { '.css': 'empty' }, external: ['preact/hooks'],
  stdin: { resolveDir: root, loader: 'ts', contents: `
    export { OverlayApp } from './ui/overlay/OverlayApp';
    export { BoardProjectionLayer } from './ui/overlay/widgets/BoardProjectionLayer';
    export { BossPredictWidget } from './ui/overlay/widgets/BossPredictWidget';
    export { RailApp } from './ui/rail/RailApp';
    export { FullscreenTopBar } from './ui/overlay/widgets/FullscreenTopBar';
    export { CollapseShortcut } from './ui/studio/career/CollapseShortcut';
    export { ExpandShortcut } from './ui/studio/career/ExpandShortcut';
    export { BanPoolWidget } from './ui/overlay/widgets/BanPoolWidget';
    export { EnemyWidget } from './ui/overlay/widgets/EnemyWidget';
    export { normalizeOverlayPreferences as normalize } from './ui/shared/phase-layout';
  ` },
});

const events = {}, changes = [], hover = [];
const api = {
  ready() {}, async getPreferences() {}, async routeData() {},
  setPreferences: patch => changes.push(patch),
  setHoverInteractive: value => hover.push(value),
};
for (const event of ['Frame', 'Status', 'SimState', 'Preferences', 'Cursor', 'Modal', 'DrawerToggle', 'PluginTheme']) {
  api['on' + event] = fn => {
    assert.ok(!events[event], '不应重复订阅 ' + event);
    events[event] = fn;
    return () => { delete events[event]; };
  };
}
const win = { overlayApi: api, railApi: api, addEventListener() {}, removeEventListener() {}, innerWidth: 960, innerHeight: 540 };
let hitTarget = 'data-direct-click', themeStyle;
const doc = {
  elementFromPoint: () => ({ closest: selector => selector.includes(hitTarget) ? {} : null }),
  addEventListener() {},
  removeEventListener() {},
  documentElement: { dataset: {}, removeAttribute() {} },
  head: { appendChild(style) { themeStyle = style; } },
  getElementById: id => themeStyle?.id === id ? themeStyle : null,
  createElement: () => ({ setAttribute() {}, remove() { themeStyle = null; } }),
};

// 保留顶层 hook 状态，只在首次渲染后运行 OverlayApp 的订阅。
let slots, cursor, effects;
const hooks = {
  useState(initial) {
    const i = cursor++, state = slots;
    if (!(i in slots)) slots[i] = typeof initial === 'function' ? initial() : initial;
    return [state[i], next => { state[i] = typeof next === 'function' ? next(state[i]) : next; }];
  },
  useRef: initial => slots[cursor++] ??= { current: initial },
  useMemo: fn => fn(),
  useEffect(fn, deps) {
    const i = cursor++, state = slots;
    if (deps && state[i] && deps.length === state[i].deps?.length && deps.every((v, n) => v === state[i].deps[n])) return;
    effects.push(() => {
      state[i]?.cleanup?.();
      const cleanup = fn();
      state[i] = { deps, cleanup };
      return cleanup;
    });
  },
  useLayoutEffect(fn, deps) {
    const i = cursor++, state = slots;
    if (deps && state[i] && deps.length === state[i].deps?.length && deps.every((v, n) => v === state[i].deps[n])) return;
    effects.push(() => {
      state[i]?.cleanup?.();
      const cleanup = fn();
      state[i] = { deps, cleanup };
      return cleanup;
    });
  },
};
const mod = {};
new Function('module', 'require', 'window', 'document', outputFiles[0].text)(
  mod, name => { assert.equal(name, 'preact/hooks'); return hooks; }, win, doc,
);
const { OverlayApp, BoardProjectionLayer, BossPredictWidget, RailApp, FullscreenTopBar, CollapseShortcut, ExpandShortcut, BanPoolWidget, EnemyWidget, normalize } = mod.exports;
const overlay = [];
function render(Component, props, state = []) {
  slots = state;
  cursor = 0;
  effects = [];
  return Component(props);
}
function nodes(tree) {
  if (Array.isArray(tree)) return tree.flatMap(nodes);
  if (!tree?.props) return [];
  return [tree, ...nodes(tree.props.children)];
}
const buttons = tree => nodes(tree).filter(n => n.type === 'button');
const app = () => render(OverlayApp, {}, overlay);
const bar = tree => render(FullscreenTopBar, nodes(tree).find(n => n.type === FullscreenTopBar).props);
app();
const cleanups = effects.map(fn => fn());
const prep = round => ({
  round, phase: 'prep', mySeat: 1,
  board: [{ x: 2, y: 2, skillfulKey: 'a' }, { x: 2, y: 3, skillfulKey: 'b' }, { x: 5, y: 8, n: '远端' }],
  covenants: [{ id: 'skillfulShip', active: true, stackCount: 40, tiers: [2] }],
});
events.Frame({ state: prep(14), listening: true });
events.Preferences(normalize({ collapseShortcut: 'Shift+Ctrl+F11' }));
for (const open of [false, true]) {
  if (open) events.DrawerToggle();
  const tab = bar(app());
  const btn = buttons(tab).find(n => n.props['aria-label'] === '收起悬浮窗');
  assert.equal(btn.props['data-direct-click'], '1');
  assert.match(btn.props.title, /Ctrl\+Shift\+F11/);
  btn.props.onClick();
  assert.deepEqual(changes.pop(), { collapsed: true });
  assert.equal(nodes(tab).some(n => n.props.class === 'ov-top-drawer'), open);
}
const zoomButton = label => buttons(bar(app())).find(n => n.props['aria-label'] === label);
for (const [label, percent] of [['放大面板', 105], ['放大面板', 110], ['缩小面板', 105], ['重置面板缩放', 100]]) {
  zoomButton(label).props.onClick();
  assert.deepEqual(changes.pop(), { drawerPercent: percent });
  assert.equal(bar(app()).props.style['--ov-drawer-factor'], percent / 100);
}
for (const [drawerPercent, label] of [[80, '缩小面板'], [150, '放大面板']]) {
  events.Preferences(normalize({ drawerPercent }));
  assert.equal(zoomButton(label).props.disabled, true);
}
for (const calibrating of [true, false]) {
  events.Status({ widgetsHidden: false, railVisible: false, targetTitle: '', unlocked: true, calibrating });
  assert.equal(zoomButton('放大面板'), undefined);
  buttons(bar(app())).find(n => n.props['aria-label'] === '收起悬浮窗').props.onClick();
  assert.deepEqual(changes.pop(), { collapsed: true });
}
events.Status({ widgetsHidden: false, railVisible: false, targetTitle: '', unlocked: false });
app();
hitTarget = 'data-skillful-hover';
events.Cursor({ inside: true, x: 0.7, y: 0.6 });
const projected = nodes(app()).find(n => n.type === BoardProjectionLayer).props.aura;
assert.deepEqual(projected.missed.map(u => u.name), ['远端']);
assert.deepEqual(hover, [], '灵巧悬停不应抢占直点');

// 常规回合（R1–R13）不显示灵巧覆盖与投影
events.Frame({ state: prep(13), listening: true });
const r13Tree = app();
assert.equal(nodes(r13Tree).some(n => String(n.props.class || '').includes('ov-aura')), false, '常规回合不应显示灵巧提示');
assert.equal(nodes(r13Tree).find(n => n.type === BoardProjectionLayer).props.aura, null, '常规回合不应投影灵巧范围');

// Boss 回合灵巧 > 100 且未激活时显示高灵巧未开预警，且不启用范围投影
events.Frame({
  state: {
    round: 14, phase: 'prep', mySeat: 1,
    board: [{ x: 2, y: 2, skillfulKey: 'a' }, { x: 5, y: 8, n: '远端' }],
    covenants: [{ id: 'skillfulShip', source: 'server', active: false, stackCount: 120, tiers: [2] }],
  },
  listening: true,
});
const warnTree = app();
const warnCard = nodes(warnTree).find(n => String(n.props.class || '').includes('ov-aura'));
assert.ok(warnCard, 'Boss 关高灵巧未开应展示预警卡');
assert.equal(warnCard.props['data-skillful-hover'], undefined, '未激活预警不应触发范围悬停');
assert.match(JSON.stringify(warnCard.props.children), /高灵巧未开预警/);
assert.match(JSON.stringify(warnCard.props.children), /120/);
assert.equal(nodes(warnTree).find(n => n.type === BoardProjectionLayer).props.aura, null, '未激活预警不应投影灵巧范围');

// 恢复 Boss 关激活态继续测试收起流程
events.Frame({ state: prep(14), listening: true });
app();
hitTarget = 'data-direct-click';
events.Modal({ tab: 'sim' });
events.Cursor({ inside: true, x: 0.75, y: 0.01 });
events.Status({ widgetsHidden: true, railVisible: true, targetTitle: '', unlocked: false });
assert.deepEqual(hover, [true, false], '收起时必须释放旧热区');
events.Frame({ state: prep(15), listening: true });
const progress = { round: 15, seat: 1, status: 'running', bossProgress: { seconds: 12, damage: 310000, remaining: 66 } };
events.SimState(progress);
events.PluginTheme({ pluginId: 'demo', revision: 1, css: ':root { --ov-accent: #abc; }' });
assert.equal(doc.documentElement.dataset.akTheme, 'demo', '收起后保持主题热同步');
const hidden = app();
assert.deepEqual(hidden.props.children.filter(n => n && !n.props.hidden).map(n => n.type), [FullscreenTopBar],
  '收起无棋盘、浮层或挂件热区');
assert.equal(nodes(hidden).find(n => n.props.class === 'ov-widgets').props.hidden, true, '保留战斗计时组件');
const restore = bar(hidden);
assert.equal(nodes(restore).length, 1);
assert.equal(restore.props['data-direct-click'], '1');
assert.equal(restore.props['data-top-drawer-zone'], undefined, '悬停恢复按钮不应弹抽屉');
restore.props.onClick();
assert.deepEqual(changes.pop(), { collapsed: false });
events.Status({ widgetsHidden: false, railVisible: false, targetTitle: '', unlocked: false });
const restored = app();
assert.equal(nodes(restored).find(n => n.type === FullscreenTopBar).props.state.round, 15);
assert.equal(nodes(restored).find(n => n.type === BossPredictWidget).props.sim, progress, '展开后接续最新推演进度');
assert.equal(nodes(restored).find(n => n.type === BoardProjectionLayer).props.aura, null, '展开不应残留灵巧投影');
assert.equal(nodes(restored).find(n => 'tab' in n.props).props.tab, null);
assert.equal(nodes(bar(restored)).some(n => n.props.class === 'ov-top-drawer'), false);
events.PluginTheme(null);
assert.equal(themeStyle, null);
cleanups.forEach(cleanup => cleanup?.());
assert.deepEqual(events, {}, '卸载后应释放主题、推演及状态订阅');
buttons(render(RailApp)).find(n => n.props.title?.includes('收起悬浮窗')).props.onClick();
assert.deepEqual(changes.pop(), { collapsed: true });

assert.equal(normalize({}).collapsed, false);
assert.equal(normalize({ collapseShortcut: 'F8' }).collapseShortcut, 'F7');
assert.equal(normalize({ collapseShortcut: '' }).collapseShortcut, '');

// REQ-039: 点击录键框（CollapseShortcut / ExpandShortcut）：录键、保守拦截、禁用、恢复默认、冲突自动清理与预加载禁用
const renderRec = (Comp, props, state = []) => {
  const outer = Comp(props);
  const tree = typeof outer?.type === 'function' ? render(outer.type, outer.props, state) : render(Comp, props, state);
  const cs = effects.map(fn => fn());
  return { tree, cs };
};
const recBtn = tree => buttons(tree).find(b => b.props['data-shortcut-role']);
const clearBtn = tree => buttons(tree).find(b => b.props['data-shortcut-clear']);
const resetBtn = tree => buttons(tree).find(b => b.props['data-shortcut-reset']);

assert.equal(recBtn(renderRec(CollapseShortcut, { value: undefined, change() {} }, []).tree).props.disabled, true,
  'CollapseShortcut 未加载完成时录键框必须禁用');
assert.equal(recBtn(renderRec(ExpandShortcut, { value: undefined, conflictWith: 'F7', change() {} }, []).tree).props.disabled, true,
  'ExpandShortcut 未加载完成时录键框必须禁用');

const cState = [];
let { tree: cTree } = renderRec(CollapseShortcut, { value: 'Ctrl+F7', conflictWith: '`', change: v => changes.push(v) }, cState);
assert.equal(recBtn(cTree).props['data-recording'], undefined);
recBtn(cTree).props.onClick();
({ tree: cTree } = renderRec(CollapseShortcut, { value: 'Ctrl+F7', conflictWith: '`', change: v => changes.push(v) }, cState));
assert.equal(recBtn(cTree).props['data-recording'], '1');
// 按单字母被保守模式拦截 -> 保留录键态并显示 alert
recBtn(cTree).props.onKeyDown({ code: 'KeyA', key: 'a', preventDefault() {}, stopPropagation() {} });
({ tree: cTree } = renderRec(CollapseShortcut, { value: 'Ctrl+F7', conflictWith: '`', change: v => changes.push(v) }, cState));
assert.ok(nodes(cTree).some(n => n.props?.role === 'alert'), '保守模式拦截单字母应提示 alert');
assert.equal(recBtn(cTree).props['data-recording'], '1');
// 按 Numpad0 录键成功并提交
recBtn(cTree).props.onKeyDown({ code: 'Numpad0', key: '0', preventDefault() {}, stopPropagation() {} });
({ tree: cTree } = renderRec(CollapseShortcut, { value: 'Num0', conflictWith: '`', change: v => changes.push(v) }, cState));
assert.equal(recBtn(cTree).props['data-recording'], undefined);
clearBtn(cTree).props.onClick();
({ tree: cTree } = renderRec(CollapseShortcut, { value: '', conflictWith: '`', change: v => changes.push(v) }, cState));
assert.equal(clearBtn(cTree).props.disabled, true);
resetBtn(cTree).props.onClick();
assert.deepEqual(changes, ['Num0', '', 'F7']);

// ExpandShortcut 录键、Esc 取消、禁用与恢复默认
const expandChanges = [];
const eState = [];
let { tree: eTree } = renderRec(ExpandShortcut, { value: '`', conflictWith: 'F7', change: v => expandChanges.push(v) }, eState);
recBtn(eTree).props.onClick();
({ tree: eTree } = renderRec(ExpandShortcut, { value: '`', conflictWith: 'F7', change: v => expandChanges.push(v) }, eState));
recBtn(eTree).props.onKeyDown({ code: 'Escape', key: 'Escape', preventDefault() {}, stopPropagation() {} });
({ tree: eTree } = renderRec(ExpandShortcut, { value: '`', conflictWith: 'F7', change: v => expandChanges.push(v) }, eState));
assert.equal(recBtn(eTree).props['data-recording'], undefined, 'Esc 应取消录键');
recBtn(eTree).props.onClick();
({ tree: eTree } = renderRec(ExpandShortcut, { value: '`', conflictWith: 'F7', change: v => expandChanges.push(v) }, eState));
recBtn(eTree).props.onKeyDown({ code: 'KeyQ', key: 'q', altKey: true, preventDefault() {}, stopPropagation() {} });
({ tree: eTree } = renderRec(ExpandShortcut, { value: 'Alt+Q', conflictWith: 'F7', change: v => expandChanges.push(v) }, eState));
resetBtn(eTree).props.onClick();
clearBtn(eTree).props.onClick();
assert.deepEqual(expandChanges, ['Alt+Q', '`', '']);

// 冲突提示清理：点击冲突默认键或录到冲突键触发 alert 后，对方解除冲突必须自动清掉旧 alert
const collapseAlertState = [];
({ tree: cTree } = renderRec(CollapseShortcut, { value: 'F6', conflictWith: 'F7', change() {} }, collapseAlertState));
resetBtn(cTree).props.onClick();
({ tree: cTree } = renderRec(CollapseShortcut, { value: 'F6', conflictWith: 'F7', change() {} }, collapseAlertState));
assert.ok(nodes(cTree).some(n => n.props?.role === 'alert'), '冲突时应显示 alert');
({ tree: cTree } = renderRec(CollapseShortcut, { value: 'F6', conflictWith: '`', change() {} }, collapseAlertState));
({ tree: cTree } = renderRec(CollapseShortcut, { value: 'F6', conflictWith: '`', change() {} }, collapseAlertState));
assert.equal(nodes(cTree).some(n => n.props?.role === 'alert'), false, '对方解除冲突后旧 alert 必须自动清除');

// Blur 退出录键 + 挂起/恢复全局热键通知 + 双录键框 B -> A 直切引用计数防竞态
const suspendLog = [];
win.api = { overlayHotkeysSuspend: on => suspendLog.push(on) };
const blurState = [];
let { tree: bTree } = renderRec(CollapseShortcut, { value: 'F7', conflictWith: '`', change() {} }, blurState);
recBtn(bTree).props.onClick();
({ tree: bTree } = renderRec(CollapseShortcut, { value: 'F7', conflictWith: '`', change() {} }, blurState));
assert.equal(recBtn(bTree).props['data-recording'], '1');
assert.deepEqual(suspendLog, [true], '进入录键态应挂起全局热键');
recBtn(bTree).props.onBlur();
({ tree: bTree } = renderRec(CollapseShortcut, { value: 'F7', conflictWith: '`', change() {} }, blurState));
assert.equal(recBtn(bTree).props['data-recording'], undefined, '按钮失焦必须立刻退出录键态');
assert.equal(suspendLog.at(-1), false, '退出录键态必须恢复全局热键');

// 模拟直接从 ExpandShortcut(B) 点击切到 CollapseShortcut(A)，且 A 的 mount effect 先于 B 的 cleanup 执行
suspendLog.length = 0;
const recAState = [];
const recBState = [];
let { tree: recA } = renderRec(CollapseShortcut, { value: 'F7', conflictWith: '`', change() {} }, recAState);
let { tree: recB } = renderRec(ExpandShortcut, { value: '`', conflictWith: 'F7', change() {} }, recBState);
recBtn(recB).props.onClick();
({ tree: recB } = renderRec(ExpandShortcut, { value: '`', conflictWith: 'F7', change() {} }, recBState));
assert.deepEqual(suspendLog, [true]);
// A 启动录键（acquire: 1 -> 2），紧接着 B 失焦清理（release: 2 -> 1，不得发 false）
recBtn(recA).props.onClick();
({ tree: recA } = renderRec(CollapseShortcut, { value: 'F7', conflictWith: '`', change() {} }, recAState));
recBtn(recB).props.onBlur();
({ tree: recB } = renderRec(ExpandShortcut, { value: '`', conflictWith: 'F7', change() {} }, recBState));
assert.equal(suspendLog.includes(false), false, 'B 清理不得覆盖正在录键的 A 的挂起状态');
// A 结束后才恢复热键（release: 1 -> 0 -> 发 false）
recBtn(recA).props.onBlur();
({ tree: recA } = renderRec(CollapseShortcut, { value: 'F7', conflictWith: '`', change() {} }, recAState));
assert.equal(suspendLog.at(-1), false, '全部录键框退出后必须恢复全局热键');
delete win.api;

const expandAlertState = [];
({ tree: eTree } = renderRec(ExpandShortcut, { value: 'F6', conflictWith: '`', change() {} }, expandAlertState));
resetBtn(eTree).props.onClick();
({ tree: eTree } = renderRec(ExpandShortcut, { value: 'F6', conflictWith: '`', change() {} }, expandAlertState));
assert.ok(nodes(eTree).some(n => n.props?.role === 'alert'), 'ExpandShortcut 默认键冲突时应显示 alert');
({ tree: eTree } = renderRec(ExpandShortcut, { value: 'F6', conflictWith: 'F7', change() {} }, expandAlertState));
({ tree: eTree } = renderRec(ExpandShortcut, { value: 'F6', conflictWith: 'F7', change() {} }, expandAlertState));
assert.equal(nodes(eTree).some(n => n.props?.role === 'alert'), false, 'ExpandShortcut 更新 conflictWith 后旧 alert 必须自动清除');

// 核验 RailApp / BanPoolWidget / EnemyWidget 动态快捷键文案与长组合紧凑显示
const textOf = tree => {
  if (Array.isArray(tree)) return tree.map(textOf).join('');
  if (tree == null || typeof tree === 'boolean') return '';
  if (typeof tree !== 'object') return String(tree);
  return textOf(tree.props?.children);
};
const railCustom = [];
render(RailApp, {}, railCustom);
const railCleanup = effects.map(fn => fn());
events.Preferences(normalize({ expandShortcut: 'Alt+E' }));
assert.match(textOf(render(RailApp, {}, railCustom)), /F9 编辑 · Alt\+E 展开\/收起/);
events.Preferences(normalize({ expandShortcut: 'Ctrl+Alt+Shift+PageDown' }));
const railLongFoot = nodes(render(RailApp, {}, railCustom)).find(n => n.props?.class === 'rail-foot');
assert.equal(textOf(railLongFoot), 'F9 编辑 · C+A+S+PgDn 展开/收起');
assert.match(railLongFoot.props.title, /Ctrl\+Alt\+Shift\+PageDown/);
events.Preferences(normalize({ expandShortcut: '' }));
assert.equal(textOf(nodes(render(RailApp, {}, railCustom)).find(n => n.props?.class === 'rail-foot')), 'F9 编辑');
railCleanup.forEach(c => c?.());

const banPoolState = {
  banPool: {
    source: 'room',
    bonds: [{ id: 'b1', name: '测试', isCore: true, banned: [], survivors: [] }],
    phoneCombos: [],
    pagerCombos: [],
    options: [{ index: 0, bonds: [{ id: 'b1', name: '测试' }] }],
  },
};
const banPill = render(BanPoolWidget, {
  state: banPoolState, assetsBase: '/a', active: true, unlocked: false, defaultExpanded: false, expandShortcut: 'Ctrl+Alt+Shift+PageDown', toggleSignal: 0,
}, []);
assert.match(textOf(banPill), /C\+A\+S\+PgDn 展开 ▴/);
assert.match(banPill.props.title, /Ctrl\+Alt\+Shift\+PageDown/);
const banPillDisabled = render(BanPoolWidget, {
  state: banPoolState, assetsBase: '/a', active: true, unlocked: false, defaultExpanded: false, expandShortcut: '', toggleSignal: 0,
}, []);
assert.doesNotMatch(textOf(banPillDisabled), /`/);

const enemyTree = render(EnemyWidget, {
  state: { round: 2, phase: 'prep', wavePlan: [{ round: 2, enemies: [] }, { round: 3, enemies: [] }] },
  spec: { variant: 'prep' }, sim: null, assetsBase: '/a', unlocked: false, hovered: null, expandShortcut: 'Ctrl+Alt+Shift+PageDown', onHoverEnemy() {},
}, []);
const enemyBtn = buttons(enemyTree).find(b => b.props['data-direct-click'] === '1');
assert.match(enemyBtn.props.title, /Ctrl\+Alt\+Shift\+PageDown/);
assert.match(textOf(enemyBtn), /全部 \(C\+A\+S\+PgDn\)/);
console.log('PASS REQ-033 / REQ-039 顶栏直点、抽屉、侧栏、穿透、收起跟帧、自定义展开键、冲突清理及紧凑动态文案');
