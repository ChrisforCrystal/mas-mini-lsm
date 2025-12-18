# Mini-LSM 学习课程 (Mini-LSM Course)

## 简介
这是一个旨在用一周时间构建 LSM 树存储引擎的教学课程项目。本项目包含完整的教程文档、参考实现以及起步代码。

> **注意**: 本项目的核心导航和详细指南请参考 [INDEX.md](INDEX.md)。

## 快速开始

### 前置要求
- Rust 工具链 (建议最新稳定版)
- Unix-like 环境 (Linux/macOS) 或 WSL

### 运行测试
你可以使用根目录下的 `verify_day1.sh` 脚本来进行分步验证：

```bash
# 单步运行（推荐）
bash verify_day1.sh 1    # 理论准备
bash verify_day1.sh 2    # 代码定位
# ... 更多步骤请参考 verify_day1.sh --help 或 INDEX.md
```

或者直接运行 Cargo 测试：

```bash
cargo test -p mini-lsm-starter --lib tests::week1_day1 -- --nocapture
```

## 项目结构
- **`mini-lsm-starter/`**: 学员的起步代码库，你需要在这里完成作业。
- **`mini-lsm/`**: 官方参考实现，包含完整功能的代码。
- **`specs/`**: 设计文档和详细的任务说明。
- **`INDEX.md`**: 项目的主要索引文件，包含所有工具和文档的导航。
- **`LEARNING_GUIDE.md`**: 完整的学习指南。

## 学习资源
- [官方教程网站](https://skyzh.github.io/mini-lsm/week1-01-memtable.html)
- [GitHub 仓库](https://github.com/skyzh/mini-lsm)

## License
Apache-2.0
