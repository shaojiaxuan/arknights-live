const assert = require('node:assert/strict');
const {
  normalizeCollapseShortcut: normalize,
  normalizeExpandShortcut,
  toElectronAccelerator,
  captureShortcutFromKeyboardEvent,
  getShortcutConflictReason,
  isLegacyExpandSupported,
  resolveOverlayShortcuts,
  formatShortcutCompact,
  matchesShortcutEvent,
} = require('../dist/engine/collapse-shortcut');
const { CollapseHotkey } = require('../dist/main/collapse-hotkey');
const { normalizeOverlayPreferences: prefs } = require('../dist/main/overlay-prefs');

// 统一保守白名单：收起与展开共用（允许 F1-F7/F11、符号键、导航键、小键盘单按；字母/数字/Tab/Space 须带安全组合修饰键）
for (const value of ['F8', 'Shift+F9', 'F10', 'F12', 'Esc', 'Escape', 'F0', 'A', 'Shift+A', 'Ctrl+C',
  'Ctrl+1', 'Tab', 'Alt+Tab', 'Alt+Shift+Tab', 'Ctrl+Alt+Tab', 'Space', 'Shift+Space', 'Ctrl+Space', 'Alt+Space',
  'Alt+F4', 'Ctrl+Shift+F4', 'Delete', 'Backspace', 'Cmd+F1', 'Ctrl+Control+F2', '+F3', 'F1+F2', 7, [], null, ' ']) {
  assert.equal(normalize(value), null, `normalizeCollapseShortcut 应拒绝: ${String(value)}`);
  assert.equal(normalizeExpandShortcut(value), null, `normalizeExpandShortcut 应拒绝: ${String(value)}`);
}
assert.equal(normalize(' Shift + control + Alt+f11'), 'Ctrl+Alt+Shift+F11');
assert.equal(normalize('num0'), 'Num0');
assert.equal(normalize('alt+num+'), 'Alt+NumAdd');
assert.equal(normalize('ctrl+shift+tab'), 'Ctrl+Shift+Tab');
assert.equal(normalize('ctrl+shift+space'), 'Ctrl+Shift+Space');
assert.equal(normalize('alt+shift+space'), 'Alt+Shift+Space');
assert.equal(normalize('alt+q'), 'Alt+Q');
assert.equal(normalize('['), '[');
assert.equal(normalize(''), '');
assert.equal(prefs({}).collapseShortcut, 'F7');
assert.equal(prefs({}).expandShortcut, '`');
const custom = prefs({ collapseShortcut: 'alt+f2', collapsed: true });
assert.equal(prefs({ collapseShortcut: 'Ctrl+F8', collapsed: 0 }, custom).collapseShortcut, 'Alt+F2');
assert.equal(prefs({ collapseShortcut: '' }, custom).collapseShortcut, '');
assert.equal(prefs({ collapsed: 'false' }, custom).collapsed, true);

// Electron Accelerator 映射
assert.equal(toElectronAccelerator('Num0'), 'num0');
assert.equal(toElectronAccelerator('Alt+NumAdd'), 'Alt+numadd');
assert.equal(toElectronAccelerator('Ctrl+Shift+Space'), 'Ctrl+Shift+Space');
assert.equal(toElectronAccelerator('`'), '`');
assert.equal(toElectronAccelerator(''), '');

