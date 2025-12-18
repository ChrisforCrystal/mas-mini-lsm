# Tasks: Memtable (Week 1 Day 1)

**Input**: Design documents from `/specs/001-memtable/`  
**Prerequisites**: plan.md ✅, spec.md ✅, research.md ✅, data-model.md ✅, contracts/ ✅

**Tests**: 使用教程测试套件 (`cargo x copy-test --week 1 --day 1` + `cargo x scheck`)，无需额外编写测试任务。

**Organization**: 任务按用户故事组织，支持独立实现和测试。

## Format: `[ID] [P?] [Story] Description`

- **[P]**: 可并行执行（不同文件，无依赖）
- **[Story]**: 所属用户故事（US1, US2, US3, US4）
- 包含精确文件路径

## Path Conventions

- **主项目**: `mini-lsm-starter/src/`
- **核心文件**: `mem_table.rs`, `lsm_storage.rs`

---

## Phase 1: Setup (项目初始化)

**Purpose**: 准备开发环境和测试套件

- [x] T001 确认 Rust 工具链已安装 (`rustc --version` 需要 stable)
- [x] T002 复制 Week 1 Day 1 测试用例 (`cargo x copy-test --week 1 --day 1`)
- [x] T003 运行测试确认全部失败 (`cargo x scheck` 红灯状态)

**验证**: `cargo test` 应该有测试失败，确认测试用例已复制。

---

## Phase 2: Foundational (基础设施)

**Purpose**: 理解现有代码结构，本阶段无代码修改

**⚠️ CRITICAL**: 所有用户故事实现前必须完成此阶段

- [x] T004 阅读 `mini-lsm-starter/src/mem_table.rs` 现有结构
- [x] T005 [P] 阅读 `mini-lsm-starter/src/lsm_storage.rs` 现有结构
- [x] T006 [P] 阅读 `mini-lsm-starter/src/key.rs` 理解 KeySlice/KeyBytes 类型
- [x] T007 理解 Copy-on-Write 模式：`Arc<RwLock<Arc<LsmStorageState>>>`

**Checkpoint**: 基础知识准备完成，可开始用户故事实现

---

## Phase 3: User Story 1 - 基础键值存取 (Priority: P1) 🎯 MVP

**Goal**: 实现 Memtable 的基础 get/put 操作，支持无锁并发读写

**Independent Test**: `cargo test test_task1`

### Implementation for User Story 1

- [x] T008 [US1] 实现 `MemTable::create(id)` 在 mini-lsm-starter/src/mem_table.rs

  - 初始化 `id` 字段
  - 创建 `Arc::new(SkipMap::new())` 作为 `map`
  - 设置 `wal = None`
  - 初始化 `approximate_size = Arc::new(AtomicUsize::new(0))`

- [x] T009 [US1] 实现 `MemTable::get(key)` 在 mini-lsm-starter/src/mem_table.rs

  - 使用 `self.map.get(key)` 查询
  - 返回 `Option<Bytes>`，值存在时克隆返回

- [x] T010 [US1] 实现 `MemTable::put(key, value)` 在 mini-lsm-starter/src/mem_table.rs

  - 将 `&[u8]` 转换为 `Bytes::copy_from_slice`
  - 调用 `self.map.insert(key, value)`
  - 返回 `Ok(())`

- [x] T011 [US1] 实现 `MemTable::approximate_size()` 在 mini-lsm-starter/src/mem_table.rs
  - 返回 `self.approximate_size.load(Ordering::Relaxed)`

**Checkpoint**: `cargo test test_task1` 应通过，US1 可独立验证

---

## Phase 4: User Story 2 - 存储引擎集成 (Priority: P2)

**Goal**: 通过 `LsmStorageInner` 接口访问 Memtable

**Independent Test**: `cargo test test_task2`

### Implementation for User Story 2

- [x] T012 [US2] 实现 `LsmStorageInner::get(key)` 在 mini-lsm-starter/src/lsm_storage.rs

  - 获取状态快照：`let guard = self.state.read(); Arc::clone(&guard)`
  - 调用 `snapshot.memtable.get(key)`
  - 处理 tombstone：值为空时返回 `Ok(None)`
  - 返回 `Ok(Some(value))` 或 `Ok(None)`

- [x] T013 [US2] 实现 `LsmStorageInner::put(key, value)` 在 mini-lsm-starter/src/lsm_storage.rs

  - 获取状态快照
  - 调用 `snapshot.memtable.put(key, value)`

- [x] T014 [US2] 实现 `LsmStorageInner::delete(key)` 在 mini-lsm-starter/src/lsm_storage.rs
  - 调用 `self.put(key, b"")` 写入空值 tombstone

**Checkpoint**: `cargo test test_task2` 应通过，US2 可独立验证

---

## Phase 5: User Story 3 - Memtable 冻结 (Priority: P3)

**Goal**: 实现 Memtable 容量管理和冻结机制

**Independent Test**: `cargo test test_task3`

### Implementation for User Story 3

- [x] T015 [US3] 修改 `MemTable::put` 添加大小累加 在 mini-lsm-starter/src/mem_table.rs

  - 在 `insert` 前调用 `self.approximate_size.fetch_add(key.len() + value.len(), Ordering::Relaxed)`

