# Week 1 Day 1 代码阅读指南

## 功能目标

用户写入键值对 → 存储在内存表 → 数据可查询 → 内存满时自动冻结 → 支持多表读取

## 代码阅读路径（类到类）

### 1. 入口类：`MiniLsm` (lsm_storage.rs)

```
pub struct MiniLsm {
    pub(crate) inner: Arc<LsmStorageInner>,
    ...
}

impl MiniLsm {
    pub fn open(path, options) -> Result<Arc<Self>> { ... }
    pub fn put(&self, key, value) -> Result<()> { ... }
    pub fn get(&self, key) -> Result<Option<Bytes>> { ... }
    pub fn delete(&self, key) -> Result<()> { ... }
}
```

**作用**: 对外暴露的公开接口（包装层）
**验证**: 运行测试 `test_task2_storage_integration`

---

### 2. 核心类：`LsmStorageInner` (lsm_storage.rs)

```
pub(crate) struct LsmStorageInner {
    pub(crate) state: Arc<RwLock<Arc<LsmStorageState>>>,  // Copy-on-Write 状态快照
    pub(crate) state_lock: Mutex<()>,                      // 冻结同步锁
    pub(crate) next_sst_id: AtomicUsize,                   // ID 生成器
    ...
}

impl LsmStorageInner {
    pub fn get(&self, key) -> Result<Option<Bytes>> { ... }       // 读路径
    pub fn put(&self, key, value) -> Result<()> { ... }           // 写路径（含冻结检查）
    pub fn delete(&self, key) -> Result<()> { ... }               // 删除（= put tombstone）
    pub fn force_freeze_memtable(...) -> Result<()> { ... }        // 强制冻结
    fn try_freeze_memtable(&self) -> Result<()> { ... }           // 自动冻结（双检锁）
}
```

**作用**: 协调 Memtable 与状态管理，实现读写与冻结逻辑
**调用关系**:

- `put` → 读 state 快照 → 调 `MemTable::put` → 调 `try_freeze_memtable`
- `get` → 读 state 快照 → 调 `MemTable::get` 与遍历冻结表列表
- `try_freeze_memtable` → 获 state_lock → 调 `force_freeze_memtable`
- `force_freeze_memtable` → 创建新 `MemTable` → 交换 COW 快照指针

**验证**:

- 运行 `test_task2_storage_integration`（基础读写）
- 运行 `test_task3_freeze_on_capacity`（自动冻结）
- 运行 `test_task4_storage_integration`（多表读）

---

### 3. 状态快照类：`LsmStorageState` (lsm_storage.rs)

```
#[derive(Clone)]
pub struct LsmStorageState {
    pub memtable: Arc<MemTable>,           // 活跃表（可写）
    pub imm_memtables: Vec<Arc<MemTable>>, // 冻结表列表（从新到旧）
    pub l0_sstables: Vec<usize>,           // L0 层 SST（Day6 及后）
    pub levels: Vec<(usize, Vec<usize>)>,  // 多层 SST（Day6 及后）
    pub sstables: HashMap<usize, Arc<SsTable>>, // SST 对象缓存（Day6 及后）
}

impl LsmStorageState {
    fn create(options) -> Self { ... }  // 初始化新状态
}
```

**作用**: 不可变快照，捕获某一时刻的所有 Memtable 与 SST 信息
**关键设计**: 克隆成本低（只克隆指针），修改时创建新快照并原子替换

**验证**:

- 查看 `test_task3_storage_integration` 中冻结后 `imm_memtables.len()` 的增长

---

### 4. 内存表类：`MemTable` (mem_table.rs)

```
pub struct MemTable {
    id: usize,
    map: Arc<SkipMap<Bytes, Bytes>>,        // 无锁 SkipMap
    wal: Option<Wal>,                       // WAL（Day6）
    approximate_size: Arc<AtomicUsize>,     // 近似大小
}

impl MemTable {
    pub fn create(id) -> Self { ... }
    pub fn get(&self, key) -> Option<Bytes> { ... }
    pub fn put(&self, key, value) -> Result<()> { ... }
    pub fn approximate_size(&self) -> usize { ... }
}
```

**作用**: 基于 `crossbeam-skiplist::SkipMap` 的无锁内存表

- `create`: 初始化空表 + 原子计数器
- `get`: 直接查询 SkipMap（零拷贝克隆 `Bytes`）
- `put`: 更新 `approximate_size` → 插入 SkipMap
- `approximate_size`: 读原子计数器（用于容量判断）

**关键设计**:

- SkipMap 的 `insert` 只需 `&self`（无需可变引用），支持无锁并发
- `Bytes::clone()` 零拷贝（只增加引用计数）
- `AtomicUsize` 允许重复累加（非精确限制）

