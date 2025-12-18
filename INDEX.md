# 🗂️ Week 1 Day 1 - 完整工具索引

> 所有工具和文档的快速导航目录

---

## 📖 文档导航

### 🎓 学习指南（按推荐阅读顺序）

| 文件                                    | 用途                    | 推荐阅读时间 | 何时打开     |
| --------------------------------------- | ----------------------- | ------------ | ------------ |
| **QUICK_REFERENCE.txt**                 | 快速参考卡，可打印      | 10 min       | 第一次       |
| **LEARNING_GUIDE.md**                   | 完整的 2 小时学习指南   | 120 min      | 详细学习     |
| **specs/001-memtable/READING_GUIDE.md** | 类级别代码导航，500+ 行 | 45 min       | 深入理解     |
| **COMPLETION_SUMMARY.md**               | Week 1 Day 1 完成总结   | 15 min       | 回顾复习     |
| **README_TOOLS.md**                     | 工具箱完整说明          | 20 min       | 了解所有工具 |

---

## 🛠️ 工具导航

### 验证脚本 (`verify_day1.sh`)

**用途**: 分步验证和学习  
**位置**: 项目根目录  
**耗时**: 每步 5-10 分钟，总计 70 分钟

```bash
# 单步运行（推荐）
bash verify_day1.sh 1    # [5 min] 理论准备
bash verify_day1.sh 2    # [5 min] 代码定位
bash verify_day1.sh 3    # [5 min] MemTable API 单元测试
bash verify_day1.sh 4    # [5 min] 存储引擎集成测试
bash verify_day1.sh 5    # [5 min] 冻结机制验证
bash verify_day1.sh 6    # [5 min] 多表读路径验证
bash verify_day1.sh 7    # [5 min] 全量测试运行
bash verify_day1.sh 8    # [10 min] 代码审查清单

# 一次性运行所有步骤
bash verify_day1.sh
```

---

### 代码导航工具 (`navigate_code.py`)

**用途**: 快速定位代码和查看执行流  
**位置**: 项目根目录  
**耗时**: 每条 1-3 分钟

```bash
# 查看 MemTable 的所有方法位置
python3 navigate_code.py memtable

# 查看 LsmStorageInner 的所有方法位置
python3 navigate_code.py storage

# 查看关键代码执行流（写/读/删/冻结）
python3 navigate_code.py flows

# 在 VS Code 中打开所有相关文件
python3 navigate_code.py vscode-open
```

---

## 💻 VS Code 任务（无需命令行）

**位置**: `.vscode/tasks.json` (自动)  
**调用**: `Cmd+Shift+P` → `Tasks: Run Task`

### 学习任务 (8 步)

```
[Week 1 Day 1] Step 1: 理论准备
[Week 1 Day 1] Step 2: 代码定位
[Week 1 Day 1] Step 3: 基础单元测试
[Week 1 Day 1] Step 4: 存储引擎集成
[Week 1 Day 1] Step 5: 冻结机制
[Week 1 Day 1] Step 6: 多表读路径
[Week 1 Day 1] Step 7: 全量验证
[Week 1 Day 1] Step 8: 代码审查清单
[Week 1 Day 1] 全部步骤
```

### 导航任务

```
[Navigation] 查看 MemTable 代码位置
[Navigation] 查看存储引擎代码位置
[Navigation] 查看关键代码执行流
```

### 测试任务

```
[Testing] 运行 MemTable 单元测试
[Testing] 运行存储引擎集成测试
[Testing] 运行冻结机制测试
[Testing] 运行所有 Week 1 Day 1 测试
```

### 文档任务

```
[Documentation] 打开学习指南
[Documentation] 打开阅读指南
[Documentation] 打开快速参考
[VS Code] 打开所有相关文件
```

---

## 📍 代码位置速查

### MemTable (`mini-lsm-starter/src/mem_table.rs`)

| 位置      | 代码                 | 用途                        |
| --------- | -------------------- | --------------------------- |
| 第 39 行  | Struct 定义          | MemTable 结构               |
| 第 56 行  | `create()`           | 初始化 SkipMap + 原子计数器 |
| 第 90 行  | `get()`              | 零拷贝查询                  |
| 第 99 行  | `put()`              | 无锁写入                    |
| 第 110 行 | `approximate_size()` | 获取近似大小                |