- [x] T016 [US3] 实现 `force_freeze_memtable` 在 mini-lsm-starter/src/lsm_storage.rs

  - 创建新 Memtable：`Arc::new(MemTable::create(self.next_sst_id()))`
  - 获取写锁：`let mut guard = self.state.write()`
  - 克隆状态：`let mut snapshot = guard.as_ref().clone()`
  - 替换 memtable：`std::mem::replace(&mut snapshot.memtable, new_memtable)`
  - 将旧表插入 imm_memtables 头部：`snapshot.imm_memtables.insert(0, old_memtable)`
  - 替换状态：`*guard = Arc::new(snapshot)`

- [x] T017 [US3] 实现 `try_freeze_memtable` 私有方法 在 mini-lsm-starter/src/lsm_storage.rs

  - 检查 `memtable.approximate_size() >= options.target_sst_size`
  - 如需冻结：获取 `state_lock`，双重检查后调用 `force_freeze_memtable`

- [x] T018 [US3] 修改 `put` 方法在写入后调用 `try_freeze_memtable` 在 mini-lsm-starter/src/lsm_storage.rs

- [x] T019 [US3] 修改 `delete` 方法在写入后调用 `try_freeze_memtable` 在 mini-lsm-starter/src/lsm_storage.rs

**Checkpoint**: `cargo test test_task3` 应通过，US3 可独立验证

---

## Phase 6: User Story 4 - 多 Memtable 读路径 (Priority: P4)

**Goal**: 支持从多个 Memtable（活跃 + 冻结）读取数据

**Independent Test**: `cargo test test_task4`

### Implementation for User Story 4

- [x] T020 [US4] 修改 `LsmStorageInner::get` 搜索 imm_memtables 在 mini-lsm-starter/src/lsm_storage.rs
  - 先搜索活跃 `memtable`
  - 若未找到，遍历 `imm_memtables`（从索引 0 开始，即从新到旧）
  - 遇到 tombstone（空值）立即返回 `Ok(None)`
  - 遇到有效值返回 `Ok(Some(value))`
  - 全部未找到返回 `Ok(None)`

**Checkpoint**: `cargo test test_task4` 应通过，US4 可独立验证

---

## Phase 7: Polish & 验证

**Purpose**: 最终验证和代码质量检查

- [x] T021 运行完整测试套件 (`cargo x scheck`)
- [x] T022 检查无编译警告 (`cargo build --release 2>&1 | grep warning`)
- [x] T023 [P] 验证代码符合 Constitution 原则（参考 `.specify/memory/constitution.md`）
- [x] T024 [P] 运行 quickstart.md 示例代码验证

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: 无依赖，立即开始
- **Foundational (Phase 2)**: 依赖 Setup 完成，阻塞所有用户故事
- **User Stories (Phase 3-6)**: 全部依赖 Foundational 完成
  - **US1 (P1)**: 无前置用户故事依赖
  - **US2 (P2)**: 依赖 US1（需要 MemTable 实现）
  - **US3 (P3)**: 依赖 US1 + US2（扩展 put 方法）
  - **US4 (P4)**: 依赖 US3（需要 imm_memtables）
- **Polish (Phase 7)**: 依赖所有用户故事完成

### Within Each User Story

- 按任务 ID 顺序执行
- 每个 Checkpoint 后运行对应测试验证
- 测试通过后再进入下一用户故事

### Parallel Opportunities

- T004, T005, T006 可并行阅读代码
- T023, T024 可并行执行最终验证
- 单人开发时建议按 P1 → P2 → P3 → P4 顺序执行

---

## Parallel Example: Setup Phase

```bash
# 可在不同终端并行执行:
Terminal 1: cargo x copy-test --week 1 --day 1
Terminal 2: # 阅读 mem_table.rs 和 lsm_storage.rs 结构
```

---

## Implementation Strategy

### MVP First (仅 User Story 1)

1. 完成 Phase 1: Setup
2. 完成 Phase 2: Foundational
3. 完成 Phase 3: User Story 1
4. **STOP and VALIDATE**: `cargo test test_task1`
5. MemTable 基础功能可用

### Incremental Delivery

1. Setup + Foundational → 环境就绪
2. US1 完成 → MemTable 基础读写 ✅
3. US2 完成 → 存储引擎集成 ✅
4. US3 完成 → 冻结机制 ✅
5. US4 完成 → 完整读路径 ✅ → Week 1 Day 1 完成！

### Tutorial-Driven Workflow

本实现遵循 [mini-LSM Week 1 Day 1 教程](https://skyzh.github.io/mini-lsm/week1-01-memtable.html)：

1. 复制测试：`cargo x copy-test --week 1 --day 1`
2. 红灯：确认测试失败
3. 实现：按 Task 1-4 顺序完成
4. 绿灯：`cargo x scheck` 全部通过
5. 提交：`[week-1-day-1] Implement Memtable`

---

## Notes

- 所有修改集中在 `mem_table.rs` 和 `lsm_storage.rs`
- 使用 `bytes::Bytes` 存储键值，零拷贝克隆
- SkipMap 的 `insert` 只需 `&self`，无需额外加锁
- `state_lock` 仅用于状态修改同步（冻结操作）
- Tombstone 用空值 `b""` 表示删除
