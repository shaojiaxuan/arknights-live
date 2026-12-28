# 从 GitHub 正式版分发

副机使用已发布的 GitHub Release。构建和创建 Release 仍由原发版流程负责。这里的版本号仅作示例。带写入的命令会修改真实渠道，请先检查预演结果。

## 准备

在受信任的本地工作副本使用 Node.js 22.17+ 或 24，安装锁文件中的开发依赖。副机若无需 Electron，可运行 `ELECTRON_SKIP_BINARY_DOWNLOAD=1 npm ci`。为 `release/` 留出完整 ZIP、可选安装包和解出的资源目录空间。使用本机文件系统，避免网络盘上的并发锁失效。

单独复制 `.env.release.example` 到 `.env.release`，Linux 上执行 `chmod 600 .env.release`。只向值班账号开放，凭证和完整日志都不要提交。环境变量优先于配置文件。所需配置如下。

| 用途 | 配置 |
| --- | --- |
| GitHub | 公共仓库默认匿名读取，可选只读 `GH_TOKEN` 或 `GITHUB_TOKEN` |
| 夸克 | `QUARK_COOKIE`、`QUARK_TARGET_DIR`，建议设置已永久分享的 `QUARK_SHARE_URL` |
| COS | `COS_BUCKET`、`COS_REGION`、`COS_SECRET_ID`、`COS_SECRET_KEY`，可选 `COS_PUBLIC_BASE_URL` |
| R2 | `R2_ENDPOINT`、`R2_BUCKET`、`R2_ACCESS_KEY_ID`、`R2_SECRET_ACCESS_KEY`、`R2_PUBLIC_BASE_URL` |

对象存储账号需能读取稳定版入口、查询对象并写入发布路径。两个公开源均需能直接 GET 和 HEAD。若版本目录已由 GitHub Actions 发布，等工作流结束后再补推。若改由副机长期接管，应让单一发布端负责写入，避免由多个主机并发更新同一入口。

## 手动执行

| 命令 | 效果 |
| --- | --- |
| `npm run distribute -- --tag v0.3.3 --dry` | 下载、核验并归档，预检 COS 和 R2 并生成夸克计划。会读取网络和写入本地，不写远端，也不验证夸克在线会话 |
| `npm run distribute -- --tag v0.3.3` | 完成归档、两源预检、夸克上传对账、两源发布和回读，登记本机成功版本 |
| `npm run publish:update -- --tag v0.3.3 --dry` | 只预演更新源，可加 `--targets r2` 选择单源 |
| `npm run publish:update -- --tag v0.3.3` | 默认补发 COS 和 R2 并回读，可显式指定单源，不登记全渠道成功版本 |

只接受 `c-x-b/arknights-live` 的正式用户版标签 `vX.Y.Z`。标签模式不可混用本地资源、补丁、版本或发布说明参数。既有 CI 的本地产物发布命令保持可用。

1. 从 GitHub 获取 ZIP、补丁、清单、SHA256SUMS 和可选安装包，按附件大小和 SHA-256、校验文件、包内清单与补丁元数据核对。仅提取清单资源，不运行下载包中的程序。成功后放到 `release/official/vX.Y.Z/`，解出的文件在同级 `resources/` 内。不要向版本目录放入其他文件。重跑会重新查询 GitHub 元数据并校验本地归档。
2. 先确认双源没有更高版本或同版摘要冲突。夸克使用版本子目录和现有中文友好文件名，核对大小和可用的远端摘要。若缺失可核验摘要或有重复冲突，停止分发并人工核查网盘。
3. COS 和 R2 仅推内容块、补丁、清单及最后的 `stable/latest.json`。完整包走夸克和 GitHub。分别回读两个公开源的入口字节，并检查补丁 HEAD 的状态及长度。HEAD 只能证明可访问性和长度，包内容摘要来自官方归档校验。
4. 全部通过后才提交本地 `release/relay.db` 中的版本和对账结果。失败时先检查渠道状态。远端各写入不构成跨服务事务，可能已有部分成功。待 CDN 缓存刷新或修复故障后用相同标签重跑。已有归档不一致时先移到版本目录以外留存排查。不要用覆盖旧版的方式修复同标签更包。

## 可选副机中继与保活

- `npm run quark:keepalive` 执行一次夸克认证检查，按服务端返回的轮换信息维护本机 Cookie。建议把 Cookie 存在受保护的 `.env.release`，避免进程环境中的旧值覆盖回写结果。会话失效需要重新登录，可用已有的 `npm run quark:login` 完成人工扫码。保活不能保证会话永不过期。
- `npm run release:relay -- --once --dry` 预演 GitHub 当前最新正式版。`--once` 去掉 `--dry` 后会实际分发。首次运行没有成功记录时，会处理当前最新正式版。
- `node scripts/release-relay.mjs --watch --interval 900` 以前台进程方式每轮结束后等待 900 秒。允许 60 至 86400 秒，默认 900。可加 `--dry`。收到 SIGTERM 或 SIGINT 后等待本轮结束，不再启动下一轮。
- 中继只追踪最新正式版，已成功的相同标签会跳过，较旧版本会被拦截。如需重新核验同一标签，请使用手动分发命令。失败不会标记成功，单次模式返回非零，守护模式下轮重试。每轮重读配置。
- 同一项目的中继、标签补发及保活 CLI 通过本机 SQLite 写事务互斥，冲突时退出或等待下轮。若自行配置任务调度，可让保活每天运行一次并错开分发窗口。脚本不会安装系统服务、修改 crontab 或自动同步 GitHub Secret。

离线回归用例为 `scripts/test-official-release.mjs`、`scripts/test-publish-update.mjs`、`scripts/test-quark-relay.mjs` 和 `scripts/test-distribute.mjs`。均使用模拟请求与临时文件。
