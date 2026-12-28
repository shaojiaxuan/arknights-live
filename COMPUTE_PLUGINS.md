# REQ-023 计算插件协议 v1

未启用计算插件时，实时和回放继续共用 `builtin:stronghold-js` 的工作队列、Boss 和限伤通道。提案复核按需运行，界面暂不提供自动搜阵。

## 安装与授权

插件目录由设置页打开。每个子目录与插件 ID 同名，内含 `plugin.json` 和一个不超过 4 MiB 的自包含 Node 脚本（`.cjs` 或 `.mjs`）。禁用路径穿越和符号链接。示例清单如下。

```json
{
  "id": "sample-sim",
  "name": "本地推演",
  "version": "1.0.0",
  "apiVersion": 1,
  "kind": "sim-backend",
  "entry": "worker.cjs",
  "permissions": ["sim:run"]
}
```

提案插件改用 `formation-proposer` 和 `formation:propose`。每类最多启用一个。计算插件默认关闭，启用时需确认来源及内容指纹，清单或脚本变更后需重新授权。仅安装可信代码。独立进程**没有操作系统沙箱**，能以当前用户权限访问本机资源。插件应自行清理派生资源，不应启动常驻子进程。

## NDJSON

主进程惰性拉起插件。每行一条 UTF-8 JSON 消息，单行上限 4 MiB。stdout 只输出协议，日志写 stderr。请求按 id 配对，可并发。握手和单次调用各有 5 秒期限，进度不续期。

```json
{"id":1,"method":"hello","params":{"protocol":1}}
{"id":1,"result":{"protocol":1,"kind":"sim-backend","capabilities":{"gameVersions":["*"],"modes":["*"],"regular":true,"boss":true,"probe":true}}}
```

- 能力列表匹配快照的 gameVersion 和 modeId，星号含未知值。清单的 compat.gameVersions 另行限制版本。R1–13 要求 regular，R14–15 同时要求 boss 与 probe。提案插件以自己的 kind 握手，声明 regular，boss 和 probe 可设为 false。
- `simulate` 的 params 含 snapshot、seeds、seedOffset、priority。终态发 `{"id":2,"result":...}`，result 直接使用常规 SimResult 或带 limits 数组的 BossPrediction。类型见 src/main/sim-service.ts。主程序按请求补齐视角，忽略插件实绩，不将外置结果写入内置校准账本或与内置原始样本混合。
- Boss 可多次发 `{"id":2,"progress":{"type":"bossProgress","progress":{"seconds":12,"damage":100,"remaining":42}}}`。另支持 progress 为 `{type:"limits",limits:BossLimitRow[]}` 或 `{type:"boss",boss:BossPrediction}`，后者表示第一遍结果。
- `propose` 的 params 只含 snapshot。result 为至多 8 组换位，例如 `[{"moves":[{"uid":1,"x":3,"y":1},{"uid":2,"x":2,"y":1}]}]`。只允许置换当前干员占用的格子。原阵和候选阵由内置引擎同种子复核，逐盟约和干员保护叠层，平均漏怪、平均扣血、清场率均不得变差，且至少一项严格改善。
- `{"id":2,"method":"cancel"}` 要求停止该任务，可回复 result 为 null。取消后的迟到消息被丢弃。能力不符只跳过本次，超时、异常退出、协议错误或 `{"id":2,"error":"..."}` 使当前会话熔断。推演改用内置，提案保留原阵。设置页可查看原因并重载重试。

参考 scripts/test-compute.mjs 和 scripts/test-plugin-rpc.mjs 中的可运行示例。
