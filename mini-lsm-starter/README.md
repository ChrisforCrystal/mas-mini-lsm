# Mini-LSM Starter

基于 [skyzh/mini-lsm](https://github.com/skyzh/mini-lsm) 教程的 LSM 存储引擎实现。

## 项目概述

Mini-LSM 是一个教学性质的 Log-Structured Merge Tree (LSM) 存储引擎实现。本项目按照官方教程逐步实现，当前已完成 **Week 1 Day 1: Memtable** 功能。

## 当前进度

### ✅ Week 1 Day 1 - Memtable (已完成)

实现了 LSM 存储引擎的内存表（Memtable）组件：

- **MemTable 基础操作**

  - `create(id)` - 创建新的 Memtable
  - `get(key)` - 查询键值（无锁，零拷贝）
  - `put(key, value)` - 插入/更新键值
  - `approximate_size()` - 返回近似字节大小

- **存储引擎集成**

  - `LsmStorageInner::get(key)` - 从存储引擎读取
  - `LsmStorageInner::put(key, value)` - 写入存储引擎
  - `LsmStorageInner::delete(key)` - 删除键（tombstone）

- **Memtable 冻结机制**

  - `force_freeze_memtable()` - 强制冻结当前 Memtable
  - 容量检查和自动冻结（基于 `target_sst_size`）
  - 双重检查锁定模式防止并发冻结

- **多 Memtable 读路径**
  - 搜索顺序：活跃表 → 冻结表（从新到旧）
  - Tombstone 处理：空值表示已删除

## 技术栈

- **语言**: Rust (latest stable, 2021 edition)
- **核心依赖**:
  - `crossbeam-skiplist` - 无锁并发 SkipMap
  - `bytes` - 零拷贝字节缓冲
  - `parking_lot` - 高效 RwLock/Mutex
  - `anyhow` - 错误处理

## 快速开始

### 环境准备

```bash
# 确认 Rust 环境
rustc --version  # 需要 stable 版本

# 克隆仓库
git clone <repository-url>
cd mini-lsm
```

### 运行测试

```bash
# 复制 Week 1 Day 1 测试用例
cargo run -p mini-lsm-xtask -- copy-test --week 1 --day 1

# 运行测试
cargo test -p mini-lsm-starter

# 运行特定任务测试
cargo test -p mini-lsm-starter test_task1  # Memtable 基础
cargo test -p mini-lsm-starter test_task2  # 存储引擎集成
cargo test -p mini-lsm-starter test_task3  # 冻结机制
cargo test -p mini-lsm-starter test_task4  # 多表读路径
```

### 使用示例

```rust
use mini_lsm_starter::lsm_storage::{LsmStorageOptions, MiniLsm};
use tempfile::tempdir;

fn main() -> anyhow::Result<()> {
    // 创建临时目录
    let dir = tempdir()?;

    // 打开存储引擎
    let storage = MiniLsm::open(
        dir.path(),
        LsmStorageOptions::default_for_week1_test()
    )?;

    // 写入数据
    storage.put(b"key1", b"value1")?;
    storage.put(b"key2", b"value2")?;

    // 读取数据
    let value = storage.get(b"key1")?;
    assert_eq!(value, Some(bytes::Bytes::from_static(b"value1")));

    // 删除数据
    storage.delete(b"key1")?;
    let value = storage.get(b"key1")?;
    assert_eq!(value, None);  // 已删除

    Ok(())
}
```

## 核心架构

### 状态管理 (Copy-on-Write)

```
Arc<RwLock<Arc<LsmStorageState>>>
     │          │
     │          └── 不可变状态快照（克隆成本低）
     └── 保护当前活跃快照指针
```

### 数据结构

```
LsmStorageState
├── memtable: Arc<MemTable>           # 当前活跃表（可写入）
├── imm_memtables: Vec<Arc<MemTable>> # 冻结表列表（从新到旧）
├── l0_sstables: Vec<usize>           # L0 层 SST（待实现）
├── levels: Vec<(usize, Vec<usize>)>  # 各层 SST（待实现）
└── sstables: HashMap<usize, Arc<SsTable>>  # SST 对象（待实现）
```

### 并发控制

- **SkipMap**: 无锁并发读写，`insert` 只需 `&self`
- **state_lock**: 串行化状态修改操作（冻结、刷新）
- **双重检查锁定**: 避免并发冻结导致的重复空表

## 目录结构

```
mini-lsm-starter/
├── Cargo.toml
├── README.md
└── src/
    ├── lib.rs           # 库入口
    ├── mem_table.rs     # MemTable 实现 ✅
    ├── lsm_storage.rs   # 存储引擎实现 ✅
    ├── key.rs           # KeySlice/KeyBytes 类型
    ├── block/           # Block 结构（Week 1 Day 3）
    ├── table/           # SSTable 结构（Week 1 Day 4）
    ├── iterators/       # 迭代器（Week 1 Day 2）
    ├── compact/         # Compaction 策略（Week 2）
    ├── mvcc/            # MVCC 事务（Week 3）
    └── tests/           # 测试用例
```

## 开发规范

本项目遵循 [Mini-LSM Constitution](../.specify/memory/constitution.md) 中定义的开发原则：

1. **Tutorial-Driven**: 严格按教程顺序实现
2. **Test-First**: 测试驱动开发
3. **Concurrency Safety**: 并发安全优先
4. **Immutable Persistence**: 不可变持久化
5. **Incremental Complexity**: 渐进式复杂度

## 后续计划

- [ ] Week 1 Day 2: Merge Iterator
- [ ] Week 1 Day 3: Block
- [ ] Week 1 Day 4: SSTable
- [ ] Week 1 Day 5: Read Path
- [ ] Week 1 Day 6: Write Path
- [ ] Week 1 Day 7: Bloom Filter

## 参考资料

- [Mini-LSM 官方教程](https://skyzh.github.io/mini-lsm/)
- [Mini-LSM GitHub 仓库](https://github.com/skyzh/mini-lsm)
- [Week 1 Day 1: Memtable](https://skyzh.github.io/mini-lsm/week1-01-memtable.html)

## License

Apache License 2.0
