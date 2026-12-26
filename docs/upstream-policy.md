# 来历、致谢与独立性

WhaleFloat 最初从 [MeteorNOX/DeepSeek-Balance-Whale-Widget](https://github.com/MeteorNOX/DeepSeek-Balance-Whale-Widget)
fork 出来做桌面移植；自 2026-12 起以独立仓库 `tigrisheep/whalefloat` 维护，**不再依附于上游**。

## 现在的定位

- **独立项目**：有自己的版本线（2.x）、自己的分支策略（只有 `main`，不开长期子分支）和自己的发版流程。
- **不跟踪上游**：不再定期对照上游提交做移植，不保留上游分支；上游的提交列表与 issue 不再驱动本仓库排期。
- **不合并上游代码**：两边语言与形态都不同（上游是 DSH 网页插件，这里是原生桌面程序）；
  合进来只会把废弃的 JS/HTML 带回工作树。
- **不改名/不脱离 Git 历史的说法**：仓库已经改名 `whalefloat`；GitHub fork 网络标记是平台层面的历史痕迹，
  不代表协作关系，申请解绑由仓库所有者向 GitHub Support 发起。

## 仍要守住的约定

- **素材与商标**按 `NOTICE-ASSETS.md` 处理：角色立绘与音效不随源码库分发，仅随安装包以「按 as-is 运行本应用」的方式附带；
  不授予再许可，不主张为原创。收到权利主张立即替换或移除。
- **致谢不删**：上游的 idea、交互设计与美术素材来源在 README 与 NOTICE 中始终写明。
- **开源许可**：本项目代码按 MIT 发布；上游代码的 MIT 许可不覆盖上游素材。

## 协作面

- `origin` 是本仓库（`tigrisheep/whalefloat`）。不再配置 `upstream` 远端，也不用 GitHub 的 “Sync fork”。
- 本仓库没有上游写权限，也不向上游推送；需要向上游反馈素材等问题时走 issue 沟通，而不是合并。
