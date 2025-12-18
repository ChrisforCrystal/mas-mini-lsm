# Feature Specification: Memtable (Week 1 Day 1)

**Feature Branch**: `001-memtable`  
**Created**: 2025-12-15  
**Status**: Draft  
**Input**: 实现 mini-LSM Week 1 Day 1 的 Memtable 功能，包括 SkipList Memtable、单 Memtable 存储引擎、Memtable 冻结和读路径

## User Scenarios & Testing _(mandatory)_

### User Story 1 - 基础键值存取 (Priority: P1)

作为存储引擎用户，我需要能够向 Memtable 写入键值对并读取它们，以便在内存中临时存储数据。

**Why this priority**: Memtable 的基础读写是整个 LSM 存储引擎的核心入口，没有这个功能，后续所有功能都无法实现。

**Independent Test**: 可以通过 `cargo x copy-test --week 1 --day 1` 复制测试，然后运行 `cargo test` 验证 `MemTable::get` 和 `MemTable::put` 功能。

**Acceptance Scenarios**:

1. **Given** 一个空的 Memtable, **When** 用户插入键值对 `("key1", "value1")`, **Then** 通过 `get("key1")` 返回 `Some("value1")`
2. **Given** Memtable 中已存在 `("key1", "value1")`, **When** 用户插入 `("key1", "value2")`, **Then** `get("key1")` 返回最新值 `Some("value2")`（覆盖写入）
3. **Given** 一个空的 Memtable, **When** 用户查询不存在的键 `"nonexistent"`, **Then** 返回 `None`

---

### User Story 2 - 存储引擎集成 (Priority: P2)

作为存储引擎用户，我需要通过 `LsmStorageInner` 接口进行读写操作，而不是直接操作 Memtable，以便获得统一的存储抽象。

**Why this priority**: 存储引擎封装是用户实际使用的接口，将 Memtable 集成到引擎中是后续所有功能的基础。

**Independent Test**: 通过 `LsmStorageInner::get/put/delete` 方法测试，验证请求正确路由到当前活跃 Memtable。

**Acceptance Scenarios**:

1. **Given** 新创建的 LSM 存储引擎, **When** 调用 `put("key", "value")`, **Then** 随后 `get("key")` 返回 `Some("value")`
2. **Given** 存储引擎中存在 `("key", "value")`, **When** 调用 `delete("key")`, **Then** `get("key")` 返回 `None`（tombstone 机制）

---

### User Story 3 - Memtable 冻结 (Priority: P3)

作为存储引擎，当活跃 Memtable 达到容量限制时，我需要能够冻结它并创建新的活跃 Memtable，以便控制内存使用并为后续持久化做准备。

**Why this priority**: 冻结机制是 LSM 写路径的关键环节，但依赖于基础读写功能，优先级较低。

**Independent Test**: 验证当 Memtable 大小超过阈值时，`force_freeze_memtable` 被触发，旧 Memtable 移入 `imm_memtables` 列表。

**Acceptance Scenarios**:

1. **Given** 活跃 Memtable 大小接近容量限制, **When** 插入数据导致超过软限制, **Then** 触发冻结，创建新的空 Memtable 作为活跃表
2. **Given** 冻结后存在多个不可变 Memtable, **When** 查询一个键, **Then** 按从新到旧的顺序搜索所有 Memtable，返回最新版本

---

### User Story 4 - 多 Memtable 读路径 (Priority: P4)

作为存储引擎用户，当存在多个 Memtable（1 个活跃 + N 个冻结）时，我需要读取操作能正确返回最新版本的数据。

**Why this priority**: 多 Memtable 读路径是冻结机制的补充，确保数据一致性。

**Independent Test**: 创建场景：写入数据 → 冻结 → 写入同键新值 → 验证读取返回最新值。

**Acceptance Scenarios**:

1. **Given** 活跃 Memtable 有 `("key", "v2")`，冻结 Memtable 有 `("key", "v1")`, **When** 查询 `"key"`, **Then** 返回 `Some("v2")`
2. **Given** 活跃 Memtable 为空，冻结 Memtable 有 `("key", "v1")`, **When** 查询 `"key"`, **Then** 返回 `Some("v1")`

---

### Edge Cases

- **并发写入**: 多线程同时调用 `put` 时，skiplist 的无锁特性应保证安全
- **并发冻结**: 多线程同时触发 `force_freeze_memtable` 时，`state_lock` 应防止创建多个空 Memtable
- **删除标记**: `delete("key")` 应写入空值作为 tombstone，而非真正删除
- **近似大小计算**: 重复写入同一个键时，大小可以被重复计算（非精确限制）
- **空 Memtable**: 新创建的存储引擎应有一个 id=0 的空活跃 Memtable

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: MemTable **必须** 支持 `get(key)` 操作，返回对应值或 None
- **FR-002**: MemTable **必须** 支持 `put(key, value)` 操作，同键覆盖旧值
- **FR-003**: MemTable **必须** 使用 `crossbeam-skiplist` 实现，支持无锁并发读写
- **FR-004**: MemTable **必须** 跟踪近似大小（approximate_size），通过累加键值字节数计算
- **FR-005**: LsmStorageInner **必须** 提供 `get/put/delete` 统一接口
- **FR-006**: `delete` 操作 **必须** 通过写入空值（tombstone）实现，而非直接删除
- **FR-007**: 存储引擎 **必须** 支持 `force_freeze_memtable` 将活跃 Memtable 冻结
- **FR-008**: 冻结后的 Memtable **必须** 添加到 `imm_memtables` 列表头部（最新的在前）
- **FR-009**: 读操作 **必须** 按顺序搜索：活跃 Memtable → imm_memtables（从新到旧）
- **FR-010**: 状态修改 **必须** 通过 `state_lock` 同步，防止并发冻结竞态

### Key Entities

- **MemTable**: 内存中的有序键值存储，基于 SkipList 实现

  - `id`: 唯一标识符
  - `map`: crossbeam_skiplist::SkipMap 存储结构
  - `approximate_size`: 近似字节大小（用于容量判断）

- **LsmStorageState**: LSM 存储引擎状态快照

  - `memtable`: 当前活跃的可变 Memtable
  - `imm_memtables`: 已冻结的不可变 Memtable 列表（从新到旧）

- **LsmStorageInner**: 存储引擎内部实现
  - `state`: `Arc<RwLock<Arc<LsmStorageState>>>` Copy-on-Write 状态管理
  - `state_lock`: `Mutex<()>` 状态修改同步锁

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: 所有 `cargo x copy-test --week 1 --day 1` 测试用例通过
- **SC-002**: `cargo x scheck` 验证通过，无编译错误或警告
- **SC-003**: 单线程 put/get 操作延迟稳定在微秒级
- **SC-004**: 并发场景下（多线程读写）无数据竞争或死锁
- **SC-005**: Memtable 冻结操作正确同步，不产生重复空表

## Assumptions

- 使用 `bytes::Bytes` 存储键值，享受零拷贝和引用计数优势
- Memtable 容量软限制与 SST 大小配置一致（默认约 256MB）
- 本阶段不涉及持久化，所有数据仅存在于内存
- 测试套件由教程提供，无需额外编写单元测试
