// Copyright (c) 2022-2025 Alex Chi Z
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::lsm_storage::LsmStorageState;

#[derive(Debug, Clone)]
pub struct SimpleLeveledCompactionOptions {
    pub size_ratio_percent: usize,
    pub level0_file_num_compaction_trigger: usize,
    pub max_levels: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SimpleLeveledCompactionTask {
    // if upper_level is `None`, then it is L0 compaction
    pub upper_level: Option<usize>,
    pub upper_level_sst_ids: Vec<usize>,
    pub lower_level: usize,
    pub lower_level_sst_ids: Vec<usize>,
    pub is_lower_level_bottom_level: bool,
}

pub struct SimpleLeveledCompactionController {
    options: SimpleLeveledCompactionOptions,
}

impl SimpleLeveledCompactionController {
    pub fn new(options: SimpleLeveledCompactionOptions) -> Self {
        Self { options }
    }

    /// Generates a compaction task.
    ///
    /// Returns `None` if no compaction needs to be scheduled. The order of SSTs in the compaction task id vector matters.
    pub fn generate_compaction_task(
        &self,
        snapshot: &LsmStorageState,
    ) -> Option<SimpleLeveledCompactionTask> {
        if self.options.max_levels == 0 {
            return None;
        }

        // 1. 统计每一层的文件数量
        // level_sizes[0] 是 L0 的文件数
        // level_sizes[1] 是 L1 的文件数，以此类推
        let mut level_sizes = Vec::new();
        level_sizes.push(snapshot.l0_sstables.len());
        for (_, files) in &snapshot.levels {
            level_sizes.push(files.len());
        }

        // 2. 检查 L0 触发条件 (L0 -> L1)
        // 如果 L0 层的文件数量超过了阈值 (level0_file_num_compaction_trigger)
        // 就触发 L0 到 L1 的压缩。
        if snapshot.l0_sstables.len() >= self.options.level0_file_num_compaction_trigger {
            println!(
                "compaction triggered at level 0 because L0 has {} SSTs >= {}",
                snapshot.l0_sstables.len(),
                self.options.level0_file_num_compaction_trigger
            );
            return Some(SimpleLeveledCompactionTask {
                upper_level: None, // None 表示 L0
                upper_level_sst_ids: snapshot.l0_sstables.clone(), // L0 所有文件都参与
                lower_level: 1,
                lower_level_sst_ids: snapshot.levels[0].1.clone(), // L1 所有文件都参与
                is_lower_level_bottom_level: false,
            });
        }

        // 3. 检查其他层级的触发条件 (Li -> Li+1)
        // 遍历 L1 到 L_max-1
        for i in 1..self.options.max_levels {
            let lower_level = i + 1;
            // 计算大小比例: 下一层文件数 / 当前层文件数
            // 注意：这里用文件数近似代表层级大小 (假设 SST 大小基本一致)
            let size_ratio = level_sizes[lower_level] as f64 / level_sizes[i] as f64;
            
            // 如果比例小于阈值 (size_ratio_percent)，说明当前层 (i) 相对于下一层 (lower) 太大了。
            // (或者说下一层太小了，还没填满)
            // 这时就需要把当前层的数据合并到下一层去。
            if size_ratio < self.options.size_ratio_percent as f64 / 100.0 {
                println!(
                    "compaction triggered at level {} and {} with size ratio {}",
                    i, lower_level, size_ratio
                );
                return Some(SimpleLeveledCompactionTask {
                    upper_level: Some(i),
                    upper_level_sst_ids: snapshot.levels[i - 1].1.clone(), // 当前层所有文件
                    lower_level,
                    lower_level_sst_ids: snapshot.levels[lower_level - 1].1.clone(), // 下一层所有文件
                    is_lower_level_bottom_level: lower_level == self.options.max_levels,
                });
            }
        }
        None
    }

    /// Apply the compaction result.
    ///
    /// The compactor will call this function with the compaction task and the list of SST ids generated. This function applies the
    /// result and generates a new LSM state. The functions should only change `l0_sstables` and `levels` without changing memtables
    /// and `sstables` hash map. Though there should only be one thread running compaction jobs, you should think about the case
    /// where an L0 SST gets flushed while the compactor generates new SSTs, and with that in mind, you should do some sanity checks
    /// in your implementation.
    /// 应用简单分层压缩结果 (Apply Simple Leveled Compaction Result)
    ///
    /// # 方法作用
    /// 更新 LSM 树的状态元数据。
    /// 简单分层压缩 (Simple Leveled) 的特点是：
    /// 1. 如果是 L0 -> L1，选部分 L0 文件合并到 L1。
    /// 2. 如果是 Li -> Li+1 (i>=1)，则是将 **整层 Li** 和 **整层 Li+1** 进行合并。
    ///
    /// 这个方法会：
    /// 1. 从状态中移除参与压缩的旧 SST。
    /// 2. 将新生成的 SST (`output`) 放入目标层。
    /// 3. 如果源层是 Li (i>=1)，压缩后该层会被清空。
    pub fn apply_compaction_result(
        &self,
        snapshot: &LsmStorageState,
        task: &SimpleLeveledCompactionTask,
        output: &[usize],
    ) -> (LsmStorageState, Vec<usize>) {
        // 1. 复制快照 (Copy-on-Write)
        let mut snapshot = snapshot.clone();
        let mut files_to_remove = Vec::new();

        // 2. 处理上层 (Upper Level) 的清理
        if let Some(upper_level) = task.upper_level {
            // 情况 A: Li -> Li+1 (i >= 1)
            // Simple Leveled 策略要求：如果是普通层级压缩，必须是"整层"参与
            assert_eq!(
                task.upper_level_sst_ids,
                snapshot.levels[upper_level - 1].1,
                "sst mismatched"
            );
            // 记录旧文件待删除
            files_to_remove.extend(&snapshot.levels[upper_level - 1].1);
            // 这一层被完全合并到了下一层，所以当前层变为空
            snapshot.levels[upper_level - 1].1.clear();
        } else {
            // 情况 B: L0 -> L1
            // L0 压缩只选择部分文件，所以需要精确移除
            files_to_remove.extend(&task.upper_level_sst_ids);
            
            // 使用 HashSet 加速查找要移除的 L0 SST ID
            let mut l0_ssts_compacted = task
                .upper_level_sst_ids
                .iter()
                .copied()
                .collect::<HashSet<_>>();
                
            // 过滤掉参与压缩的 L0 SST，保留剩下的
            let new_l0_sstables = snapshot
                .l0_sstables
                .iter()
                .copied()
                .filter(|x| !l0_ssts_compacted.remove(x))
                .collect::<Vec<_>>();
            
            assert!(l0_ssts_compacted.is_empty());
            snapshot.l0_sstables = new_l0_sstables;
        }

        // 3. 处理下层 (Lower Level) 的更新
        // Simple Leveled 策略要求：目标层也是"整层"参与合并
        assert_eq!(
            task.lower_level_sst_ids,
            snapshot.levels[task.lower_level - 1].1,
            "sst mismatched"
        );
        // 记录下层旧文件待删除
        files_to_remove.extend(&snapshot.levels[task.lower_level - 1].1);
        
        // 4. 写入新文件
        // 将压缩生成的新 SST 列表直接替换掉下层原来的列表
        // 注意：这里直接替换，说明 Simple Leveled 策略下，下层原来的文件都被合并重写了
        snapshot.levels[task.lower_level - 1].1 = output.to_vec();
        
        (snapshot, files_to_remove)
    }
}