// 自定义展开快捷键归一化与冲突提示
assert.equal(normalizeExpandShortcut('`'), '`');
assert.equal(normalizeExpandShortcut('Backquote'), '`');
assert.equal(normalizeExpandShortcut('shift+control+['), 'Ctrl+Shift+[');
assert.equal(normalizeExpandShortcut('alt+e'), 'Alt+E');
assert.equal(normalizeExpandShortcut('control+shift+9'), 'Ctrl+Shift+9');
assert.equal(normalizeExpandShortcut('pgup'), 'PageUp');
assert.equal(normalizeExpandShortcut('PgDn'), 'PageDown');
assert.equal(normalizeExpandShortcut('ins'), 'Insert');
assert.equal(normalizeExpandShortcut('f6'), 'F6');
assert.equal(normalizeExpandShortcut('Numpad5'), 'Num5');
assert.equal(normalizeExpandShortcut(''), '');
assert.match(getShortcutConflictReason('F8', 'expand', 'F7'), /F8/);
assert.match(getShortcutConflictReason('F9', 'expand', 'F7'), /F9/);
assert.match(getShortcutConflictReason('F10', 'expand', 'F7'), /F10/);
assert.match(getShortcutConflictReason('Esc', 'expand', 'F7'), /Esc/);
assert.match(getShortcutConflictReason('F12', 'expand', 'F7'), /F12/);
assert.match(getShortcutConflictReason('Alt+F4', 'expand', 'F7'), /Alt\+F4/);
assert.match(getShortcutConflictReason('Alt+Tab', 'collapse', '`'), /Tab/);
assert.match(getShortcutConflictReason('Alt+Space', 'collapse', '`'), /Space/);
assert.match(getShortcutConflictReason('E', 'expand', 'F7'), /字母\/主数字/);
assert.match(getShortcutConflictReason('Ctrl+F7', 'expand', 'Ctrl+F7'), /收起/);
assert.match(getShortcutConflictReason('F6', 'collapse', 'F6'), /展开/);
assert.equal(getShortcutConflictReason('', 'expand', 'F7'), null);

// 点击录键框事件解析
assert.deepEqual(captureShortcutFromKeyboardEvent({ code: 'ControlLeft', key: 'Control', ctrlKey: true }, 'collapse', '`'), { status: 'ignore' });
assert.deepEqual(captureShortcutFromKeyboardEvent({ code: 'Escape', key: 'Escape' }, 'collapse', '`'), { status: 'cancel' });
assert.equal(captureShortcutFromKeyboardEvent({ code: 'KeyE', key: 'e', metaKey: true }, 'collapse', '`').status, 'error');
assert.equal(captureShortcutFromKeyboardEvent({ code: 'KeyE', key: 'e' }, 'expand', 'F7').status, 'error');
assert.equal(captureShortcutFromKeyboardEvent({ code: 'Backspace', key: 'Backspace' }, 'expand', 'F7').status, 'error');
assert.equal(captureShortcutFromKeyboardEvent({ code: 'F7', key: 'F7' }, 'expand', 'F7').status, 'error');
assert.deepEqual(captureShortcutFromKeyboardEvent({ code: 'KeyE', key: 'e', altKey: true }, 'expand', 'F7'), { status: 'ok', shortcut: 'Alt+E' });
assert.deepEqual(captureShortcutFromKeyboardEvent({ code: 'Numpad0', key: '0' }, 'collapse', '`'), { status: 'ok', shortcut: 'Num0' });
assert.deepEqual(captureShortcutFromKeyboardEvent({ code: 'NumpadAdd', key: '+', ctrlKey: true }, 'collapse', '`'), { status: 'ok', shortcut: 'Ctrl+NumAdd' });

