# 🎓 Week 1 Day 1 代码学习工具箱

这是一套完整的代码学习工具，帮助你系统地理解 mini-LSM 的 Memtable 实现。

---

## 📦 工具清单

### 1. **验证脚本** (`verify_day1.sh`)

**用途**: 交互式分步验证和学习

**使用方式**:

```bash
# 逐步运行（推荐初学者）
bash verify_day1.sh 1    # 理论准备
bash verify_day1.sh 2    # 代码定位
bash verify_day1.sh 3    # 基础单元测试
bash verify_day1.sh 4    # 存储引擎集成
bash verify_day1.sh 5    # 冻结机制
bash verify_day1.sh 6    # 多表读路径
bash verify_day1.sh 7    # 全量验证
bash verify_day1.sh 8    # 代码审查清单

# 或一次性运行所有步骤
bash verify_day1.sh
```

**优点**:

- 📍 每一步都提供代码位置
- ✅ 每一步都可以单独运行
- 🔍 包含验证命令
- 💡 包含关键概念说明

**耗时**: 约 70 分钟（全部）或 10 分钟（单步）

---

### 2. **代码导航工具** (`navigate_code.py`)

**用途**: 快速查找代码位置和执行流

**使用方式**:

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

**输出示例**:

```
📍 MEMTABLE - 跳过SkipMap的无锁并发内存表
📄 文件: mini-lsm-starter/src/mem_table.rs

位置                    行号    用途
────────────────────────────
Struct 定义             39
create                  56      初始化 SkipMap + AtomicUsize
get                     90      零拷贝查询
put                     99      无锁写入
approximate_size        110     获取近似大小

💡 VS Code 快速打开: code mini-lsm-starter/src/mem_table.rs:56
```

**优点**:

- ⚡ 秒级定位任何方法
- 📍 可直接复制行号用 VS Code 跳转
- 🔄 显示完整的代码执行流

---

### 3. **学习指南** (`LEARNING_GUIDE.md`)

**用途**: 详细的自学指南，涵盖理论、实践、验证

**内容**:

- 📚 推荐学习路径（第一天计划）
- ✅ 关键验证点（8 个）
- 🧠 常见问题解答（6 个）
- 📊 学习进度检查清单
- 🚀 快速启动命令

**推荐阅读**: 1-2 小时

---

### 4. **阅读指南** (`specs/001-memtable/READING_GUIDE.md`)

**用途**: 类级别的代码导航，完整的设计解析

**内容**:

- 🏗️ 4 大核心类（MiniLsm, LsmStorageInner, LsmStorageState, MemTable）
- 🔄 3 种完整代码流（写/读/删）
- 🎨 3 个设计模式验证（COW, 双检锁, SkipMap）
- 📋 测试映射表（5 个测试 → 代码位置）
- ❓ 常见问题与解答

**推荐阅读**: 30-45 分钟

---

### 5. **快速参考卡** (`QUICK_REFERENCE.txt`)

**用途**: 粘贴在显示器旁的速查表（可打印）

**内容**:

- 🛠️ 所有工具命令
- 🧠 核心概念速记
- 📍 代码位置速查
- 🔄 关键代码流
- ✅ 验证检查清单
- ⏱️ 学习时间表
- 🤔 常见疑惑

**最适合**: 打印后随时查看

---

### 6. **VS Code 任务** (`.vscode/tasks.json`)

**用途**: 在 VS Code 中一键运行所有工具

**如何使用**:

1. 按 `Cmd+Shift+P` (Mac) 或 `Ctrl+Shift+P` (Linux/Windows)
2. 输入 `Tasks: Run Task`
3. 选择任务（例如 `[Week 1 Day 1] Step 1: 理论准备`）
4. 自动在终端中运行

**可用任务** (共 20+ 个):

- `[Week 1 Day 1] Step 1-8` - 各个学习步骤
- `[Week 1 Day 1] 全部步骤` - 一次性运行所有
- `[Navigation] ...` - 代码导航工具
- `[Testing] ...` - 各个单元测试
- `[Documentation] ...` - 打开文档

**优点**:

- 🖱️ 无需记住命令
- 📋 一键自动完成
- 🎯 快捷键提示

---

## 📖 推荐学习路径

### **第一天（2 小时）**

#### ⏱️ 前 30 分钟

1. 阅读 `QUICK_REFERENCE.txt`（10 分钟）
2. 运行 `bash verify_day1.sh 1`（5 分钟）
3. 运行 `python3 navigate_code.py memtable`（5 分钟）
4. 运行 `python3 navigate_code.py storage`（5 分钟）

#### ⏱️ 后 30 分钟

5. 打开 `READING_GUIDE.md`，逐节阅读（30 分钟）

#### ⏱️ 下一个小时

6. 依次运行 `bash verify_day1.sh 3-7`（30 分钟）
7. 打开代码文件对照检查（30 分钟）

### **第二天（1 小时）**

1. 复习 `QUICK_REFERENCE.txt` 的代码位置（10 分钟）
2. 运行 `bash verify_day1.sh 8` 代码审查清单（20 分钟）
3. 尝试在脑海中描述整个读写流程（20 分钟）
4. 准备进阶 Week 1 Day 2

---

## 🎯 学习检查点

