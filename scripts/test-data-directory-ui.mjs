// REQ-035：编译真实设置组件，模拟目录查询、取消、错误与主进程重启确认。
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { buildSync } from 'esbuild';

const { outputFiles } = buildSync({
  absWorkingDir: fileURLToPath(new URL('../', import.meta.url)),
  entryPoints: ['ui/studio/career/DataDirectory.tsx'],
  tsconfig: 'tsconfig.ui.json', bundle: true, write: false,
  platform: 'node', format: 'cjs', external: ['preact/hooks'],
});
const api = {};
let slots, cursor, effect;
const hooks = {
  useState(initial) {
    const i = cursor++;
    if (!(i in slots)) slots[i] = initial;
    return [slots[i], next => { slots[i] = typeof next === 'function' ? next(slots[i]) : next; }];
  },
  useRef: initial => slots[cursor++] ??= { current: initial },
  useEffect(fn, deps) {
    const i = cursor++;
    if (slots[i] && slots[i].value === deps[0]) return;
    effect = () => {
      slots[i]?.cleanup();
      slots[i] = { value: deps[0], cleanup: fn() };
    };
  },
};
const mod = {};
new Function('module', 'require', 'window', outputFiles[0].text)(mod, name => {
  assert.equal(name, 'preact/hooks');
  return hooks;
}, { api });
function render(listening = false) {
  cursor = 0;
  effect = null;
  const tree = mod.exports.DataDirectory({ listening });
  effect?.();
  return tree;
}
function flatten(tree) {
  if (Array.isArray(tree)) return tree.flatMap(flatten);
  return tree?.props ? [tree, ...flatten(tree.props.children)] : [tree];
}
const buttons = tree => flatten(tree).filter(n => n?.type === 'button');
const button = (tree, mode) => buttons(tree).find(n => n.props['data-directory'] === mode);
const text = tree => flatten(tree).filter(n => typeof n === 'string').join('');
const settle = () => new Promise(resolve => setImmediate(resolve));
const location = {
  root: 'D:\\卫戍协议', recordsDir: 'D:\\卫戍协议\\records', careerDir: 'C:\\用户资料',
  custom: true, override: false,
};
const requests = [];
let confirm;
api.changeDataLocation = mode => {
  requests.push(mode);
  return new Promise(resolve => { confirm = resolve; });
};
async function mount(value) {
  slots = [];
  api.dataLocation = async () => value;
  assert.match(text(render()), /正在读取目录/);
  await settle();
  return render();
}

let view = await mount({ ...location, custom: false });
assert.equal(button(view, 'reset').props.disabled, true);
assert.equal(button(view, 'switch').props.disabled, false);
assert.match(text(view), /保留原文件.*不覆盖已有文件/);
assert.match(text(view), /重启应用/);
for (const path of [location.root, location.recordsDir, location.careerDir]) assert.ok(text(view).includes(path));
view = await mount({ ...location, override: true, warning: '迁移失败，已回退' });
assert.match(text(view), /环境变量/);
assert.match(text(view), /迁移失败，已回退/);
for (const b of buttons(view)) {
  assert.equal(b.props.disabled, true);
  b.props.onClick();
}
await mount(location);
view = render(true);
assert.match(text(view), /停止监听/);
for (const b of buttons(view)) {
  assert.equal(b.props.disabled, true);
  b.props.onClick();
}
assert.deepEqual(requests, []);

slots = [];
api.dataLocation = async () => { throw Error('read'); };
render();
await settle();
view = render();
assert.match(text(view), /无法读取/);
api.dataLocation = async () => location;
buttons(view)[0].props.onClick();
render();
await settle();

view = render();
button(view, 'migrate').props.onClick();
button(view, 'switch').props.onClick();
assert.deepEqual(requests, ['migrate'], '同一帧重复点击只发送一次请求');
assert.ok(buttons(render()).every(b => b.props.disabled));
confirm(false);
await settle();
view = render();
assert.ok(buttons(view).every(b => !b.props.disabled));
assert.ok(text(view).includes(location.root), '取消操作保留实际路径');

api.changeDataLocation = async mode => {
  requests.push(mode);
  throw Error("Error invoking remote method 'app:change-data-dir': Error: 目标目录不可写");
};
button(view, 'switch').props.onClick();
await settle();
view = render();
assert.match(text(view), /目标目录不可写/);
assert.doesNotMatch(text(view), /remote method/);
api.changeDataLocation = async mode => { requests.push(mode); return true; };
button(view, 'reset').props.onClick();
await settle();
view = render();
assert.deepEqual(requests, ['migrate', 'switch', 'reset']);
assert.match(text(view), /正在重启/);
assert.doesNotMatch(text(view), /目标目录不可写/);
assert.ok(buttons(view).every(b => b.props.disabled));
console.log('PASS REQ-035 数据目录路径、只读、监听、取消、重试、失败提示和重启确认');
