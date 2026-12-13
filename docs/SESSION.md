# M3-3 独立会话契约

## 职责边界

`dual-session` 是本地与未来网络适配器共享的规则推进边界。它只依赖 `dual-sim`；不依赖 Macroquad、音频、AI 调度器、网络或时间源。Session 独占可变 Simulation，提供只读查询和显式变更接口。现有规则与冻结回放不修改。

客户端 LocalMatch 负责选择场地与模式、本地输入采样和 AI 输入生成。ClientRuntime 负责本地固定步长、暂停、命中停顿及表现。两方输入都准备好后，LocalMatch 调用 Session::advance。渲染、音频及战术反馈仅消费成功返回的 FrameOutcome，不从终局状态重复分发事件。

## 身份与推进

- FrameId = (generation: u64, frame: u64)，作用域是一个已约定的 Session 实例，而非全局或线上会话 ID。新会话从 (0, 0) 开始。
- frame 是已提交规则帧数。帧 0 是初始快照；首个 PairedInput 的 frame 为 1。输入必须恰好匹配 next_frame。数组下标 0、1 固定对应 Side::One、Side::Two，与本地玩家视角无关。
- 每次成功 advance 恰好推进一个规则帧，返回同一 FrameId 与不可变快照（含该帧事件、比分、终局）。没有等待时钟、补默认输入、预测、回滚或隐式推进。
- 缺少一方输入时，调用者不得构造 PairedInput；此边界不管理单方队列。重复、跳帧、错 generation、非有限瞄准角均拒绝且不改变规则状态。终局优先返回 RoundFinished。成功帧结果是事件消费边界；只读快照可能仍包含终局事件，不能当作新事件流。
- frame 与 generation 使用 checked_add；溢出失败，不回绕。构造时验证 rounds_to_win 为 1..=128（最多 255 回合），出生位置坐标为有限值；M4 仍须约定并验证线上允许的精确配置、坐标与输入范围。

## 生命周期

reset(at, transition) 要求 at 等于当前已提交 cursor；成功时 generation 加一、frame 清零。即便手动重开同一个未完成回合，也不复用帧身份。

| 变更 | 前置条件 | 比分及配置 |
| --- | --- | --- |
| RestartActiveRound | 活动回合 | 保留比分、seed、场地 |
| AdvanceRound | 回合终局且整场未结束 | 保留比分、seed、场地 |
| Rematch { seed } | 整场终局 | 清空比分，保留配置，指定新 seed |
| ReplaceMatch { config, seed } | 显式本地模式/场地替换 | 清空比分，指定配置及 seed |

失败不修改规则状态或 generation。重置清空旧事件、回合状态与投射物。LocalMatch 保持原有 AI 策略：回合推进保留 AI 状态，整场再战、模式切换与演示重启重建 AI；演示沿用原有 seed 递增策略。ReplaceMatch 与 RestartActiveRound 是本地功能，不授权网络对端单方面重置。

## M4 网络契约前置条件

M3-3 不改变历史 dual-protocol 编解码，也不声称跨平台浮点位级确定性。新网络协议必须另行定义：

- 全局会话身份、规则/协议版本、种子、场地与固定配置的握手，规范化双方瞄准值及 AI 专用字段的权限。
- 单方输入的身份和来源验证、缓冲上限、超时、重复/冲突/过期输入策略，配对后才调用 advance。
- 双方一致授权的回合推进与再战，断线及终止语义。不得将本地壁钟、八步追帧预算、暂停或命中表现停顿用作网络规则时钟。
- 跨端状态一致性证据与分歧检测；浮点快照相等仅在已验证环境内成立。

[开发路线](ROADMAP.md) · [验收记录](acceptance/macroquad/2026-12-13-m33.md)

## V1 规则状态摘要

Session::state_digest_v1 提供完整规则状态的非加密摘要。该接口不修改规则，不属于每帧强制调用；网络适配器在成功推进后显式读取。线上会话身份和 generation 独立校验。详见 [摘要规范](STATE_DIGEST.md)。
