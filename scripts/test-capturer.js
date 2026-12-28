/**
 * 内置轻量级 Npcap 抓包器（bin/ak-cap.exe）回归测试：
 *  1) findCapturer() 优先命中 builtin 的 bin/ak-cap.exe（无需 Wireshark）；
 *  2) ak-cap.exe --version / -D 与 listInterfaces() 正常枚举 UTF-8 友好网卡名；
 *  3) 真实环回 TCP 流量抓包（含中文路径 pcapng、增量 PcapngTail、l3Of linktype=0、
 *     FlowTracker 切帧 + SYN/FIN 事件、BattleLifecycleDetector 自动开局/结算、--stop-file 优雅退出）。
 */
const assert = require('node:assert/strict');
const { execFileSync, spawn, spawnSync } = require('node:child_process');
const { EventEmitter } = require('node:events');
const fs = require('node:fs');
const { createRequire } = require('node:module');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const vm = require('node:vm');

const root = path.resolve(__dirname, '..');
const exe = path.join(root, 'bin', 'ak-cap.exe');
const {
  etwAvailable,
  findCapturer,
  getLastEgressInfo,
  listInterfaces,
  npcapPresent,
  portsToBpfFilter,
  quoteWinArg,
  quoteForStartProcess,
} = require('../dist/live/capture');
const { readPcapng } = require('../dist/engine/pcapng');
const { l3Of, tcpOf } = require('../dist/engine/net');
const { FlowTracker } = require('../dist/live/flows');
const { PcapngTail } = require('../dist/live/pcapng-tail');
const { BattleLifecycleDetector } = require('../dist/live/lifecycle');

function makeFrame(msg, body) {
  const b = Buffer.from(body);
  const out = Buffer.alloc(8 + b.length);
  out.writeUInt32BE(b.length, 0);
  out.writeUInt32BE(msg, 4);
  b.copy(out, 8);
  return out;
}

function loadCaptureWithMockSpawn(spawnFn) {
  const file = path.join(root, 'dist', 'live', 'capture.js');
  const local = createRequire(file);
  const mod = { exports: {} };
  const wrapper = vm.runInNewContext(
    '(function(require,module,exports,__dirname){' + fs.readFileSync(file, 'utf8') + '\n})',
    { console, Buffer, process, setTimeout, clearTimeout, setInterval, clearInterval },
  );
  wrapper(
    (name) => (name === 'node:child_process' ? { spawn: spawnFn, spawnSync } : local(name)),
    mod,
    mod.exports,
    path.dirname(file),
  );
  return mod.exports;
}

