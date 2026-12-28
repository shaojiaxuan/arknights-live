// Deterministic game-window discovery checks (using overlay-geometry.ts).
const assert = require('node:assert/strict');
const { isAutoGameWindow, isMuMuEmulatorWindow, pickAutoGameWindow, scoreAutoGameWindow, summarizeWindowDiagnostics } = require('../dist/main/overlay-geometry');

const ghost = { hwnd: '1383844', title: 'Arknights Live (未响应)', className: 'Ghost' };
const nonGameWindows = [
  ghost,
  { hwnd: '43', title: '明日方舟 (未响应)', className: 'Ghost' },
  { hwnd: '44', title: 'Arknights Live Overlay', className: 'Other' },
  { hwnd: '45', title: '明日方舟', className: 'Other', processName: 'arknights-live.exe' },
  { hwnd: '46', title: 'MuMu安卓设备 (未响应)', className: 'Ghost', displayClass: 'nemuwin' },
  { hwnd: '20', title: '明日方舟攻略', className: 'Chrome_WidgetWin_1' },
  { hwnd: '21', title: 'Arknights wiki', className: 'MozillaWindowClass' },
  { hwnd: '22', title: '文档', className: 'Other' },
  { hwnd: '23', title: 'arknights-live', className: 'CabinetWClass' },
  { hwnd: '24', title: 'ArknightsGameData', className: 'CabinetWClass' },
  { hwnd: '25', title: 'PowerShell - C:\\Projects\\arknights-live', className: 'CASCADIA_HOSTING_WINDOW_CLASS' },
  { hwnd: '26', title: '卫戍协议攻略草稿.txt - 记事本', className: 'Notepad' },
  { hwnd: '27', title: 'C:\\Projects\\notes', className: 'OtherCustomApp' },
  { hwnd: '28', title: '对局实时记录 - 明日方舟', className: 'OtherCustomApp' },
  { hwnd: '29', title: '复盘与攻略 - 明日方舟', className: 'OtherCustomApp' },
  { hwnd: '30', title: '', className: 'UnityWndClass' },
  { hwnd: '31', title: '明日方舟启动器', className: 'Qt5QWindowIcon' },
  { hwnd: '32', title: 'Arknights Launcher', className: 'HwndWrapper[Launcher;;123]' },
  { hwnd: '33', title: '明日方舟安装程序', className: '#32770' },
  { hwnd: '34', title: 'Arknights Updater', className: '#32770' },
  // MuMu 管理器 / 多开器 / 键位浮层 / 弹窗 / 浏览器攻略页不得误吸附
  { hwnd: '35', title: 'MuMuNxDevice', className: 'Qt5156QWindowToolSaveBits', processName: 'MuMuNxDevice.exe' },
  { hwnd: '36', title: 'MuMu模拟器', className: 'Qt5156QWindowIcon', processName: 'MuMuNxMain.exe' },
  { hwnd: '37', title: 'MuMu多开器', className: 'Qt5156QWindowIcon', processName: 'MuMuManager.exe' },
  { hwnd: '38', title: 'MuMu Multi-Instance Manager', className: 'Qt5156QWindowIcon' },
  { hwnd: '39', title: '提示', className: 'Qt5156QWindowIcon', processName: 'MuMuNxDevice.exe' },
  { hwnd: '40', title: 'MuMu模拟器教程 - OBS', className: 'Qt5QWindowIcon', processName: 'obs64.exe' },
  { hwnd: '41', title: 'MuMu安卓设备 官网', className: 'Chrome_WidgetWin_1', processName: 'chrome.exe' },
  { hwnd: '42', title: 'MuMu Player 12', className: 'CabinetWClass', processName: 'explorer.exe' },
];

for (const w of nonGameWindows) {
  assert.equal(isAutoGameWindow(w), false, `Must reject non-game window: ${w.title} (${w.className} / ${w.processName || ''})`);
}

const validGameWindows = [
  { hwnd: '99', title: '明日方舟', className: 'UnityWndClass', processName: 'Arknights.exe' },
  { hwnd: '100', title: 'Arknights', className: 'UnityWndClass', processName: 'Arknights.exe' },
  { hwnd: '101', title: '明日方舟 - MuMu模拟器', className: 'Qt5156QWindowIcon' },
  // MuMu 12.5 / NX / 5.0 默认标题（运行明日方舟时主窗标题仍为「MuMu安卓设备」）
  { hwnd: '102', title: 'MuMu安卓设备', className: 'Qt5156QWindowIcon', processName: 'MuMuNxDevice.exe', displayClass: 'nemuwin' },
  // MuMu 实例被用户自定义改名后，只要内嵌 nemuwin 画面子窗仍应自动识别
  { hwnd: '103', title: '小号1', className: 'Qt5156QWindowIcon', processName: 'MuMuNxDevice.exe', displayClass: 'nemuwin' },
  // 旧版 MuMu 12 与英文版标题兜底
  { hwnd: '104', title: 'MuMu模拟器12', className: 'Qt5156QWindowIcon', processName: 'MuMuPlayer.exe', displayClass: 'nemuwin' },
  { hwnd: '105', title: 'MuMu Player 12', className: 'Qt5156QWindowIcon' },
];

