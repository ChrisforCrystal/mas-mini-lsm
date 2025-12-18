# Implementation Plan: Memtable (Week 1 Day 1)

**Branch**: `001-memtable` | **Date**: 2025-12-15 | **Spec**: [spec.md](./spec.md)
**Input**: Feature specification from `/specs/001-memtable/spec.md`

## Summary

实现 mini-LSM 存储引擎的内存表（Memtable）组件，作为 LSM 树的写入缓冲层。基于 `crossbeam-skiplist` 提供无锁并发读写，支持键值对的 get/put 操作、Memtable 冻结机制和多表读路径。这是 Week 1 Day 1 的教程内容，为后续 SST、Compaction 等功能奠定基础。

## Technical Context

**Language/Version**: Rust (latest stable, 2021 edition)  
**Primary Dependencies**:

- `crossbeam-skiplist`: 无锁并发 SkipMap
- `bytes`: 零拷贝字节缓冲（`Bytes` 类型）
- `parking_lot`: 高效 RwLock/Mutex
- `anyhow`: 错误处理

**Storage**: 内存存储（本阶段无持久化）  
**Testing**: `cargo x copy-test --week 1 --day 1` + `cargo x scheck`  
**Target Platform**: Linux/macOS (开发环境)  
**Project Type**: 单项目 Rust Crate  
**Performance Goals**: 单线程 put/get 微秒级延迟，支持多线程并发读写  
**Constraints**: Memtable 软容量限制 = SST 大小（约 256MB）  
**Scale/Scope**: 教育项目，单机存储引擎

## Constitution Check

_GATE: Must pass before Phase 0 research. Re-check after Phase 1 design._

| Principle                 | Status  | Notes                                              |
| ------------------------- | ------- | -------------------------------------------------- |
| I. Tutorial-Driven        | ✅ PASS | Week 1 Day 1，按顺序实现                           |
| II. Test-First            | ✅ PASS | 使用教程测试套件验证                               |
| III. Concurrency Safety   | ✅ PASS | 使用 crossbeam-skiplist 无锁结构 + state_lock 同步 |
| IV. Immutable Persistence | ⚪ N/A  | 本阶段无持久化                                     |
| V. Incremental Complexity | ✅ PASS | 仅实现 Memtable，不涉及 SST/Compaction             |

**Gate Result**: ✅ PASS - 可进入实现阶段

## Project Structure

### Documentation (this feature)

```text
specs/001-memtable/
├── plan.md              # 本文件
├── spec.md              # 功能规范
├── research.md          # 技术研究
├── data-model.md        # 数据模型
├── quickstart.md        # 快速开始指南
├── contracts/           # API 契约
└── checklists/
    └── requirements.md  # 需求检查清单
```

### Source Code (mini-lsm-starter)

```text
mini-lsm-starter/
├── Cargo.toml
└── src/
    ├── lib.rs
    ├── mem_table.rs      # [修改] MemTable 实现
    ├── lsm_storage.rs    # [修改] LsmStorageInner 集成
    ├── key.rs            # KeySlice/KeyBytes 类型
    ├── iterators/        # 迭代器（Day 2 实现）
    └── tests/            # 测试用例（通过 cargo x copy-test 复制）
```

**Structure Decision**: 使用 mini-lsm-starter 作为实现目标，这是教程提供的起始代码框架。所有修改集中在 `src/mem_table.rs` 和 `src/lsm_storage.rs`。

---

## Phase 0: Research

### 技术决策

| 决策              | 选择                     | 理由                                 | 备选方案                        |
| ----------------- | ------------------------ | ------------------------------------ | ------------------------------- |
| Memtable 数据结构 | crossbeam-skiplist       | 教程指定，支持无锁并发读写           | BTreeMap（需要锁）, ART（复杂） |
| 字节存储          | bytes::Bytes             | 零拷贝克隆，教程指定                 | Vec<u8>（拷贝开销大）           |
| 并发控制          | RwLock + 独立 state_lock | Copy-on-Write 模式，最小化锁持有时间 | 单一写锁（延迟高）              |
| 删除实现          | Tombstone (空值)         | LSM 标准做法，延迟删除               | 立即删除（破坏不可变性）        |

### 关键实现细节

1. **SkipMap 无锁特性**: `insert` 只需 `&self`（不可变引用），无需额外加锁
2. **Copy-on-Write 状态管理**: `Arc<RwLock<Arc<LsmStorageState>>>`
   - 读操作：获取读锁 → 克隆 Arc → 释放锁 → 操作快照
   - 写操作：创建新状态 → 获取写锁 → 替换指针 → 释放锁
3. **state_lock 用途**: 同步状态修改操作（冻结、刷新），防止并发竞态
4. **近似大小计算**: 累加 key.len() + value.len()，允许重复计算

---

## Phase 1: Design

### Data Model

参见 [data-model.md](./data-model.md)

### API Contracts

参见 [contracts/](./contracts/)

### Quick Start

参见 [quickstart.md](./quickstart.md)

---

## Implementation Tasks

### Task 1: SkipList Memtable (P1)

**文件**: `src/mem_table.rs`

- [ ] 实现 `MemTable::create(id)` - 创建新 Memtable
- [ ] 实现 `MemTable::get(key)` - 查询键值
- [ ] 实现 `MemTable::put(key, value)` - 插入/更新键值
- [ ] 实现 `MemTable::approximate_size()` - 返回近似大小

**验证**: `cargo test test_task1`

### Task 2: Single Memtable in Engine (P2)

**文件**: `src/lsm_storage.rs`

- [ ] 实现 `LsmStorageInner::get(key)` - 从活跃 Memtable 查询
- [ ] 实现 `LsmStorageInner::put(key, value)` - 写入活跃 Memtable
- [ ] 实现 `LsmStorageInner::delete(key)` - 写入空值 tombstone

**验证**: `cargo test test_task2`

### Task 3: Freezing Memtable (P3)

**文件**: `src/lsm_storage.rs`, `src/mem_table.rs`

- [ ] 在 `put` 中添加近似大小累加
- [ ] 实现 `force_freeze_memtable` - 冻结当前 Memtable
- [ ] 在 `put/delete` 后检查容量，触发冻结
- [ ] 使用 `state_lock` 防止并发冻结竞态

**验证**: `cargo test test_task3`

### Task 4: Multi-Memtable Read Path (P4)

**文件**: `src/lsm_storage.rs`

- [ ] 修改 `get` 搜索顺序：活跃表 → imm_memtables（从新到旧）
- [ ] 处理 tombstone：返回 None

**验证**: `cargo test test_task4`

---

## Validation Checklist

- [ ] `cargo x copy-test --week 1 --day 1` 复制测试
- [ ] `cargo x scheck` 全部通过
- [ ] 无编译警告
- [ ] 代码符合 Constitution 原则
