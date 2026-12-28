/**
 * REQ-023 Phase A 插件化框架底座全链路自动化单测：
 * 1. 目录扫描、零插件零开销与 registry.json 持久化 / 损坏兜底
 * 2. plugin.json schema 严格校验、未来扩展 kind 兼容跳过与权限白名单
 * 3. 安全边界：路径穿越、NTFS Junction 符号链接拦截、非法 CSS / 外链 / 转义注入、协议越界与 Range 206
 * 4. Mock 主题包加载、CSS Token 净化与 url() 重写、热切换、失效自动回退默认主题
 * 5. Mock 语音包加载、AppEventTracker 状态跃迁提取、PluginAudioBus 轮播 / 冷却节流 / 优先级抢占 / 静音与试听
 * 6. 本地文件夹与 ZIP 压缩包安全导入（含单顶层目录自动剥离、重名冲突保护、回滚与 zip-slip 拦截）
 * 7. 渲染层 theme-runtime 热切换与失败自动回退 + OverlayController 跨窗口主题同步
 *
 * 运行：node scripts/test-plugins.mjs
 */
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const { getPluginsDir, resolveAppPaths } = require(path.join(root, 'dist/main/paths.js'));
const {
  AppEventTracker,
  PluginManager,
  checkAppVersionCompat,
  parsePluginAssetUrl,
  resolvePluginProtocolRequest,
  sanitizeThemeCss,
  validatePluginDirectory,
} = require(path.join(root, 'dist/main/plugins/index.js'));
const { OverlayController } = require(path.join(root, 'dist/main/overlay-window.js'));
const { loadChessData } = require(path.join(root, 'dist/engine/chess.js'));
const { writeZipFile } = require(path.join(root, 'scripts/build-patch.js'));

const themeRuntime = await import('../ui/shared/theme-runtime.ts');
const audioBusMod = await import('../ui/shared/audio-bus.ts');

let passed = 0;
function test(name, fn) {
  fn();
  passed += 1;
  console.log(`  [PASS] ${name}`);
}
async function testAsync(name, fn) {
  await fn();
  passed += 1;
  console.log(`  [PASS] ${name}`);
}

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function writeFiles(baseDir, map) {
  for (const [rel, content] of Object.entries(map)) {
    const dest = path.join(baseDir, rel);
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    if (Buffer.isBuffer(content)) fs.writeFileSync(dest, content);
    else fs.writeFileSync(dest, content, 'utf8');
  }
}

function createMockThemeFiles(id = 'theme-rhodes-gold', overrides = {}) {
  return {
    'plugin.json': JSON.stringify(
      {
        id,
        name: '罗德岛黑金主题',
        version: '1.0.0',
        apiVersion: 1,
        kind: 'theme',
        author: 'Rhodes Studio',
        description: '测试黑金主题包',
        compat: { appVersion: '>=0.3.0', gameVersions: ['*'] },
        entry: 'tokens.css',
        permissions: ['ui:tokens'],
        ...overrides.manifest,
      },
      null,
      2,
    ),
    'tokens.css':
      overrides.css ??
      `/* 黑金配色 */
:root {
  --ak-bg: #120f0a;
  --ak-surface: #1b160e;
  --ak-accent: #fbbf24;
  --ak-bg-image: url("assets/bg.webp");
}
.career {
  --accent: #f59e0b;
}
.ov-tactical {
  --ak-tactical-bg-rgb: 20, 16, 10;
}
`,
    'assets/bg.webp': overrides.bg ?? Buffer.from('RIFF\x12\x00\x00\x00WEBPVP8 mock'),
  };
}

function createMockVoiceFiles(id = 'voice-amiya-cn', overrides = {}) {
  return {
    'plugin.json': JSON.stringify(
      {
        id,
        name: '阿米娅战术播报',
        version: '1.2.0',
        apiVersion: 1,
        kind: 'voice',
        author: 'Rhodes Audio',
        description: '测试语音包',
        compat: { appVersion: '>=0.3.0' },
        entry: 'triggers.json',
        permissions: ['audio:events'],
        ...overrides.manifest,
      },
      null,
      2,
    ),
    'triggers.json':
      overrides.triggers ??
      JSON.stringify(
        {
          volumeScale: 1.0,
          defaultCooldownMs: 2000,
          triggers: [
            {
              event: 'round:prep_start',
              clips: ['audio/prep1.ogg', 'audio/prep2.ogg'],
              mode: 'sequential',
              priority: 40,
              cooldownMs: 3000,
              volume: 0.9,
            },
            {
              event: 'sim:leak_warning',
              clips: ['audio/leak.wav'],
              mode: 'random',
              priority: 80,
              cooldownMs: 5000,
              volume: 1.0,
              when: { minLeaks: 1 },
            },
            {
              event: 'boss:incoming',
              clips: ['audio/boss.mp3'],
              priority: 95,
              cooldownMs: 1000,
            },
            {
              event: 'round:battle_end',
              clips: ['audio/win.ogg'],
              priority: 50,
              cooldownMs: 1000,
              when: { win: true },
            },
            {
              event: 'bond:tier_up',
              clips: ['audio/bond.ogg'],
              priority: 60,
              cooldownMs: 1000,
              when: { minTier: 2 },
            },
          ],
        },
        null,
        2,
      ),
    'audio/prep1.ogg': Buffer.from('OggS-mock-prep-1'),
    'audio/prep2.ogg': Buffer.from('OggS-mock-prep-2'),
    'audio/leak.wav': Buffer.from('RIFF-mock-leak-wav'),
    'audio/boss.mp3': Buffer.from('ID3-mock-boss-mp3'),
    'audio/win.ogg': Buffer.from('OggS-mock-win'),
    'audio/bond.ogg': Buffer.from('OggS-mock-bond'),
  };
}

function readStreamAll(stream) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    stream.on('data', (c) => chunks.push(c));
    stream.on('end', () => resolve(Buffer.concat(chunks)));
    stream.on('error', reject);
  });
}

console.log('=== REQ-023 Phase A Plugin Framework Tests ===');

test('paths: pluginsDir 位于 userData 并与 resources/app-manifest.json 彻底解耦', () => {
  const packaged = resolveAppPaths({
    isPackaged: true,
    appRoot: 'C:/Apps/ak/resources/app',
    resourcesPath: 'C:/Apps/ak/resources',
    userDataDir: 'C:/Users/doc/AppData/Roaming/arknights-live',
    env: {},
    existsSync: () => false,
  });
  assert.equal(packaged.pluginsDir, path.resolve('C:/Users/doc/AppData/Roaming/arknights-live/plugins'));
  assert.equal(packaged.pluginsDir.startsWith(packaged.runtimeRoot), false, '插件目录绝不能落在 resources 下');
  assert.equal(
    getPluginsDir('C:/Users/doc/AppData/Roaming/arknights-live', { AK_PLUGINS_DIR: 'D:/MyPlugins' }),
    path.resolve('D:/MyPlugins'),
  );
  assert.equal(
    getPluginsDir('C:/Users/doc/AppData/Roaming/arknights-live', { AK_DATA_DIR: 'E:/AkData' }),
    packaged.pluginsDir,
  );
});

test('PluginManager: 零插件启动不建冗余文件且保持零开销空状态', () => {
  const base = makeTempDir('ak-plg-empty-');
  const pluginsDir = path.join(base, 'plugins');
  try {
    const mgr = new PluginManager({ pluginsDir, currentAppVersion: '0.3.2' });
    assert.equal(fs.existsSync(pluginsDir), false, '零插件初始化不应主动创建空目录');
    assert.equal(mgr.hasActiveTheme(), false);
    assert.equal(mgr.hasActiveVoicePack(), false);
    const snap = mgr.getSnapshot();
    assert.deepEqual(snap.plugins, []);
    assert.equal(snap.activeTheme, null);
    assert.equal(snap.activeVoice, null);
    assert.equal(snap.fallbackNotice, null);
  } finally {
    fs.rmSync(base, { recursive: true, force: true });
  }
});

