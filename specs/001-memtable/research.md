# Research: Memtable (Week 1 Day 1)

## 技术研究总结

本文档记录了 Memtable 实现的技术研究结果，所有决策均基于 [mini-LSM 官方教程](https://skyzh.github.io/mini-lsm/week1-01-memtable.html)。

---

## 1. 数据结构选择

### 决策: crossbeam-skiplist

**选择理由**:

- 教程指定使用 `crossbeam-skiplist` 作为 Memtable 底层结构
- 支持无锁并发读写，`insert` 操作只需要不可变引用 `&self`
- 提供类似 `BTreeMap` 的有序键值存储接口
- 天然支持范围扫描（后续 Day 2 Iterator 需要）

**备选方案及排除理由**:

| 方案                         | 排除理由                                    |
| ---------------------------- | ------------------------------------------- |
| `std::collections::BTreeMap` | 需要 `&mut self` 修改，必须加锁，并发性能差 |
| `dashmap::DashMap`           | 无序，不支持范围扫描                        |
| ART (Adaptive Radix Tree)    | 实现复杂，教程未使用                        |
| Vector + 排序                | 写入 O(n)，不适合频繁写入场景               |

---

## 2. 字节存储类型

### 决策: bytes::Bytes

**选择理由**:

- `Bytes` 类似 `Arc<[u8]>`，克隆操作是零拷贝（仅增加引用计数）
- 切片操作不复制数据，只创建新引用
- 教程指定使用，与 skiplist 配合良好
- 内存在无引用时自动释放

**API 使用**:

```rust
use bytes::Bytes;

// 从切片创建（会复制数据）
let b = Bytes::copy_from_slice(b"hello");

// 克隆（零拷贝）
let b2 = b.clone(); // 只增加引用计数

// 切片（零拷贝）
let slice = b.slice(0..3); // 共享底层数据
```

---

## 3. 并发控制策略

### 决策: Copy-on-Write + state_lock

**状态结构**:

```rust
pub(crate) struct LsmStorageInner {
    pub(crate) state: Arc<RwLock<Arc<LsmStorageState>>>,
    pub(crate) state_lock: Mutex<()>,
    // ...
}
```

**设计理由**:

1. **双层 Arc 的作用**:

   - 内层 `Arc<LsmStorageState>`: 不可变状态快照，克隆成本低
   - 外层 `RwLock`: 保护当前活跃快照指针

2. **读操作流程**:

   ```rust
   let snapshot = {
       let guard = self.state.read();
       Arc::clone(&guard) // 快速克隆，立即释放锁
   };
   // 使用 snapshot 操作，无锁
   ```

3. **写操作流程**（状态修改）:

   ```rust
   let new_state = {
       let current = self.state.read();
       let mut state = current.as_ref().clone();
       // 修改 state
       Arc::new(state)
   };
   {
       let mut guard = self.state.write();
       *guard = new_state; // 原子替换
   }
   ```

4. **state_lock 的作用**:
   - 防止多线程同时触发状态修改（如冻结、刷新）
   - 示例：两个线程同时检测到容量超限，可能创建多个空 Memtable

---

## 4. 删除操作实现

### 决策: Tombstone（空值标记）

**选择理由**:

- LSM 树标准做法，保持数据不可变性
- 延迟删除，由后台 Compaction 清理
- 简化并发控制

**实现方式**:

```rust
pub fn delete(&self, key: &[u8]) -> Result<()> {
    self.put(key, b"") // 写入空值作为 tombstone
}

pub fn get(&self, key: &[u8]) -> Result<Option<Bytes>> {
    match memtable.get(key) {
        Some(value) if value.is_empty() => Ok(None), // tombstone
        Some(value) => Ok(Some(value)),
        None => Ok(None),
    }
}
```

---

## 5. 容量管理

### 决策: 近似大小 + 软限制

**计算方式**:

```rust
// put 时累加
self.approximate_size.fetch_add(
    key.len() + value.len(),
    Ordering::Relaxed
);
```

**特点**:

- 非精确计算：重复写入同一个键会重复累加
- 软限制：超过阈值时触发冻结，但不阻止当前写入
- 阈值 = `target_sst_size`（约 256MB）

**冻结触发逻辑**:

```rust
fn put(&self, key: &[u8], value: &[u8]) -> Result<()> {
    // 1. 写入 memtable
    // 2. 检查大小
    if self.approximate_size() >= self.options.target_sst_size {
        let _lock = self.state_lock.lock();
        // 双重检查，防止并发冻结
        if self.state.read().memtable.approximate_size() >= self.options.target_sst_size {
            self.force_freeze_memtable()?;
        }
    }
    Ok(())
}
```

---

## 6. 读路径顺序

### 决策: 活跃表优先，从新到旧

**搜索顺序**:

1. 当前活跃 `memtable`
2. `imm_memtables[0]`（最近冻结）
3. `imm_memtables[1]`
4. ...（从新到旧）

**理由**:

- 最新数据在活跃表
- 冻结表按时间倒序排列
- 找到即返回，保证返回最新版本

---

## 参考资料

- [Mini-LSM Week 1 Day 1: Memtables](https://skyzh.github.io/mini-lsm/week1-01-memtable.html)
- [crossbeam-skiplist 文档](https://docs.rs/crossbeam-skiplist/latest/crossbeam_skiplist/)
- [bytes crate 文档](https://docs.rs/bytes/latest/bytes/)