完成以下所有项目，说明已完全掌握 Week 1 Day 1：

- [ ] **理论**:

  - [ ] 理解 MemTable 为什么用 SkipMap
  - [ ] 理解 COW 状态管理的好处
  - [ ] 理解双检锁的必要性

- [ ] **代码**:

  - [ ] 能快速定位 MemTable::put 的实现
  - [ ] 能快速定位 LsmStorageInner::get 的实现
  - [ ] 能快速定位 try_freeze_memtable 的实现

- [ ] **验证**:

  - [ ] 所有 6 个测试通过
  - [ ] 能解释每个测试在验证什么
  - [ ] 能运行并理解每一步的输出

- [ ] **深度理解**:
  - [ ] 用自己的话解释 Tombstone 的作用
  - [ ] 用自己的话解释双检锁的流程
  - [ ] 用自己的话解释冻结表的排序规则

---

## 🔧 工具之间的关系

```
┌─ LEARNING_GUIDE.md (学习入门)
│
├─> verify_day1.sh (分步验证)
│   ├─> Step 1: 理论准备
│   ├─> Step 2: 代码定位 ──────┐
│   ├─> Step 3-8: 验证与审查    │
│                               │
└─> navigate_code.py (快速定位) ◄──┘
    ├─> memtable / storage 列表
    ├─> flows 执行流
    └─> vscode-open 打开文件
        ├─> READING_GUIDE.md (深入理解)
        ├─> mem_table.rs (代码查看)
        └─> lsm_storage.rs (代码查看)

┌─ QUICK_REFERENCE.txt (速查卡)
├─> 工具命令速查
├─> 代码位置速查
└─> 常见疑惑解答

┌─ .vscode/tasks.json (VS Code 集成)
└─> 一键运行所有上述工具
```

---

## 💡 使用技巧

### 1. **快速跳转代码**

```bash
# 在 VS Code 中按 Cmd+G，输入:
mem_table.rs:99      # 跳到 MemTable::put
lsm_storage.rs:265   # 跳到 LsmStorageInner::get
```

### 2. **快速搜索**

```bash
# 在 VS Code 中按 Cmd+F，搜索:
approximate_size >= 1024  # 搜索冻结条件
state_lock.lock()         # 搜索双检锁
for imm in                # 搜索冻结表遍历
```

### 3. **运行单个测试**

```bash
# 只运行某一个测试
cargo test -p mini-lsm-starter test_task1_memtable_get -- --nocapture

# 查看详细测试输出
RUST_BACKTRACE=1 cargo test -p mini-lsm-starter test_task3 -- --nocapture
```

### 4. **并行学习**

```bash
# 一个终端运行测试
cargo test -p mini-lsm-starter --lib tests::week1_day1

# 另一个终端打开代码
code mini-lsm-starter/src/mem_table.rs:99

# 第三个终端查看流程
python3 navigate_code.py flows
```

---

## 🚨 常见问题

### Q: 脚本找不到文件？

**A**: 确保在项目根目录运行（`/Users/jiwn2/dev/masallsome/mini-lsm`）

### Q: 测试编译失败？

**A**: 运行 `cargo build -p mini-lsm-starter` 先编译

### Q: 想要更详细的输出？

**A**: 在脚本中添加 `--nocapture` 或 `RUST_LOG=debug`

### Q: 能否离线使用这些工具？

**A**: 是的，所有工具都是本地的，无需网络连接

---

## 📞 获取帮助

如果你卡住了：

1. **首先查看 `QUICK_REFERENCE.txt`** - 可能答案就在那里
2. **运行 `bash verify_day1.sh 8`** - 代码审查清单会逐项检查
3. **查阅 `READING_GUIDE.md` 的 Q&A 部分** - 常见问题都有详细解答
4. **参考官方教程** - https://skyzh.github.io/mini-lsm/week1-01-memtable.html

---

## 📝 下一步

完成 Week 1 Day 1 后，建议：

1. **深化理解**: 尝试修改代码（例如改变冻结条件），看看会发生什么
2. **进阶学习**: 移进 Week 1 Day 2（迭代器与范围查询）
3. **性能优化**: 使用 `cargo flamegraph` 分析性能热点
4. **论文学习**: 阅读 LSM 树的经典论文

---

## 📅 文件生成日期

- `verify_day1.sh` - 2025-01-12
- `navigate_code.py` - 2025-01-12
- `LEARNING_GUIDE.md` - 2025-01-12
- `QUICK_REFERENCE.txt` - 2025-01-12
- `.vscode/tasks.json` - 2025-01-12
- `README_TOOLS.md` (本文件) - 2025-01-12

---

## ✅ 验证工具正常工作

```bash
# 测试 verify_day1.sh
bash verify_day1.sh 1 | head -20

# 测试 navigate_code.py
python3 navigate_code.py memtable | head -20

# 测试 VS Code 任务
code --list-extensions | grep rust

# 运行所有测试
cargo test -p mini-lsm-starter --lib tests::week1_day1
```

---

**最后祝你学习愉快！🎉**

这套工具应该能帮助你在 2-3 小时内完全理解 Week 1 Day 1 的代码。

如有任何问题，请参考 `QUICK_REFERENCE.txt` 或 `LEARNING_GUIDE.md` 的 Q&A 部分。