test('Mock 主题包加载、CSS Token 净化、热切换、持久化与失效自动回退', () => {
  const base = makeTempDir('ak-plg-theme-');
  const pluginsDir = path.join(base, 'plugins');
  try {
    writeFiles(path.join(pluginsDir, 'theme-rhodes-gold'), createMockThemeFiles('theme-rhodes-gold'));
    const pushed = [];
    const mgr = new PluginManager({
      pluginsDir,
      currentAppVersion: '0.3.2',
      onChange: (snap) => pushed.push(snap),
    });

    const snap0 = mgr.getSnapshot();
    assert.equal(snap0.plugins.length, 1);
    assert.equal(snap0.plugins[0].status, 'ready');
    assert.equal(snap0.plugins[0].stats.tokenCount, 6);
    assert.equal(snap0.activeTheme, null);

    // 启用主题
    const enableRes = mgr.setActiveTheme('theme-rhodes-gold');
    assert.equal(enableRes.ok, true);
    assert.equal(mgr.hasActiveTheme(), true);
    assert.equal(enableRes.snapshot.activeTheme.pluginId, 'theme-rhodes-gold');
    assert.match(
      enableRes.snapshot.activeTheme.css,
      /url\("ak-plugin:\/\/theme-rhodes-gold\/assets\/bg\.webp\?v=[0-9a-f]{8}"\)/,
    );
    const oldBgUrlMatch = enableRes.snapshot.activeTheme.css.match(/ak-plugin:\/\/[^"]+/);
    assert.ok(oldBgUrlMatch);
    assert.ok(pushed.length >= 1);

    // 第2轮审校回归 P1-4：覆盖图片素材后哈希 ?v=<hex> 自动变化，击穿 Blink MemoryCache
    fs.writeFileSync(path.join(pluginsDir, 'theme-rhodes-gold', 'assets', 'bg.webp'), Buffer.from('RIFF-updated-bg-v2'));
    const reloadedAfterImg = mgr.reload();
    const newBgUrlMatch = reloadedAfterImg.activeTheme.css.match(/ak-plugin:\/\/[^"]+/);
    assert.ok(newBgUrlMatch);
    assert.notEqual(newBgUrlMatch[0], oldBgUrlMatch[0], '替换图片后 ?v= 内容哈希必须变化以触发热刷新');
    assert.notEqual(reloadedAfterImg.activeTheme.revision, enableRes.snapshot.activeTheme.revision);

    // 第2轮审校回归 P1-1：独立 themeRevision / voiceRevision，调节音量不改变主题/语音版本，切主题不打断语音版本
    writeFiles(path.join(pluginsDir, 'voice-independent'), createMockVoiceFiles('voice-independent'));
    mgr.reload();
    assert.equal(mgr.setActiveVoice('voice-independent').ok, true);
    const revBeforeThemeToggle = mgr.getSnapshot().activeVoice.revision;
    const themeRevBeforeAudio = mgr.getSnapshot().activeTheme.revision;
    mgr.setAudioSettings({ volume: 0.65 }, { deferSave: true });
    assert.equal(mgr.getSnapshot().activeTheme.revision, themeRevBeforeAudio, '调音量不得递增 themeRevision');
    assert.equal(mgr.getSnapshot().activeVoice.revision, revBeforeThemeToggle, '调音量不得递增 voiceRevision');
    mgr.flushRegistrySave();
    mgr.setActiveTheme(null);
    assert.equal(mgr.getSnapshot().activeVoice.revision, revBeforeThemeToggle, '切主题不得递增 voiceRevision');
    mgr.setActiveTheme('theme-rhodes-gold');
    assert.equal(mgr.getSnapshot().activeVoice.revision, revBeforeThemeToggle, '重开主题不得递增 voiceRevision');

    // 持久化校验：重启新实例后自动恢复启用状态
    const mgr2 = new PluginManager({ pluginsDir, currentAppVersion: '0.3.2' });
    assert.equal(mgr2.getSnapshot().activeThemeId, 'theme-rhodes-gold');
    assert.equal(mgr2.hasActiveTheme(), true);

    // 模拟磁盘上的已启用主题被改坏 -> reload 自动回退默认主题并产出 fallbackNotice
    fs.writeFileSync(
      path.join(pluginsDir, 'theme-rhodes-gold', 'tokens.css'),
      '@import url("https://evil.example/a.css"); :root { --ak-bg: #000; }',
      'utf8',
    );
    const snapAfterBreak = mgr2.reload();
    assert.equal(snapAfterBreak.activeThemeId, null);
    assert.equal(snapAfterBreak.activeTheme, null);
    assert.ok(snapAfterBreak.fallbackNotice && snapAfterBreak.fallbackNotice.includes('已自动回退默认主题'));
    assert.equal(snapAfterBreak.plugins[0].status, 'error');

    // registry.json 已被更新为 null，避免反复报错
    const savedReg = JSON.parse(fs.readFileSync(path.join(pluginsDir, 'registry.json'), 'utf8'));
    assert.equal(savedReg.activeThemeId, null);
  } finally {
    fs.rmSync(base, { recursive: true, force: true });
  }
});

test('安全边界与错误隔离：坏 JSON、路径穿越、非法 CSS 注入、越权、符号链接与未来 kind', () => {
  const base = makeTempDir('ak-plg-sec-');
  const pluginsDir = path.join(base, 'plugins');
  try {
    // 1. 合法主题包（应不受同级坏插件影响）
    writeFiles(path.join(pluginsDir, 'theme-good'), createMockThemeFiles('theme-good'));
    // 2. 损坏 JSON
    writeFiles(path.join(pluginsDir, 'broken-json'), { 'plugin.json': '{ invalid json' });
    // 3. 目录名与 id 不一致
    writeFiles(path.join(pluginsDir, 'wrong-folder'), createMockThemeFiles('theme-other-id'));
    // 4. 越权权限声明
    writeFiles(
      path.join(pluginsDir, 'theme-bad-perm'),
      createMockThemeFiles('theme-bad-perm', { manifest: { permissions: ['ui:tokens', 'input:click'] } }),
    );
    // 5. entry 路径穿越
    writeFiles(
      path.join(pluginsDir, 'theme-traversal'),
      createMockThemeFiles('theme-traversal', { manifest: { entry: '../secret.css' } }),
    );
    // 6. 未来扩展点 kind（overlay-widget / sim-backend） -> 应识别为 unsupported 而非 error
    writeFiles(path.join(pluginsDir, 'widget-future'), {
      'plugin.json': JSON.stringify({
        id: 'widget-future',
        name: '未来挂件',
        version: '0.1.0',
        apiVersion: 1,
        kind: 'overlay-widget',
        entry: 'widget.json',
        permissions: ['ui:overlay-readonly'],
      }),
    });
    // 7. 版本不兼容 -> unsupported
    writeFiles(
      path.join(pluginsDir, 'theme-future-ver'),
      createMockThemeFiles('theme-future-ver', { manifest: { compat: { appVersion: '>=9.0.0' } } }),
    );
    // 8. 恶意语音包音频路径穿越
    writeFiles(
      path.join(pluginsDir, 'voice-traversal'),
      createMockVoiceFiles('voice-traversal', {
        triggers: JSON.stringify({
          triggers: [{ event: 'match:start', clips: ['../../windows/win.ini'] }],
        }),
      }),
    );

    // 9. NTFS Junction 逃逸检测（在 Windows 无需管理员即可创建目录联接）
    const outsideSecret = path.join(base, 'outside-secret');
    writeFiles(outsideSecret, { 'leak.webp': Buffer.from('secret-image') });
    const symlinkPlugin = path.join(pluginsDir, 'theme-junction');
    writeFiles(symlinkPlugin, {
      'plugin.json': JSON.stringify({
        id: 'theme-junction',
        name: '联接穿越测试',
        version: '1.0.0',
        apiVersion: 1,
        kind: 'theme',
        entry: 'tokens.css',
        permissions: ['ui:tokens'],
      }),
      'tokens.css': ':root { --ak-bg-image: url("assets/leak.webp"); }',
    });
    let junctionCreated = false;
    try {
      fs.symlinkSync(outsideSecret, path.join(symlinkPlugin, 'assets'), process.platform === 'win32' ? 'junction' : 'dir');
      junctionCreated = true;
    } catch {
      // 某些受限环境无法创建 symlink 时跳过该子断言
    }

    const mgr = new PluginManager({ pluginsDir, currentAppVersion: '0.3.2' });
    const byDir = new Map(mgr.getSnapshot().plugins.map((p) => [p.dirName, p]));

    assert.equal(byDir.get('theme-good')?.status, 'ready');
    assert.equal(byDir.get('broken-json')?.status, 'error');
    assert.equal(byDir.get('wrong-folder')?.status, 'error');
    assert.equal(byDir.get('theme-bad-perm')?.status, 'error');
    assert.equal(byDir.get('theme-traversal')?.status, 'error');
    assert.equal(byDir.get('voice-traversal')?.status, 'error');
    assert.equal(byDir.get('widget-future')?.status, 'unsupported');
    assert.equal(byDir.get('theme-future-ver')?.status, 'unsupported');
    if (junctionCreated) {
      assert.equal(byDir.get('theme-junction')?.status, 'error', '必须拦截目录联接/符号链接');
    }

    // 坏插件存在时仍可正常启用合法主题
    assert.equal(mgr.setActiveTheme('theme-good').ok, true);
    assert.equal(mgr.setActiveTheme('broken-json').ok, false);
    assert.equal(mgr.setActiveTheme('widget-future').ok, false);

    // 针对 CSS 净化器的攻击向量逐一验证（全部 fail-closed）
    const goodDir = path.join(pluginsDir, 'theme-good');
    const evilSamples = [
      '@import "https://evil.test/x.css"; :root { --ak-bg: #000; }',
      'body { display: none; }',
      ':root { display: none; }',
      ':root { --ak-bg: url("https://evil.test/bg.png"); }',
      ':root { --ak-bg: url("javascript:alert(1)"); }',
      ':root { --ak-bg: url("data:image/png;base64,AAAA"); }',
      ':root { --ak-bg: expression(alert(1)); }',
      ':root { --ak-bg: \\75rl(https://evil.test/a.png); }',
      ':root { --ak-bg: "</style><script>alert(1)</script>"; }',
      ':root { --ak-bg: url("ak-plugin://other-plugin/assets/bg.webp"); }',
      ':root { --ak-bg: url("../broken-json/plugin.json"); }',
      '/* unclosed comment :root { --ak-bg: #111; }',
      'input[value^="a"] { --ak-bg: #111; }',
      // 第1轮审校回归：P0-1 \f 换页符断串突破、P0-2 image-set 裸串绕过、任意外链协议、分号注入
      ':root { --ak-x: "\x0c; display: none !important; --ak-y: "; }',
      ':root { --ak-bg-image: image-set("/C:/Users/demo/secret.png" 1x); }',
      ':root { --ak-bg-image: -webkit-image-set("../../../app.asar/secret.png" 1x); }',
      ':root { --ak-bg-image: url("blob:null/1234"); }',
      ':root { --ak-x: "a; display: none"; }',
    ];
    for (const css of evilSamples) {
      const res = sanitizeThemeCss(css, 'theme-good', goodDir);
      assert.equal(res.ok, false, `必须拦截恶意 CSS: ${css}`);
    }

    // 第1轮审校回归 P1-6：合法多行 linear-gradient、引号内 /* */、文件名含括号的 url() 应正常通过并编码括号
    writeFiles(goodDir, { 'assets/bg (dark).webp': Buffer.from('RIFF\x12\x00\x00\x00WEBPVP8 dark') });
    const legCss = `:root {
      --ak-grad: linear-gradient(
        180deg,
        rgba(12, 16, 22, 0.9),
        rgba(20, 24, 30, 0.8)
      );
      --ak-bg-image: url("assets/bg (dark).webp");
    }`;
    const legRes = sanitizeThemeCss(legCss, 'theme-good', goodDir);
    assert.equal(legRes.ok, true, legRes.errors.join('; '));
    assert.ok(legRes.css.includes('assets/bg%20%28dark%29.webp'));

    // 第1轮审校回归 P1-7：Windows 保留名与纯数字/十六进制 IPv4 形态 ID 必须拒绝
    for (const badId of ['con', 'nul', 'com1', 'lpt9', '12345', '0x10']) {
      const badDir = path.join(pluginsDir, badId);
      const v = validatePluginDirectory(goodDir, { currentAppVersion: '0.3.2', requireDirNameMatchId: false });
      assert.equal(v.record.status, 'ready');
      assert.equal(parsePluginAssetUrl(`ak-plugin://${badId}/assets/bg.webp`), null, `必须拒绝保留/数字 ID: ${badId}`);
      void badDir;
    }

    // 第1轮审校回归 P1-9：尝试启用已被改坏的主题 B 时，不得误关当前健康的主题 A
    writeFiles(path.join(pluginsDir, 'theme-b'), createMockThemeFiles('theme-b'));
    mgr.reload();
    assert.equal(mgr.setActiveTheme('theme-good').ok, true);
    fs.writeFileSync(path.join(pluginsDir, 'theme-b', 'tokens.css'), 'body { display: none; }', 'utf8');
    const badSwitch = mgr.setActiveTheme('theme-b');
    assert.equal(badSwitch.ok, false);
    assert.equal(badSwitch.snapshot.activeThemeId, 'theme-good', '启用坏插件 B 失败时必须保留原健康主题 A');

    // compat.appVersion 语义测试
    assert.equal(checkAppVersionCompat('>=0.3.0 <1.0.0', '0.3.2').ok, true);
    assert.equal(checkAppVersionCompat('^0.3.0', '0.3.9').ok, true);
    assert.equal(checkAppVersionCompat('^0.3.0', '0.4.0').ok, false);
    assert.equal(checkAppVersionCompat('>=0.4.0', '0.3.2').ok, false);
  } finally {
    fs.rmSync(base, { recursive: true, force: true });
  }
});

await testAsync('ak-plugin:// 协议处理器：白名单 MIME、Range 206 与非法路径拦截', async () => {
  const base = makeTempDir('ak-plg-proto-');
  const pluginsDir = path.join(base, 'plugins');
  try {
    writeFiles(path.join(pluginsDir, 'voice-amiya-cn'), createMockVoiceFiles('voice-amiya-cn'));
    writeFiles(path.join(pluginsDir, 'voice-amiya-cn'), {
      'audio/evil.svg': '<svg><script/></svg>',
      'audio/cross-kind.png': Buffer.from('PNG-data'),
    });
    const mgr = new PluginManager({ pluginsDir, currentAppVersion: '0.3.2' });

    // 未启用插件默认不可经 ak-plugin:// 访问（最小权限原则）
    assert.equal(resolvePluginProtocolRequest('ak-plugin://voice-amiya-cn/audio/prep1.ogg', mgr).status, 404);
    assert.equal(mgr.setActiveVoice('voice-amiya-cn').ok, true);

    // 语音包不得跨类型对外提供图片文件（仅放行音频 MIME）
    assert.equal(resolvePluginProtocolRequest('ak-plugin://voice-amiya-cn/audio/cross-kind.png', mgr).status, 403);

    // 正常 200 GET
    const res200 = resolvePluginProtocolRequest('ak-plugin://voice-amiya-cn/audio/prep1.ogg', mgr);
    assert.equal(res200.status, 200);
    assert.equal(res200.headers['Content-Type'], 'audio/ogg');
    assert.equal(res200.headers['Accept-Ranges'], 'bytes');
    assert.equal(res200.headers['X-Content-Type-Options'], 'nosniff');
    const fullBuf = await readStreamAll(res200.body);
    assert.equal(fullBuf.toString('utf8'), 'OggS-mock-prep-1');

    // 正常 206 Range
    const res206 = resolvePluginProtocolRequest('ak-plugin://voice-amiya-cn/audio/prep1.ogg', mgr, {
      rangeHeader: 'bytes=0-3',
    });
    assert.equal(res206.status, 206);
    assert.equal(res206.headers['Content-Range'], `bytes 0-3/${fullBuf.length}`);
    assert.equal((await readStreamAll(res206.body)).toString('utf8'), 'OggS');

    // 416 超范围 Range
    const res416 = resolvePluginProtocolRequest('ak-plugin://voice-amiya-cn/audio/prep1.ogg', mgr, {
      rangeHeader: 'bytes=999-1000',
    });
    assert.equal(res416.status, 416);

    // 禁止读取非白名单扩展名（.json / .svg）
    assert.equal(resolvePluginProtocolRequest('ak-plugin://voice-amiya-cn/plugin.json', mgr).status, 403);
    assert.equal(resolvePluginProtocolRequest('ak-plugin://voice-amiya-cn/audio/evil.svg', mgr).status, 403);

    // 禁止路径穿越 / 双重编码 / 非法 query / 未知插件 / 非 GET；仅放行 ?v=<hex> 版本参数
    assert.equal(parsePluginAssetUrl('ak-plugin://voice-amiya-cn/%2e%2e/registry.json'), null);
    assert.equal(parsePluginAssetUrl('ak-plugin://voice-amiya-cn/audio/prep1.ogg?foo=1'), null);
    assert.deepEqual(parsePluginAssetUrl('ak-plugin://voice-amiya-cn/audio/prep1.ogg?v=a1b2c3d4'), {
      pluginId: 'voice-amiya-cn',
      relPath: 'audio/prep1.ogg',
    });
    assert.equal(resolvePluginProtocolRequest('ak-plugin://voice-amiya-cn/%2e%2e/registry.json', mgr).status, 400);
    assert.equal(resolvePluginProtocolRequest('ak-plugin://not-installed/audio/prep1.ogg', mgr).status, 404);
    assert.equal(
      resolvePluginProtocolRequest('ak-plugin://voice-amiya-cn/audio/prep1.ogg', mgr, { method: 'POST' }).status,
      405,
    );
  } finally {
    fs.rmSync(base, { recursive: true, force: true });
  }
});

test('AppEventTracker + PluginAudioBus：事件提取、条件过滤、轮播、冷却节流、抢占与静音', () => {
  const base = makeTempDir('ak-plg-voice-');
  const pluginsDir = path.join(base, 'plugins');
  try {
    writeFiles(path.join(pluginsDir, 'voice-amiya-cn'), createMockVoiceFiles('voice-amiya-cn'));
    const mgr = new PluginManager({ pluginsDir, currentAppVersion: '0.3.2' });
    const res = mgr.setActiveVoice('voice-amiya-cn');
    assert.equal(res.ok, true);
    const activeVoice = res.snapshot.activeVoice;
    assert.ok(activeVoice);
    assert.equal(activeVoice.sampleClipUrl, 'ak-plugin://voice-amiya-cn/audio/prep1.ogg');

    // 1. 状态跃迁事件提取器测试
    const tracker = new AppEventTracker();
    const baseState = {
      gameVersion: 'V3_1_1',
      modeId: 'mode_single_15',
      mapId: 'map_1',
      boss: null,
      damage: [],
      round: 0,
      phase: 'idle',
      gold: 0,
      term: 1,
      price: 2,
      hp: 10,
      maxHp: 10,
      shop: [],
      shopSlots: 5,
      note: '',
      options: null,
      picked: null,
      decision: null,
      board: [],
      bench: [],
      beq: [],
      players: [],
      battle: null,
      assistance: null,
      assistances: [],
      syncedAt: null,
      mySeat: 1,
      viewingSeat: null,
      prepReady: false,
      layoutPending: false,
      command: null,
      commandChoices: null,
      wave: null,
      wavePlan: [],
      plannedBosses: { normal: { name: '腐败骑士' }, hidden: { name: '渎罪奇美拉' } },
      bounty: null,
      extraEnemies: [],
      enemyPool: null,
      covenants: [],
      covenantAttribution: null,
      predictedLayers: null,
      banPool: null,
    };

    assert.deepEqual(tracker.onViewState(baseState, 1000), []);
    // 第2轮审校回归 P0-2：赛前选人 prematch（round=0）不触发 match:start，避免选人+开局重复触发
    assert.deepEqual(tracker.onViewState({ ...baseState, round: 0, phase: 'prematch' }, 1500), []);
    const ev1 = tracker.onViewState({ ...baseState, round: 1, phase: 'prep' }, 2000);
    assert.deepEqual(
      ev1.map((e) => e.type),
      ['match:start', 'round:prep_start'],
    );

    // 第2轮审校回归 P0-2：idle 后直接中途切入 R8 必须自动 prime 不刷历史事件
    const midJoinTracker = new AppEventTracker();
    assert.deepEqual(midJoinTracker.onViewState(baseState, 1000), []);
    assert.deepEqual(
      midJoinTracker.onViewState(
        {
          ...baseState,
          round: 8,
          phase: 'prep',
          covenants: [{ id: 'kazimierz', name: '卡西米尔', tiers: [3, 6], tier: 2, count: 6, stack: true, stackCount: 0, source: 'server', syncedAt: 1, active: true, units: [] }],
        },
        2000,
      ),
      [],
      'idle 后中途切入 R8 不得喷发历史事件',
    );

    // 盟约升阶（仅本机视角触发，观战队友不触发）
    const evTeammate = tracker.onViewState(
      {
        ...baseState,
        round: 1,
        phase: 'prep',
        viewingSeat: 2,
        covenants: [{ id: 'kazimierz', name: '卡西米尔', tiers: [3, 6], tier: 2, count: 6, stack: true, stackCount: 0, source: 'server', syncedAt: 1, active: true, units: [] }],
      },
      2500,
    );
    assert.deepEqual(evTeammate, [], '观战队友不应触发本机盟约升阶事件');

    const evBond = tracker.onViewState(
      {
        ...baseState,
        round: 1,
        phase: 'prep',
        viewingSeat: null,
        covenants: [{ id: 'kazimierz', name: '卡西米尔', tiers: [3, 6], tier: 2, count: 6, stack: true, stackCount: 0, source: 'server', syncedAt: 1, active: true, units: [] }],
      },
      3000,
    );
    assert.deepEqual(evBond.map((e) => e.type), ['bond:tier_up']);
    assert.equal(evBond[0].tier, 2);

    // 第2轮审校回归 P1-5：休整期临时撤下又放回同档盟约不重复播报 bond:tier_up
    assert.deepEqual(
      tracker.onViewState(
        {
          ...baseState,
          round: 1,
          phase: 'prep',
          covenants: [{ id: 'kazimierz', name: '卡西米尔', tiers: [3, 6], tier: 1, count: 3, stack: true, stackCount: 0, source: 'server', syncedAt: 2, active: true, units: [] }],
        },
        3020,
      ),
      [],
    );
    assert.deepEqual(
      tracker.onViewState(
        {
          ...baseState,
          round: 1,
          phase: 'prep',
          covenants: [{ id: 'kazimierz', name: '卡西米尔', tiers: [3, 6], tier: 2, count: 6, stack: true, stackCount: 0, source: 'server', syncedAt: 3, active: true, units: [] }],
        },
        3040,
      ),
      [],
      '同局重复达到已触发过的档位不得刷屏',
    );

    // Sim 漏怪预警（仅休整期自身非未来波次非 stale 且无 actualBattle 时触发，且同回合不重复刷屏）
    const simLeak = {
      available: true,
      enabled: true,
      seeds: 10,
      status: 'ready',
      reason: '',
      round: 1,
      currentRound: 1,
      isFutureWave: false,
      seat: 1,
      isSelf: true,
      stale: false,
      error: '',
      result: { round: 1, meanLeaks: 1.4, actualBattle: null },
    };
    assert.deepEqual(tracker.onSimState(simLeak, 3100).map((e) => e.type), ['sim:leak_warning']);
    assert.deepEqual(tracker.onSimState(simLeak, 3200), [], '相同漏怪值不应重复播报');
    assert.deepEqual(tracker.onSimState({ ...simLeak, isSelf: false }, 3300), [], '队友推演不应触发本机预警');
    assert.deepEqual(tracker.onSimState({ ...simLeak, result: { round: 1, meanLeaks: 2.2, actualBattle: { kills: 5, leaks: 0, loss: 0 } } }, 3350), [], '战后带 actualBattle 不得再报战前预警');
    assert.deepEqual(tracker.onSimState({ ...simLeak, result: { round: 1, meanLeaks: 2.2, actualBattle: null } }, 3400).map((e) => e.type), ['sim:leak_warning']);

    // 开战 -> 结算 -> R14 Boss -> R14 团灭判定 win:false + 无 idle 连续下一局重置
    assert.deepEqual(tracker.onViewState({ ...baseState, round: 1, phase: 'battle' }, 4000).map((e) => e.type), ['round:battle_start']);
    assert.deepEqual(tracker.onSimState({ ...simLeak, result: { round: 1, meanLeaks: 5.0, actualBattle: null } }, 4100), [], '开战阶段不得触发战前漏怪预警');
    const evEnd = tracker.onViewState({ ...baseState, round: 1, phase: 'waiting', battle: { kills: 10, leaks: 0, loss: 0 } }, 5000);
    assert.deepEqual(evEnd.map((e) => e.type), ['round:battle_end']);
    assert.equal(evEnd[0].win, true);

    const evBoss = tracker.onViewState({ ...baseState, round: 14, phase: 'prep' }, 6000);
    assert.deepEqual(evBoss.map((e) => e.type), ['boss:incoming', 'round:prep_start']);
    assert.equal(evBoss[0].bossName, '腐败骑士');

    // 第2轮审校回归 P0-2：R14 Boss 团灭（个人 hp=27 仍 > 0，但 boss.hp > 0 且非隐秘）必须判 win: false
    const evBossLoss = tracker.onViewState(
      { ...baseState, round: 14, phase: 'result', hp: 27, boss: { round: 14, name: '腐败骑士', hp: 50000, maxHp: 300000, teamHp: 0, hidden: false } },
      7000,
    );
    assert.deepEqual(evBossLoss.map((e) => e.type), ['match:end']);
    assert.equal(evBossLoss[0].win, false);

    // 第2轮审校回归 P1-5：不经 idle 直接切到下一局 R1，应完整重置并重新触发 match:start + bond:tier_up
    const evNextMatch = tracker.onViewState({ ...baseState, round: 1, phase: 'prep' }, 7500);
    assert.deepEqual(evNextMatch.map((e) => e.type), ['match:start', 'round:prep_start']);

    // 预留倒计时去重
    assert.equal(tracker.emitPrepCountdown(5, 9.2, 8000).length, 1);
    assert.equal(tracker.emitPrepCountdown(5, 9.1, 8100).length, 0);

    // 中途 prime 不回放历史事件
    const midTracker = new AppEventTracker();
    midTracker.prime({ ...baseState, round: 8, phase: 'prep' });
    assert.deepEqual(midTracker.onViewState({ ...baseState, round: 8, phase: 'prep' }, 9000), []);

    // 2. PluginAudioBus 播放/冷却/轮播/抢占/静音测试
    let clock = 10000;
    const played = [];
    const players = [];
    const bus = new audioBusMod.PluginAudioBus({
      now: () => clock,
      createPlayer: (url) => {
        const p = {
          url,
          volume: 1,
          paused: false,
          onended: null,
          onerror: null,
          play() {
            played.push({ url, volume: p.volume, at: clock });
            return Promise.resolve();
          },
          pause() {
            p.paused = true;
          },
        };
        players.push(p);
        return p;
      },
    });

    // 零语音包时零 Audio 对象创建
    assert.equal(bus.dispatch({ type: 'round:prep_start', timestamp: clock }).reason, 'no-voice-pack');
    assert.equal(players.length, 0);

    // 启用语音包
    bus.configure(activeVoice, { muted: false, volume: 0.5 });

    // 顺序轮播 + 冷却节流
    const d1 = bus.dispatch({ type: 'round:prep_start', timestamp: clock, round: 1 });
    assert.equal(d1.queued, true);
    assert.equal(d1.clipUrl, 'ak-plugin://voice-amiya-cn/audio/prep1.ogg');
    assert.equal(played.length, 1);
    assert.ok(Math.abs(played[0].volume - 0.45) < 1e-6);

    // 第2轮审校回归 P1-2：播放中途调大主音量时必须保留该规则的 ruleVolume (0.9)，不能直接覆盖成裸主音量
    bus.configure(activeVoice, { muted: false, volume: 0.8 });
    assert.ok(Math.abs(players[0].volume - 0.72) < 1e-6, `期望 0.8 * 0.9 = 0.72，实际 ${players[0].volume}`);
    bus.configure(activeVoice, { muted: false, volume: 0.5 });

    // 冷却期内再次触发被拦截
    clock += 1000;
    const dCool = bus.dispatch({ type: 'round:prep_start', timestamp: clock, round: 2 });
    assert.equal(dCool.queued, false);
    assert.equal(dCool.reason, 'cooldown');

    // 高优先级 Boss 事件（priority 95 vs 当前 40）应打断当前播放
    const dBoss = bus.dispatch({ type: 'boss:incoming', timestamp: clock, round: 14 });
    assert.equal(dBoss.queued, true);
    assert.equal(players[0].paused, true, '低优先级播放应被高优先级打断');
    assert.equal(played.at(-1).url, 'ak-plugin://voice-amiya-cn/audio/boss.mp3');

    // 播完后推进时钟超过 3000ms，顺序轮播应切到 prep2.ogg
    players.at(-1).onended();
    clock += 4000;
    const d2 = bus.dispatch({ type: 'round:prep_start', timestamp: clock, round: 3 });
    assert.equal(d2.queued, true);
    assert.equal(d2.clipUrl, 'ak-plugin://voice-amiya-cn/audio/prep2.ogg');

    // 条件过滤：when.win=true 时输掉不播
    assert.equal(
      bus.dispatch({ type: 'round:battle_end', timestamp: clock, round: 3, leaks: 2, win: false }).reason,
      'no-match',
    );
    // 静音短路且停止当前播放
    bus.configure(activeVoice, { muted: true, volume: 0.5 });
    assert.equal(players.at(-1).paused, true);
    assert.equal(bus.dispatch({ type: 'boss:incoming', timestamp: clock + 5000, round: 15 }).reason, 'muted');

    // 试听无视冷却
    assert.equal(bus.previewClip(activeVoice.sampleClipUrl, activeVoice.volumeScale), true);
    assert.equal(played.at(-1).url, activeVoice.sampleClipUrl);
  } finally {
    fs.rmSync(base, { recursive: true, force: true });
  }
});

test('文件夹与 ZIP 导入：校验、冲突保护、覆盖、单顶层目录剥离与 zip-slip 拦截', () => {
  const base = makeTempDir('ak-plg-import-');
  const pluginsDir = path.join(base, 'plugins');
  try {
    const mgr = new PluginManager({ pluginsDir, currentAppVersion: '0.3.2' });

    // 1. 文件夹导入（源目录名与 id 不同也应按 manifest.id 规范落盘）
    const srcFolder = path.join(base, 'SomeDownloadedTheme');
    writeFiles(srcFolder, createMockThemeFiles('theme-rhodes-gold'));
    const imp1 = mgr.importFromFolder(srcFolder);
    assert.equal(imp1.ok, true);
    assert.equal(imp1.pluginId, 'theme-rhodes-gold');
    assert.equal(fs.existsSync(path.join(pluginsDir, 'theme-rhodes-gold', 'plugin.json')), true);

    // 重名默认返回 conflict 而不覆盖
    const impDup = mgr.importFromFolder(srcFolder);
    assert.equal(impDup.ok, false);
    assert.equal(impDup.conflict?.pluginId, 'theme-rhodes-gold');

    // 显式 overwrite=true 覆盖升级
    writeFiles(srcFolder, createMockThemeFiles('theme-rhodes-gold', { manifest: { version: '2.0.0' } }));
    const impOverwrite = mgr.importFromFolder(srcFolder, { overwrite: true });
    assert.equal(impOverwrite.ok, true);
    assert.equal(
      mgr.getSnapshot().plugins.find((p) => p.id === 'theme-rhodes-gold')?.manifest?.version,
      '2.0.0',
    );

    // 2. ZIP 导入（带单顶层目录 + macOS Finder __MACOSX/.DS_Store 冗余条目自动剥离）
    const voiceFiles = createMockVoiceFiles('voice-zip-demo');
    const zipPath = path.join(base, 'voice-pack.zip');
    writeZipFile(
      zipPath,
      [
        ...Object.entries(voiceFiles).map(([rel, content]) => ({
          zipPath: `wrapped-folder/${rel}`,
          data: Buffer.isBuffer(content) ? content : Buffer.from(content, 'utf8'),
        })),
        { zipPath: '__MACOSX/wrapped-folder/._plugin.json', data: Buffer.from('mac-meta') },
        { zipPath: 'wrapped-folder/.DS_Store', data: Buffer.from('ds-store') },
      ],
    );
    const impZip = mgr.importFromZip(zipPath);
    assert.equal(impZip.ok, true, impZip.error);
    assert.equal(impZip.pluginId, 'voice-zip-demo');
    assert.equal(mgr.setActiveVoice('voice-zip-demo').ok, true);

    // 3. 含路径穿越的恶意 ZIP 必须被拒绝
    const evilZipPath = path.join(base, 'evil.zip');
    writeZipFile(evilZipPath, [{ zipPath: '../pwned.txt', data: Buffer.from('boom') }]);
    const impEvil = mgr.importFromZip(evilZipPath);
    assert.equal(impEvil.ok, false);
    assert.equal(fs.existsSync(path.join(base, 'pwned.txt')), false);
  } finally {
    fs.rmSync(base, { recursive: true, force: true });
  }
});

test('渲染层 theme-runtime 热切换、错误自动回退与 OverlayController 跨窗同步', () => {
  // 构造最小模拟 DOM
  function createFakeDocument(throwOnAppend = false) {
    const byId = new Map();
    const doc = {
      documentElement: {
        dataset: {},
        removeAttribute(name) {
          if (name === 'data-ak-theme') delete this.dataset.akTheme;
        },
      },
      head: {
        appendChild(el) {
          if (throwOnAppend) throw new Error('DOM write blocked');
          byId.set(el.id, el);
          return el;
        },
      },
      getElementById(id) {
        return byId.get(id) ?? null;
      },
      createElement() {
        const el = {
          id: '',
          textContent: '',
          attrs: {},
          setAttribute(k, v) {
            this.attrs[k] = v;
          },
          remove() {
            byId.delete(this.id);
          },
        };
        return el;
      },
    };
    return doc;
  }

  const doc = createFakeDocument();
  // 应用合法主题（含第3轮审校回归：--ak-data / --ui-chrome / --ak-file 等合法自定义属性不得被误杀）
  const r1 = themeRuntime.applyPluginTheme(
    {
      pluginId: 'theme-a',
      name: 'A',
      version: '1.0.0',
      css: ':root {\n  --ak-accent: #ff00aa;\n  --ak-data: #112233;\n  --ui-chrome: #223344;\n  --ak-file: #334455;\n}\n',
      tokenCount: 4,
      warnings: [],
      revision: 1,
    },
    doc,
  );
  assert.equal(r1.ok, true);
  assert.equal(doc.documentElement.dataset.akTheme, 'theme-a');
  assert.ok(doc.getElementById(themeRuntime.PLUGIN_THEME_STYLE_ID)?.textContent.includes('#ff00aa'));

  // 渲染层纵深校验拦截非法 CSS（含贪婪引号跨行绕过与 \f 换页符）并回退清空残留
  const rBad = themeRuntime.applyPluginTheme(
    {
      pluginId: 'theme-bad',
      name: 'Bad',
      version: '1.0.0',
      css: ':root { --a: url("ak-plugin://theme-bad/a) } @import \'https://evil.test/x.css\'; :root { --b: "); }',
      tokenCount: 1,
      warnings: [],
      revision: 2,
    },
    doc,
  );
  assert.equal(rBad.ok, false);
  assert.equal(doc.documentElement.dataset.akTheme, undefined);
  assert.equal(doc.getElementById(themeRuntime.PLUGIN_THEME_STYLE_ID), null);

  const rFormFeed = themeRuntime.applyPluginTheme(
    {
      pluginId: 'theme-ff',
      name: 'FF',
      version: '1.0.0',
      css: ':root { --ak-x: "\x0c; display: none; --ak-y: "; }',
      tokenCount: 1,
      warnings: [],
      revision: 2,
    },
    doc,
  );
  assert.equal(rFormFeed.ok, false);

  // DOM 异常同样安全回退
  const brokenDoc = createFakeDocument(true);
  const rThrow = themeRuntime.applyPluginTheme(
    {
      pluginId: 'theme-a',
      name: 'A',
      version: '1.0.0',
      css: ':root { --ak-accent: #fff; }',
      tokenCount: 1,
      warnings: [],
      revision: 3,
    },
    brokenDoc,
  );
  assert.equal(rThrow.ok, false);

  // OverlayController 跨窗热同步（overlay + rail 窗口均收到缓存与实时推送）
  const sentOverlay = [];
  const sentRail = [];
  let createdIdx = 0;
  const makeMockWin = (sink) => ({
    isDestroyed: () => false,
    isVisible: () => false,
    showInactive() {},
    hide() {},
    destroy() {},
    setMenu() {},
    loadFile() {},
    on() {},
    removeAllListeners() {},
    setBounds() {},
    setAlwaysOnTop() {},
    setIgnoreMouseEvents() {},
    setVisibleOnAllWorkspaces() {},
    setFocusable() {},
    getNativeWindowHandle: () => Buffer.alloc(8),
    webContents: {
      send: (ch, payload) => sink.push({ ch, payload }),
      on() {},
    },
  });
  const tmpPrefs = path.join(makeTempDir('ak-ov-theme-'), 'overlay-prefs.json');
  try {
    const ctrl = new OverlayController({
      createWindow: () => makeMockWin(createdIdx++ === 0 ? sentOverlay : sentRail),
      displays: {
        screenToDipRect: (_w, r) => r,
        getDisplayMatching: () => ({ bounds: { x: 0, y: 0, width: 1920, height: 1080 }, workArea: { x: 0, y: 0, width: 1920, height: 1040 } }),
        getPrimaryDisplay: () => ({ bounds: { x: 0, y: 0, width: 1920, height: 1080 }, workArea: { x: 0, y: 0, width: 1920, height: 1040 } }),
      },
      watch: () => () => {},
      overlayHtml: 'o.html',
      overlayPreload: 'o.js',
      railHtml: 'r.html',
      railPreload: 'r.js',
      preferencesFile: tmpPrefs,
    });
    const theme1 = { pluginId: 'theme-a', name: 'A', version: '1.0.0', css: ':root { --ak-accent: #123456; }', tokenCount: 1, warnings: [], revision: 1 };
    ctrl.updatePluginTheme(theme1);
    ctrl.startPreview();
    ctrl.overlayRendererReady();
    ctrl.railRendererReady();
    assert.deepEqual(sentOverlay.find((m) => m.ch === 'overlay:plugin-theme')?.payload, theme1);
    assert.deepEqual(sentRail.find((m) => m.ch === 'rail:plugin-theme')?.payload, theme1);

    // 运行中热切换到默认主题（null）
    ctrl.updatePluginTheme(null);
    assert.equal(sentOverlay.filter((m) => m.ch === 'overlay:plugin-theme').at(-1)?.payload, null);
    assert.equal(sentRail.filter((m) => m.ch === 'rail:plugin-theme').at(-1)?.payload, null);
    ctrl.dispose();
  } finally {
    fs.rmSync(path.dirname(tmpPrefs), { recursive: true, force: true });
  }
});

test('REQ-039: PluginManager.readPluginReadme / resolveInstalledPluginDir 安全读取与防穿越/防超大', () => {
  const base = makeTempDir('ak-plg-readme-');
  const pluginsDir = path.join(base, 'plugins');
  try {
    writeFiles(path.join(pluginsDir, 'theme-doc'), {
      ...createMockThemeFiles('theme-doc'),
      'README.md': '\uFEFF# 主题说明\n\n支持 **三窗热切换** 与 `ak-plugin://`。',
    });
    writeFiles(path.join(pluginsDir, 'theme-nodoc'), createMockThemeFiles('theme-nodoc'));
    writeFiles(path.join(pluginsDir, 'theme-bigdoc'), {
      ...createMockThemeFiles('theme-bigdoc'),
      'README.md': 'x'.repeat(130 * 1024),
    });
    writeFiles(path.join(pluginsDir, 'theme-dirreadme'), createMockThemeFiles('theme-dirreadme'));
    fs.mkdirSync(path.join(pluginsDir, 'theme-dirreadme', 'README.md'), { recursive: true });
    writeFiles(path.join(pluginsDir, 'theme-symreadme'), createMockThemeFiles('theme-symreadme'));
    const secretMd = path.join(base, 'secret.md');
    fs.writeFileSync(secretMd, '# outside secret', 'utf8');
    let createdSym = false;
    try {
      fs.symlinkSync(secretMd, path.join(pluginsDir, 'theme-symreadme', 'README.md'), 'file');
      createdSym = true;
    } catch {
      /* 非提权 Windows 无 Developer Mode 时忽略文件软链创建 */
    }

    const mgr = new PluginManager({ pluginsDir, currentAppVersion: '0.3.2' });
    const okRes = mgr.readPluginReadme('theme-doc');
    assert.equal(okRes.ok, true);
    assert.equal(okRes.fileName, 'README.md');
    assert.ok(okRes.content && okRes.content.startsWith('# 主题说明'));

    const noneRes = mgr.readPluginReadme('theme-nodoc');
    assert.equal(noneRes.ok, true);
    assert.equal(noneRes.content, null);

    const dirRes = mgr.readPluginReadme('theme-dirreadme');
    assert.equal(dirRes.ok, true);
    assert.equal(dirRes.content, null, '名为 README.md 的目录应被忽略');

    if (createdSym) {
      const symRes = mgr.readPluginReadme('theme-symreadme');
      assert.equal(symRes.ok, false, '符号链接 README.md 必须被安全拦截');
    }

    const bigRes = mgr.readPluginReadme('theme-bigdoc');
    assert.equal(bigRes.ok, false);
    assert.match(bigRes.error, /体积超限/);

    assert.equal(mgr.readPluginReadme('../outside').ok, false);
    assert.equal(mgr.resolveInstalledPluginDir('../outside'), null);
    assert.ok(mgr.resolveInstalledPluginDir('theme-doc')?.endsWith('theme-doc'));
  } finally {
    fs.rmSync(base, { recursive: true, force: true });
  }
});

await testAsync('REQ-039: VS Code 风格插件页（方案 A 语音控制、内置分组、搜索筛选、启停与 SafeReadme 无 XSS）', async () => {
  const { buildSync } = await import('esbuild');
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
        export { PluginManagerSection } from './ui/studio/settings/PluginManagerSection';
        export { SafeReadme } from './ui/studio/settings/SafeReadme';
      `,
    },
  });

  const snap = {
    pluginsDir: 'C:\\plugins',
    revision: 1,
    activeThemeId: null,
    activeVoiceId: 'voice-demo',
    activeTheme: null,
    activeVoice: { pluginId: 'voice-demo', name: '演示语音', version: '1.0.0', volumeScale: 1, defaultCooldownMs: 3000, triggers: [], sampleClipUrl: 'ak-plugin://voice-demo/a.ogg', revision: 1 },
    audio: { muted: false, volume: 0.8 },
    fallbackNotice: null,
    computeNotices: {},
    plugins: [
      { id: 'theme-ice', dirName: 'theme-ice', status: 'ready', enabled: false, manifest: { id: 'theme-ice', name: '雪境主题', version: '1.0.0', apiVersion: 1, kind: 'theme', author: 'Dev', description: '冷灰浅色主题', entry: 'tokens.css', permissions: ['ui:tokens'] }, errors: [], warnings: [], stats: { tokenCount: 12 } },
      { id: 'voice-demo', dirName: 'voice-demo', status: 'ready', enabled: true, manifest: { id: 'voice-demo', name: '演示语音', version: '1.2.0', apiVersion: 1, kind: 'voice', author: 'Lab', description: '战术事件语音', entry: 'triggers.json', permissions: ['audio:events'] }, errors: [], warnings: [], stats: { triggerCount: 4, clipCount: 9 } },
    ],
  };
  let statePush;
  const toggled = [];
  let readmeCalls = 0;
  const api = {
    pluginsState: async () => snap,
    onPluginsState: (cb) => { statePush = cb; return () => {}; },
    pluginsReadReadme: async (key) => {
      readmeCalls++;
      return { ok: true, fileName: 'README.md', content: `# ${key}\n\n<script>alert(1)</script> **安全** [外链](javascript:alert(1))` };
    },
    pluginsSetTheme: async (id) => { toggled.push(['theme', id]); return { ok: true, snapshot: { ...snap, activeThemeId: id } }; },
    pluginsSetVoice: async (id) => { toggled.push(['voice', id]); return { ok: true, snapshot: { ...snap, activeVoiceId: id } }; },
    pluginsOpenDir: async () => 'C:\\plugins',
  };
  let slots = [], cursor = 0, effects = [];
  const hooks = {
    useState(init) {
      const i = cursor++;
      if (!(i in slots)) slots[i] = typeof init === 'function' ? init() : init;
      return [slots[i], (next) => { slots[i] = typeof next === 'function' ? next(slots[i]) : next; }];
    },
    useRef: (init) => (slots[cursor++] ??= { current: init }),
    useMemo: (fn) => fn(),
    useEffect(fn, deps) {
      const i = cursor++;
      if (deps && slots[i] && deps.length === slots[i].deps?.length && deps.every((v, n) => v === slots[i].deps[n])) return;
      effects.push(() => {
        slots[i]?.cleanup?.();
        slots[i] = { deps, cleanup: fn() };
      });
    },
  };
  const mod = {};
  new Function('module', 'require', 'window', outputFiles[0].text)(
    mod,
    (name) => { assert.equal(name, 'preact/hooks'); return hooks; },
    { api, addEventListener() {}, removeEventListener() {} },
  );
  const { PluginManagerSection, SafeReadme } = mod.exports;
  const nodes = (t) => (Array.isArray(t) ? t.flatMap(nodes) : t?.props ? [t, ...nodes(t.props.children)] : [t]);
  const textOf = (t) => nodes(t).filter((x) => typeof x === 'string').join('');
  const renderSec = (active = true) => { cursor = 0; effects = []; const tree = PluginManagerSection({ active }); effects.forEach((f) => f()); return tree; };
  const settle = () => new Promise((r) => setImmediate(r));

  // 隐藏态（active=false）不应预加载 README
  renderSec(false);
  statePush(snap);
  renderSec(false);
  await settle();
  assert.equal(readmeCalls, 0, '插件页隐藏时不应后台重复读盘加载 README');

  let tree = renderSec(true);
  await settle();
  tree = renderSec(true);
  assert.equal(readmeCalls, 1);
  // 音量拖动推送新 revision 时不应重新加载 README 或闪空
  statePush({ ...snap, revision: 2, audio: { muted: false, volume: 0.6 } });
  tree = renderSec(true);
  await settle();
  assert.equal(readmeCalls, 1, '音频/状态推送不得触发 README 重读与闪烁');
  // 切离插件页再切回时，同一插件未重载不应重复读盘
  renderSec(false);
  tree = renderSec(true);
  await settle();
  assert.equal(readmeCalls, 1, '切页回访同一插件且未重载不得重复读盘');
  // 默认选中首个已安装插件（theme-ice）-> 方案 A 不应显示语音控制条
  assert.equal(nodes(tree).some((n) => n?.props?.['data-plugin-audio-bar'] !== undefined), false, '主题详情不应显示语音控制条');
  assert.equal(nodes(tree).filter((n) => n?.props?.['data-plugin-group'] === 'builtin').length, 1, '应默认展开内置分组');
  // 切换选中 voice-demo -> 方案 A 显示语音控制条 + 加载 README
  nodes(tree).find((n) => n?.props?.['data-plugin-item'] === 'voice-demo').props.onClick();
  tree = renderSec(true);
  await settle();
  tree = renderSec(true);
  assert.equal(readmeCalls, 2);
  assert.equal(nodes(tree).some((n) => n?.props?.['data-plugin-audio-bar'] !== undefined), true, '语音详情应显示方案 A 播报控制条');
  // 折叠内置分组
  nodes(tree).find((n) => n?.props?.['data-plugin-builtin-toggle'] !== undefined).props.onClick();
  tree = renderSec(true);
  assert.equal(nodes(tree).some((n) => n?.props?.['data-plugin-group'] === 'builtin'), false, '内置分组应可折叠');
  // 快捷启停按钮生效
  nodes(tree).find((n) => n?.props?.['data-plugin-toggle'] === 'theme-ice').props.onClick({ stopPropagation() {} });
  await settle();
  assert.deepEqual(toggled[0], ['theme', 'theme-ice']);

  // SafeReadme 零 HTML/script 注入、拦截 javascript: 链接 + 防死循环回归（带空格 info string / 4反引号 / 行首行内三反引号）
  const mdTree = SafeReadme({
    markdown: [
      '# 标题',
      '',
      '<script>alert(1)</script> [点我](javascript:alert(1)) [官网](https://example.com)',
      '',
      '```ts title="demo"',
      'const x = 1;',
      '```',
      '',
      '````md',
      '```nested```',
      '````',
      '',
      '```inline``` 普通段落不死循环',
    ].join('\n'),
  });
  assert.equal(nodes(mdTree).some((n) => n?.type === 'script' || n?.type === 'a'), false, 'SafeReadme 不得生成 script 或原始 a 标签');
  assert.equal(nodes(mdTree).some((n) => n?.props?.dangerouslySetInnerHTML), false);
  assert.equal(nodes(mdTree).filter((n) => n?.type === 'pre').length, 2, '带空格 info string 与 4 反引号围栏均应正确解析');
  assert.match(textOf(mdTree), /标题/);
  assert.match(textOf(mdTree), /普通段落不死循环/);
});

test('语音扩展：unit:acquired / item:acquired 增量追踪、跨版本棋子键、乐观过滤与中途基线保护', () => {
  const chessData = loadChessData(root);
  const tracker = new AppEventTracker(chessData);

  const makeSnap = (overrides = {}) => ({
    gameVersion: 'V3_1_1',
    round: 1,
    phase: 'prep',
    hp: 30,
    mySeat: 1,
    viewingSeat: null,
    layoutPending: false,
    battle: null,
    boss: null,
    covenants: [],
    board: [],
    bench: [],
    beq: [],
    ...overrides,
  });

  // 1) 开局入局 + 乐观占位负 ID 不得触发，真实正 ID 到来只触发一次
  const ev1 = tracker.onViewState(
    makeSnap({
      round: 1,
      bench: [{ slot: 0, id: -1, c: 294, n: '维什戴尔', av: 'char_1035_wisdel', lv: 6, star: '', eq: [], eqn: [], d: '', dn: -1 }],
      beq: [{ slot: 0, id: -1, c: 337, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] }],
    }),
    1000,
  );
  assert.equal(ev1.some((e) => e.type === 'unit:acquired' || e.type === 'item:acquired'), false, '乐观负 ID 不应触发');

  // 2) 真实 DIY 普通干员入场 -> 触发 isDiy=true, elite=false
  const ev2 = tracker.onViewState(
    makeSnap({
      round: 5,
      bench: [{ slot: 0, id: 1001, c: 294, n: '维什戴尔', av: 'char_1035_wisdel', lv: 6, star: '', eq: [], eqn: [], d: '', dn: -1 }],
    }),
    2000,
  );
  const diyNormal = ev2.find((e) => e.type === 'unit:acquired');
  assert.ok(diyNormal);
  assert.equal(diyNormal.isDiy, true);
  assert.equal(diyNormal.elite, false);
  assert.equal(diyNormal.chessKey, 'chess_char_6_diy1_a');
  assert.equal(diyNormal.unitName, '维什戴尔');

  // 3) 休整期拖到场上不重复触发；随后博士投影同实体晋升精二触发 elite=true
  const evMove = tracker.onViewState(
    makeSnap({
      round: 5,
      board: [{ x: 2, y: 2, id: 1001, c: 294, n: '维什戴尔', av: 'char_1035_wisdel', lv: 6, star: '', eq: [], eqn: [], d: '→', dn: 1 }],
    }),
    2500,
  );
  assert.equal(evMove.some((e) => e.type === 'unit:acquired'), false, '拖动位置不得重复触发');

  const evPromote = tracker.onViewState(
    makeSnap({
      round: 6,
      board: [{ x: 2, y: 2, id: 1001, c: 306, n: '维什戴尔', av: 'char_1035_wisdel', lv: 6, star: 'b', eq: [], eqn: [], d: '→', dn: 1 }],
    }),
    3000,
  );
  const diyElite = evPromote.find((e) => e.type === 'unit:acquired');
  assert.ok(diyElite);
  assert.equal(diyElite.isDiy, true);
  assert.equal(diyElite.elite, true);
  assert.equal(diyElite.chessKey, 'chess_char_6_diy1_a');

  // 4) 3 投资人激活 + 缪尔赛思同时产出 2 个转职蛋（337）
  const evEggs = tracker.onViewState(
    makeSnap({
      round: 6,
      covenants: [{ id: 'investShip', name: '投资人', tier: 1, active: true }],
      board: [{ x: 2, y: 2, id: 1001, c: 306, n: '维什戴尔', av: 'char_1035_wisdel', lv: 6, star: 'b', eq: [], eqn: [], d: '→', dn: 1 }],
      bench: [{ slot: 0, id: 1002, c: 274, n: '缪尔赛思', av: 'char_249_mlyss', lv: 6, star: '', eq: [], eqn: [], d: '', dn: -1 }],
      beq: [
        { slot: 0, id: 5001, c: 337, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] },
        { slot: 1, id: 5002, c: 337, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] },
      ],
    }),
    4000,
  );
  assert.equal(evEggs.filter((e) => e.type === 'bond:tier_up' && e.bondId === 'investShip').length, 1);
  assert.equal(evEggs.filter((e) => e.type === 'unit:acquired' && e.unitName === '缪尔赛思' && e.isDiy === false).length, 1);
  const eggEvents = evEggs.filter((e) => e.type === 'item:acquired');
  assert.equal(eggEvents.length, 2);
  assert.equal(eggEvents[0].itemKey, 'chess_item_6_03_e_a');
  assert.equal(eggEvents[0].itemName, '变形同构体');

  // 5) 转职蛋装上干员后又卖干员回备战席（实体号 5001 不变）不应重复触发；切看队友视角也不触发
  const evReappear = tracker.onViewState(
    makeSnap({
      round: 6,
      beq: [{ slot: 0, id: 5001, c: 337, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] }],
    }),
    5000,
  );
  assert.equal(evReappear.some((e) => e.type === 'item:acquired'), false);

  const evTeammate = tracker.onViewState(
    makeSnap({
      round: 6,
      viewingSeat: 2,
      board: [{ x: 1, y: 1, id: 9999, c: 307, n: '逻各斯', av: 'char_4133_logos', lv: 6, star: 'b', eq: [], eqn: [], d: '→', dn: 1 }],
      beq: [{ slot: 0, id: 9998, c: 337, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] }],
    }),
    5500,
  );
  assert.equal(evTeammate.length, 0, '切看队友视角不得派发事件');

  // 6) 中途加入（round > 1 且首帧 layoutPending=true）-> 首帧真实布局仅建基线不刷屏，后续 V3_1 旧编号 335 仍正确识别为变形同构体
  const midTracker = new AppEventTracker(chessData);
  assert.equal(midTracker.onViewState(makeSnap({ gameVersion: 'V3_1', round: 7, layoutPending: true }), 6000).length, 0);
  const evFirstLayout = midTracker.onViewState(
    makeSnap({
      gameVersion: 'V3_1',
      round: 7,
      layoutPending: false,
      board: [{ x: 1, y: 1, id: 2001, c: 304, n: '自带精二', av: 'char_1035_wisdel', lv: 6, star: 'b', eq: [], eqn: [], d: '→', dn: 1 }],
      beq: [{ slot: 0, id: 6001, c: 335, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] }],
    }),
    6500,
  );
  assert.equal(evFirstLayout.some((e) => e.type === 'unit:acquired' || e.type === 'item:acquired'), false, '中途首次拿到真实布局不应历史刷屏');

  const evV31Egg = midTracker.onViewState(
    makeSnap({
      gameVersion: 'V3_1',
      round: 7,
      layoutPending: false,
      board: [{ x: 1, y: 1, id: 2001, c: 304, n: '自带精二', av: 'char_1035_wisdel', lv: 6, star: 'b', eq: [], eqn: [], d: '→', dn: 1 }],
      beq: [
        { slot: 0, id: 6001, c: 335, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] },
        { slot: 1, id: 6002, c: 335, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] },
      ],
    }),
    7000,
  );
  assert.equal(evV31Egg.length, 1);
  assert.equal(evV31Egg[0].type, 'item:acquired');
  assert.equal(evV31Egg[0].itemKey, 'chess_item_6_03_e_a');

  // 7) R1 审查回归：中途加入收到未同步空快照（syncedAt:null, layoutPending:false）不得提前置 primed
  const preSyncTracker = new AppEventTracker(chessData);
  assert.equal(
    preSyncTracker.onViewState(makeSnap({ round: 7, syncedAt: null, layoutPending: false }), 8000).length,
    0,
  );
  const evRealSync = preSyncTracker.onViewState(
    makeSnap({
      round: 7,
      syncedAt: 8500,
      layoutPending: false,
      covenants: [{ id: 'investShip', name: '投资人', tier: 1, active: true }],
      board: [
        { x: 2, y: 2, id: 3001, c: 306, n: '维什戴尔', av: 'char_1035_wisdel', lv: 6, star: 'b', eq: ['变形同'], eqn: ['变形同构体'], d: '→', dn: 1 },
      ],
      beq: [{ slot: 0, id: 7001, c: 337, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] }],
    }),
    8500,
  );
  assert.equal(
    evRealSync.some((e) => e.type === 'bond:tier_up' || e.type === 'unit:acquired' || e.type === 'item:acquired'),
    false,
    '未同步空快照后的首帧权威同步不得历史刷屏',
  );

  // 8) R1 审查回归：中途 prime 时已穿在身上的转职蛋，后续卖掉该干员退回 beq 不得误报 item:acquired
  const evSoldReturn = preSyncTracker.onViewState(
    makeSnap({
      round: 8,
      syncedAt: 9000,
      covenants: [{ id: 'investShip', name: '投资人', tier: 1, active: true }],
      board: [],
      beq: [
        { slot: 0, id: 7001, c: 337, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] },
        { slot: 1, id: 7002, c: 337, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] },
      ],
    }),
    9000,
  );
  assert.equal(evSoldReturn.some((e) => e.type === 'item:acquired'), false, '卖出已持装备干员退回 beq 不得误报新获得');

  // 9) R1 审查回归：观战队友时调用 prime()（或 mySeat=null 且 viewingSeat=2），切回自身视角不得刷 bond:tier_up/unit/item
  const specTracker = new AppEventTracker(chessData);
  specTracker.prime(
    makeSnap({
      round: 8,
      syncedAt: 9500,
      mySeat: null,
      viewingSeat: 2,
      covenants: [{ id: 'yanShip', name: '炎', tier: 2, active: true }],
    }),
  );
  const evBackSelf = specTracker.onViewState(
    makeSnap({
      round: 8,
      syncedAt: 9600,
      mySeat: 1,
      viewingSeat: null,
      covenants: [{ id: 'investShip', name: '投资人', tier: 1, active: true }],
      board: [{ x: 1, y: 1, id: 4001, c: 306, n: '维什戴尔', av: 'char_1035_wisdel', lv: 6, star: 'b', eq: [], eqn: [], d: '→', dn: 1 }],
    }),
    9600,
  );
  assert.equal(
    evBackSelf.some((e) => e.type === 'bond:tier_up' || e.type === 'unit:acquired' || e.type === 'item:acquired'),
    false,
    '观战态 prime 后切回本机视角不得刷历史盟约/干员/装备',
  );

  // 10) R2 审查回归：中途加入收到 syncedAt 非空但 layoutPending=true 且 covenants 为空时，不得提前置 bondsPrimed
  const pendingBondTracker = new AppEventTracker(chessData);
  assert.equal(
    pendingBondTracker.onViewState(makeSnap({ round: 7, syncedAt: 9700, layoutPending: true, covenants: [] }), 9700).length,
    0,
  );
  const evResolvedBond = pendingBondTracker.onViewState(
    makeSnap({
      round: 7,
      syncedAt: 9800,
      layoutPending: false,
      covenants: [{ id: 'investShip', name: '投资人', tier: 1, active: true }],
    }),
    9800,
  );
  assert.equal(evResolvedBond.some((e) => e.type === 'bond:tier_up'), false, 'layoutPending 解除后的首帧已有盟约不得误报');

  // 11) R2 审查回归：已知实体从干员卸回 beq 与同帧新获得同名装备同时发生时，新装备不得被误吞
  const sameFrameReturnEv = preSyncTracker.onViewState(
    makeSnap({
      round: 8,
      syncedAt: 9200,
      covenants: [{ id: 'investShip', name: '投资人', tier: 1, active: true }],
      board: [{ x: 2, y: 2, id: 3002, c: 274, n: '缪尔赛思', av: 'char_249_mlyss', lv: 6, star: '', eq: ['变形同'], eqn: ['变形同构体'], d: '→', dn: 1 }],
      beq: [{ slot: 0, id: 7001, c: 337, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] }],
    }),
    9200,
  );
  assert.equal(sameFrameReturnEv.some((e) => e.type === 'item:acquired'), false);
  const evReturnPlusNew = preSyncTracker.onViewState(
    makeSnap({
      round: 8,
      syncedAt: 9300,
      covenants: [{ id: 'investShip', name: '投资人', tier: 1, active: true }],
      board: [],
      beq: [
        { slot: 0, id: 7001, c: 337, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] },
        { slot: 1, id: 7002, c: 337, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] },
        { slot: 2, id: 7003, c: 337, n: '变形同', full: '变形同构体', gold: false, av: '', lv: 6, eqn: [] },
      ],
    }),
    9300,
  );
  assert.equal(evReturnPlusNew.filter((e) => e.type === 'item:acquired').length, 1, '同帧旧蛋退回与新蛋获得并存时，新蛋 #7003 必须正常触发');
});

