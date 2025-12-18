# Week 1 Day 1 - 代码阅读与验证完整指南

## 🎯 你现在拥有的工具

### 1. **verify_day1.sh** - 交互式验证脚本

```bash
# 逐步运行（推荐）
bash verify_day1.sh 1    # 理论准备
bash verify_day1.sh 2    # 代码定位
bash verify_day1.sh 3    # 基础单元测试
bash verify_day1.sh 4    # 存储引擎集成
bash verify_day1.sh 5    # 冻结机制
bash verify_day1.sh 6    # 多表读路径
bash verify_day1.sh 7    # 全量验证
bash verify_day1.sh 8    # 代码审查清单

# 或一次性运行所有
bash verify_day1.sh
```

### 2. **navigate_code.py** - 代码导航工具

```bash
# 查看 MemTable 的所有方法位置
python3 navigate_code.py memtable

# 查看 LsmStorageInner 的所有方法位置
python3 navigate_code.py storage

# 查看关键代码执行流
python3 navigate_code.py flows

# 在 VS Code 中打开所有相关文件
python3 navigate_code.py vscode-open
```

### 3. **READING_GUIDE.md** - 详细的代码阅读指南

位置: `specs/001-memtable/READING_GUIDE.md`

包含：

- 完整的类级别调用链
- 每个方法的详细说明（中文注释）
- 设计模式验证（COW、双检锁、SkipMap）
- 测试映射表

---

## 📚 推荐学习路径

### 第一天（2 小时）

#### 1️⃣ **理论基础** (15 min)

```bash
bash verify_day1.sh 1
```

要点：

- MemTable 为什么用 SkipMap？（无锁并发）
- 为什么需要 LsmStorageState？（COW 模式）
- state_lock 的作用是什么？（防止并发冻结重复）

#### 2️⃣ **代码定位** (10 min)

```bash
python3 navigate_code.py memtable
python3 navigate_code.py storage
```

在 VS Code 中打开这些文件：

- `mini-lsm-starter/src/mem_table.rs` (150 行)
- `mini-lsm-starter/src/lsm_storage.rs` (410 行)

#### 3️⃣ **单元测试验证** (5 min)

```bash
bash verify_day1.sh 3
```

理解 MemTable API：

- `create()` 初始化 SkipMap + 原子计数器
- `put()` 更新大小后插入
- `get()` 零拷贝查询

#### 4️⃣ **代码走读** (30 min)

打开 `specs/001-memtable/READING_GUIDE.md`，按顺序阅读：

1. 入口点分析（MiniLsm）
2. 核心类（LsmStorageInner）
3. 状态快照（LsmStorageState）
4. 内存表（MemTable）

#### 5️⃣ **集成测试验证** (10 min)

```bash
bash verify_day1.sh 4
bash verify_day1.sh 5
bash verify_day1.sh 6
```

验证：

- 读写路径的交互
- 冻结机制的双检锁
- 多表读的版本隔离

#### 6️⃣ **全量验证** (5 min)

```bash
bash verify_day1.sh 7
```

确认所有 6 个测试通过

#### 7️⃣ **代码审查清单** (15 min)

```bash
bash verify_day1.sh 8
```

逐项检查实现，理解每个设计决策

---

## 🔍 关键验证点（快速检查表）

### ✅ MemTable 的无锁并发

```rust
// ✓ 在 mem_table.rs:39 中检查结构
pub struct MemTable {
    map: Arc<SkipMap<Bytes, Bytes>>,
    approximate_size: Arc<AtomicUsize>,
}
// 为什么？SkipMap 和 AtomicUsize 都是无锁的
```

**验证命令：**

```bash
cargo test -p mini-lsm-starter test_task1_memtable -- --nocapture
```

**预期输出：**

```
test result: ok. 2 passed
```

---

### ✅ COW 状态管理

```rust
// ✓ 在 lsm_storage.rs:42 中检查 state 字段
state: Arc<RwLock<Arc<LsmStorageState>>>,
// 为什么双 Arc？
// - 外层 Arc<RwLock<...>>: 保护对状态指针的写入
// - 内层 Arc<LsmStorageState>: 多个读者可共享相同的不可变状态快照
```

**验证命令：**

```bash
cargo test -p mini-lsm-starter test_task2_storage_integration -- --nocapture
```

**预期输出：**

```
test result: ok. 1 passed
```

---

### ✅ 双检锁冻结机制

```rust
// ✓ 在 lsm_storage.rs:380 中检查双检锁
// 第一次检查（无锁）
if should_freeze {
    // 获排他锁
    let mut state_guard = self.state_lock.lock();
    // 第二次检查（防并发冻结重复）
    if should_freeze {
        // 执行冻结
    }
}
// 为什么需要双检？减少锁持有时间
```

**验证命令：**

```bash
cargo test -p mini-lsm-starter test_task3_freeze_on_capacity -- --nocapture
```

**预期输出：**

```
test result: ok. 1 passed
```

---

### ✅ 多表读的版本隔离

```rust
// ✓ 在 lsm_storage.rs:265 中检查读路径
let snapshot = self.state.read().clone();  // Clone 整个指针，不是数据
// imm_memtables 从新到旧组织
for imm in snapshot.imm_memtables.iter() {
    if let Some(v) = imm.get(key) {
        // 从第一个冻结表找到则返回
    }
}
```

**验证命令：**

```bash
cargo test -p mini-lsm-starter test_task4_storage_integration -- --nocapture
```