### LsmStorageInner (`mini-lsm-starter/src/lsm_storage.rs`)

| 位置      | 代码                      | 用途                       |
| --------- | ------------------------- | -------------------------- |
| 第 42 行  | `LsmStorageState` 结构    | 不可变状态快照             |
| 第 136 行 | `LsmStorageInner` 结构    | 存储引擎核心               |
| 第 171 行 | `new()`                   | 初始化                     |
| 第 265 行 | `get()`                   | 读路径（活跃+冻结）        |
| 第 303 行 | `put()`                   | 写路径（写后自动检查冻结） |
| 第 330 行 | `delete()`                | 删除（写 Tombstone）       |
| 第 350 行 | `force_freeze_memtable()` | 强制冻结                   |
| 第 380 行 | `try_freeze_memtable()`   | 双检锁自动冻结             |

---

## ✅ 测试命令速查

### 单个单元测试

```bash
cargo test -p mini-lsm-starter test_task1_memtable_get -- --nocapture
cargo test -p mini-lsm-starter test_task1_memtable_overwrite -- --nocapture
cargo test -p mini-lsm-starter test_task2_storage_integration -- --nocapture
cargo test -p mini-lsm-starter test_task3_freeze_on_capacity -- --nocapture
```

### 全部 Week 1 Day 1 测试

```bash
cargo test -p mini-lsm-starter --lib tests::week1_day1 -- --nocapture
```

### 带详细输出

```bash
RUST_BACKTRACE=1 cargo test -p mini-lsm-starter --lib tests::week1_day1 -- --nocapture
```

---

## 🚀 推荐快速启动顺序

### 5 分钟快速预览

```bash
cat QUICK_REFERENCE.txt          # 看完快速卡
python3 navigate_code.py flows   # 看执行流
```

### 30 分钟快速学习

```bash
bash verify_day1.sh 1            # 理论
bash verify_day1.sh 2            # 定位
bash verify_day1.sh 3            # 测试
python3 navigate_code.py memtable # 定位 MemTable
```

### 2 小时完整学习

```bash
# 阅读文档（30 分钟）
# 打开 QUICK_REFERENCE.txt
# 打开 LEARNING_GUIDE.md
# 打开 specs/001-memtable/READING_GUIDE.md

# 运行工具（30 分钟）
bash verify_day1.sh 1-7

# 代码审查（30 分钟）
bash verify_day1.sh 8

# 自我检验（30 分钟）
# 闭卷回答常见问题
```

---

## 📋 学习检查表

完成以下所有项目，说明已完全掌握：

### 理论理解

- [ ] SkipMap 的无锁并发优势
- [ ] COW 的两层 Arc 设计
- [ ] 双检锁的防重复机制
- [ ] Tombstone 的删除语义
- [ ] 冻结表的新旧排序规则

### 代码定位

- [ ] 能快速打开 MemTable (20 秒)
- [ ] 能快速打开 LsmStorageInner (20 秒)
- [ ] 能快速打开 try_freeze_memtable (20 秒)
- [ ] 能快速打开 test_task1_memtable_get (20 秒)

### 测试验证

- [ ] `test_task1_memtable_get` 通过
- [ ] `test_task1_memtable_overwrite` 通过
- [ ] `test_task2_storage_integration` 通过
- [ ] `test_task3_freeze_on_capacity` 通过
- [ ] `test_task4_storage_integration` 通过
- [ ] 所有 6 个测试同时通过

### 设计验证

- [ ] 理解写路径的完整流程
- [ ] 理解读路径的完整流程
- [ ] 理解删路径如何转化为写
- [ ] 理解冻结机制的双检锁
- [ ] 理解多表读的版本隔离

---

## 🔗 相关资源

### 官方资源

