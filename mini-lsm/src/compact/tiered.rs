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

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::lsm_storage::LsmStorageState;

/// 分层压缩任务 (Tiered Compaction Task)
///
/// # 什么是 Tiered Compaction (Universal Compaction)?
/// 这是一种**写优化** (Write-Optimized) 的压缩策略，常见于 Cassandra, HBase, RocksDB (Universal)。
///
/// # 与 Leveled Compaction 的区别
/// - **Leveled**: 每一层内有序且无重叠。合并时必须把上层文件和下层所有重叠文件一起重写。
///   - *优点*: 读性能好 (每层只读 1 次)。
///   - *缺点*: 写放大严重 (一个文件可能被反复重写多次)。
///
/// - **Tiered**: 每一层 (Tier) 内部是有序的，但**层与层之间 Key 范围重叠**。
///   - 每次 Flush 都会生成一个新的 Tier。
///   - 压缩时，选择几个 Tiers，把它们合并成一个更大的 Tier。
///   - *优点*: 写放大极低 (文件只在合并时重写，不会被反复卷入)。
///   - *缺点*: 读性能较差 (需要查所有 Tiers)。
#[derive(Debug, Serialize, Deserialize)]
pub struct TieredCompactionTask {
    /// 参与压缩的 Tiers 列表
    pub tiers: Vec<(usize, Vec<usize>)>,
    /// 是否包含了最底层的 Tier (用于决定是否清理墓碑)
    pub bottom_tier_included: bool,
}

#[derive(Debug, Clone)]
pub struct TieredCompactionOptions {
    pub num_tiers: usize,
    pub max_size_amplification_percent: usize,
    pub size_ratio: usize,
    pub min_merge_width: usize,
    pub max_merge_width: Option<usize>,
}

pub struct TieredCompactionController {
    options: TieredCompactionOptions,
}

impl TieredCompactionController {
    pub fn new(options: TieredCompactionOptions) -> Self {
        Self { options }
    }

    pub fn generate_compaction_task(
        &self,
        snapshot: &LsmStorageState,
    ) -> Option<TieredCompactionTask> {
        // Tiered Compaction 不处理 L0，它假设 L0 已经被 Flush 成了 Tier
        assert!(
            snapshot.l0_sstables.is_empty(),
            "should not add l0 ssts in tiered compaction"
        );
        if snapshot.levels.len() < self.options.num_tiers {
            return None;
        }

        // 触发条件 1: 空间放大 (Space Amplification)
        // 如果除了最后一层之外的所有层总大小，占最后一层的比例过高，说明垃圾太多了。
        // 此时触发全量压缩 (Major Compaction)，把所有 Tiers 合并成一个。
        let mut size = 0;
        for id in 0..(snapshot.levels.len() - 1) {
            size += snapshot.levels[id].1.len();
        }
        let space_amp_ratio =
            (size as f64) / (snapshot.levels.last().unwrap().1.len() as f64) * 100.0;
        if space_amp_ratio >= self.options.max_size_amplification_percent as f64 {
            println!(
                "compaction triggered by space amplification ratio: {}",
                space_amp_ratio
            );
            return Some(TieredCompactionTask {
                tiers: snapshot.levels.clone(),
                bottom_tier_included: true,
            });
        }

        // 触发条件 2: 大小比例 (Size Ratio)
        // 类似于 Simple Leveled，我们希望 Tiers 的大小呈指数增长。
        // 如果前面的 Tiers 加起来太小，而后面的 Tier 太大，比例失调，就触发压缩。
        let size_ratio_trigger = (100.0 + self.options.size_ratio as f64) / 100.0;
        let mut size = 0;
        for id in 0..(snapshot.levels.len() - 1) {
            size += snapshot.levels[id].1.len();
            let next_level_size = snapshot.levels[id + 1].1.len();
            let current_size_ratio = next_level_size as f64 / size as f64;
            // 如果 next_tier / sum(prev_tiers) > trigger，说明前面的 Tiers 太小了，应该合并起来壮大自己
            if current_size_ratio > size_ratio_trigger && id + 1 >= self.options.min_merge_width {
                println!(
                    "compaction triggered by size ratio: {} > {}",
                    current_size_ratio * 100.0,
                    size_ratio_trigger * 100.0
                );
                return Some(TieredCompactionTask {
                    tiers: snapshot
                        .levels
                        .iter()
                        .take(id + 1)
                        .cloned()
                        .collect::<Vec<_>>(),
                    // Size ratio trigger will never include the bottom level
                    bottom_tier_included: false,
                });
            }
        }

        // 触发条件 3: 减少 Sorted Runs (Reduce Sorted Runs)
        // 如果 Tiers 数量太多了 (超过 max_merge_width)，读性能会下降。
        // 此时强制选几个 Tiers 合并一下，减少总数。
        let num_tiers_to_take = snapshot
            .levels
            .len()
            .min(self.options.max_merge_width.unwrap_or(usize::MAX));
        println!("compaction triggered by reducing sorted runs");
        Some(TieredCompactionTask {
            tiers: snapshot
                .levels
                .iter()
                .take(num_tiers_to_take)
                .cloned()
                .collect::<Vec<_>>(),
            bottom_tier_included: snapshot.levels.len() >= num_tiers_to_take,
        })
    }