async function testCaptureLaunchAndFastStop() {
  // A) 引号转义单测 + 真实 PowerShell Start-Process 端到端校验（空格 / $ / 单引号 / 括号 / 中文）
  assert.equal(quoteWinArg('C:\\a b\\'), '"C:\\a b\\\\"');
  assert.equal(quoteForStartProcess("D:\\A's $Game (1)\\test.ps1"), '\'"D:\\A\'\'s $Game (1)\\test.ps1"\'');

  const tmpBase = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-ps-quote '));
  try {
    const trickyDir = path.join(tmpBase, "测试 空间 (1) $var O'Brien");
    fs.mkdirSync(trickyDir, { recursive: true });
    const echoPs = path.join(trickyDir, 'echo-args.ps1');
    fs.writeFileSync(
      echoPs,
      'param([string]$Out,[string]$Ports,[string]$Capturer)\n' +
        '@{ Out=$Out; Ports=$Ports; Capturer=$Capturer } | ConvertTo-Json -Compress | ' +
        "Set-Content -Path (Join-Path $Out 'args.json') -Encoding UTF8\n",
      'utf8',
    );
    const fakeCap = path.join(trickyDir, 'ak cap.exe');
    const rawArgs = ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', echoPs, '-Out', trickyDir, '-Ports', '6000-6009,6100-6109', '-Capturer', fakeCap];
    const cmd = `Start-Process -FilePath powershell.exe -NoNewWindow -Wait -ArgumentList @(${rawArgs.map(quoteForStartProcess).join(',')})`;
    const r = spawnSync('powershell.exe', ['-NoProfile', '-Command', cmd], { encoding: 'utf8', windowsHide: true });
    assert.equal(r.status, 0, `Start-Process 传参失败：${r.stderr}`);
    const parsed = JSON.parse(fs.readFileSync(path.join(trickyDir, 'args.json'), 'utf8').replace(/^\uFEFF/, ''));
    assert.equal(parsed.Out, trickyDir);
    assert.equal(parsed.Ports, '6000-6009,6100-6109');
    assert.equal(parsed.Capturer, fakeCap);

    // A2) portsToBpfFilter 校验 + 原生 ak-cap.exe 直启与原生 --elevate 提权分支（全程零 PowerShell）
    assert.equal(portsToBpfFilter('6000-6009,6100-6109'), 'tcp portrange 6000-6009 or tcp portrange 6100-6109');
    assert.equal(portsToBpfFilter('6101'), 'tcp port 6101');
    assert.throws(() => portsToBpfFilter('bad'));

    // B) 管理员直启分支（不走 Start-Process -Verb RunAs）+ 子进程未写文件提前退出立即报错
    const spawned = [];
    const { LiveCapture: MockCapture } = loadCaptureWithMockSpawn((bin, args) => {
      const proc = new EventEmitter();
      proc.stderr = new EventEmitter();
      proc.killed = false;
      proc.kill = () => { proc.killed = true; };
      spawned.push({ bin, args, proc });
      return proc;
    });

    // B0) 原生 ak-cap.exe 管理员直启与普通态原生 --elevate --parent-hwnd（零 PowerShell）
    const nativeCapPath = path.join(trickyDir, 'ak-cap.exe');
    fs.writeFileSync(nativeCapPath, '');
    const dirNativeAdmin = path.join(tmpBase, 'native admin');
    const capNativeAdmin = new MockCapture({
      dir: dirNativeAdmin,
      tag: 't0a',
      ifIndex: 5,
      ifName: '\\Device\\NPF_{DEMO}',
      ports: '6000-6009,6100-6109',
      scriptPath: echoPs,
      capturerPath: nativeCapPath,
      elevated: true,
    });
    capNativeAdmin.start();
    const sNativeAdmin = spawned.at(-1);
    assert.equal(sNativeAdmin.bin, nativeCapPath, '原生 ak-cap.exe 管理员态应直接 spawn ak-cap.exe，不走 PowerShell');
    assert(!sNativeAdmin.args.includes('--elevate'), '管理员态不应带 --elevate');
    assert(sNativeAdmin.args.includes('--backend') && sNativeAdmin.args.includes('auto'));
    assert(sNativeAdmin.args.includes('--ports') && sNativeAdmin.args.includes('6000-6009,6100-6109'));
    assert(
      sNativeAdmin.args.includes('--status-file') &&
        sNativeAdmin.args.includes('--hotkey-file') &&
        sNativeAdmin.args.includes('--fg-flag-file') &&
        sNativeAdmin.args.includes('--esc-flag-file'),
    );
    sNativeAdmin.proc.stderr.emit('data', Buffer.from('native boom\n'));
    sNativeAdmin.proc.emit('exit', 1);
    await assert.rejects(capNativeAdmin.waitRunning(5000), /抓包进程启动失败：native boom/);
    await capNativeAdmin.stop(60000);

    // B0b) 原生 ak-cap.exe ETW 免驱动模式参数校验
    const dirNativeEtw = path.join(tmpBase, 'native etw');
    const capNativeEtw = new MockCapture({
      dir: dirNativeEtw,
      tag: 't0e',
      ifIndex: 0,
      ports: '6000-6009,6100-6109',
      backend: 'etw',
      scriptPath: echoPs,
      capturerPath: nativeCapPath,
      elevated: true,
    });
    capNativeEtw.start();
    const sNativeEtw = spawned.at(-1);
    assert.equal(sNativeEtw.bin, nativeCapPath);
    assert.equal(sNativeEtw.args[sNativeEtw.args.indexOf('--backend') + 1], 'etw');
    assert.equal(sNativeEtw.args[sNativeEtw.args.indexOf('-i') + 1], 'etw:all');
    sNativeEtw.proc.emit('exit', 1);
    await assert.rejects(capNativeEtw.waitRunning(5000), /提前退出/);
    await capNativeEtw.stop(60000);

    const dirNativeUac = path.join(tmpBase, 'native uac');
    const capNativeUac = new MockCapture({
      dir: dirNativeUac,
      tag: 't0b',
      ifIndex: 5,
      ports: '6100-6109',
      scriptPath: echoPs,
      capturerPath: nativeCapPath,
      elevated: false,
      parentHwnd: '987654',
    });
    capNativeUac.start();
    const sNativeUac = spawned.at(-1);
    assert.equal(sNativeUac.bin, nativeCapPath, '原生 ak-cap.exe 普通态应通过自身 --elevate 提权，不走 PowerShell');
    assert.equal(sNativeUac.args[0], '--elevate');
    assert.equal(sNativeUac.args[1], '--parent-hwnd');
    assert.equal(sNativeUac.args[2], '987654');
    sNativeUac.proc.stderr.emit('data', Buffer.from('UAC_CANCELLED\n'));
    sNativeUac.proc.emit('exit', 1223);
    await assert.rejects(capNativeUac.waitRunning(5000), /管理员授权被取消/);
    await capNativeUac.stop(60000);

    // B1) 回退 PowerShell（如 dumpcap.exe）管理员直启分支
    const dirDirect = path.join(tmpBase, 'direct mode');
    const capDirect = new MockCapture({ dir: dirDirect, tag: 't1', ifIndex: 1, scriptPath: echoPs, elevated: true });
    capDirect.start();
    const sDirect = spawned.at(-1);
    assert.equal(sDirect.bin, 'powershell.exe');
    assert(sDirect.args.includes('-File') && sDirect.args.includes(echoPs), '管理员直启应直接传 -File 给 powershell.exe');
    assert(!sDirect.args.some((a) => /Start-Process/i.test(a)), '管理员直启不应再套 Start-Process -Verb RunAs');
    sDirect.proc.stderr.emit('data', Buffer.from('mock ps boom\n'));
    sDirect.proc.emit('exit', 1);
    await assert.rejects(capDirect.waitRunning(5000), /mock ps boom/);
    const t0 = Date.now();
    await capDirect.stop(60000);
    assert(Date.now() - t0 < 1000, '直启失败后 stop() 不应空等 60 秒');

    // C) 普通态 UAC 被取消（含中文 Windows GBK 编码 stderr）-> 识别为取消授权且无乱码，stop() 立即返回
    const dirCancel = path.join(tmpBase, 'uac cancel');
    const capCancel = new MockCapture({ dir: dirCancel, tag: 't2', ifIndex: 1, scriptPath: echoPs, elevated: false });
    capCancel.start();
    const sCancel = spawned.at(-1);
    assert(sCancel.args.at(-1).includes('-Verb RunAs'), '普通态应通过 Start-Process -Verb RunAs 提权');
    // GBK 编码的 "操作已被用户取消"（验证非 UTF-8 字节流不会乱码漏判）
    const gbkCancel = Buffer.from([0xb2, 0xd9, 0xd7, 0xf7, 0xd2, 0xd1, 0xb1, 0xbb, 0xd3, 0xc3, 0xbb, 0xa7, 0xc8, 0xa1, 0xcf, 0xfb]);
    sCancel.proc.stderr.emit('data', gbkCancel);
    sCancel.proc.emit('exit', 1);
    await assert.rejects(capCancel.waitRunning(5000), /管理员授权被取消/);
    const t1 = Date.now();
    await capCancel.stop(60000);
    assert(Date.now() - t1 < 1000, 'UAC 取消后 stop() 不应空等 60 秒');

    // C2) 非取消的 GBK 中文报错应正常解码为可读中文，绝不出现 U+FFFD 乱码
    const dirGbkErr = path.join(tmpBase, 'gbk err');
    const capGbkErr = new MockCapture({ dir: dirGbkErr, tag: 't2b', ifIndex: 1, scriptPath: echoPs, elevated: false });
    capGbkErr.start();
    const sGbkErr = spawned.at(-1);
    // GBK 编码的 "拒绝访问"
    const gbkDenied = Buffer.from([0xbe, 0xdc, 0xbe, 0xf8, 0xb7, 0xc3, 0xce, 0xca]);
    sGbkErr.proc.stderr.emit('data', gbkDenied);
    sGbkErr.proc.emit('exit', 1);
    await assert.rejects(capGbkErr.waitRunning(5000), /管理员提权失败：拒绝访问/);
    await capGbkErr.stop(60000);

    // D) 普通态 UAC 阻塞挂起（launch 未退出且无文件）-> stop() 立即 kill 拉起进程并返回
    const dirHang = path.join(tmpBase, 'uac hang');
    const capHang = new MockCapture({ dir: dirHang, tag: 't3', ifIndex: 1, scriptPath: echoPs, elevated: false });
    capHang.start();
    const sHang = spawned.at(-1);
    const t2 = Date.now();
    await capHang.stop(60000);
    assert(sHang.proc.killed, 'UAC 挂起时 stop() 应清理仍在等待的拉起进程');
    assert(Date.now() - t2 < 1000, 'UAC 挂起超时后 stop() 不应再空等 60 秒');

    // E) PPPoE 校园网/宽带拨号网卡排序与 egressAdapter 识别校验（优先走原生 ak-cap --net-info，零 PowerShell）
    const makeMockNetList = (netPayload, seenBins = [], npcapEmpty = false) =>
      loadCaptureWithMockSpawn((bin, args) => {
        seenBins.push({ bin, args });
        const proc = new EventEmitter();
        proc.stdout = new EventEmitter();
        proc.stderr = new EventEmitter();
        proc.kill = () => {};
        setImmediate(() => {
          if (Array.isArray(args) && args.includes('--net-info')) {
            proc.stdout.emit('data', Buffer.from(JSON.stringify(netPayload), 'utf8'));
          } else if (/powershell/i.test(bin)) {
            proc.stdout.emit('data', Buffer.from(JSON.stringify(netPayload), 'utf8'));
          } else if (!npcapEmpty) {
            proc.stdout.emit(
              'data',
              Buffer.from(
                [
                  '1. \\Device\\NPF_{WLAN} (WLAN)',
                  '2. \\Device\\NPF_NdisWanIp (WAN Miniport (IP))',
                  '3. \\Device\\NPF_{ETH} (以太网)',
                  '4. \\Device\\NPF_Loopback (Adapter for loopback traffic capture)',
                ].join('\n'),
                'utf8',
              ),
            );
          }
          proc.emit('exit', 0);
          proc.emit('close', 0);
        });
        return proc;
      });

    // E1) 校园网 PPPoE：出网 IP 在「宽带连接」(Ppp)，物理以太网为 172.17.x，不应选中 WAN Miniport，且全程零 PowerShell
    const campusBins = [];
    const mockCampus = makeMockNetList({
      egress: '10.30.112.101',
      admin: true,
      rows: [
        { ifIndex: 12, name: '宽带连接', desc: 'WAN Miniport (PPPOE)', type: 'Ppp', ip: '10.30.112.101', up: true },
        { ifIndex: 7, name: '以太网', desc: 'Realtek PCIe GbE Family Controller', type: 'Ethernet', ip: '172.17.184.138', up: true },
        { ifIndex: 9, name: 'WLAN', desc: 'Intel Wi-Fi 6', type: 'Wireless80211', ip: '169.254.79.77', up: false },
      ],
    }, campusBins);
    const campusList = await mockCampus.listInterfaces(true, nativeCapPath, 'npcap');
    assert.equal(campusList[0].desc, '以太网', '校园网 PPPoE 场景应推荐物理以太网');
    assert.equal(campusList[0].recommended, true);
    assert.equal(campusList.find((x) => x.desc === 'WLAN').virtual, true);
    assert(!campusBins.some((b) => /powershell/i.test(b.bin)), '内置 ak-cap --net-info 正常时不应调用 powershell.exe');
    assert.deepEqual({ ...mockCampus.getLastEgressInfo() }, {
      ip: '10.30.112.101',
      name: '宽带连接',
      desc: 'WAN Miniport (PPPOE)',
      type: 'Ppp',
      up: true,
    });

    // E1b) ETW 后端网卡枚举校验：首项为 etw:all（推荐）+ 物理网卡项，且零 PowerShell
    const etwMockList = await mockCampus.listInterfaces(true, nativeCapPath, 'etw');
    assert.equal(etwMockList[0].name, 'etw:all', 'ETW 模式首项应为 etw:all 全部网卡');
    assert.equal(etwMockList[0].recommended, true);
    assert.equal(etwMockList[0].backend, 'etw');
    assert(etwMockList.some((x) => x.name === 'etw:7' && x.desc === '以太网'), 'ETW 模式应附带单网卡选项');

    // E1c) 缓存隔离校验：Npcap -D 为空且 auto 自动回退 ETW 时，绝不污染 npcap 缓存槽
    const mockAdminOnlyNpcap = makeMockNetList(
      {
        egress: '192.168.1.3',
        admin: false,
        rows: [{ ifIndex: 7, name: '以太网', desc: 'Realtek PCIe GbE', type: 'Ethernet', ip: '192.168.1.3', up: true }],
      },
      [],
      true,
    );
    const autoFallbackList = await mockAdminOnlyNpcap.listInterfaces(false, nativeCapPath, 'auto');
    assert.equal(autoFallbackList[0].name, 'etw:all', 'Npcap -D 为空时 auto 应自动回退 ETW 列表');
    const strictNpcapList = await mockAdminOnlyNpcap.listInterfaces(false, nativeCapPath, 'npcap');
    assert.equal(strictNpcapList.length, 0, '紧随其后切到 npcap 后端时不应读到被 auto 污染的 etw 缓存');

    // E2) 纯桥接宽带 PPPoE：物理以太网无 DHCP（169.254.x 但链路 Up），仍应排在 WAN Miniport 之前
    const mockBridge = makeMockNetList({
      egress: '100.64.10.2',
      admin: true,
      rows: [
        { ifIndex: 12, name: '宽带连接', desc: 'WAN Miniport (PPPOE)', type: 'Ppp', ip: '100.64.10.2', up: true },
        { ifIndex: 7, name: '以太网', desc: 'Realtek PCIe GbE Family Controller', type: 'Ethernet', ip: '169.254.12.34', up: true },
        { ifIndex: 9, name: 'WLAN', desc: 'Intel Wi-Fi 6', type: 'Wireless80211', ip: '169.254.79.77', up: false },
      ],
    });
    const bridgeList = await mockBridge.listInterfaces(true, nativeCapPath, 'npcap');
    assert.equal(bridgeList[0].desc, '以太网', '桥接 PPPoE 下 Up 的物理以太网（169.254）不应被 WAN Miniport 抢占');
    assert.equal(bridgeList[0].virtual, false);
    assert.equal(bridgeList.find((x) => x.desc === 'WLAN').virtual, true);

    // F) live-capture.ps1 语法校验
    const psCheck = spawnSync(
      'powershell.exe',
      [
        '-NoProfile',
        '-Command',
        `$err=$null; [void][System.Management.Automation.Language.Parser]::ParseFile('${path.join(root, 'scripts', 'live-capture.ps1').replace(/'/g, "''")}',[ref]$null,[ref]$err); if($err.Count){$err | ForEach-Object{$_.Message}; exit 1}`,
      ],
      { encoding: 'utf8', windowsHide: true },
    );
    assert.equal(psCheck.status, 0, `live-capture.ps1 语法错误：${psCheck.stdout} ${psCheck.stderr}`);
    console.log('PASS Start-Process tricky path quoting, elevated direct spawn, fast stop on startup failure, and live-capture.ps1 syntax');
  } finally {
    fs.rmSync(tmpBase, { recursive: true, force: true });
  }
}