test('语音扩展：combo 起手与跨规则连胡衔接、多蛋冷却吞重与超时回起手', () => {
  const dir = makeTempDir('ak-plg-naiwa-');
  try {
    const packDir = path.join(dir, 'voice-naiwa');
    const clips = ['audio/laugh-01.ogg', 'audio/laugh-02.ogg', 'audio/laugh-03.ogg', 'audio/laugh-04.ogg'];
    writeFiles(packDir, {
      'plugin.json': JSON.stringify({
        id: 'voice-naiwa',
        name: '奶蛙大笑语音包',
        version: '0.1.0',
        apiVersion: 1,
        kind: 'voice',
        entry: 'triggers.json',
        permissions: ['audio:events'],
      }),
      'triggers.json': JSON.stringify({
        volumeScale: 1,
        defaultCooldownMs: 3000,
        triggers: [
          { event: 'bond:tier_up', when: { bondId: 'investShip', minTier: 1 }, clips, mode: 'combo', comboGroup: 'laugh', comboWindowMs: 15000, priority: 85, cooldownMs: 3000 },
          { event: 'unit:acquired', when: { isDiy: true, elite: true }, clips, mode: 'combo', comboGroup: 'laugh', comboWindowMs: 15000, priority: 85, cooldownMs: 800 },
          { event: 'item:acquired', when: { itemKey: 'chess_item_6_03_e_a' }, clips, mode: 'combo', comboGroup: 'laugh', comboWindowMs: 15000, priority: 85, cooldownMs: 3000 },
        ],
      }),
      'audio/laugh-01.ogg': Buffer.from('OggS mock 1'),
      'audio/laugh-02.ogg': Buffer.from('OggS mock 2'),
      'audio/laugh-03.ogg': Buffer.from('OggS mock 3'),
      'audio/laugh-04.ogg': Buffer.from('OggS mock 4'),
    });

    const validated = validatePluginDirectory(packDir, { requireDirNameMatchId: true, currentAppVersion: '0.3.2' });
    assert.equal(validated.record.status, 'ready', validated.record.errors.join('; '));
    assert.ok(validated.voicePayload);

    // 非法 comboGroup / 非布尔 isDiy / 非 combo 模式配置 comboGroup 均应被拒绝
    const badDir = path.join(dir, 'voice-bad-combo');
    writeFiles(badDir, {
      'plugin.json': JSON.stringify({
        id: 'voice-bad-combo',
        name: '非法连击',
        version: '1.0.0',
        apiVersion: 1,
        kind: 'voice',
        entry: 'triggers.json',
        permissions: ['audio:events'],
      }),
      'triggers.json': JSON.stringify({
        triggers: [
          { event: 'unit:acquired', when: { isDiy: 'yes' }, clips: ['a.ogg'], mode: 'combo', comboGroup: 'bad group!' },
          { event: 'item:acquired', clips: ['a.ogg'], mode: 'random', comboGroup: 'laugh', comboWindowMs: 5000 },
        ],
      }),
      'a.ogg': Buffer.from('OggS'),
    });
    const badRes = validatePluginDirectory(badDir, { currentAppVersion: '0.3.2' });
    assert.equal(badRes.record.status, 'error');
    assert.ok(badRes.record.errors.some((e) => e.includes('mode="combo"')));

    let now = 10000;
    const players = [];
    const bus = new audioBusMod.PluginAudioBus({
      now: () => now,
      createPlayer: (url) => {
        const p = { url, volume: 1, paused: false, onended: null, onerror: null, play() {}, pause() { this.paused = true; } };
        players.push(p);
        return p;
      },
    });
    bus.configure({ ...validated.voicePayload, revision: 1 }, { muted: false, volume: 0.8 });

    // 第 1 发：3 投资人 -> 播放最经典 laugh-01 起手
    const r1 = bus.dispatch({ type: 'bond:tier_up', timestamp: now, round: 6, bondId: 'investShip', tier: 1 });
    assert.equal(r1.queued, true);
    assert.match(r1.clipUrl, /laugh-01\.ogg$/);

    // 第 2 发（仍在播 laugh-01）：3 投资人买缪尔赛思出 2 个蛋 -> 第 1 个蛋衔接 laugh-02，第 2 个蛋被 3000ms CD 吞掉
    now += 1000;
    const r2a = bus.dispatch({ type: 'item:acquired', timestamp: now, round: 6, itemKey: 'chess_item_6_03_e_a', itemName: '变形同构体' });
    const r2b = bus.dispatch({ type: 'item:acquired', timestamp: now, round: 6, itemKey: 'chess_item_6_03_e_a', itemName: '变形同构体' });
    assert.equal(r2a.queued, true);
    assert.match(r2a.clipUrl, /laugh-02\.ogg$/);
    assert.equal(r2b.queued, false);
    assert.equal(r2b.reason, 'cooldown');

    // 第 3 发（仍在播 laugh-01）：自带干员精二 -> 衔接 laugh-03；普通非精二自带干员不触发
    now += 500;
    const rNoMatch = bus.dispatch({ type: 'unit:acquired', timestamp: now, round: 6, isDiy: true, elite: false, unitName: '维什戴尔' });
    assert.equal(rNoMatch.queued, false);
    assert.equal(rNoMatch.reason, 'no-match');
    const r3 = bus.dispatch({ type: 'unit:acquired', timestamp: now, round: 6, isDiy: true, elite: true, unitName: '维什戴尔' });
    assert.equal(r3.queued, true);
    assert.match(r3.clipUrl, /laugh-03\.ogg$/);

    // 依次播完 laugh-01 -> laugh-02 -> laugh-03
    assert.equal(players.length, 1);
    now += 3000;
    players[0].onended();
    assert.equal(players.length, 2);
    assert.match(players[1].url, /laugh-02\.ogg$/);
    now += 2200;
    players[1].onended();
    assert.equal(players.length, 3);
    assert.match(players[2].url, /laugh-03\.ogg$/);
    now += 2200;
    players[2].onended();

    // 播完 5 秒后（< 15s comboWindowMs）再触发自带干员精二 -> 衔接 laugh-04
    now += 5000;
    const r4 = bus.dispatch({ type: 'unit:acquired', timestamp: now, round: 7, isDiy: true, elite: true, unitName: '逻各斯' });
    assert.equal(r4.queued, true);
    assert.match(r4.clipUrl, /laugh-04\.ogg$/);
    now += 2100;
    players[3].onended();

    // 播完 4 秒后（仍在 15s 窗内）第 5 连击 -> 从 laugh-02 循环续接（不回起手）
    now += 4000;
    const r5 = bus.dispatch({ type: 'item:acquired', timestamp: now, round: 7, itemKey: 'chess_item_6_03_e_a', itemName: '变形同构体' });
    assert.equal(r5.queued, true);
    assert.match(r5.clipUrl, /laugh-02\.ogg$/);
    now += 2200;
    players[4].onended();

    // 静音超过 15 秒（20 秒后）-> 重置回经典 laugh-01 起手
    now += 20000;
    const rReset = bus.dispatch({ type: 'item:acquired', timestamp: now, round: 9, itemKey: 'chess_item_6_03_e_a', itemName: '变形同构体' });
    assert.equal(rReset.queued, true);
    assert.match(rReset.clipUrl, /laugh-01\.ogg$/);
    now += 2100;
    players[5].onended();

    // R1 审查回归：同组不同优先级排队重排、队列淘汰与 stopAll/试听打断均不得错序或跳过起手
    const edgePlayers = [];
    let edgeNow = 0; // 从 0 开始同步验证 lastEndedAt=null 防哨兵误判
    const edgeBus = new audioBusMod.PluginAudioBus({
      now: () => edgeNow,
      maxQueueSize: 1,
      createPlayer: (url) => {
        const p = { url, volume: 1, paused: false, onended: null, onerror: null, play() {}, pause() { this.paused = true; } };
        edgePlayers.push(p);
        return p;
      },
    });
    const baseUrl = 'ak-plugin://voice-edge/';
    edgeBus.configure(
      {
        pluginId: 'voice-edge',
        name: 'Edge',
        version: '1.0.0',
        volumeScale: 1,
        defaultCooldownMs: 0,
        sampleClipUrl: `${baseUrl}c1.ogg`,
        revision: 1,
        triggers: [
          { event: 'round:prep_start', clips: [`${baseUrl}other.ogg`], mode: 'sequential', priority: 75, cooldownMs: 0, volume: 1 },
          { event: 'bond:tier_up', clips: [`${baseUrl}c1.ogg`, `${baseUrl}c2.ogg`], mode: 'combo', comboGroup: 'g', comboWindowMs: 0, priority: 70, cooldownMs: 0, volume: 1 },
          { event: 'unit:acquired', clips: [`${baseUrl}c1.ogg`, `${baseUrl}c2.ogg`], mode: 'combo', comboGroup: 'g', comboWindowMs: 0, priority: 80, cooldownMs: 0, volume: 1 },
          { event: 'item:acquired', clips: [`${baseUrl}solo.ogg`], mode: 'combo', comboGroup: 'solo', comboWindowMs: 5000, priority: 50, cooldownMs: 0, volume: 1 },
        ],
      },
      { muted: false, volume: 0.8 },
    );
    // 先播非连击（prio 75），再进 combo prio 70，再进更高 prio 80 同组 combo 淘汰 prio 70 -> 真正开播必须仍为 c1 起手而非 c2
    edgeBus.dispatch({ type: 'round:prep_start', timestamp: edgeNow, round: 1 });
    edgeBus.dispatch({ type: 'bond:tier_up', timestamp: edgeNow, round: 1 });
    edgeBus.dispatch({ type: 'unit:acquired', timestamp: edgeNow, round: 1 });
    edgePlayers[0].onended();
    assert.match(edgePlayers[1].url, /c1\.ogg$/, '队内淘汰与重排后首次实际播放必须仍为 c1 起手');
    // 播放中再排队一个同组 combo，即使 comboWindowMs=0 且时钟推进 1ms，直连队列也应衔接 c2
    edgeBus.dispatch({ type: 'bond:tier_up', timestamp: edgeNow, round: 1 });
    edgeNow += 1;
    edgePlayers[1].onended();
    assert.match(edgePlayers[2].url, /c2\.ogg$/, 'comboWindowMs=0 时直连排队片段应衔接 c2');
    // stopAll / 试听打断应重置连击状态，下次回到 c1 起手
    edgeBus.stopAll();
    edgeNow += 1;
    edgeBus.dispatch({ type: 'bond:tier_up', timestamp: edgeNow, round: 2 });
    assert.match(edgePlayers[3].url, /c1\.ogg$/, 'stopAll 后必须重置回 c1 起手');
    edgePlayers[3].onended();
    // 单片段 combo 规则不应出现除以零或异常，重复触发稳定播放 solo.ogg
    const rSolo1 = edgeBus.dispatch({ type: 'item:acquired', timestamp: edgeNow, round: 2 });
    assert.equal(rSolo1.queued, true);
    assert.match(rSolo1.clipUrl, /solo\.ogg$/);
    edgePlayers[4].onended();
    const rSolo2 = edgeBus.dispatch({ type: 'item:acquired', timestamp: edgeNow, round: 2 });
    assert.equal(rSolo2.queued, true);
    assert.match(rSolo2.clipUrl, /solo\.ogg$/);
    edgePlayers[5].onended();
    // 播放出错（含同步抛错与异步 onerror）应回滚步数不吞起手，且后续排队片段应以 c1 起手
    const failPlayers = [];
    let failCount = 0;
    const failBus = new audioBusMod.PluginAudioBus({
      now: () => 5000,
      createPlayer: (url) => {
        failCount += 1;
        if (failCount === 1) throw new Error('autoplay blocked');
        const p = { url, volume: 1, onended: null, onerror: null, play() {}, pause() {} };
        failPlayers.push(p);
        return p;
      },
    });
    failBus.configure(
      {
        pluginId: 'voice-fail',
        name: 'Fail',
        version: '1.0.0',
        volumeScale: 1,
        defaultCooldownMs: 0,
        sampleClipUrl: `${baseUrl}c1.ogg`,
        revision: 1,
        triggers: [
          { event: 'item:acquired', clips: [`${baseUrl}c1.ogg`, `${baseUrl}c2.ogg`], mode: 'combo', comboGroup: 'f', comboWindowMs: 10000, priority: 80, cooldownMs: 0, volume: 1 },
        ],
      },
      { muted: false, volume: 0.8 },
    );
    failBus.dispatch({ type: 'item:acquired', timestamp: 5000, round: 1 });
    failBus.dispatch({ type: 'item:acquired', timestamp: 5500, round: 1 });
    failBus.dispatch({ type: 'item:acquired', timestamp: 5600, round: 1 });
    assert.equal(failPlayers.length, 1);
    assert.match(failPlayers[0].url, /c1\.ogg$/, '同步抛错后下次仍应播放 c1 起手');
    // 异步 onerror 触发时，队内后续片段必须仍以 c1 起手而非跳到 c2
    failPlayers[0].onerror();
    assert.equal(failPlayers.length, 2);
    assert.match(failPlayers[1].url, /c1\.ogg$/, '异步 onerror 回滚后排队片段必须仍以 c1 起手');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

console.log(`ALL ${passed} plugin framework tests passed!`);
