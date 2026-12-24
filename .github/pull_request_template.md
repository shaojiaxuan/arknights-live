## 改动说明

<!-- 简述本 PR 解决的问题、改动范围；如关联 Issue 或依赖其他 PR，请注明编号（如 Closes #12 / 依赖 #7）。 -->

## 测试与验证

- [ ] `npm run build` 与 `npm run typecheck:ui` 通过
- [ ] `npm test`（或对应跨平台测试脚本）通过
- [ ] 如涉及引擎/复盘数据改动，已运行对应 `scripts/test-*.js` 验证公开样例

<!-- 可补充实机/录像测试结果，以及尚未覆盖的边界场景。 -->

## 提交前自检

- [ ] 未在本仓库直接修改 `vendor/stronghold-sim/`（模拟器机制修复请提至上游 `Stronghold-Protocol:dev` 或中转分支 `c-x-b/Stronghold-Protocol:live/sim-fixes`）
- [ ] 新增图片素材已放入 `assets/`（未放进 `ui/`），并在 `ASSETS.md` 写明来源
- [ ] 新增的落盘 / 联网功能默认为关闭（opt-in），且不含 UID / 昵称 / Token 等隐私信息
- [ ] 未提交原始 `.pcap`/`.pcapng` 抓包、游戏音频或私有调试文件
