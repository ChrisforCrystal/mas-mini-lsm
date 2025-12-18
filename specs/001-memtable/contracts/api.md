# API Contracts: Memtable (Week 1 Day 1)

本文档定义 Memtable 功能的 API 契约。

---

## MemTable API

### `MemTable::create`

创建新的空 Memtable。

```rust
pub fn create(id: usize) -> Self
```

| 参数 | 类型    | 说明                |
| ---- | ------- | ------------------- |
| `id` | `usize` | Memtable 唯一标识符 |

**返回**: 新创建的 `MemTable` 实例

**行为约束**:

- 返回的 Memtable 为空（`is_empty() == true`）
- `approximate_size() == 0`
- 无 WAL 关联

---

### `MemTable::get`

查询指定键的值。

```rust
pub fn get(&self, key: &[u8]) -> Option<Bytes>
```

| 参数  | 类型    | 说明       |
| ----- | ------- | ---------- |
| `key` | `&[u8]` | 要查询的键 |

**返回**:

- `Some(value)`: 键存在且值非空
- `None`: 键不存在

**行为约束**:

- 无锁操作，线程安全
- 返回值的 `Bytes` 是零拷贝的引用

**注意**: 此 API 不区分 "键不存在" 和 "tombstone"，需要调用方处理空值。

---

### `MemTable::put`

插入或更新键值对。

```rust
pub fn put(&self, key: &[u8], value: &[u8]) -> Result<()>
```

| 参数    | 类型    | 说明                     |
| ------- | ------- | ------------------------ |
| `key`   | `&[u8]` | 键                       |
| `value` | `&[u8]` | 值（空值表示 tombstone） |

**返回**: `Ok(())` 成功

**行为约束**:

- 同键覆盖旧值
- 累加 `approximate_size += key.len() + value.len()`
- 无锁操作，线程安全
- 写入后立即对其他线程可见

---

### `MemTable::approximate_size`

返回近似字节大小。

```rust
pub fn approximate_size(&self) -> usize
```

**返回**: 累计写入的键值字节数

**注意**:

- 非精确值，重复写入同一键会重复累加
- 用于容量判断的软限制

---

### `MemTable::id`

返回 Memtable ID。

```rust
pub fn id(&self) -> usize
```

**返回**: 创建时指定的 ID

---

### `MemTable::is_empty`

判断是否为空。

```rust
pub fn is_empty(&self) -> bool
```

**返回**: 是否无任何键值对

---

## LsmStorageInner API

### `LsmStorageInner::get`

从存储引擎读取键值。

```rust
pub fn get(&self, key: &[u8]) -> Result<Option<Bytes>>
```

| 参数  | 类型    | 说明       |
| ----- | ------- | ---------- |
| `key` | `&[u8]` | 要查询的键 |

**返回**:

- `Ok(Some(value))`: 键存在
- `Ok(None)`: 键不存在或已删除（tombstone）

**搜索顺序**:

1. 活跃 `memtable`
2. `imm_memtables[0]`（最新冻结）
3. `imm_memtables[1]`
4. ...（从新到旧）

**行为约束**:

- 返回第一个找到的值
- 遇到 tombstone（空值）返回 `None`

---

### `LsmStorageInner::put`

写入键值对。

```rust
pub fn put(&self, key: &[u8], value: &[u8]) -> Result<()>
```

| 参数    | 类型    | 说明 |
| ------- | ------- | ---- |
| `key`   | `&[u8]` | 键   |
| `value` | `&[u8]` | 值   |

**返回**: `Ok(())` 成功

**行为约束**:

- 写入当前活跃 Memtable
- 写入后检查容量，可能触发冻结
- 支持并发调用

---

### `LsmStorageInner::delete`

删除键（写入 tombstone）。

```rust
pub fn delete(&self, key: &[u8]) -> Result<()>
```

| 参数  | 类型    | 说明       |
| ----- | ------- | ---------- |
| `key` | `&[u8]` | 要删除的键 |

**返回**: `Ok(())` 成功

**行为约束**:

- 等价于 `put(key, b"")`
- 实际删除发生在 Compaction 阶段

---

### `LsmStorageInner::force_freeze_memtable`

强制冻结当前活跃 Memtable。

```rust
pub fn force_freeze_memtable(&self, state_lock_observer: &MutexGuard<()>) -> Result<()>
```

| 参数                  | 类型              | 说明                               |
| --------------------- | ----------------- | ---------------------------------- |
| `state_lock_observer` | `&MutexGuard<()>` | 状态锁的观察者，证明调用方已获取锁 |

**返回**: `Ok(())` 成功

**行为约束**:

- 将当前 `memtable` 移入 `imm_memtables[0]`
- 创建新的空 Memtable 作为活跃表
- 必须持有 `state_lock`

---

## 错误处理

所有返回 `Result<T>` 的方法可能返回以下错误：

| 错误类型        | 说明                 |
| --------------- | -------------------- |
| `anyhow::Error` | 通用错误，包含错误链 |

Week 1 Day 1 的实现中，错误主要来自 I/O 操作（本阶段无 I/O，错误较少）。