**验证**:

- 运行 `test_task1_memtable_get`（查询 API）
- 运行 `test_task1_memtable_overwrite`（覆盖写入）

---

## 完整读写流程（代码追踪）

### 写入流程：`storage.put("key1", "value1")`

```
1. MiniLsm::put("key1", "value1")
   ├─> LsmStorageInner::put("key1", "value1")
   │   ├─> 获读锁：state.read() → 快照
   │   ├─> 调 MemTable::put(key, value)
   │   │   ├─> Bytes::copy_from_slice(key)
   │   │   ├─> Bytes::copy_from_slice(value)
   │   │   ├─> approximate_size.fetch_add(key.len() + value.len())
   │   │   └─> SkipMap::insert(key_bytes, value_bytes)
   │   │
   │   └─> 调 try_freeze_memtable()
   │       ├─> 读快照的 memtable.approximate_size()
   │       ├─> 若 >= target_sst_size
   │       │   ├─> 获 state_lock（排他）
   │       │   ├─> 再次检查（双检锁）
   │       │   └─> 调 force_freeze_memtable()
   │       │       ├─> 创建新 MemTable
   │       │       ├─> 获写锁：state.write()
   │       │       ├─> 克隆当前快照
   │       │       ├─> std::mem::replace(memtable, new)
   │       │       ├─> imm_memtables.insert(0, old)
   │       │       └─> *guard = Arc::new(new_snapshot)
   │       └─> 释放 state_lock
   │
   └─> Ok(())
```

**代码位置**:

- 入口: `lsm_storage.rs:422` (`MiniLsm::put`)
- 核心: `lsm_storage.rs:303` (`LsmStorageInner::put`)
- MemTable: `mem_table.rs:99` (`MemTable::put`)
- 冻结: `lsm_storage.rs:380` (`try_freeze_memtable`)

**验证命令**:

```bash
# 测试基础写入
cargo test -p mini-lsm-starter test_task2_storage_integration

# 测试自动冻结
cargo test -p mini-lsm-starter test_task3_freeze_on_capacity -- --nocapture
```

---

### 读取流程：`storage.get("key1")`

```
1. MiniLsm::get("key1")
   ├─> LsmStorageInner::get("key1")
   │   ├─> 获读锁并克隆快照：Arc::clone(&state.read())
   │   ├─> 调 memtable.get(key)
   │   │   ├─> SkipMap::get(key) → Option<Entry>
   │   │   └─> value.clone() → Some(Bytes)
   │   │
   │   ├─> 若未找到，遍历 imm_memtables（从 [0] 到末尾，即新→旧）
   │   │   ├─> for imm_memtable in imm_memtables
   │   │   │   ├─> imm_memtable.get(key)
   │   │   │   ├─> 若找到且为空值（tombstone）→ 返回 Ok(None)
   │   │   │   └─> 若找到且非空 → 返回 Ok(Some(value))
   │   │   └─> 全部未找到 → Ok(None)
   │   │
   │   └─> 返回 Result<Option<Bytes>>
   │
   └─> 用户收到 Ok(Some(b"value1"))
```

**代码位置**:

- 入口: `lsm_storage.rs:410` (`MiniLsm::get`)
- 核心: `lsm_storage.rs:265` (`LsmStorageInner::get`)
- MemTable: `mem_table.rs:90` (`MemTable::get`)

**验证命令**:

```bash
# 测试多表读（活跃+冻结）
cargo test -p mini-lsm-starter test_task4_storage_integration -- --nocapture

# 输出 imm_memtables 数量与各表内容
cargo test -p mini-lsm-starter test_task4_storage_integration -- --nocapture --test-threads=1
```

---

### 删除流程：`storage.delete("key1")`

```
1. MiniLsm::delete("key1")
   ├─> LsmStorageInner::delete("key1")
   │   └─> self.put(key, b"")  // Tombstone
   │       ├─> MemTable::put(key, empty_bytes)
   │       └─> try_freeze_memtable()
   │
   └─> Ok(())

2. 后续 get("key1") 时：
   ├─> 查到空值（tombstone）
   └─> 返回 Ok(None)
```

**代码位置**:

- 入口: `lsm_storage.rs:429` (`MiniLsm::delete`)
- 实现: `lsm_storage.rs:330` (`LsmStorageInner::delete`)

**验证命令**:

```bash
cargo test -p mini-lsm-starter test_task2_storage_integration -- --nocapture
# 其中包含 storage.delete(b"2") 与随后 assert!(storage.get(b"2").unwrap().is_none())
```

---

## 关键设计验证

