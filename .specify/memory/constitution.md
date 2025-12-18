<!--
SYNC IMPACT REPORT
==================
Version Change: N/A → 1.0.0 (Initial ratification)
Modified Principles: N/A (Initial creation)
Added Sections:
  - Core Principles (5 principles)
  - Technical Stack
  - Development Workflow
  - Governance
Removed Sections: N/A
Templates Requiring Updates:
  - .specify/templates/plan-template.md ✅ (Compatible)
  - .specify/templates/spec-template.md ✅ (Compatible)
  - .specify/templates/tasks-template.md ✅ (Compatible)
Follow-up TODOs: None
-->

# Mini-LSM Constitution

## Core Principles

### I. Tutorial-Driven Development

本项目严格遵循 [skyzh/mini-lsm](https://github.com/skyzh/mini-lsm) 官方教程进行实现。所有功能开发 **必须** 按照教程章节顺序（Week 1 → Week 2 → Week 3）推进。每个 Task 的实现 **必须** 参考对应教程章节的规范说明和设计决策。不得跳过教程章节或自行引入未在教程中说明的优化。

**理由**: 教程经过精心设计，每个章节都建立在前一章节的基础上。跳过或重排会导致理解缺失和实现错误。

### II. Test-First Validation

所有实现 **必须** 通过教程提供的测试套件验证。开发流程：

1. 使用 `cargo x copy-test --week X --day Y` 复制对应章节测试
2. 运行 `cargo x scheck` 确认测试失败（红灯）
3. 实现功能代码
4. 运行测试直至通过（绿灯）
5. 重构优化（保持测试通过）

测试不通过 **禁止** 提交代码。

**理由**: 测试套件是验证实现正确性的唯一可靠标准，确保与教程预期行为一致。

### III. Concurrency Safety (NON-NEGOTIABLE)

所有涉及共享状态的代码 **必须** 考虑并发安全：

- Memtable 读写使用 `crossbeam-skiplist` 的无锁特性，**禁止** 额外加锁
- LSM 状态修改 **必须** 遵循 Copy-on-Write 模式：`Arc<RwLock<Arc<LsmStorageState>>>`
- 状态修改操作 **必须** 通过 `state_lock` 互斥锁同步，防止多线程竞态
- I/O 操作 **必须** 在锁区域外执行，最小化锁持有时间

**理由**: LSM 存储引擎是高并发系统，不正确的锁策略会导致数据竞争或性能退化。

### IV. Immutable Persistence

持久化数据（SST 文件）一旦写入 **禁止** 原地修改：

- SST 文件写入后视为只读
- 更新和删除通过追加新数据（tombstone）实现
- 后台 Compaction 负责合并和清理过期数据
- Manifest 文件记录所有 SST 状态变更，支持故障恢复

**理由**: 不可变持久化是 LSM 树的核心设计原则，简化并发控制并提供崩溃安全性。

### V. Incremental Complexity

功能实现 **必须** 遵循渐进式复杂度：

- Week 1: 基础存储结构（Memtable → Block → SST → Iterator）
- Week 2: Compaction 策略（Simple Leveled → Tiered → Leveled）
- Week 3: MVCC 多版本并发控制

每周功能在前一周基础上扩展，**禁止** 提前引入后续章节的复杂度。

**理由**: 渐进式学习确保对每个组件的深入理解，避免过早优化导致的架构问题。

## Technical Stack

**Language/Version**: Rust (latest stable)  
**Primary Dependencies**:

- `crossbeam-skiplist`: 无锁并发 skiplist（Memtable）
- `bytes`: 零拷贝字节缓冲
- `moka`: 高性能缓存（Block Cache）
- `parking_lot`: 高效同步原语
- `serde`: 序列化框架

**Storage Layout**:

```
data/
├── MANIFEST          # SST 元数据日志
├── *.sst             # Sorted String Table 文件
└── *.wal             # Write-Ahead Log 文件
```

**Testing**: `cargo test` + 教程测试套件 (`cargo x copy-test`, `cargo x scheck`)  
**Build**: `cargo build --release`  
**Constraints**:

- Block 大小: 4KB (可配置)
- SST 大小: 256MB (软限制)
- Memtable 容量: 与 SST 大小一致

## Development Workflow

### 章节开发流程

1. **阅读教程**: 完整阅读对应章节文档
2. **复制测试**: `cargo x copy-test --week X --day Y`
3. **理解测试**: 分析测试用例预期行为
4. **实现代码**: 按照教程指导编写实现
5. **验证通过**: `cargo x scheck` 全部通过
6. **代码审查**: 对照教程"Test Your Understanding"思考题
7. **提交代码**: 附带章节完成说明

### 代码审查检查项

- [ ] 遵循教程实现路径，无跳跃
- [ ] 所有测试通过
- [ ] 并发操作有明确的锁策略说明
- [ ] 复杂度与当前章节匹配（无过早优化）
- [ ] 关键设计决策有注释说明

### 提交消息格式

```
[week-X-day-Y] 简短描述

- 实现的具体功能
- 关键设计决策
- 已知限制或 TODO
```

## Governance

- 本 Constitution **优先于** 所有其他开发实践
- 修订 Constitution **必须** 记录变更理由和影响范围
- 教程官方更新时，应评估是否需要同步修订 Constitution
- 所有 PR/代码审查 **必须** 验证对 Constitution 的合规性
- 运行时开发指导请参考教程文档: https://skyzh.github.io/mini-lsm/

**Version**: 1.0.0 | **Ratified**: 2025-12-15 | **Last Amended**: 2025-12-15