// 联合冲突保护（向后兼容旧配置无 expandShortcut + OverlayController 整包 merge 语义互不覆盖）
const withExpand = prefs({ collapseShortcut: 'F6', expandShortcut: 'Alt+E' });
assert.equal(withExpand.collapseShortcut, 'F6');
assert.equal(withExpand.expandShortcut, 'Alt+E');
assert.equal(prefs({ expandShortcut: 'F6' }, withExpand).expandShortcut, 'Alt+E', '补丁碰撞时保留原展开键');
assert.deepEqual(
  prefs({ ...withExpand, expandShortcut: 'F6' }, withExpand),
  { ...withExpand },
  '整包 merge 改展开键碰撞时不得覆盖为默认反引号',
);
const withFnExpand = prefs({ collapseShortcut: 'F7', expandShortcut: 'F6' });
assert.equal(prefs({ collapseShortcut: 'F6' }, withFnExpand).collapseShortcut, 'F7', '补丁碰撞时保留原收起键');
assert.deepEqual(
  prefs({ ...withFnExpand, collapseShortcut: 'F6' }, withFnExpand),
  { ...withFnExpand },
  '整包 merge 改收起键碰撞时不得清空/改写原展开键',
);
assert.deepEqual(resolveOverlayShortcuts('F6', 'F6', 'F7', '`'), { collapseShortcut: 'F6', expandShortcut: '`' });
assert.deepEqual(resolveOverlayShortcuts('`', '`', 'F7', '`'), { collapseShortcut: 'F7', expandShortcut: '`' });
assert.deepEqual(resolveOverlayShortcuts('`', '`', 'F7', 'Alt+E'), { collapseShortcut: '`', expandShortcut: '' });
assert.deepEqual(resolveOverlayShortcuts('F6', 'BAD', 'F7', 'F6'), { collapseShortcut: 'F7', expandShortcut: 'F6' });
assert.deepEqual(resolveOverlayShortcuts('BAD', 'F6', 'F6', 'Alt+E'), { collapseShortcut: 'F6', expandShortcut: 'Alt+E' });
assert.equal(formatShortcutCompact('`'), '`');
assert.equal(formatShortcutCompact('Alt+E'), 'Alt+E');
assert.equal(formatShortcutCompact('NumAdd'), 'Num+');
assert.equal(formatShortcutCompact('Ctrl+Alt+Shift+PageDown'), 'C+A+S+PgDn');
assert.equal(formatShortcutCompact('Ctrl+Shift+Insert'), 'C+S+Ins');
assert.equal(formatShortcutCompact('Ctrl+Shift+Space'), 'C+S+Spc');

// 本地 KeyboardEvent 匹配
assert.equal(matchesShortcutEvent({ code: 'Backquote', key: '`' }, '`'), true);
assert.equal(matchesShortcutEvent({ code: 'Backquote', key: '`', repeat: true }, '`'), false);
assert.equal(matchesShortcutEvent({ code: 'Backquote', key: '`', ctrlKey: true }, '`'), false);
assert.equal(matchesShortcutEvent({ code: 'KeyE', key: 'e', altKey: true }, 'Alt+E'), true);
assert.equal(matchesShortcutEvent({ code: 'KeyE', key: 'E', altKey: true, shiftKey: true }, 'Alt+E'), false);
assert.equal(matchesShortcutEvent({ key: 'e', altKey: true }, 'Alt+E'), true);
assert.equal(matchesShortcutEvent({ code: 'Numpad0', key: '0' }, 'Num0'), true);
assert.equal(matchesShortcutEvent({ code: 'Space', key: ' ', ctrlKey: true, shiftKey: true }, 'Ctrl+Shift+Space'), true);
assert.equal(matchesShortcutEvent({ code: 'BracketLeft', key: '[', ctrlKey: true, shiftKey: true }, 'Ctrl+Shift+['), true);
assert.equal(matchesShortcutEvent({ code: 'Backquote', key: '`' }, ''), false);

let fires = 0;
const keys = new Map();
const managed = new CollapseHotkey((key, handler) => {
  assert.equal(keys.size, 0);
  if (key === 'F1') return false;
  keys.set(key, handler);
  return true;
}, key => assert.ok(keys.delete(key)), () => fires++);
assert.ok(managed.sync('F7'));
assert.ok(managed.sync('F7'));
const late = keys.get('F7');
late();
assert.ok(managed.sync('Alt+F2'));
late();
keys.get('Alt+F2')();
assert.equal(fires, 2);
assert.equal(managed.sync('F1'), false);
assert.equal(keys.size, 0);
assert.ok(managed.sync('F7'));
assert.ok(managed.sync(''));
keys.get('F7')?.();
assert.equal(fires, 2);
console.log('PASS collapse & expand shortcut validation, recorder, conflicts, preferences and handoff');

