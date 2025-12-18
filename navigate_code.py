#!/usr/bin/env python3
"""
Week 1 Day 1 代码导航快速定位工具
使用: python3 navigate_code.py [command]

示例:
  python3 navigate_code.py memtable          # 打印 MemTable 所有方法位置
  python3 navigate_code.py storage           # 打印 LsmStorageInner 所有方法位置
  python3 navigate_code.py flows             # 打印所有关键代码流
  python3 navigate_code.py vscode-open       # 在 VS Code 中打开所有文件
"""

import subprocess
import sys
import json
from pathlib import Path

# 根目录
STARTER = "mini-lsm-starter"
SPEC = "specs/001-memtable"

# 代码位置映射
CODE_MAP = {
    "memtable": {
        "file": f"{STARTER}/src/mem_table.rs",
        "locations": {
            "Struct 定义": 39,
            "create": 56,
            "get": 90,
            "put": 99,
            "approximate_size": 110,
            "for_testing_get_slice": 119,
            "for_testing_put_slice": 129,
        },
        "desc": "跳过SkipMap的无锁并发内存表"
    },
    "storage": {
        "file": f"{STARTER}/src/lsm_storage.rs",
        "locations": {
            "LsmStorageState 定义": 42,
            "LsmStorageInner 定义": 136,
            "new": 171,
            "get": 265,
            "put": 303,
            "delete": 330,
            "force_freeze_memtable": 350,
            "try_freeze_memtable": 380,
        },
        "desc": "LSM 存储引擎核心，管理活跃表与冻结表"
    },
    "tests": {
        "file": f"{STARTER}/src/tests/week1_day1.rs",
        "locations": {
            "test_task1_memtable_get": "grep",
            "test_task1_memtable_overwrite": "grep",
            "test_task2_storage_integration": "grep",
            "test_task3_freeze_on_capacity": "grep",
            "test_task4_storage_integration": "grep",
        },
        "desc": "所有 Week 1 Day 1 单元测试"
    }
}

# 关键代码流
FLOWS = {
    "写路径": {
        "entry": ("MiniLsm::put", f"{STARTER}/src/lib.rs:?"),
        "steps": [
            ("1. 调用", "LsmStorageInner::put", f"{STARTER}/src/lsm_storage.rs:303"),
            ("2. 读快照", "state.read() / memtable clone", f"{STARTER}/src/lsm_storage.rs:305"),
            ("3. 写入", "MemTable::put", f"{STARTER}/src/mem_table.rs:99"),
            ("4. 检查冻结", "try_freeze_memtable (双检锁)", f"{STARTER}/src/lsm_storage.rs:317"),
        ]
    },
    "读路径": {
        "entry": ("MiniLsm::get", f"{STARTER}/src/lib.rs:?"),
        "steps": [
            ("1. 调用", "LsmStorageInner::get", f"{STARTER}/src/lsm_storage.rs:265"),
            ("2. 读快照", "state.read() / memtable clone", f"{STARTER}/src/lsm_storage.rs:269"),
            ("3. 查活跃表", "MemTable::get (活跃表)", f"{STARTER}/src/mem_table.rs:90"),
            ("4. 检查 Tombstone", "value.is_empty() → Ok(None)", f"{STARTER}/src/lsm_storage.rs:279"),
            ("5. 查冻结表", "for imm in imm_memtables (新到旧)", f"{STARTER}/src/lsm_storage.rs:280"),
            ("6. 返回", "Ok(Some(v)) 或 Ok(None)", f"{STARTER}/src/lsm_storage.rs:290"),
        ]
    },
    "删除路径": {
        "entry": ("MiniLsm::delete", f"{STARTER}/src/lib.rs:?"),
        "steps": [
            ("1. 调用", "LsmStorageInner::delete", f"{STARTER}/src/lsm_storage.rs:330"),
            ("2. 转化", "delete → put(key, b\\\"\\\")", f"{STARTER}/src/lsm_storage.rs:346"),
            ("3. 执行", "LsmStorageInner::put (Tombstone)", f"{STARTER}/src/lsm_storage.rs:303"),
            ("4. 后续 get", "识别 Tombstone 返回 None", f"{STARTER}/src/lsm_storage.rs:279"),
        ]
    },
    "冻结机制": {
        "entry": ("自动冻结触发", "try_freeze_memtable"),
        "steps": [
            ("1st check", "approximate_size >= MEMTABLE_SIZE? (无锁)", f"{STARTER}/src/lsm_storage.rs:383"),
            ("Lock", "state_lock.lock() (排他锁)", f"{STARTER}/src/lsm_storage.rs:390"),
            ("2nd check", "再次检查 approximate_size (防重复)", f"{STARTER}/src/lsm_storage.rs:391"),
            ("强制冻结", "force_freeze_memtable", f"{STARTER}/src/lsm_storage.rs:350"),
            ("状态转移", "new memtable, old → imm[0]", f"{STARTER}/src/lsm_storage.rs:356-378"),
        ]
    }
}

