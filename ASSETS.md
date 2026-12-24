# 素材来源与版权声明

本项目使用的《明日方舟》（Arknights）游戏美术资源与静态游戏数据，其著作权归 **上海鹰角网络科技有限公司（Hypergryph）** 所有。

本项目为免费、非商业的玩家自制同人辅助工具，与上海鹰角网络科技有限公司无关联，亦未获得其官方认可或授权。如权利方提出要求，我们将及时移除相关素材。

仓库根目录的 [`LICENSE`](./LICENSE)（GPL-3.0-or-later）仅适用于本项目源代码与内置推演引擎代码，**不涵盖**下列第三方美术与游戏数据文件。

## 图像素材（`assets/`）

| 目录 | 内容 | 来源 | 同步/拉取脚本 |
|---|---|---|---|
| `assets/operator-avatars/` | 全量干员头像（120×120 PNG） | [MaaAssistantArknights](https://github.com/MaaAssistantArknights/MaaAssistantArknights) (`resource/template/avatar`)；其中医疗形态阿米娅 `char_1037_amiya3.png` 取自 stronghold_stats；游戏美术归上海鹰角网络所有 | `scripts/sync-assets.js` |
| `assets/equipment-icons/` | 卫戍协议装备图标（164×164 PNG，按中文名索引） | 社区整理资源（本地目录 `STRONGHOLD_RECORDER_ROOT/resources/equipment-icons`）；游戏美术归上海鹰角网络所有 | `scripts/sync-assets.js` |
| `assets/enemy-icons/` | 卫戍协议敌人与首领图标（158×158 PNG） | [yuanyan3060/ArknightsGameResource](https://github.com/yuanyan3060/ArknightsGameResource) (`enemy/`，经 jsDelivr 拉取)；游戏美术归上海鹰角网络所有 | `scripts/fetch-enemy-icons.js` |
| `assets/covenant-icons/` | 卫戍协议盟约图标（PNG） | [PRTS Wiki](https://prts.wiki) (`media.prts.wiki`)；游戏美术归上海鹰角网络所有 | `scripts/fetch-covenant-icons.js` |
| `assets/maps/tunlab/` | 卫戍协议战场平面底图与格子坐标（WebP / JSON） | [Tunlab](https://tunlab.cn)（公开页面资源，来源与校验值记录在 `assets/maps/tunlab/sources.json`）；游戏画面与地图归上海鹰角网络所有，坐标整理归原站方所有，如权利方要求将立即移除 | `scripts/fetch-map-assets.js` |
| `assets/strategy-icons/` | 卫戍协议策略图标（180×180 WebP，按 `band_*` 编号索引） | 森空岛公开资源（`web.hycdn.cn` 的 `auto_chess/band_icon`），经 stronghold_stats 转为 WebP；游戏美术归上海鹰角网络所有 | 无（随仓库提供） |
| `assets/career/` | 复盘总览的赛季背景（1920×400 WebP） | 森空岛公开资源（`bbs.hycdn.cn`），经 stronghold_stats 裁剪压缩；游戏美术归上海鹰角网络所有 | 无（随仓库提供） |

## 静态游戏数据（`data/`）

| 文件 / 目录 | 内容 | 来源 | 生成脚本 |
|---|---|---|---|
| `data/*.json`、`data/versions/` | 卫戍协议多版本棋子映射、干员/敌人名录、盟约、技能指令、效果、首领、出怪池与路线定义 | [Kengxxiao/ArknightsGameData](https://github.com/Kengxxiao/ArknightsGameData) 国服 `zh_CN/gamedata`；游戏数据归上海鹰角网络所有 | `scripts/sync-gamedata.js` |

## 内置精简战斗推演核心（`vendor/stronghold-sim/`）

- **[Stronghold-Protocol](https://github.com/sganggs/Stronghold-Protocol)**（`GPL-3.0-or-later`）：本项目通过 `scripts/sync-sim-engine.mjs` 仅提取其无头战斗推演核心所需的最小纯 JS 模块与卫戍协议三期数据子集至 `vendor/stronghold-sim/`（保留上游 `LICENSE` 与 `UPSTREAM.json` 溯源记录），使打包产物点开即可直接进行战前战斗推演。
- 因包含 GPL-3.0-or-later 代码，本项目整体代码亦以 `GPL-3.0-or-later` 许可分发。
