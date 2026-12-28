<div align="center">

# Arknights Live

**《明日方舟》「卫戍协议」对局实时悬浮层、旁路记录回放与战前战斗推演助手**

[![Platform](https://img.shields.io/badge/platform-Windows%20x64-0078D4?style=flat-square)](#快速上手普通玩家)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0--or--later-blue?style=flat-square)](./LICENSE)
[![Release](https://img.shields.io/github/v/release/c-x-b/arknights-live?style=flat-square&label=release)](https://github.com/c-x-b/arknights-live/releases)
[![Sim Core](https://img.shields.io/badge/sim%20core-Stronghold--Protocol-orange?style=flat-square)](https://github.com/sganggs/Stronghold-Protocol)

</div>

> **安全与非商业同人声明**
> - **纯只读旁路工具**：本工具仅通过 Windows 原生免驱动 ETW（`ndiscap.sys`）或 Npcap 对网络流量进行**旁路被动嗅探**与本地状态还原，**不注入游戏进程、不读取/修改游戏内存、不修改系统 `hosts`、不安装根证书、不拦截 HTTPS、不执行任何自动操作或脚本挂机**。抓包进程异常或关闭不会影响游戏正常连接与延迟。（源码/开发态另含完全可选的森空岛只读战绩查询模块，默认不启用且常规用户发行版已剥离。）
> - **内置隐私脱敏**：落盘 `.jsonl` 对局记录时自动清空认证握手帧（`c2s:5`）中的 UID / 对局 ID / 会话 Token，剔除无关社交帧（点赞/表情），并对记录头来源路径做去目录化处理；如需公开分享录包或提交 Issue，可使用 `npm run sanitize -- <in.jsonl> <out.jsonl> --anonymize` 进一步匿名化 `300/802` 中的玩家 UID、昵称与 `#编号`。
> - **版权归属**：本项目为免费、非商业的玩家自制同人工具，与上海鹰角网络科技有限公司（Hypergryph）无关联。《明日方舟》游戏美术资源与静态游戏数据著作权归上海鹰角网络科技有限公司所有，来源与权属详见 [ASSETS.md](./ASSETS.md)。源代码以 [GPL-3.0-or-later](./LICENSE) 许可开源。

---

## 核心特性

### 1. 实战三窗口战术界面（Preact + Vite + Electron）
- **Game Overlay（透明置顶悬浮层）**：精准贴合《明日方舟》游戏客户区（全屏 / 窗口模式共用同一套布局，支持**四角透视校准**）。默认 100% 鼠标穿透不影响游戏操作，光标悬停在交互卡片时自动放行：
  - **赛前 Ban 位与干员池**：实时解析匹配/房间阶段 Ban 池与当前可刷干员组合提示。
  - **本波 / 后续敌情与战场路径投影**：悬停敌人即可直接在游戏棋盘上方实时投影怪物行进路线，并区分悬赏额外怪。
  - **战前 30Hz 战斗推演**：休整期后台多核蒙特卡洛推演本回合漏怪风险、关键干员阵亡率与赏金收益提示。
  - **灵巧覆盖**在休整期检查本方全部已部署干员。悬停提示可看覆盖格和漏吃位置。达到 40 层后覆盖对角，层数未同步时只提示确定漏吃的干员。
  - **R14 / R15 Boss 预测**在休整期显示当前座位的总伤、血池占比、排名和阵亡预警。长局先显示模拟进度，首遍完成后再追加一遍。区间为两遍的最小和最大值，击杀均时只统计成功击杀的样本。队友阵容未同步时按已知阵容推演。作战时切至实时输出条，R15 休整期可直点回看 R14 战报。
  - **单击限伤**按向上取整后的伤害判定。27 万起黄警，30 万起红警。触限整击取消，次数和理论损失按两遍累计。翻页可看各干员技能的峰值与拐源。去拐值在同一帧移除识别到的外部增益、装备和盟约，并保留当时的技能与敌人状态。拆拐后整场战斗的时间、目标和触发顺序都可能改变。
- **SideRail（外侧窄侧栏）**：游戏窗口化且侧边留空 ≥ 112 px 时自动贴靠在游戏外侧（不抢焦点），实时展示极简 Ban 位胶囊、本回合新增盟约叠层、整局协防漏怪/保血统计；游戏全屏时自动切换为顶部悬浮下拉栏接管。
- **Studio（启动器与完整回放分析台）**：**监听与回放双管线解耦**——后台持续监听记录新对局的同时，也能随时打开历史 `.jsonl` 对局进行复盘：
  - 回合分段彩色时间轴，一键跳转任意回合，支持 `1× / 2× / 4× / 8×` 倍速、单步步进与自动快进作战。
  - 完整还原 5×9 棋盘、朝向、精锐、备战席、溢出装备、商店货架、盟约层数归因曲线与协防明细。

### 2. 纯旁路被动抓包 & 轻量自研原生组件
- **内置 `ak-cap.exe`（轻量 C 原生抓包器）**：支持 **Npcap 优先 + Windows 原生免驱动 ETW（系统自带 `ndiscap.sys`）自动兜底**，**无需安装 Wireshark、无需 Python，未装 Npcap 也可开箱即用**。单次 UAC 授权后即可持续监听连打多局，自动通过 TCP 流重组识别开局、切换与结算并落盘 `.jsonl` 原始帧记录。
- **内置 `ak-win.exe`（~35 KB Win32 原生工具）**：纯系统 API 实现窗口枚举、WGC / `PrintWindow` / `ScreenDC` 抓帧与 GDI+ 编码，零第三方 DLL 依赖；支持按需勾选同步录屏（默认关闭，有 `ffmpeg` 输出 H.264 MP4，无 `ffmpeg` 自动降级 MJPEG-AVI）。

### 3. 内置开箱即用的 30Hz 战斗推演核心
- 通过 `scripts/sync-sim-engine.mjs` 从开源模拟器 [Stronghold-Protocol](https://github.com/sganggs/Stronghold-Protocol) 精简提取最小无头纯 JS 推演内核与三期数据（`vendor/stronghold-sim/`，零 npm 运行时依赖，多线程 Worker 池并行跑多组随机种子），下载便携包即可开箱使用，亦支持通过 `SP_ROOT` 环境变量指向外部本地模拟器目录。

### 4. 免安装便携分发与轻量增量补丁

默认补丁支持从 v0.2.1 起的同底座版本跨版升级。发布流程会拦截超过 5 MiB 的补丁。资源基线 `scripts/patch-assets.json` 提取自 v0.2.1 发布清单中所有 `assets/` 文件的 SHA-256。更换 Electron 底座时需用新完整包的清单重新生成基线。
- 采用 `asar: false` 平铺目录与文件级 SHA-256 清单（`app-manifest.json`）：
  - 首次使用下载完整便携包 `arknights-live-<ver>-win-x64.zip` 解压即用；
  - 同底座小版本升级只需下载体积仅几 MB 的 `arknights-live-<ver>-patch-win-x64.zip` 解压覆盖根目录，个人对局记录与配置独立存于 `%APPDATA%\arknights-live`，绝不被覆盖。

---

### 5. 站位求解（实验，本 fork 新增）
- 休整期在推演卡底部点 **「求解」**：用 arknights-live 识别到的本回合局面（地图、模式、敌人波次、场上和整备区干员、装备、盟约层数、当前站位），交给 [AlphaArk](https://github.com/Archettto/alpha-ark) 的**站位生成器**（placement-v0.2.0）给出十几个候选，**打分器**（placement-scorer-v0.1.0）预估，再用复刻版战斗模拟把每个候选各打 8 局，按模拟成绩排序。
- 推荐站位比当前站位至少好 0.5 分（约少掉 0.5 点血）时，推演卡列出要挪的干员，棋盘上用绿框、箭头和朝向三角投影出「从哪格挪到哪格、朝哪」；差距在误差内时只提示「不用挪」。**只做计算，不替你操作游戏。**
- 求解器是 Rust 命令行程序（`native/placement-solver`，AlphaArk 引擎 + 新增的 `src/place.rs`），运行时数据和模型在 `vendor/placement-solver`。普通回合可用；首领回合（14、15）暂不支持。
- 限制：战斗是复刻版的模拟，和实机仍有出入；干员技能和模组按 AlphaArk 的固定配置，不是你的实际养成；生成器只按「复奏」策略训练过；选择自编干员和召唤物没有接入。模型权重为 **CC BY-NC 4.0，仅限个人非商业使用**。

## 快速上手（普通玩家）

1. **下载并运行（免装 Npcap 开箱即用）**：前往 [GitHub Releases](https://github.com/c-x-b/arknights-live/releases) 下载最新 `arknights-live-<ver>-win-x64.zip`，解压到任意非系统只读目录，双击运行 `arknights-live.exe`。Windows 10/11 未装 Npcap 时会自动使用系统内置原生免驱动抓包（如需更低高带宽负载，也可选装 [npcap.com](https://npcap.com/#download) 官方驱动，无需 Wireshark）。
2. **开始监听**：打开《明日方舟》并进入卫戍协议，在 Studio 主界面点击 **「开始使用」**（确认一次 UAC 授权），悬浮层与侧栏会自动贴合游戏窗口；每局结束自动保存对局记录并继续待机等待下一局。

### 常用快捷键

| 快捷键 | 作用 |
| :---: | :--- |
| `F9` | 切换悬浮层**布局编辑态**（解锁拖拽各挂件、进入棋盘四角透视校准 / 重置布局） |
| `F10` | 呼出/收起全屏顶隙栏或切换一键隐屏 |
| `` ` `` | 快速展开 / 收起敌情预览面板 |
| `F8` | 局内打点（在时间轴与 `markers.jsonl` 记录当前时刻与上下文，便于赛后复盘） |
| `Esc` | 仅在悬浮层弹窗或顶隙栏展开时关闭对应面板，平时不拦截游戏 `Esc` |

---

## 工作原理与架构

```text
  游戏网络流量（TCP 6000-6009 房间服 / 6100-6109 战斗服，含本地代理回环自动旁路）
        │  纯旁路被动嗅探（Npcap / Windows 原生免驱动 ETW + ak-cap.exe）
        ▼
  PcapngTail ──► FlowTracker（TCP 序号重组）──► BattleLifecycleDetector
        │                                                │
        ▼                                                ▼
  LiveEngine（流式状态机，实机与回放 100% 共享）    自动落盘 records/*.jsonl
        ├──► Studio（启动器 / 回放分析台）
        ├──► GameOverlay（透明穿透悬浮层 + 棋盘路径投影）
        ├──► SideRail（外侧不抢焦点窄侧栏）
        └──► SimService ──► sim-worker-host（Stronghold-Protocol 30Hz 多线程推演）
```

### 目录结构

```text
arknights-live/
├── src/
│   ├── engine/              # 纯 TS 核心状态机（无 Electron 依赖）：pcapng / TCP 重组 / 协议解析 / 盟约 / 战斗与复盘
│   ├── live/                # 实机监听会话、Npcap / ETW 提权桥接、窗口追踪、录像编码
│   ├── main/                # Electron 主进程、三窗调度（Studio/Overlay/Rail）、推演服务、路径管理、可选森空岛只读客户端
│   └── tools/               # pcapng → jsonl 离线转换、静态表导出与自检 CLI
├── ui/
│   ├── studio/              # 启动器与全功能回放分析台（Preact + Vite）
│   ├── overlay/             # 透明穿透游戏悬浮层与各战术挂件
│   ├── rail/                # 游戏外侧窄侧栏
│   └── shared/              # 跨窗口共享组件、透视投影与路线求解器
├── native/
│   ├── ak-cap/              # 轻量被动抓包器 C 源码（Npcap 优先 + Windows 原生 ETW 兜底 + 代理回环）
│   └── ak-win/              # Win32 窗口枚举、WGC/GDI 抓帧与 GDI+ 编码 C 源码（编译 ~35 KB）
├── vendor/stronghold-sim/   # 从 Stronghold-Protocol 提取的最小无头 30Hz 推演内核（GPL-3.0）
├── data/                    # 多版本离线静态游戏表（默认最新 + data/versions/<ver>/）
├── assets/                  # 离线图像素材（头像 / 装备 / 敌人 / 盟约 / 地图，权属见 ASSETS.md）
├── scripts/                 # 构建、原生编译、打包/增量补丁、数据同步、离线推演诊断与自动化测试
└── .github/workflows/       # GitHub Actions Windows 自动构建、自检与 Release 工作流
```

---

## 从源码构建与开发

### 环境要求（Windows x64）
- **Node.js 22+**（本地推荐 Node 22 LTS 或 Node 24；GitHub Actions 发布工作流使用 Node 24，Electron 45 内置 Node 24）
- **C 编译器（源码编译内置原生工具必需）**：MinGW-w64 `gcc` 或 MSVC `cl`，用于执行 `npm run build:native` 编译 `native/ak-cap` 与 `native/ak-win`（若仅开发 UI/引擎而不重编原生工具，可直接运行 `npm run build && npm run app`）
- **Npcap 驱动**为可选项。免驱动监听约 90 秒仍未获取对局数据时，若已进入对局，可检查网卡或切换到 Npcap。尚未开局时可以继续等待。

### 常用命令

```powershell
# 安装依赖
npm install

# 编译主进程 + 前端 UI + 原生工具并启动应用
npm start

# 仅类型检查 / 构建
npm run typecheck:ui
npm run build
npm run build:native

# 打包 Windows 产物
npm run pack:dir          # 免安装目录：release/win-unpacked/arknights-live.exe
npm run pack:zip          # 便携压缩包：release/arknights-live-<ver>-win-x64.zip
npm run pack:patch        # 完整代码和模拟器，加上相对 v0.2.1 的累计资源差异
npm run release           # 或直接双击根目录 pack-release.bat 进入交互式打包向导
```

> 打包态数据目录默认落在 `%APPDATA%\arknights-live\`（可通过环境变量 `AK_DATA_DIR`、`AK_RECORDS_DIR` 覆盖）；源码开发态直接读写仓库下的 `records/`（已被 `.gitignore` 忽略）。

### 数据、素材与推演内核同步

```powershell
# 从本地 ArknightsGameData 同步卫戍协议静态表（支持 AK_GAMEDATA_DIR 环境变量）
npm run sync-data

# 从本地 Stronghold-Protocol 同步最小无头推演核心（支持 SP_ROOT 环境变量）
npm run sync-sim

# 拉取在线敌人图标 / 盟约图标 / 地图底图，以及本地头像与装备同步
node scripts/fetch-enemy-icons.js
node scripts/fetch-covenant-icons.js
node scripts/fetch-map-assets.js
node scripts/sync-assets.js
```

### 离线工具与自动化自检

```powershell
# 将本地 pcapng 转为可回放的 .jsonl 记录（默认剥离凭证，加 --anonymize 可额外匿名化玩家）
npm run record -- <battle.pcapng> records/<name>.jsonl --seat 1

# 对已有 .jsonl 执行隐私脱敏 / 公开分享匿名化（也支持 <dir> --in-place）
npm run sanitize -- records/<match>.jsonl records/<match>_share.jsonl --anonymize

# 核心自动化测试（零外部录包依赖，干净克隆可直接运行，需先 npm run build && npm run build:native）
npm test
npm run test:etw  # 在有 gcc 或 MSVC cl 的 Windows 终端中离线验证无线帧和开局识别
node scripts/test-battle-ports.js
node scripts/test-decisions.js

# 基于个人本地 records/*.jsonl 的模拟服务校验与离线推演诊断
node scripts/run-node22.js scripts/test-sim-service.mjs
npm run sim:diagnose -- records/<match>.jsonl
npm run sim:regression -- --all-sources --with-300
npm run sim:boss -- --all-sources
```

---

## 参与贡献、致谢与开源协议

欢迎提交 Issue 与 Pull Request，贡献规范、模拟器修复双轨通道及本地自检步骤请见 **[CONTRIBUTING.md](./CONTRIBUTING.md)**。

本项目的实现离不开以下开源项目与社区贡献者：
- **[Stronghold-Protocol](https://github.com/sganggs/Stronghold-Protocol)**（GPL-3.0-or-later）：提供内置 30Hz 无头战斗推演核心与卫戍协议机制实现
- **[AlphaArk](https://github.com/Archettto/alpha-ark)**（代码 GPL-3.0-or-later，模型权重 CC BY-NC 4.0）：站位生成器、打分器与 Rust 引擎（`native/placement-solver`、`vendor/placement-solver`）
- **[Kengxxiao/ArknightsGameData](https://github.com/Kengxxiao/ArknightsGameData)**：提供国服静态游戏数据表
- **[MaaAssistantArknights](https://github.com/MaaAssistantArknights/MaaAssistantArknights)**、[ArknightsGameResource](https://github.com/yuanyan3060/ArknightsGameResource)、[PRTS Wiki](https://prts.wiki)、[Tunlab](https://tunlab.cn)：提供社区整理的图标与地图底图参考

本项目源代码与内置推演核心按 **[GNU General Public License v3.0 or later](./LICENSE)** 协议开源；`assets/`、`data/` 与 `vendor/placement-solver/data/` 目录下的第三方游戏美术、社区地图底图与静态游戏数据**不适用** GPL-3.0 许可，其版权归属与权利人移除声明详见 **[ASSETS.md](./ASSETS.md)**；`vendor/placement-solver/models/` 下的模型权重按 CC BY-NC 4.0 授权，仅限个人非商业使用（见 `vendor/placement-solver/NOTICE.md`）。

副机可按 [正式版归档与全渠道分发说明](RELEASE_RELAY.md) 从 GitHub Release 补发，或按需启用中继和夸克保活。
