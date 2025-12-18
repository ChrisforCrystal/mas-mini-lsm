前进# 中文注释指南

## 概述

已为 `mini-lsm-starter/src/lsm_storage.rs` 添加详细的中文注释，帮助快速理解核心数据结构和并发模式。

## 已添加注释的位置

### 1. BlockCache 类型别名 (Line ~9)

```rust
/// Block 缓存：键为 (SST_ID, Block_Index)，值为缓存的 Block 数据块
pub type BlockCache = moka::sync::Cache<(usize, usize), Arc<Block>>;
```

**说明**: 解释 Block 缓存的作用和键值结构

---

### 2. LsmStorageState 结构体 (Line ~13)

```rust
/// 存储引擎的状态快照（不可变）
///
/// 使用 Copy-on-Write 模式管理：新的修改创建新快照并原子替换指针。
/// 这样读操作可以在快照上进行，不被并发写阻塞。
#[derive(Clone)]
pub struct LsmStorageState {
```

#### 字段注释：

- **memtable**: 当前活跃的 Memtable（可写入）
- **imm_memtables**: 已冻结的不可变 Memtable 列表（新到旧排序）
- **l0_sstables**: L0 层的 SST 列表（还未分层）
- **levels**: 各层的 SST 列表（用于分层压缩）
- **sstables**: SST 对象的缓存映射

**关键概念**:

- CoW (Copy-on-Write) 模式实现无阻塞读
- 状态快照是不可变的，可安全共享
- Week 6 前 `l0_sstables` 和 `levels` 为空

---

### 3. CompactionFilter 枚举 (Line ~53)

```rust
/// Compaction 过滤器：在压缩时可以删除满足条件的数据。
/// 例如 Prefix 过滤器可以删除特定前缀的所有 KV。
#[derive(Clone, Debug)]
pub enum CompactionFilter {
```

**说明**: Week 2+ 功能，用于 Compaction 时的数据过滤

---

### 4. LsmStorageInner 结构体 (Line ~62)

```rust
/// LSM 树的存储引擎核心实现
///
/// 包含所有读写操作、状态管理、冻结/刷盘/压缩逻辑。
/// 外部通过 MiniLsm 包装器访问。
pub(crate) struct LsmStorageInner {
```

#### 核心字段注释：

##### 1. 状态管理 (state + state_lock)

```rust
/// Copy-on-Write 状态管理：
/// - 外层 RwLock: 保护当前活跃状态指针（读锁快，写锁罕见）
/// - 内层 Arc<LsmStorageState>: 不可变快照（克隆廉价，可安全共享）
/// 读操作：获取读锁 → 克隆 Arc → 释放锁 → 在快照上操作（无锁）
pub(crate) state: Arc<RwLock<Arc<LsmStorageState>>>,

/// 状态修改锁：串行化冻结、刷盘、压缩等状态变更操作。
/// 防止并发修改导致的竞态条件（如两个线程同时冻结）。
pub(crate) state_lock: Mutex<()>,
```

##### 2. 资源管理

```rust
path: PathBuf,  // 数据文件存储目录路径

/// Block 缓存：缓存最近访问的数据块，加速重复查询。
pub(crate) block_cache: Arc<BlockCache>,

/// SST ID 生成器：保证每个新 SST 有唯一 ID。原子操作，无需锁。
next_sst_id: AtomicUsize,
```

##### 3. 配置与策略

```rust
/// 存储引擎配置项（容量限制、压缩策略等）。
pub(crate) options: Arc<LsmStorageOptions>,

/// 压缩控制器：管理 Leveled/Tiered/Simple 等压缩策略。Week 2 启用。
pub(crate) compaction_controller: CompactionController,
```

##### 4. Week 2+ 功能

```rust
/// 元数据清单：记录 SST 文件列表、版本号等。用于持久化与恢复。Week 1 Day 6 启用。
pub(crate) manifest: Option<Manifest>,

/// MVCC 模块：事务、可见性、时间戳水位线管理。Week 3 启用。
pub(crate) mvcc: Option<LsmMvccInner>,

/// Compaction 过滤器列表：压缩时应用这些过滤器删除数据。
pub(crate) compaction_filters: Arc<Mutex<Vec<CompactionFilter>>>,
```

**关键设计**:

- 双重检查锁定（Double-Checked Locking）优化 `try_freeze_memtable`
- 原子操作用于 SST ID 生成（无锁）
- 状态快照使读操作无阻塞

---

### 5. MiniLsm 结构体 (Line ~130)

```rust
/// LSM 存储引擎的外部接口（用户应该使用这个）
///
/// 包装 LsmStorageInner 并管理后台线程（刷盘、压缩）。
/// 对外提供 get/put/delete/scan 等标准数据库操作。
pub struct MiniLsm {
```

#### 字段注释：

- **inner**: 内核引擎实现
- **flush_notifier/flush_thread**: Memtable 刷盘线程控制（Week 1 Day 6）
- **compaction_notifier/compaction_thread**: Compaction 线程控制（Week 2）