### 1. Copy-on-Write 状态管理

**设计**: `Arc<RwLock<Arc<LsmStorageState>>>`

**验证**:

```rust
// 快照克隆 → 低成本
let snapshot = {
    let guard = self.state.read();
    Arc::clone(&guard)  // 只增加引用计数，不复制实际数据
};

// 状态修改 → 原子替换
let mut guard = self.state.write();
*guard = Arc::new(new_snapshot);  // 指针交换，极速
```

**检查点**: 在 `lsm_storage.rs:265-295` (`LsmStorageInner::get`) 与 `lsm_storage.rs:350-378` (`force_freeze_memtable`) 中观察

---

### 2. 双重检查锁定

**设计**: 防止并发冻结创建多个空表

**验证**:

```rust
// 第一次检查（无锁）
let should_freeze = {
    let guard = self.state.read();
    guard.memtable.approximate_size() >= self.options.target_sst_size
};

if !should_freeze {
    return Ok(());
}

// 获锁后第二次检查（持有排他锁）
let state_lock = self.state_lock.lock();
let should_freeze = { ... };  // 再次确认
if should_freeze {
    self.force_freeze_memtable(&state_lock)?;
}
```

**检查点**: 在 `lsm_storage.rs:380-404` (`try_freeze_memtable`) 中观察

**验证命令**:

```bash
# 高并发测试：多线程同时触发冻结
cargo test -p mini-lsm-starter test_task3_freeze_on_capacity -- --nocapture --test-threads=4
# 应该只看到预期数量的冻结表，不会有重复空表
```

---

### 3. SkipMap 无锁并发

**设计**: `SkipMap::insert` 只需 `&self`

**验证**:

```rust
// 在 MemTable 中，put 无需 &mut self
pub fn put(&self, key: &[u8], value: &[u8]) -> Result<()> {
    // self 是不可变引用，但 SkipMap::insert 仍可写入（内部使用原子操作）
    self.map.insert(key_bytes, value_bytes);
    Ok(())
}
```

**检查点**: `mem_table.rs:99-112` 的 `put` 方法

---

## 快速验证清单

| 功能          | 测试用例                         | 代码行号                 |
| ------------- | -------------------------------- | ------------------------ |
| MemTable 基础 | `test_task1_memtable_get`        | `mem_table.rs:90`        |
| MemTable 覆盖 | `test_task1_memtable_overwrite`  | `mem_table.rs:90`        |
| 存储引擎读写  | `test_task2_storage_integration` | `lsm_storage.rs:265/303` |
| 冻结机制      | `test_task3_freeze_on_capacity`  | `lsm_storage.rs:380`     |
| 多表读路径    | `test_task4_storage_integration` | `lsm_storage.rs:265-295` |

**一键验证**:

```bash
cd /Users/jiwn2/dev/masallsome/mini-lsm
cargo test -p mini-lsm-starter --lib tests::week1_day1 -- --nocapture
```

---

## 代码阅读建议顺序

1. **从测试反推**: 打开 `src/tests/week1_day1.rs`，理解每个 `#[test]` 在验证什么
2. **读接口定义**:
   - `src/mem_table.rs` 的 `MemTable` 公开 API（`create/get/put/approximate_size`）
   - `src/lsm_storage.rs` 的 `LsmStorageInner` 核心方法
3. **追踪调用链**:
   - 选一个测试用例（如 `test_task3_freeze_on_capacity`）
   - 在 IDE 中"转到定义"逐层深入
   - 标注关键的锁点（`state_lock`、`state.write()`）
4. **理解数据结构**:
   - `LsmStorageState` 的各字段含义（活跃表 vs 冻结表）
   - `MemTable` 的 `Arc<SkipMap<Bytes, Bytes>>` 与 `Arc<AtomicUsize>`

---

## 常见问题

**Q: 为什么 `put` 要同时更新 `approximate_size`？**  
A: 用于容量判断。当累加大小 ≥ `target_sst_size` 时，触发冻结（Day 6 会刷到 SST）。

**Q: 为什么冻结表用 `Vec<Arc<MemTable>>` 而非 `Vec<MemTable>`？**  
A: `Arc` 允许多个指针共享同一份数据，避免冻结后还要复制。新读者可以继续访问冻结表。

**Q: Tombstone（空值）如何区分"不存在的键"？**  
A: 检查值是否为空字节：`if value.is_empty() { return Ok(None) }`。逻辑上等同"已删除"。

**Q: 为什么需要 `state_lock` 而不是只用 `state` 的写锁？**  
A: `state_lock` 是状态修改操作（冻结、刷盘）的排他保护。`state` 的写锁用于快速替换指针。分离降低延迟。
