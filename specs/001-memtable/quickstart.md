# Quick Start: Memtable (Week 1 Day 1)

本指南帮助你快速开始 Memtable 功能的实现。

---

## 环境准备

### 1. 克隆仓库

```bash
git clone https://github.com/skyzh/mini-lsm.git
cd mini-lsm
```

### 2. 验证 Rust 环境

```bash
rustc --version  # 需要 stable 版本
cargo --version
```

### 3. 复制测试用例

```bash
cargo x copy-test --week 1 --day 1
```

### 4. 运行测试（预期全部失败）

```bash
cargo x scheck
```

---

## 实现步骤

### Task 1: SkipList Memtable

**文件**: `mini-lsm-starter/src/mem_table.rs`

```rust
impl MemTable {
    /// 创建新的 Memtable
    pub fn create(id: usize) -> Self {
        Self {
            id,
            map: Arc::new(SkipMap::new()),
            wal: None,
            approximate_size: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// 查询键值
    pub fn get(&self, key: &[u8]) -> Option<Bytes> {
        self.map
            .get(key)
            .map(|entry| entry.value().clone())
    }

    /// 插入键值对
    pub fn put(&self, key: &[u8], value: &[u8]) -> Result<()> {
        let key = Bytes::copy_from_slice(key);
        let value = Bytes::copy_from_slice(value);
        self.approximate_size
            .fetch_add(key.len() + value.len(), Ordering::Relaxed);
        self.map.insert(key, value);
        Ok(())
    }
}
```

**验证**:

```bash
cargo test test_task1
```

---

### Task 2: Single Memtable in Engine

**文件**: `mini-lsm-starter/src/lsm_storage.rs`

```rust
impl LsmStorageInner {
    /// 从存储引擎读取
    pub fn get(&self, key: &[u8]) -> Result<Option<Bytes>> {
        let snapshot = {
            let guard = self.state.read();
            Arc::clone(&guard)
        };

        if let Some(value) = snapshot.memtable.get(key) {
            if value.is_empty() {
                return Ok(None); // tombstone
            }
            return Ok(Some(value));
        }
        Ok(None)
    }

    /// 写入存储引擎
    pub fn put(&self, key: &[u8], value: &[u8]) -> Result<()> {
        let guard = self.state.read();
        guard.memtable.put(key, value)
    }

    /// 删除（写入 tombstone）
    pub fn delete(&self, key: &[u8]) -> Result<()> {
        self.put(key, b"")
    }
}
```

**验证**:

```bash
cargo test test_task2
```

---

### Task 3: Freezing Memtable

**文件**: `mini-lsm-starter/src/lsm_storage.rs`

```rust
impl LsmStorageInner {
    /// 强制冻结当前 Memtable
    pub fn force_freeze_memtable(&self, state_lock_observer: &MutexGuard<()>) -> Result<()> {
        let new_memtable = Arc::new(MemTable::create(self.next_sst_id()));

        let mut guard = self.state.write();
        let mut snapshot = guard.as_ref().clone();

        // 将当前活跃表移入冻结列表头部
        let old_memtable = std::mem::replace(&mut snapshot.memtable, new_memtable);
        snapshot.imm_memtables.insert(0, old_memtable);

        *guard = Arc::new(snapshot);
        Ok(())
    }

    /// 修改 put 以检查容量
    pub fn put(&self, key: &[u8], value: &[u8]) -> Result<()> {
        {
            let guard = self.state.read();
            guard.memtable.put(key, value)?;
        }

        // 检查是否需要冻结
        self.try_freeze_memtable()?;
        Ok(())
    }

    fn try_freeze_memtable(&self) -> Result<()> {
        let should_freeze = {
            let guard = self.state.read();
            guard.memtable.approximate_size() >= self.options.target_sst_size
        };

        if should_freeze {
            let state_lock = self.state_lock.lock();
            // 双重检查
            let guard = self.state.read();
            if guard.memtable.approximate_size() >= self.options.target_sst_size {
                drop(guard);
                self.force_freeze_memtable(&state_lock)?;
            }
        }
        Ok(())
    }
}
```

**验证**:

```bash
cargo test test_task3
```

---

### Task 4: Multi-Memtable Read Path

**文件**: `mini-lsm-starter/src/lsm_storage.rs`

```rust
impl LsmStorageInner {
    pub fn get(&self, key: &[u8]) -> Result<Option<Bytes>> {
        let snapshot = {
            let guard = self.state.read();
            Arc::clone(&guard)
        };

        // 1. 搜索活跃 Memtable
        if let Some(value) = snapshot.memtable.get(key) {
            if value.is_empty() {
                return Ok(None);
            }
            return Ok(Some(value));
        }

        // 2. 搜索冻结 Memtables（从新到旧）
        for imm in &snapshot.imm_memtables {
            if let Some(value) = imm.get(key) {
                if value.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(value));
            }
        }

        Ok(None)
    }
}
```

**验证**:

```bash
cargo test test_task4
```

---

## 完整验证

```bash
# 运行所有 Week 1 Day 1 测试
cargo x scheck

# 或单独运行
cargo test week1_day1
```

---

## 常见问题

### Q: 为什么 put 不需要 &mut self？

A: `crossbeam-skiplist` 的 `insert` 方法只需要 `&self`，内部使用原子操作实现无锁并发。

### Q: 为什么使用 state_lock 而不是 state.write()？

A: `state_lock` 用于同步状态修改操作，防止多线程同时触发冻结。I/O 操作在锁外执行，最小化锁持有时间。

### Q: tombstone 什么时候被清理？

A: Week 2 的 Compaction 会在合并 SST 时清理 tombstone（如果是 bottom level）。

---

## 下一步

完成后继续 [Week 1 Day 2: Merge Iterator](https://skyzh.github.io/mini-lsm/week1-02-merge-iterator.html)