// 模拟已启动的提权桥。真实文件协议（v0/v1/v2/v3）、能力协商、撤销旧绑定、失焦和停止均不依赖 Windows。
{
  const fs = require('node:fs');
  const path = require('node:path');
  const { LiveCapture } = require('../dist/live/capture');
  const { LiveSession } = require('../dist/live/session');

  // fg-active.flag 纯编码测试（v0/v1/v2 兼容旧版，v3 支持全保守白名单双键 VK）
  assert.deepEqual(LiveCapture.encodeForegroundFlag(''), { flag: '1\n', collapseBinding: 0, expandBinding: 0 });
  assert.deepEqual(LiveCapture.encodeForegroundFlag('F7'), { flag: '1\n007\n', collapseBinding: 7, expandBinding: 0 });
  assert.equal(LiveCapture.encodeForegroundFlag('F7', '`').flag, '1\n007\n0C0\n');
  assert.equal(LiveCapture.encodeForegroundFlag('', 'Alt+E').flag, '1\n000\n145\n');
  assert.equal(LiveCapture.encodeForegroundFlag('Ctrl+F2', '').flag, '1\n202\n000\n');
  assert.equal(LiveCapture.encodeForegroundFlag('Shift+Alt+Ctrl+F11', 'Ctrl+Shift+[').flag, '1\n711\n6DB\n');
  assert.equal(LiveCapture.encodeForegroundFlag('Ctrl+F7', 'Ctrl+F7').flag, '1\n207\n000\n', '自冲突时抑制展开键');
  assert.equal(LiveCapture.encodeForegroundFlag('F7', 'F8').flag, '1\n007\n000\n', '非法键抑制展开键');
  assert.deepEqual(LiveCapture.encodeForegroundFlag('F7', '`', { v3: true }), {
    flag: '2\n076\n0C0\n',
    collapseBinding: 0x0076,
    expandBinding: 0x00c0,
  });
  assert.deepEqual(LiveCapture.encodeForegroundFlag('Alt+Q', 'Num0', { v3: true }), {
    flag: '2\n151\n060\n',
    collapseBinding: (1 << 8) | 0x51,
    expandBinding: 0x0060,
  });
  assert.deepEqual(LiveCapture.encodeForegroundFlag('Ctrl+Shift+Tab', 'Ctrl+Shift+Space', { v3: true }), {
    flag: '2\n609\n620\n',
    collapseBinding: (6 << 8) | 0x09,
    expandBinding: (6 << 8) | 0x20,
  });
  assert.equal(LiveCapture.encodeForegroundFlag('Alt+E', 'Alt+E', { v3: true }).flag, '2\n145\n000\n', 'v3 自冲突抑制展开键');

  const dir = fs.mkdtempSync(path.join(__dirname, '../dist/test-collapse-'));
  try {
    const capture = new LiveCapture({ dir });
    const session = new LiveSession('');
    session.capture = capture;
    session.captureHotkeysReady = true;
    const setCapability = (collapseHotkey, expandHotkey, hotkeyVk) => {
      fs.writeFileSync(capture.statusFile, JSON.stringify({ status: 'running', collapseHotkey, expandHotkey, hotkeyVk }));
      const st = capture.status();
      session.captureCollapseReady = st.collapseHotkey === true;
      session.captureExpandReady = st.expandHotkey === true;
      session.captureHotkeyVkReady = st.hotkeyVk === true;
    };
    const flag = () => fs.readFileSync(capture.fgFlagFile, 'utf8');
    setCapability(undefined, undefined, undefined);
    assert.equal(session.hasElevatedCollapse(), false);
    assert.equal(session.hasElevatedExpand(), false);
    assert.equal(session.hasElevatedHotkeyVk(), false);
    session.setForegroundCapture(true);
    assert.equal(flag(), '1\n');
    setCapability(true, undefined, undefined);
    assert.equal(session.hasElevatedCollapse(), true);
    assert.equal(session.hasElevatedExpand(), false);
    session.setForegroundCapture(true);
    assert.equal(flag(), '1\n007\n');
    const events = [];
    session.on('hotkey', ev => events.push(ev.key));
    const enqueue = (binding, k = 'Collapse') =>
      fs.appendFileSync(capture.hotkeyFile, JSON.stringify({ k, binding, fg: '1', t: Date.now() }) + '\n');
    enqueue(7);
    session.setForegroundCapture(true, 'Shift+Alt+Ctrl+F11');
    assert.equal(flag(), '1\n711\n');
    enqueue(711);
    enqueue(0, 'F10');
    enqueue(0, '`');
    session.drainHotkeys();
    assert.deepEqual(events, ['Collapse', 'F10', '`']);

    // v2 能力位（0.4.4 兼容）：支持常规展开键；遇到仅 v3 支持的 Num*/Tab/Space 时降级为 000 保留收起键
    setCapability(true, true, undefined);
    assert.equal(session.hasElevatedExpand(), true);
    assert.equal(session.hasElevatedHotkeyVk(), false);
    assert.equal(isLegacyExpandSupported('Alt+E'), true);
    assert.equal(isLegacyExpandSupported('Num0'), false);
    assert.equal(isLegacyExpandSupported('Ctrl+Shift+Space'), false);
    session.setForegroundCapture(true, 'F7', 'Alt+E');
    assert.equal(flag(), '1\n007\n145\n');
    enqueue(0x00c0, '`');
    enqueue((1 << 8) | 0x45, '`');
    session.drainHotkeys();
    assert.deepEqual(events, ['Collapse', 'F10', '`', '`']);
    session.setForegroundCapture(true, 'F7', 'Num0');
    assert.equal(flag(), '1\n007\n000\n', 'ak-cap 0.4.4 收到 v3 专属展开键时不得破坏 F7 收起键');

    // v3 能力位（0.4.5+：收起与展开均走全保守白名单 VK）
    setCapability(true, true, true);
    assert.equal(session.hasElevatedHotkeyVk(), true);
    session.setForegroundCapture(true, 'Alt+Q', 'Num0');
    assert.equal(flag(), '2\n151\n060\n');
    enqueue(711, 'Collapse'); // 旧十进制残留 -> 丢弃
    enqueue((1 << 8) | 0x51, 'Collapse'); // 当前 Alt+Q -> 通过
    enqueue((1 << 8) | 0x45, '`'); // 旧 Alt+E -> 丢弃
    enqueue(0x0060, '`'); // 当前 Num0 -> 通过
    session.drainHotkeys();
    assert.deepEqual(events, ['Collapse', 'F10', '`', '`', 'Collapse', '`']);

    session.setForegroundCapture(true, '', '');
    assert.equal(flag(), '2\n000\n000\n');
    enqueue((1 << 8) | 0x51, 'Collapse');
    enqueue(0x0060, '`');
    session.drainHotkeys();
    assert.equal(events.length, 6, '双键禁用后均不应透传');

    session.setForegroundCapture(true, 'Ctrl+F1', 'Insert');
    assert.equal(flag(), '2\n270\n02D\n');
    session.setForegroundCapture(false);
    assert.equal(fs.existsSync(capture.fgFlagFile), false);
    enqueue((2 << 8) | 0x70, 'Collapse');
    enqueue(0x002d, '`');
    session.drainHotkeys();
    assert.equal(events.length, 6);
    session.stopping = true;
    session.setForegroundCapture(true);
    assert.equal(fs.existsSync(capture.fgFlagFile), false);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}
console.log('PASS elevated collapse & expand v0/v1/v2/v3 bridge capability, rebinding, foreground and stop');
