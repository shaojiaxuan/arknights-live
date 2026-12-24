# 参与贡献（Contributing Guide）

欢迎给 **Arknights Live** 提交 Bug 反馈、数据校正或 Pull Request！为了让评审更顺畅、减少反复返工，请先花 2 分钟过一遍以下约定。

---

## 一、先选对提交渠道（主程序 vs 战斗模拟器）

| 改动类型 | 目标仓库与分支 | 说明 |
| :--- | :--- | :--- |
| **主程序、UI、抓包、复盘、打包与脚本**（不改战斗推演内核） | 本仓库 `c-x-b/arknights-live`：<br>• 小修 / 独立改进 → **`main`**<br>• 大版本关联特性（如当前 v0.3.0 复盘/更新）→ 对应集成分支（如 **`feat/v0.3-career`**） | 超过 ~500 行或涉及界面结构调整的大改，建议先开 Issue 对齐交互与拆分方案（例如拆成「数据层 PR」+「UI 层 PR」）。 |
| **战斗模拟器机制修复**（干员技能、敌人/首领机制、盟约、伤害与攻速公式等） | **首选**：直接向上游 [sganggs/Stronghold-Protocol](https://github.com/sganggs/Stronghold-Protocol) 的 **`dev`** 分支提 PR<br>**次选（中转通道）**：向 [c-x-b/Stronghold-Protocol](https://github.com/c-x-b/Stronghold-Protocol) 的 **`live/sim-fixes`** 分支提 PR | **请勿在本仓库直接修改 `vendor/stronghold-sim/`**。该目录由 `npm run sync-sim` 从上游单向裁剪同步，直接修改会被下次同步覆盖且无法运行上游 6 版本 Golden 校验。 |

### 模拟器中转通道说明（`c-x-b/Stronghold-Protocol:live/sim-fixes`）
如果你在使用 Arknights Live 时发现了模拟器机制问题、但不熟悉上游 6 版本 Golden 与 17 项 CI 流程，可以向中转分支提交：
- **一机制一原子 PR**：仅含纯代码改动与针对性单元测试，**不要包含 `test/golden/*.json` 改动**；
- **附机制依据**：客户端配置表字段 / PRTS 原文 / 实机录屏或脱敏数值摘要（至少提供其一）；
- 维护者会用本地实机录包跑全量回归，确认无回退后先同步进本仓库给玩家使用，并在补齐 6 版本 Golden 后转交上游 `dev`（PR 正文保留原实现贡献者署名）。

---

## 二、5 条仓库红线（PR 自动 CI 会检查）

1. **禁止手改 `vendor/stronghold-sim/`**：模拟器改动请走上方双轨通道；本仓库仅接受 `npm run sync-sim`（同步更新 `UPSTREAM.json`）产生的同步提交。
2. **图片素材放 `assets/`，不要放进 `ui/`**：`dist/ui/` 会完整打进每次增量补丁（受 5 MiB 体积上限约束）。新增图片请放入 `assets/` 对应子目录，通过 `assetsBase` 加载，并在 [ASSETS.md](./ASSETS.md) 登记来源与版权声明。
3. **新增落盘或联网功能必须默认关闭（opt-in）且零隐私泄露**：默认状态下不得向用户目录写无上限文件或发起未授权联网请求；任何日志、账本与公开样例不得包含玩家 UID、昵称、会话 Token 或原始认证帧。
4. **禁止提交原始抓包与游戏音频/解包素材**：不要提交 `.pcap` / `.pcapng` / 音频文件 / `.ab` 资源或个人完整录像；公开测试样例统一经 `npm run sanitize -- <in> <out> --anonymize` 脱敏后放最小集于 `scripts/fixtures/records/`。
5. **提交信息与合入方式**：
   - 保持提交信息简明清晰（不添加 `Co-Authored-By:` 等自动署名尾行）；
   - 本仓库外部 PR 默认采用 **Squash and merge** 合入。

---

## 三、本地开发与提交前验证

```bash
# 安装依赖（Linux/无 Electron 缓存环境可加 ELECTRON_SKIP_BINARY_DOWNLOAD=1）
npm ci

# 构建主进程 + 前端 UI + UI 类型检查
npm run build
npm run typecheck:ui

# 跨平台核心测试（无需私有录像；Windows 含原生编译与抓包测试）
npm test
```

- **Windows 完整验证**：如有 MinGW-w64 `gcc` 或 MSVC `cl`，建议同时运行 `npm run build:native` 与 `npm run test:etw`。
- **引擎公开样例回归**：可使用 `npm run test:engine` 校验公开 `scripts/fixtures/records/` 样例（缺少私有录像的用例会自动跳过）。
- 提交 PR 后，GitHub Actions（`.github/workflows/ci.yml`）会自动运行 PR 护栏、Linux 跨平台测试与 Windows 原生构建自检，确保绿灯即可等待评审。