for (const w of validGameWindows) {
  assert.equal(isAutoGameWindow(w), true, `Must accept game window: ${w.title} (${w.className})`);
}
assert.equal(isMuMuEmulatorWindow(validGameWindows[3]), true);
assert.equal(isMuMuEmulatorWindow(validGameWindows[4]), true);
assert.equal(isMuMuEmulatorWindow(validGameWindows[0]), false);

// 优先级选窗：即使非 Unity 同名辅助窗排在前面或在前台，存在 UnityWndClass 时必须优先真游戏主窗
const helper = { hwnd: '100', title: '明日方舟', className: 'CustomSplashWindow' };
const unity = { hwnd: '200', title: '明日方舟', className: 'UnityWndClass', processName: 'Arknights.exe' };
const emulator = { hwnd: '300', title: '明日方舟 - MuMu模拟器', className: 'Qt5156QWindowIcon' };
const mumuNx1 = { hwnd: '401', title: 'MuMu安卓设备', className: 'Qt5156QWindowIcon', processName: 'MuMuNxDevice.exe', displayClass: 'nemuwin' };
const mumuNx2 = { hwnd: '402', title: '小号设备', className: 'Qt5156QWindowIcon', processName: 'MuMuNxDevice.exe', displayClass: 'nemuwin' };
const mumuOverlay = { hwnd: '403', title: 'MuMuNxDevice', className: 'Qt5156QWindowToolSaveBits', processName: 'MuMuNxDevice.exe' };
const mumuHub = { hwnd: '404', title: 'MuMu模拟器', className: 'Qt5156QWindowIcon', processName: 'MuMuNxMain.exe' };

assert.equal(pickAutoGameWindow([ghost], ghost.hwnd), null);
assert.equal(pickAutoGameWindow([mumuNx1, ghost], ghost.hwnd), mumuNx1, '前台未响应替身不能抢走 MuMu 绑定');
assert.equal(pickAutoGameWindow([helper, unity])?.hwnd, '200', 'UnityWndClass 必须优先于同名非 Unity 窗口');
assert.equal(pickAutoGameWindow([helper, unity], '100')?.hwnd, '200', '即使非 Unity 窗口在前台，仍应优先 UnityWndClass');
assert.equal(pickAutoGameWindow([helper, emulator], '300')?.hwnd, '300', '同为非 Unity 窗口时应优先当前前台游戏窗');
assert.equal(pickAutoGameWindow([emulator])?.hwnd, '300', '无 PC 端时正常选中安卓模拟器窗口');
assert.equal(pickAutoGameWindow([mumuOverlay, mumuHub, mumuNx1])?.hwnd, '401', 'MuMu 12.5/NX 必须跳过键位浮层与多开中心，准确选中真实安卓设备主窗');
assert.equal(pickAutoGameWindow([mumuNx1, mumuNx2], '402')?.hwnd, '402', '多开 MuMu 实例时应优先当前前台实例（含自定义改名）');
assert.equal(pickAutoGameWindow([mumuNx1, unity])?.hwnd, '200', '同时开 PC 官服与 MuMu 时自动模式优先 PC UnityWndClass');
assert.ok(scoreAutoGameWindow(unity, '200') > scoreAutoGameWindow(helper, '100'));

// 诊断摘要校验：未支持的其他模拟器（雷电/蓝叠/自定义外壳）须在日志中留下进程/类名/子窗线索，同时绝不泄露浏览器或私人窗口标题
const diag = summarizeWindowDiagnostics([
  { hwnd: '501', title: '雷电模拟器', className: 'LDPlayerMainFrame', processName: 'dnplayer.exe', childClass: 'TheRender' },
  { hwnd: '502', title: 'BlueStacks App Player', className: 'Qt5154QWindowOwnDCIcon', processName: 'HD-Player.exe', childClass: 'BlueStacksApp' },
  { hwnd: '503', title: '我的私人银行账单 - Chrome', className: 'Chrome_WidgetWin_1', processName: 'chrome.exe' },
  { hwnd: '504', title: '机密合同草稿', className: 'CustomUnknownEmuWnd', processName: 'UnknownEmu.exe', childClass: 'RenderSurface' },
]);
assert.equal(diag.candidates.length, 2, '雷电与蓝叠应进入模拟器诊断候选列表');
assert.equal(diag.candidates[0].proc, 'dnplayer.exe');
assert.equal(diag.candidates[0].childCls, 'TheRender');
assert.equal(diag.candidates[0].auto, false);
assert.equal(diag.candidates[1].proc, 'HD-Player.exe');
assert.equal(diag.unmatched.length, 1, '未知非浏览器窗口应进入脱敏 unmatched 摘要');
assert.equal(diag.unmatched[0].proc, 'UnknownEmu.exe');
assert.equal(diag.unmatched[0].childCls, 'RenderSurface');
assert.equal('title' in diag.unmatched[0], false, 'unmatched 摘要严禁记录无关窗口标题以防隐私泄露');
assert.ok(!JSON.stringify(diag).includes('私人银行账单'), '浏览器标题不得出现在窗口诊断日志中');
assert.ok(!JSON.stringify(diag).includes('机密合同草稿'), '未知窗口标题不得出现在 unmatched 诊断日志中');

console.log('PASS game window auto-discovery filters, priority ranking & privacy-safe emulator diagnostics');