async function testSessionZeroNpcapFallback() {
  const Module = require('node:module');
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-etw-session-'));
  const origLoad = Module._load;
  const startedOpts = [];
  const statuses = [];
  const logs = [];
  let etwStats, etwWarmup = true;
  try {
    const sessionModPath = require.resolve('../dist/live/session');
    delete require.cache[sessionModPath];
    Module._load = function (request, parent, isMain) {
      if (parent && parent.filename === sessionModPath && request === './capture') {
        return {
          npcapPresent: () => false,
          etwAvailable: () => true,
          normalizeCaptureBackend: (v) => (v === 'npcap' || v === 'etw' || v === 'auto' ? v : 'auto'),
          findCapturer: () => ({ exe: 'ak-cap.exe', kind: 'builtin' }),
          checkProcessElevated: async () => true,
          listInterfaces: async (_f, _e, backend) => {
            assert.equal(backend, 'etw', '无 Npcap 时应按 etw 后端枚举接口');
            return [
              { index: 0, name: 'etw:all', desc: '全部网卡（Windows 原生免驱动）', ip: '192.168.1.3', virtual: false, recommended: true, backend: 'etw' },
            ];
          },
          LiveCapture: class {
            constructor(opts) {
              startedOpts.push(opts);
              this.pcapFile = path.join(opts.dir, 'battle.pcapng');
              this.logFile = path.join(opts.dir, 'live-capture.log');
            }
            start() {
              fs.mkdirSync(path.dirname(this.pcapFile), { recursive: true });
              fs.writeFileSync(this.pcapFile, Buffer.alloc(48));
            }
            status() {
              return { status: 'running', detail: 'ak-cap pid=999 (backend=etw, linktype=101, ifIndex=0)', pcap: this.pcapFile, updatedAt: null, etwStats, etwWarmup };
            }
            async waitRunning() {
              return this.status();
            }
            async stop() {
              return { status: 'stopped', detail: 'ok', pcap: this.pcapFile, updatedAt: null };
            }
          },
        };
      }
      return origLoad.call(this, request, parent, isMain);
    };

    const { LiveSession } = require(sessionModPath);
    const session = new LiveSession('fake.ps1', 'ak-cap.exe');
    session.on('status', (st) => statuses.push(st));
    // 故意传入旧的 Npcap 设备名，验证切到无 Npcap ETW 时不会报错而是自动回退 etw:all
    await session.start({
      ifName: '\\Device\\NPF_{STALE}',
      onLog: (level, message, meta) => logs.push({ level, message, meta }),
      captureHealthIntervalMs: 0,
      continuous: true,
      recordVideo: false,
      dataDir: tmp,
      recordsDir: tmp,
      scriptDir: tmp,
    });
    assert.equal(startedOpts.length, 1);
    assert.equal(startedOpts[0].backend, 'etw');
    assert.equal(startedOpts[0].ifName, 'etw:all');
    assert(statuses.some((s) => s.phase === 'waiting' && /Windows 原生免驱动/.test(s.message)));
    session.pump();
    assert(!statuses.some(s => s.message.includes('暂未捕获对局数据')));
    etwStats = 'events=100';
    session.pump();
    assert(!logs.some(l => l.message === 'ETW capture health'));
    etwWarmup = false;
    etwStats = 'events=203763 wifi=203763 portMatched=0 written=0';
    session.pump();
    session.pump();
    assert.equal(statuses.filter(s => s.phase === 'waiting' && s.message.includes('暂未捕获对局数据')).length, 1);
    const reports = logs.filter(l => l.message === 'ETW capture health');
    assert.equal(reports.length, 1);
    assert.equal(reports[0].level, 'warn');
    assert.deepEqual(reports[0].meta, { stats: etwStats, pcapBytes: 48 });
    await session.stop();

    // 额外校验：有 Npcap 但 -D 为空在 auto 下降级返回 ETW 列表时，既能保留手选 etw:7，也能丢弃过期 NPF 设备名
    delete require.cache[sessionModPath];
    const autoFallbackOpts = [];
    Module._load = function (request, parent, isMain) {
      if (parent && parent.filename === sessionModPath && request === './capture') {
        return {
          npcapPresent: () => true,
          etwAvailable: () => true,
          normalizeCaptureBackend: (v) => (v === 'npcap' || v === 'etw' || v === 'auto' ? v : 'auto'),
          findCapturer: () => ({ exe: 'ak-cap.exe', kind: 'builtin' }),
          checkProcessElevated: async () => true,
          listInterfaces: async () => [
            { index: 0, name: 'etw:all', desc: '全部网卡（Windows 原生免驱动）', ip: '192.168.1.3', virtual: false, recommended: true, backend: 'etw' },
            { index: 7, name: 'etw:7', desc: '以太网', ip: '192.168.1.3', virtual: false, recommended: false, backend: 'etw' },
          ],
          LiveCapture: class {
            constructor(opts) {
              autoFallbackOpts.push(opts);
              this.pcapFile = path.join(opts.dir, 'battle.pcapng');
              this.logFile = path.join(opts.dir, 'live-capture.log');
              this.hotkeyFile = path.join(opts.dir, 'hotkeys.jsonl');
            }
            setForegroundCapture() {}
            setEscapeCapture() {}
            start() {
              fs.mkdirSync(path.dirname(this.pcapFile), { recursive: true });
              fs.writeFileSync(this.pcapFile, Buffer.alloc(48));
            }
            status() {
              return { status: 'running', detail: 'ak-cap pid=1001 (backend=etw, linktype=101, ifIndex=7)', pcap: this.pcapFile, updatedAt: null };
            }
            async waitRunning() { return this.status(); }
            async stop() { return { status: 'stopped', detail: 'ok', pcap: this.pcapFile, updatedAt: null }; }
          },
        };
      }
      return origLoad.call(this, request, parent, isMain);
    };
    const { LiveSession: FallbackSession } = require(sessionModPath);
    const s1 = new FallbackSession('fake.ps1', 'ak-cap.exe');
    await s1.start({ ifName: 'etw:7', continuous: true, recordVideo: false, dataDir: tmp, recordsDir: tmp, scriptDir: tmp });
    assert.equal(autoFallbackOpts.at(-1).backend, 'etw');
    assert.equal(autoFallbackOpts.at(-1).ifName, 'etw:7', 'auto 降级 ETW 时应保留用户手动选中的 etw:7');
    await s1.stop();

    const s2 = new FallbackSession('fake.ps1', 'ak-cap.exe');
    await s2.start({ ifName: '\\Device\\NPF_{GONE}', continuous: true, recordVideo: false, dataDir: tmp, recordsDir: tmp, scriptDir: tmp });
    assert.equal(autoFallbackOpts.at(-1).backend, 'etw');
    assert.equal(autoFallbackOpts.at(-1).ifName, 'etw:all', 'auto 降级 ETW 时应自动丢弃旧 NPF 名称避免报错阻断');
    await s2.stop();

    delete require.cache[sessionModPath];
    console.log('PASS LiveSession zero-Npcap automatic ETW fallback (incl. auto-downgrade cache/ifName isolation)');
  } finally {
    Module._load = origLoad;
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

(async () => {
  await testCaptureLaunchAndFastStop();
  await testSessionZeroNpcapFallback();
  assert(fs.existsSync(exe), `缺少 ${exe}，请先执行 npm run build:cap`);
  const capInfo = findCapturer(exe);
  assert(capInfo && capInfo.kind === 'builtin' && path.resolve(capInfo.exe) === path.resolve(exe));

  const ver = execFileSync(exe, ['--version'], { encoding: 'utf8' }).trim();
  assert(ver.startsWith('ak-cap 0.4.5'), `意外版本号：${ver}`);
  assert(/etw=(ready|missing)/.test(ver), `版本号应包含 ETW 就绪态：${ver}`);
  const isAdm = execFileSync(exe, ['--is-admin'], { encoding: 'utf8' }).trim();
  assert(isAdm === '0' || isAdm === '1', `ak-cap --is-admin 应输出 0 或 1，实际 ${isAdm}`);
  const netInfoRaw = execFileSync(exe, ['--net-info'], { encoding: 'utf8' }).trim();
  const netInfo = JSON.parse(netInfoRaw);
  assert(Array.isArray(netInfo.rows) && typeof netInfo.admin === 'boolean', 'ak-cap --net-info 应返回有效网卡 JSON');
  // 静态防误报审计：ak-cap.exe 与 ak-win.exe 均不得导入 GetAsyncKeyState / SetWindowsHookEx 等键盘轮询/钩子 API
  const winExe = path.join(root, 'bin', 'ak-win.exe');
  for (const binPath of [exe, ...(fs.existsSync(winExe) ? [winExe] : [])]) {
    const rawBin = fs.readFileSync(binPath);
    assert(!rawBin.includes(Buffer.from('GetAsyncKeyState')), `${path.basename(binPath)} 不应包含 GetAsyncKeyState 导入`);
    assert(!rawBin.includes(Buffer.from('SetWindowsHookEx')), `${path.basename(binPath)} 不应包含 SetWindowsHookEx 导入`);
  }
  console.log('PASS builtin capturer found:', ver, `isAdmin=${isAdm}`, `adapters=${netInfo.rows.length}`, '(zero keylogger API imports)');

  if (etwAvailable()) {
    const etwIfaces = await listInterfaces(true, exe, 'etw');
    assert(etwIfaces.length > 0 && etwIfaces[0].name === 'etw:all' && etwIfaces[0].recommended, 'ETW 枚举应返回 etw:all 推荐项');
    console.log(`PASS ETW zero-driver interface list: ${etwIfaces.length} entries (default=${etwIfaces[0].name})`);
  }

  if (!npcapPresent()) {
    console.log('SKIP live Npcap checks (Npcap not installed on this machine)');
    return;
  }

  const ifaces = await listInterfaces(true, exe);
  assert(ifaces.length > 0, 'ak-cap -D 应至少枚举出 1 张网卡');
  assert(ifaces.some((i) => i.recommended), '应能选出推荐网卡');
  const egressInfo = getLastEgressInfo();
  console.log(
    `PASS ak-cap -D + listInterfaces: ${ifaces.length} interfaces, recommended=${ifaces.find((i) => i.recommended)?.desc}, egress=${egressInfo ? `${egressInfo.ip}(${egressInfo.type ?? '?'})` : 'none'}`,
  );

  // 真实环回 TCP 抓包端到端校验（含 Unicode 输出路径 + --stop-file 优雅刷盘退出）
  const loopback = ifaces.find((i) => /loopback/i.test(i.name) || /loopback/i.test(i.desc));
  if (!loopback) {
    console.log('SKIP loopback capture check (Npcap Loopback adapter not enabled)');
    return;
  }

  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-cap-test-'));
  const pcap = path.join(tmp, '中文路径_battle.pcapng');
  const stopFile = path.join(tmp, 'live.stop');
  const statusFile = path.join(tmp, 'live-status.json');
  const logFile = path.join(tmp, 'live-capture.log');
  const hotkeyFile = path.join(tmp, 'hotkeys.jsonl');
  const escFlagFile = path.join(tmp, 'esc-capture.flag');

  const srv = net.createServer((sock) => {
    sock.on('data', () => {
      const f300 = makeFrame(300, Buffer.alloc(24, 1));
      const b302 = Buffer.alloc(16);
      b302[0] = 2; b302[1] = 7; b302[2] = 15; // R15 result
      sock.write(f300);
      sock.end(makeFrame(302, b302));
    });
  });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const port = srv.address().port;

  const child = spawn(exe, [
    '-q',
    '-i', loopback.name,
    '-f', `tcp port ${port}`,
    '-w', pcap,
    '--stop-file', stopFile,
    '--status-file', statusFile,
    '--log-file', logFile,
    '--tag', 'selftest',
    '--hotkey-file', hotkeyFile,
    '--esc-flag-file', escFlagFile,
  ], { stdio: ['ignore', 'pipe', 'pipe'] });

  let stderr = '';
  child.stderr.on('data', (d) => { stderr += d.toString(); });
  const exited = new Promise((r) => child.on('exit', (code) => r(code)));

  for (let i = 0; i < 40 && !fs.existsSync(pcap); i++) await new Promise((r) => setTimeout(r, 50));
  if (!fs.existsSync(pcap)) {
    child.kill();
    srv.close();
    fs.rmSync(tmp, { recursive: true, force: true });
    console.log('SKIP loopback capture (Npcap requires elevation):', stderr.trim());
    return;
  }

  for (let i = 0; i < 20; i++) {
    if (fs.existsSync(statusFile)) {
      const st = JSON.parse(fs.readFileSync(statusFile, 'utf8'));
      if (st.status === 'running') break;
    }
    await new Promise((r) => setTimeout(r, 50));
  }
  assert.equal(JSON.parse(fs.readFileSync(statusFile, 'utf8')).status, 'running', '原生 ak-cap 应直接写出 running 状态文件');

  const tail = new PcapngTail(pcap);
  const tracker = new FlowTracker(port);
  const lifecycle = new BattleLifecycleDetector({ resultGraceMs: 100, closeAfterResultMs: 50 });
  const frames = [];
  const events = [];

  const cli = net.createConnection({ host: '127.0.0.1', port }, () => {
    cli.resume();
    cli.write(makeFrame(5, Buffer.from('handshake-payload')));
  });
  await new Promise((r) => cli.on('close', r));
  await new Promise((r) => setTimeout(r, 250));

  for (const pkt of tail.readNew()) {
    const ip = l3Of(pkt.linktype, pkt.data);
    const tcp = tcpOf(ip);
    if (!tcp) continue;
    tracker.push({ ts: pkt.ts, src: tcp.src, sport: tcp.sport, dst: tcp.dst, dport: tcp.dport, seq: tcp.seq, flags: tcp.flags, payload: tcp.payload }, frames, events);
  }

  fs.writeFileSync(stopFile, 'stop');
  const code = await exited;
  srv.close();

  assert.equal(code, 0, `ak-cap 退出码应为 0，stderr=${stderr}`);
  const finalStatus = JSON.parse(fs.readFileSync(statusFile, 'utf8'));
  assert.equal(finalStatus.status, 'stopped', '优雅退出后应写入 stopped 状态');
  assert.equal(finalStatus.tag, 'selftest');
  const capLogText = fs.readFileSync(logFile, 'utf8');
  assert.match(capLogText, /ak-cap 0\.4\.5 started/);
  assert.match(capLogText, /running:/);
  assert.match(capLogText, /done:/);
  const offlinePkts = readPcapng(fs.readFileSync(pcap));
  assert(offlinePkts.length >= 6, `预期至少抓到 6 个 TCP 包，实际 ${offlinePkts.length}`);
  assert(frames.some((f) => f.dir === 'c2s' && f.msg === 5), '应实时解出 c2s:5 握手帧');
  assert(frames.some((f) => f.dir === 's2c' && f.msg === 300), '应实时解出 s2c:300 棋子表帧');
  assert(frames.some((f) => f.dir === 's2c' && f.msg === 302), '应实时解出 s2c:302 结算帧');
  assert(events.some((e) => e.kind === 'syn'), '应捕获 TCP SYN 事件');
  assert(events.some((e) => e.kind === 'fin'), '应捕获 TCP FIN 事件');

  const actions = lifecycle.ingest({
    frames,
    flowEvents: events,
    hadBattleTraffic: true,
    activeFlowCount: tracker.activeFlowCount,
    now: 1000,
  });
  assert(actions.some((a) => a.type === 'start' && a.midJoin === false), '应自动触发正常开局');
  assert(actions.some((a) => a.type === 'ending' && a.reason === 'result'), '应自动触发结算收尾');
  const endActs = lifecycle.tick(1100);
  assert(endActs.some((a) => a.type === 'end' && a.reason === 'result'), '宽限期后应自动结束');

  // 顺带验证物理以太网（linktype=1）启动时会自动把 BPF 扩展为含 pppoes 兼容规则
  const phys = ifaces.find((i) => i.recommended && !i.virtual && !/loopback/i.test(`${i.name} ${i.desc}`));
  if (phys) {
    const tmpEth = fs.mkdtempSync(path.join(os.tmpdir(), 'ak-cap-pppoe-'));
    const ethPcap = path.join(tmpEth, 'eth.pcapng');
    const ethStop = path.join(tmpEth, 'eth.stop');
    const ethStatus = path.join(tmpEth, 'eth-status.json');
    const ethLog = path.join(tmpEth, 'eth.log');
    const ethChild = spawn(exe, [
      '-q',
      '-i', phys.name,
      '-f', 'tcp portrange 6000-6009 or tcp portrange 6100-6109',
      '-w', ethPcap,
      '--stop-file', ethStop,
      '--status-file', ethStatus,
      '--log-file', ethLog,
      '--tag', 'pppoe-check',
    ], { stdio: ['ignore', 'pipe', 'pipe'] });
    const ethExited = new Promise((r) => ethChild.on('exit', (c) => r(c)));
    for (let i = 0; i < 40; i++) {
      if (fs.existsSync(ethStatus)) {
        const st = JSON.parse(fs.readFileSync(ethStatus, 'utf8'));
        if (st.status === 'running' || st.status === 'error') break;
      }
      await new Promise((r) => setTimeout(r, 50));
    }
    fs.writeFileSync(ethStop, 'stop');
    const ethCode = await ethExited;
    if (ethCode === 0 && fs.existsSync(ethLog)) {
      const ethLogText = fs.readFileSync(ethLog, 'utf8');
      if (/linktype=1\b/.test(ethLogText)) {
        assert.match(
          ethLogText,
          /filter=\[\(tcp portrange 6000-6009 or tcp portrange 6100-6109\) or \(pppoes and \(tcp portrange 6000-6009 or tcp portrange 6100-6109\)\)\]/,
          `以太网 linktype=1 应自动启用 pppoes 兼容 BPF，实际日志：${ethLogText}`,
        );
        console.log('PASS ethernet linktype=1 auto-expands BPF with pppoes fallback');
      }
    }
    fs.rmSync(tmpEth, { recursive: true, force: true });
  }

  fs.rmSync(tmp, { recursive: true, force: true });
  console.log(`PASS real live Npcap loopback capture via 34KB ak-cap.exe (${offlinePkts.length} pkts, ${frames.length} frames, SYN+FIN, clean stop-file exit)`);
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
