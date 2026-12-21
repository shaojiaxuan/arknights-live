# NOTICE

## 非官方作品

本项目是玩家自制的非官方同人作品，与上海鹰角网络科技有限公司（Hypergryph）、Yostar 及其关联方没有任何关系，未获其授权或认可。
《明日方舟》及「卫戍协议」相关的名称、角色、文本与数据，版权归原权利人所有。

## 各部分的许可

| 内容 | 许可 |
|---|---|
| 本仓库自己编写的代码（`engine/`、`training/`、`scripts/` 中的源码） | GPL-3.0-or-later，见 [LICENSE](LICENSE) |
| 模型权重（Releases）与评估报告 | CC BY-NC 4.0 |
| 游戏数据及由其生成的数据：`data/` 下的模拟数据、装备与自选池、对上游数据的补丁，`engine/` 下的数据表，`training/econ/` 下的数值表，`training/econ/full/enemy_buffs_single20.json` 和 `enemy_buffs_multi_abyss.json`（按实机每回合敌人增益整理的数值） | 不适用以上任何许可，版权归原权利人 |

## 上游项目

- **Stronghold-Protocol**（https://github.com/sganggs/Stronghold-Protocol，GPL-3.0-or-later）：本项目的规则实现、数据格式和战斗模拟移植自它。
  仓库不包含它的代码和数据；`scripts/fetch_upstream.sh` 按 `data/upstream.env` 里的固定版本拉取，再打上 `data/sp-data.patch`（V3_1_1 数据）
  和 `data/sp-code.patch`（V3_1_1 需要的代码改动）。这两个补丁是对 GPL 代码和游戏数据的修改，分别适用上游的许可和上面的游戏数据条款。
- **GarrisonFarm**（https://github.com/UnknownGlyph/GarrisonFarm）：JS 参考环境用到它的 `garrison_sim`。它没有许可证文件，本仓库不包含它的任何文件，
  只在 `scripts/fetch_upstream.sh --garrisonfarm` 时从原仓库拉取。

## 使用限制

仅供学习交流与个人非商业使用，严禁任何形式的盈利（售卖、付费分发、收费服务、广告变现等）。
本项目按「现状」提供，不提供任何担保，使用风险自负。

权利人如认为本项目侵犯其权益，请通过 Issue 联系，我们会立即删除相关内容。