def print_code_locations(key):
    """打印代码位置表"""
    if key not in CODE_MAP:
        print(f"❌ 未知命令: {key}")
        print(f"✅ 可用选项: {', '.join(CODE_MAP.keys())}")
        return
    
    info = CODE_MAP[key]
    file = info["file"]
    locations = info["locations"]
    desc = info["desc"]
    
    print(f"\n{'='*70}")
    print(f"📍 {key.upper()} - {desc}")
    print(f"{'='*70}")
    print(f"📄 文件: {file}\n")
    print(f"{'位置':<30} {'行号':<10} {'用途':<30}")
    print(f"{'-'*70}")
    
    for name, line in locations.items():
        if isinstance(line, int):
            print(f"{name:<30} {line:<10} {desc[:30]}")
        else:
            print(f"{name:<30} {line:<10} (grep search)")
    
    print(f"\n💡 VS Code 快速打开: code {file}:56")

def print_flows():
    """打印关键代码流"""
    print(f"\n{'='*80}")
    print("🔄 关键代码执行流")
    print(f"{'='*80}\n")
    
    for flow_name, flow_info in FLOWS.items():
        entry = flow_info["entry"]
        steps = flow_info["steps"]
        
        print(f"📌 {flow_name}")
        print(f"   入口: {entry[0]} ({entry[1]})")
        print()
        
        for i, (label, action, location) in enumerate(steps, 1):
            indent = "   " * i
            arrow = "└─> " if i == 1 else "├─> " if i < len(steps) else "└─> "
            print(f"{indent}{arrow}{label} {action}")
            print(f"{indent}    [{location}]")
        
        print()

def print_table_markdown():
    """生成 Markdown 表格"""
    print(f"\n{'='*80}")
    print("| 模块 | 文件 | 关键方法 | 行号 | 目的 |")
    print("|------|------|---------|------|------|")
    
    for key, info in CODE_MAP.items():
        file = info["file"]
        locations = info["locations"]
        desc = info["desc"]
        
        for name, line in list(locations.items())[:3]:  # 只显示前 3 个
            if isinstance(line, int):
                print(f"| {key} | {file} | {name} | {line} | {desc} |")

def open_in_vscode():
    """在 VS Code 中打开所有相关文件"""
    files = set()
    for info in CODE_MAP.values():
        files.add(info["file"])
    
    files.add(SPEC + "/READING_GUIDE.md")
    files.add(SPEC + "/data-model.md")
    
    for file in files:
        if Path(file).exists():
            subprocess.run(["open", "-a", "Visual Studio Code", file])
            print(f"✅ 打开: {file}")
        else:
            print(f"⚠️  文件不存在: {file}")

def run_verification_step(step):
    """运行验证步骤"""
    step_num = int(step)
    script = "./verify_day1.sh"
    
    if not Path(script).exists():
        print(f"❌ 脚本不存在: {script}")
        return
    
    subprocess.run(["bash", script, str(step_num)])

def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return
    
    command = sys.argv[1].lower()
    
    if command in CODE_MAP:
        print_code_locations(command)
    elif command == "flows":
        print_flows()
    elif command == "table":
        print_table_markdown()
    elif command == "vscode-open":
        open_in_vscode()
    elif command == "step" and len(sys.argv) > 2:
        run_verification_step(sys.argv[2])
    else:
        print(f"❌ 未知命令: {command}")
        print(__doc__)

if __name__ == "__main__":
    main()