**说明**: MiniLsm 是用户面向的 API，内部管理两个后台线程

---

### 6. LsmStorageOptions 结构体 (Line ~160)

```rust
/// LSM 存储引擎的配置项
#[derive(Debug, Clone)]
pub struct LsmStorageOptions {
```

#### 配置字段注释：

```rust
/// Block 数据块的大小（字节）。Day 3 开始使用。
/// 一个 SST 包含多个 Block；Block 是 I/O 和缓存的基本单位。
pub block_size: usize,

/// SST（不可变表）的目标大小（字节）。也是 Memtable 冻结的阈值。
/// 当 Memtable 的 approximate_size 超过此值时触发冻结。
/// 典型值：2 MB (2 << 20)
pub target_sst_size: usize,

/// 内存中最多保留的 Memtable 数（活跃 + 冻结）。
/// 超过此数则必须强制刷盘（flush）最老的冻结表，否则会 block 新写入。
/// Day 6 实现 flush 后生效。
pub num_memtable_limit: usize,

/// 压缩策略配置：NoCompaction / Simple / Leveled / Tiered。
/// Week 1 使用 NoCompaction；Week 2 开始选择具体策略。
pub compaction_options: CompactionOptions,

/// 是否启用 Write-Ahead Log（WAL）持久化。
/// false: 宕机丢失；true: 宕机可恢复。Day 6 实现。
pub enable_wal: bool,

/// 是否启用可串行化隔离级别（SERIALIZABLE）。
/// 需要 MVCC 支持，Week 3 实现。
pub serializable: bool,
```

---

### 7. LsmStorageInner::next_sst_id 方法 (Line ~186)

```rust
/// 获取下一个 SST ID（线程安全，无锁）
///
/// 用于创建新 Memtable 或新 SST。返回值全局递增，保证唯一性。
pub(crate) fn next_sst_id(&self) -> usize {
    // 原子操作，多线程安全。SeqCst 保证全局可见性。
    self.next_sst_id
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}
```

---

## 关键概念汇总

### Copy-on-Write (CoW) 模式

```
读操作流程：
  1. 获取 RwLock 读锁
  2. 克隆 Arc<LsmStorageState> 指针（O(1) 操作）
  3. 释放锁
  4. 在快照上进行查询（无锁）

写操作流程：
  1. 获取 state_lock（互斥锁）
  2. 获取 RwLock 写锁
  3. 创建新的 LsmStorageState
  4. 原子替换指针
  5. 释放写锁和互斥锁
```

### 并发保证

- **读读**: 无竞争（基于快照）
- **读写**: 无阻塞（读获取快照，写修改快照）
- **写写**: 序列化（state_lock 保证）

### Week 别对应的启用功能

- **Week 1 Day 1**: memtable、get、put、delete、冻结机制
- **Week 1 Day 6**: flush（刷盘）、manifest、WAL
- **Week 2**: Compaction、compaction_controller、压缩过滤器
- **Week 3**: MVCC、事务、可见性控制

---

## 使用指南

### 快速导航

1. **理解状态管理** → 从 `LsmStorageState` 开始
2. **理解并发** → 看 `LsmStorageInner` 的 `state` 和 `state_lock`
3. **理解读路径** → 查看 `LsmStorageInner::get()` 的实现
4. **理解写路径** → 查看 `LsmStorageInner::put()` 的实现
5. **理解冻结机制** → 查看 `try_freeze_memtable()` 和 `force_freeze_memtable()`

### 验证方式

运行 Week 1 Day 1 的完整测试：

```bash
cd /Users/jiwn2/dev/masallsome/mini-lsm
cargo test -p mini-lsm-starter --lib tests::week1_day1 -- --nocapture
```

所有 6 个测试应该全部通过：

- ✅ test_task1_memtable
- ✅ test_task2_storage_integration
- ✅ test_task3_freeze_on_capacity
- ✅ test_task4_multi_table_read

---

## 文件位置参考

```
mini-lsm-starter/src/
├── lsm_storage.rs          ← 所有这些注释都在这里
├── mem_table.rs            ← 已有中文注释（之前添加）
├── block.rs
├── table.rs
├── tests/
│   └── week1_day1.rs       ← Week 1 Day 1 的测试用例
```

---

## 下一步学习路径

1. **理解数据结构** (现在)

   - 阅读 `LsmStorageState` 和 `LsmStorageInner` 的注释
   - 理解 CoW 模式如何实现无阻塞读

2. **跟踪执行流** (参考 READING_GUIDE.md)

   - get() 方法：如何在 memtable → imm_memtables → levels 中搜索
   - put() 方法：如何进入 memtable 并触发冻结
   - freeze() 方法：双重检查锁定的实现

3. **理解并发**

   - RwLock 的作用（快速获取快照）
   - state_lock 的作用（序列化状态修改）
   - 原子操作的作用（SST ID 的安全生成）

4. **复习 Week 1 Day 1 测试**
   - 运行测试验证理解
   - 尝试修改代码看行为如何改变

---

**最后更新**: $(date '+%Y-%m-%d %H:%M:%S')