**预期输出：**

```
test result: ok. 1 passed
```

---

## 🧠 常见问题解答（带代码位置）

### Q1: 为什么 MemTable::put 更新大小后才 insert？

**答案位置：** `mem_table.rs:99-108`

```rust
// ✓ 先更新大小（原子操作）
let added_size = key.len() + value.len();
self.approximate_size.fetch_add(added_size, Ordering::Relaxed);

// ✓ 再插入（无锁 SkipMap 操作）
self.map.insert(key.clone(), value.clone());
```

**原因：** 这样可以让 `try_freeze_memtable` 的第一次检查看到最新的大小，提高冻结的响应速度。

---

### Q2: 为什么使用 Bytes 而不是 Vec<u8>？

**答案位置：** `mem_table.rs:90 中的 .clone()`

```rust
// ✓ Bytes::clone() 是零拷贝的
let v = self.map.get(key)?;
Some(v.value().clone())  // Bytes 克隆只增加引用计数
```

**原因：** 多个查询可以共享同一个字节缓冲区，不需要复制数据。

---

### Q3: LsmStorageState 为什么需要两层 Arc？

**答案位置：** `lsm_storage.rs:42`

```rust
// 外层: Arc<RwLock<...>>
// - 保护状态指针的变化
// - 只有写入时需要持有写锁

// 内层: Arc<LsmStorageState>
// - 读时克隆内层指针（O(1)，不复制数据）
// - 所有读者共享相同的不可变数据
```

**验证：** 打开 `lsm_storage.rs:305`

```rust
let snapshot = self.state.read().clone();  // 这里克隆的只是 Arc
```

---

### Q4: try_freeze_memtable 的双检锁怎样防止重复冻结？

**答案位置：** `lsm_storage.rs:380-404`

时间轴：

```
T1: 线程 A 检查 approximate_size >= 1024? Yes
T2: 线程 B 检查 approximate_size >= 1024? Yes
    [都想冻结，竞争]
T3: 线程 A 获到 state_lock
T4: 线程 B 等待 state_lock
T5: 线程 A 第二次检查 approximate_size >= 1024? Yes
T6: 线程 A 执行冻结，新建内存表，置 approximate_size = 0
T7: 线程 B 获到 state_lock
T8: 线程 B 第二次检查 approximate_size >= 1024? No（已重置为 0）
T9: 线程 B 不执行冻结，直接返回
```

结果：只冻结一次！

---

### Q5: 为什么 Tombstone（空值）可以代表删除？

**答案位置：** `lsm_storage.rs:330-346 与 279`

设计：

- `put(key, b"") → Tombstone`
- 查询时遇到空值立即返回 `None`，不继续查冻结表

优点：

- 不需要特殊的删除操作
- 删除也是写入（ACID 一致性）
- WAL 恢复时无需特殊处理

---

### Q6: 为什么冻结表要按新到旧组织？

**答案位置：** `lsm_storage.rs:265-285`

```rust
// 冻结表从新到旧排列
// 最新冻结的在 imm_memtables[0]
// 最早冻结的在 imm_memtables[n]

for imm in snapshot.imm_memtables.iter() {
    if let Some(v) = imm.get(key) {
        // 从新到旧找，找到则返回（版本隔离）
        return Ok(v);
    }
}
```

优点：

- 找到最新版本就可以停止
- 符合 MVCC 的逻辑

---

## 🎓 深入学习资源

### 官方教程

- 📖 [Week 1 Day 1](https://skyzh.github.io/mini-lsm/week1-01-memtable.html)
- 🔗 [官方参考实现](https://github.com/skyzh/mini-lsm/blob/main/mini-lsm/src/lsm_storage.rs)

### 关键概念

- **LSM Tree**: 写优化的存储引擎（Log-Structured Merge Tree）
- **SkipMap**: 无锁并发数据结构（替代 BTreeMap）
- **MVCC**: 多版本并发控制（通过不可变状态快照实现）
- **COW**: Copy-on-Write（通过 Arc 实现）

### 下一步

- Week 1 Day 2: 迭代器与范围查询 (`scan`)
- Week 1 Day 3: Block 分层存储
- Week 1 Day 4: SSTable 与 LevelDB 兼容格式

---

## 🚀 快速启动

### 一键验证所有测试

```bash
cargo test -p mini-lsm-starter --lib tests::week1_day1 -- --nocapture
```

### 一键阅读代码

```bash
python3 navigate_code.py vscode-open
```

### 逐步学习（推荐）

```bash
for i in {1..8}; do
  echo "=== Step $i ==="
  bash verify_day1.sh $i
  read -p "按 Enter 继续..."
done
```

---

## 📊 学习进度检查

- [ ] 理解 MemTable 的无锁设计
- [ ] 理解 LsmStorageState 的 COW 模式
- [ ] 理解 try_freeze_memtable 的双检锁
- [ ] 理解读路径的版本隔离
- [ ] 通过 `test_task1_memtable_get` 测试
- [ ] 通过 `test_task2_storage_integration` 测试
- [ ] 通过 `test_task3_freeze_on_capacity` 测试
- [ ] 通过 `test_task4_storage_integration` 测试
- [ ] 能用自己的话解释 Tombstone 的作用
- [ ] 能用自己的话解释双检锁的必要性

所有项都 ✓ 时，表示已完全掌握 Week 1 Day 1！

---

**最后更新**: 2025-01-12
**状态**: ✅ 所有 6 个测试通过