    /// 应用分层压缩结果 (Apply Tiered Compaction Result)
    ///
    /// # 方法作用
    /// 更新 LSM 树的状态元数据。
    /// Tiered Compaction (分层/通用压缩) 的特点是：
    /// 将多个层级 (Tiers) 合并为一个新的层级。
    ///
    /// 这个方法会：
    /// 1. 找到所有参与压缩的旧 Tiers 并移除。
    /// 2. 在正确的位置插入新生成的 Tier (`output`)。
    ///    插入位置通常是所有被移除 Tiers 中最老(或最新，取决于遍历顺序)的那个位置之后，
    ///    以保持数据的时序性 (Newer data shadows older data)。
    pub fn apply_compaction_result(
        &self,
        snapshot: &LsmStorageState,
        task: &TieredCompactionTask,
        output: &[usize],
    ) -> (LsmStorageState, Vec<usize>) {
        // 1. 前置检查
        // 在这个实现中，Tiered Compaction 似乎假设 L0 SSTs 已经被移动到 levels 向量中或者为空
        assert!(
            snapshot.l0_sstables.is_empty(),
            "should not add l0 ssts in tiered compaction"
        );

        // 2. 复制快照 (Copy-on-Write)
        let mut snapshot = snapshot.clone();

        // 3. 构建待移除 Tiers 的哈希表
        // 使用 HashMap 是为了在遍历时能 O(1) 判断当前 Tier 是否需要被移除
        // key 是 tier_id (在 levels 向量中的第一个元素)
        let mut tier_to_remove = task
            .tiers
            .iter()
            .map(|(x, y)| (*x, y))
            .collect::<HashMap<_, _>>();

        let mut levels = Vec::new();
        let mut new_tier_added = false;
        let mut files_to_remove = Vec::new();

        // 4. 遍历现有 Tiers 重建列表
        // 我们需要保持 Tiers 的相对顺序，同时替换掉被合并的部分
        for (tier_id, files) in &snapshot.levels {
            // 检查当前 Tier 是否在待移除列表中
            if let Some(ffiles) = tier_to_remove.remove(tier_id) {
                // 情况 A: 当前 Tier 参与了压缩，需要移除
                assert_eq!(ffiles, files, "file changed after issuing compaction task");
                // 记录旧文件待删除
                files_to_remove.extend(ffiles.iter().copied());
            } else {
                // 情况 B: 当前 Tier 不参与压缩，保留
                levels.push((*tier_id, files.clone()));
            }

            // 5. 插入新 Tier
            // 逻辑是：当我们移除了所有需要移除的 Tiers 后，立即插入新的 Tier。
            // 这样可以保证新 Tier 处于它所替代的一组 Tiers 的位置，维持时间局部性。
            if tier_to_remove.is_empty() && !new_tier_added {
                new_tier_added = true;
                // output[0] 是新生成的 SST 的第一个 ID，通常用作新 Tier 的 ID
                levels.push((output[0], output.to_vec()));
            }
        }

        // 6. 完整性检查
        if !tier_to_remove.is_empty() {
            unreachable!("some tiers not found??");
        }

        snapshot.levels = levels;
        (snapshot, files_to_remove)
    }
}