- [Week 1 Day 1 官方教程](https://skyzh.github.io/mini-lsm/week1-01-memtable.html)
- [官方参考实现](https://github.com/skyzh/mini-lsm/tree/main/mini-lsm/src)

### 项目文档

- `specs/001-memtable/` - 完整的设计文档
- `mini-lsm-starter/README.md` - 项目 README

### 依赖库文档

- [crossbeam-skiplist](https://docs.rs/crossbeam-skiplist/) - SkipMap
- [bytes](https://docs.rs/bytes/) - Bytes 类型

---

## 🎯 下一步方向

完成 Week 1 Day 1 后：

1. **巩固** (1 小时)

   - 修改 MEMTABLE_SIZE 常数，看测试如何变化
   - 尝试写一个自己的 LSM 查询（不修改代码）

2. **进阶** (Day 2+)

   - Week 1 Day 2: 迭代器与范围查询
   - Week 1 Day 3: Block 层存储
   - Week 1 Day 4-7: 完整 SST 路径

3. **深化** (可选)
   - 阅读官方参考实现
   - 尝试用 Go/Java 重写同一个模块
   - 查阅 LSM 树相关论文

---

## 📞 获取帮助

### 按优先级查看

1. **快速答案** → `QUICK_REFERENCE.txt` (常见疑惑部分)
2. **详细答案** → `LEARNING_GUIDE.md` (常见问题部分)
3. **代码示例** → `READING_GUIDE.md` (Q&A 部分)
4. **官方文档** → https://skyzh.github.io/mini-lsm/

---

## 📊 文件总览

```
mini-lsm/
├── 📄 INDEX.md                 ← 你正在看的文件
├── 📖 LEARNING_GUIDE.md        # 完整学习指南（120 min）
├── 📍 QUICK_REFERENCE.txt      # 快速参考卡（可打印）
├── 📝 COMPLETION_SUMMARY.md    # 完成总结
├── 📚 README_TOOLS.md          # 工具箱说明
│
├── 🛠️ verify_day1.sh           # 验证脚本（8 步）
├── 🧭 navigate_code.py         # 代码导航工具
│
├── mini-lsm-starter/
│   ├── src/mem_table.rs        # MemTable（150 行，全注释）
│   ├── src/lsm_storage.rs      # 存储引擎（410 行，全注释）
│   └── README.md               # 项目 README
│
├── specs/001-memtable/
│   ├── READING_GUIDE.md        # 类级别阅读指南（500+ 行）
│   ├── data-model.md           # 数据模型
│   ├── research.md             # 技术决策
│   ├── tasks.md                # 24 项任务
│   └── contracts/api.md        # API 契约
│
└── .vscode/
    └── tasks.json              # VS Code 任务（20+ 个）
```

---

## ✨ 快速查询表

| 需要...         | 打开...             | 运行...                                                  | 耗时    |
| --------------- | ------------------- | -------------------------------------------------------- | ------- |
| 查看快速参考    | QUICK_REFERENCE.txt | 无                                                       | 10 min  |
| 完整学习        | LEARNING_GUIDE.md   | `bash verify_day1.sh`                                    | 2 hours |
| 查看代码流      | READING_GUIDE.md    | `python3 navigate_code.py flows`                         | 5 min   |
| 定位 MemTable   | navigate_code.py    | `python3 navigate_code.py memtable`                      | 1 min   |
| 定位存储引擎    | navigate_code.py    | `python3 navigate_code.py storage`                       | 1 min   |
| 运行所有测试    | 终端                | `cargo test -p mini-lsm-starter --lib tests::week1_day1` | 1 min   |
| 在 VS Code 打开 | 无                  | `Cmd+Shift+P → Tasks: Run Task`                          | 1 min   |

---

## 🎓 使用建议

1. **第一次**: 按"推荐快速启动顺序"走一遍
2. **复习**: 打开 QUICK_REFERENCE.txt 看一眼
3. **深化**: 打开 READING_GUIDE.md 对照代码
4. **验证**: 运行 `bash verify_day1.sh 8` 代码审查
5. **巩固**: 修改代码看测试如何变化

---

**最后更新**: 2025-01-12  
**状态**: ✅ Week 1 Day 1 完成  
**下一步**: Week 1 Day 2 迭代器与范围查询

---

💡 **提示**: 将此文件加入书签，快速导航所有工具和资源！
