# Data Model: Memtable (Week 1 Day 1)

本文档定义 Memtable 功能涉及的核心数据实体和关系。

---

## 实体定义

### MemTable

内存中的有序键值存储，基于 SkipList 实现。

| 字段               | 类型                         | 说明                              |
| ------------------ | ---------------------------- | --------------------------------- |
| `id`               | `usize`                      | 唯一标识符，用于后续 SST 文件命名 |
| `map`              | `Arc<SkipMap<Bytes, Bytes>>` | 底层存储结构，支持无锁并发读写    |
| `approximate_size` | `Arc<AtomicUsize>`           | 近似字节大小，用于容量判断        |
| `wal`              | `Option<Wal>`                | Write-Ahead Log（本阶段为 None）  |

**不变量 (Invariants)**:

- `id` 在存储引擎生命周期内唯一
- `map` 中同一个 key 只有一个 entry（覆盖写入）
- 删除操作写入空值（tombstone），不真正删除

---

### LsmStorageState

LSM 存储引擎的状态快照，采用 Copy-on-Write 模式管理。

| 字段            | 类型                           | 说明                            |
| --------------- | ------------------------------ | ------------------------------- |
| `memtable`      | `Arc<MemTable>`                | 当前活跃的可变 Memtable         |
| `imm_memtables` | `Vec<Arc<MemTable>>`           | 已冻结的不可变 Memtable 列表    |
| `l0_sstables`   | `Vec<usize>`                   | L0 层 SST ID 列表（本阶段为空） |
| `levels`        | `Vec<(usize, Vec<usize>)>`     | 各层 SST（本阶段为空）          |
| `sstables`      | `HashMap<usize, Arc<SsTable>>` | SST 对象映射（本阶段为空）      |

**不变量 (Invariants)**:

- 始终有且仅有一个活跃 `memtable`
- `imm_memtables` 按冻结时间倒序排列（`[0]` 是最新冻结的）
- 状态快照一旦创建即不可变

---

### LsmStorageInner

存储引擎内部实现，管理状态和并发控制。

| 字段          | 类型                                | 说明                   |
| ------------- | ----------------------------------- | ---------------------- |
| `state`       | `Arc<RwLock<Arc<LsmStorageState>>>` | Copy-on-Write 状态管理 |
| `state_lock`  | `Mutex<()>`                         | 状态修改同步锁         |
| `path`        | `PathBuf`                           | 存储目录路径           |
| `block_cache` | `Arc<BlockCache>`                   | 块缓存（本阶段未使用） |
| `next_sst_id` | `AtomicUsize`                       | 下一个 SST/Memtable ID |
| `options`     | `Arc<LsmStorageOptions>`            | 配置选项               |

**并发控制**:

- `state.read()`: 获取当前状态快照的只读访问
- `state.write()`: 替换状态快照（原子操作）
- `state_lock`: 串行化状态修改操作（冻结、刷新）

---

### LsmStorageOptions

存储引擎配置选项。

| 字段                 | 类型                | 说明                  | 默认值        |
| -------------------- | ------------------- | --------------------- | ------------- |
| `block_size`         | `usize`             | Block 大小（字节）    | 4096          |
| `target_sst_size`    | `usize`             | SST/Memtable 目标大小 | 2 << 20 (2MB) |
| `num_memtable_limit` | `usize`             | 最大 Memtable 数量    | 3             |
| `compaction_options` | `CompactionOptions` | 压缩策略配置          | NoCompaction  |
| `enable_wal`         | `bool`              | 是否启用 WAL          | false         |
| `serializable`       | `bool`              | 是否启用可串行化事务  | false         |

---

## 实体关系

```
┌─────────────────────────────────────────────────────────────┐
│                    LsmStorageInner                          │
│  ┌─────────────────────────────────────────────────────┐   │
│  │  state: Arc<RwLock<Arc<LsmStorageState>>>           │   │
│  │  ┌───────────────────────────────────────────────┐  │   │
│  │  │           LsmStorageState (Snapshot)          │  │   │
│  │  │  ┌─────────────────┐                          │  │   │
│  │  │  │    memtable     │ ◄── 活跃表（可写入）      │  │   │
│  │  │  │  Arc<MemTable>  │                          │  │   │
│  │  │  └─────────────────┘                          │  │   │
│  │  │  ┌─────────────────────────────────────────┐  │  │   │
│  │  │  │           imm_memtables                 │  │  │   │
│  │  │  │  [0]: 最新冻结                           │  │  │   │
│  │  │  │  [1]: 次新冻结                           │  │  │   │
│  │  │  │  ...                                    │  │  │   │
│  │  │  └─────────────────────────────────────────┘  │  │   │
│  │  └───────────────────────────────────────────────┘  │   │
│  └─────────────────────────────────────────────────────┘   │
│  state_lock: Mutex<()>  ◄── 状态修改同步                    │
└─────────────────────────────────────────────────────────────┘
```

---

## 状态转换

### Memtable 生命周期

```
创建 (id=N)
    │
    ▼
┌─────────────┐
│   Active    │ ◄── state.memtable
│  (Mutable)  │
└─────────────┘
    │ 容量达到限制
    ▼
┌─────────────┐
│   Frozen    │ ◄── state.imm_memtables[0]
│ (Immutable) │
└─────────────┘
    │ (Week 1 Day 6: Flush to SST)
    ▼
┌─────────────┐
│  Flushed    │ ◄── 从内存移除，持久化为 SST
└─────────────┘
```

### 冻结操作状态变化

**Before**:

```
memtable: MemTable(id=0, size=260MB)
imm_memtables: []
```

**After `force_freeze_memtable`**:

```
memtable: MemTable(id=1, size=0)  ◄── 新创建
imm_memtables: [MemTable(id=0, size=260MB)]  ◄── 旧表移入
```
