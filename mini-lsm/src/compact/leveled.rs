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

/// 分层压缩任务 (Leveled Compaction Task) 的描述结构体
///
/// # 什么是分层压缩?
/// 在 Leveled Compaction 策略中(类似 RocksDB)，数据被分为多层 (L0, L1, ... Lmax)。
/// - **L0**: 包含从内存刷盘下来的 SST，Key 范围可能重叠。
/// - **L1~Lmax**: 每一层内的 SST Key 范围互不重叠，且有序。
///
/// # 压缩任务要做什么?
/// 压缩的核心是将"上层"的数据合并到"下层"。
/// 比如把 L1 的某些文件合并到 L2。
///
/// # 为什么需要这个结构体?
/// 这个结构体定义了一次压缩操作的"输入参数"：
/// 1. **选谁?** 从上层选了哪些文件 (`upper_level_sst_ids`)。
/// 2. **跟谁合?** 下层有哪些文件跟它们 Key 范围冲突 (`lower_level_sst_ids`)。
/// 3. **合到哪?** 目标是哪一层 (`lower_level`)。
///
/// 执行器拿到这个 Task 后，就会把这两组文件读出来，进行归并排序(Merge Sort)，
/// 生成一组新的、无重叠的 SST 文件放到 `lower_level`。
#[derive(Debug, Serialize, Deserialize)]
pub struct LeveledCompactionTask {
    /// 上层层级 ID (来源层)
    /// - None: 表示来源是 L0 层 (L0 -> Lbase)
    /// - Some(i): 表示来源是第 i 层 (Li -> Li+1)
    pub upper_level: Option<usize>,
    /// 上层参与压缩的 SST ID 列表
    pub upper_level_sst_ids: Vec<usize>,
    /// 下层层级 ID (目标层)
    pub lower_level: usize,
    /// 下层参与压缩的 SST ID 列表
    /// 这些 SST 与上层选中的 SST 在 Key 范围上有重叠，因此必须一起参与压缩
    pub lower_level_sst_ids: Vec<usize>,
    /// 下层是否是 LSM 树的最底层
    /// 如果是 true，压缩时可以丢弃墓碑(Tombstone)记录，因为不可能有更旧的版本了
    pub is_lower_level_bottom_level: bool,
}

#[derive(Debug, Clone)]
pub struct LeveledCompactionOptions {
    /// 每一层的容量放大倍数(L_{i+1} = L_i * multiplier)
    pub level_size_multiplier: usize,
    /// 触发 L0 → base level 压缩的阈值(L0 文件数)
    pub level0_file_num_compaction_trigger: usize,
    /// 层级数量(L1..Lmax)
    pub max_levels: usize,
    /// 基准层的目标容量(MB)
    pub base_level_size_mb: usize,
}

pub struct LeveledCompactionController {
    options: LeveledCompactionOptions,
}

impl LeveledCompactionController {
    pub fn new(options: LeveledCompactionOptions) -> Self {
        Self { options }
    }

    /// 找到指定层里与给定 SST 列表有 key 区间重叠的 SST
    fn find_overlapping_ssts(
        &self,
        snapshot: &LsmStorageState,
        sst_ids: &[usize],
        in_level: usize,
    ) -> Vec<usize> {
        let begin_key = sst_ids
            .iter()
            .map(|id| snapshot.sstables[id].first_key())
            .min()
            .cloned()
            .unwrap();
        let end_key = sst_ids
            .iter()
            .map(|id| snapshot.sstables[id].last_key())
            .max()
            .cloned()
            .unwrap();
        let mut overlap_ssts = Vec::new();
        for sst_id in &snapshot.levels[in_level - 1].1 {
            let sst = &snapshot.sstables[sst_id];
            let first_key = sst.first_key();
            let last_key = sst.last_key();
            if !(last_key < &begin_key || first_key > &end_key) {
                overlap_ssts.push(*sst_id);
            }
        }
        overlap_ssts
    }

    pub fn generate_compaction_task(
        &self,
        snapshot: &LsmStorageState,
    ) -> Option<LeveledCompactionTask> {
        // 第一步: 计算每层的目标容量
        let mut target_level_size = (0..self.options.max_levels).map(|_| 0).collect::<Vec<_>>(); // exclude level 0
        let mut real_level_size = Vec::with_capacity(self.options.max_levels);
        let mut base_level = self.options.max_levels;
        for i in 0..self.options.max_levels {
            real_level_size.push(
                snapshot.levels[i]
                    .1
                    .iter()
                    .map(|x| snapshot.sstables.get(x).unwrap().table_size())
                    .sum::<u64>() as usize,
            );
        }
        let base_level_size_bytes = self.options.base_level_size_mb * 1024 * 1024;

        // 第二步: 选择基准层并计算目标层容量
        target_level_size[self.options.max_levels - 1] =
            real_level_size[self.options.max_levels - 1].max(base_level_size_bytes);
        for i in (0..(self.options.max_levels - 1)).rev() {
            let next_level_size = target_level_size[i + 1];
            let this_level_size = next_level_size / self.options.level_size_multiplier;
            if next_level_size > base_level_size_bytes {
                target_level_size[i] = this_level_size;
            }
            if target_level_size[i] > 0 {
                base_level = i + 1;
            }
        }

        // 第三步: 当 L0 文件数达到阈值时，优先压缩到基准层
        //
        // [关键点: 混合架构的转换点]
        // 你的理解非常深刻！这就是 "Tiered + Leveled" 的结合点。
        // - L0 层 (Tiered): 允许重叠，写得快 (Chaos)。
        // - Base Level (Leveled): 不允许重叠，读得快 (Order)。
        //
        // 当 L0 里的"混乱"积累到一定程度 (level0_file_num_compaction_trigger)，
        // 我们就触发一次压缩，把这些混乱的数据合并、排序，融入到有序的 Base Level 中。
        // 这就是 "L0 -> Base" 的压缩，也是系统中最重要的一次"规整"操作。
        if snapshot.l0_sstables.len() >= self.options.level0_file_num_compaction_trigger {
            println!("flush L0 SST to base level {}", base_level);
            return Some(LeveledCompactionTask {
                upper_level: None,
                upper_level_sst_ids: snapshot.l0_sstables.clone(),
                lower_level: base_level,
                lower_level_sst_ids: self.find_overlapping_ssts(
                    snapshot,
                    &snapshot.l0_sstables,
                    base_level,
                ),
                is_lower_level_bottom_level: base_level == self.options.max_levels,
            });
        }

        // 第四步: 其他层按 “实际容量/目标容量” 的优先级挑选要压缩的层
        let mut priorities = Vec::with_capacity(self.options.max_levels);
        for level in 0..self.options.max_levels {
            let prio = real_level_size[level] as f64 / target_level_size[level] as f64;
            if prio > 1.0 {
                priorities.push((prio, level + 1));
            }
        }
        priorities.sort_by(|a, b| a.partial_cmp(b).unwrap().reverse());
        let priority = priorities.first();
        if let Some((_, level)) = priority {
            println!(
                "target level sizes: {:?}, real level sizes: {:?}, base_level: {}",
                target_level_size
                    .iter()
                    .map(|x| format!("{:.3}MB", *x as f64 / 1024.0 / 1024.0))
                    .collect::<Vec<_>>(),
                real_level_size
                    .iter()
                    .map(|x| format!("{:.3}MB", *x as f64 / 1024.0 / 1024.0))
                    .collect::<Vec<_>>(),
                base_level,
            );

            let level = *level;
            let selected_sst = snapshot.levels[level - 1].1.iter().min().copied().unwrap(); // select the oldest sst to compact
            println!(
                "compaction triggered by priority: {level} out of {:?}, select {selected_sst} for compaction",
                priorities
            );
            return Some(LeveledCompactionTask {
                upper_level: Some(level),
                upper_level_sst_ids: vec![selected_sst],
                lower_level: level + 1,
                lower_level_sst_ids: self.find_overlapping_ssts(
                    snapshot,
                    &[selected_sst],
                    level + 1,
                ),
                is_lower_level_bottom_level: level + 1 == self.options.max_levels,
            });
        }
        None
    }

    /// 应用压缩结果 (Apply Compaction Result)
    ///
    /// # 核心逻辑总结 (书架整理类比)
    /// 想象我们有两个书架：上层 (Upper) 和下层 (Lower)。
    /// 1. **准备**: 复制一份当前的书架清单 (Snapshot)。
    /// 2. **清理上层**: 把上层那本被选中的旧书拿走 (Remove `upper_level_sst_ids`)。
    /// 3. **清理下层**: 把下层那些跟旧书内容冲突的书也拿走 (Remove `lower_level_sst_ids`)。
    /// 4. **上架新书**: 把后台刚刚装订好的新书 (`output`) 放到下层书架上。
    /// 5. **整理排序**: 把下层书架上的书按顺序排好 (Sort)，确保整齐有序。
    /// 6. **垃圾回收**: 把拿走的旧书扔进垃圾桶 (`files_to_remove`)。
    ///
    /// # 方法目的
    /// 当后台压缩线程完成工作（即把旧 SST 合并成了新 SST）后，调用此方法来更新 LSM 树的元数据状态。
    /// 简单来说，就是**"去旧迎新"**。
    ///
    /// # 核心逻辑
    /// 1. **清理旧账**: 从上层 (`upper_level`) 和下层 (`lower_level`) 中，移除掉那些已经参与压缩的旧 SST ID。
    /// 2. **登记新账**: 把压缩生成的新 SST ID (`output`) 加入到下层。
    /// 3. **维持秩序**: 确保下层的所有 SST 依然是按 Key 排序的 (这是 Leveled 策略的核心要求)。
    /// 4. **垃圾回收**: 返回那些被移除的旧 SST ID，以便后续物理删除文件。
    pub fn apply_compaction_result(
        &self,
        snapshot: &LsmStorageState,
        task: &LeveledCompactionTask,
        output: &[usize],
        in_recovery: bool,
    ) -> (LsmStorageState, Vec<usize>) {
        // 1. 复制当前状态快照 (Copy-on-Write)
        // 我们不直接修改传入的 snapshot，而是创建一个副本进行修改，最后返回新状态
        let mut snapshot = snapshot.clone(); 
        
        // 2. 初始化待删除文件列表
        // 压缩完成后，参与压缩的旧 SST 文件需要被物理删除
        let mut files_to_remove = Vec::new(); 
        
        // 3. 构建快速查找集合 (HashSet)
        // 这一行代码做了一个数据结构的转换：Vec<usize> -> HashSet<usize>
        // 语法拆解:
        // 1. `task.upper_level_sst_ids`: 这是一个数组，存着 [1, 2, 3] 这样的 ID
        // 2. `.iter()`: 创建迭代器，拿到的是引用 &1, &2, &3
        // 3. `.copied()`: 把引用变成值，拿到 1, 2, 3 (因为 usize 是 Copy 类型，开销很小)
        // 4. `.collect::<HashSet<_>>()`: 把这些值收集到一个哈希表中
        //
        // 为什么要这么做? (性能优化)
        // 下面我们需要遍历这一层所有的 SST，挨个问："你在不在压缩任务里？"
        // - 如果用 Vec (数组) 查找，每次都要从头扫到尾，速度慢 (O(n))
        // - 如果用 HashSet (哈希表) 查找，直接就能算出位置，速度极快 (O(1))
        let mut upper_level_sst_ids_set = task
            .upper_level_sst_ids
            .iter()
            .copied()
            .collect::<HashSet<_>>(); 
            
        // 同理，构建"下层参与压缩的 SST ID"集合
        // [回答你的问题] 是的，这里的"下层" (lower_level) 就是压缩的目标层 (例如 L1->L2 中的 L2)。
        // 但是注意：lower_level_sst_ids 指的是目标层中"现有的"、"与上层数据有重叠"的 SST 文件。
        // 这些文件也必须参与压缩 (被读出来，和上层数据合并，然后生成新的 SST)，
        // 所以它们也会被从状态中移除 (remove)，最后被新生成的文件 (output) 替代。
        let mut lower_level_sst_ids_set = task
            .lower_level_sst_ids
            .iter()
            .copied()
            .collect::<HashSet<_>>(); 

        // 4. 处理上层 (Upper Level) 的 SST 列表更新
        // 上层可能是 L0，也可能是普通层级 (L1, L2...)
        if let Some(upper_level) = task.upper_level {
            // 情况 A: 上层是普通层级 (非 L0)
            // 
            // 这里的语法解释:
            // 1. `snapshot.levels`: 这是一个 Vec<(usize, Vec<usize>)> 类型的数组
            //    - 它的 index 是 0-based 的 (0, 1, 2...)
            //    - 但它存储的是 L1, L2, L3... 的数据
            //    - 所以: index 0 对应 L1, index 1 对应 L2...
            //    - 因此: 如果 upper_level 是 1 (代表 L1)，我们需要访问 index 0，所以要 `upper_level - 1`
            //
            // 2. `.1`: `levels` 里的元素是元组 `(LevelID, SST_IDs)`
            //    - `.0` 是层级 ID (比如 1)
            //    - `.1` 是该层包含的 SST ID 列表 (Vec<usize>)
            //    - 我们需要操作的是文件列表，所以用 `.1`
            let new_upper_level_ssts = snapshot.levels[upper_level - 1]
                .1
                .iter()
                .filter_map(|x| {
                    // 如果当前 SST ID 在待删除集合中，说明它参与了压缩，需要从这一层移除 -> 返回 None
                    if upper_level_sst_ids_set.remove(x) { 
                        return None;
                    }
                    // 否则保留 -> 返回 Some
                    Some(*x) 
                })
                .collect::<Vec<_>>();
            
            // 断言检查: 确保任务中指定的所有上层 SST 都确实存在于该层中 (集合被清空)
            assert!(upper_level_sst_ids_set.is_empty()); 
            
            // 更新快照中该层的 SST 列表
            snapshot.levels[upper_level - 1].1 = new_upper_level_ssts; 
        } else {
            // 情况 B: 上层是 L0 层
            // 逻辑同上，只是操作对象变成了 snapshot.l0_sstables
            let new_l0_ssts = snapshot
                .l0_sstables
                .iter()
                .filter_map(|x| {
                    if upper_level_sst_ids_set.remove(x) { 
                        return None;
                    }
                    Some(*x)
                })
                .collect::<Vec<_>>();
            
            assert!(upper_level_sst_ids_set.is_empty());
            snapshot.l0_sstables = new_l0_ssts; 
        }

        // 5. 记录需要物理删除的文件
        // 将参与压缩的旧文件 ID 加入待删除列表
        files_to_remove.extend(&task.upper_level_sst_ids); 
        files_to_remove.extend(&task.lower_level_sst_ids); 

        // 6. 处理下层 (Lower Level) 的 SST 列表更新
        // 下层一定是普通层级 (L1~Lmax)
        // 逻辑: 移除参与压缩的旧 SST + 加入压缩生成的新 SST (output)
        // 同样: `task.lower_level - 1` 是因为 levels 数组下标从 0 开始 (L1 -> index 0)
        // `.1` 是获取元组中的 SST ID 列表
        let mut new_lower_level_ssts = snapshot.levels[task.lower_level - 1]
            .1
            .iter()
            .filter_map(|x| {
                // 移除旧的
                if lower_level_sst_ids_set.remove(x) { 
                    return None;
                }
                Some(*x) // 保留未参与压缩的
            })
            .collect::<Vec<_>>();
            
        assert!(lower_level_sst_ids_set.is_empty());
        
        // 将压缩生成的新 SST ID (output) 追加到下层列表
        new_lower_level_ssts.extend(output); 

        // 7. 对下层 SST 进行排序
        // Leveled Compaction 要求每一层 (L0除外) 的 SST 必须按 Key 范围有序且不重叠
        // 注意: 在崩溃恢复 (Recovery) 阶段，SST 对象可能还没加载进内存，无法获取 first_key，所以跳过排序
        // (恢复阶段的顺序由 manifest 重放保证，或者在 open 结束时统一排序)
        if !in_recovery {
            new_lower_level_ssts.sort_by(|x, y| {
                snapshot
                    .sstables
                    .get(x)
                    .unwrap()
                    .first_key()
                    .cmp(snapshot.sstables.get(y).unwrap().first_key())
            });
        }
        
        // 更新快照中下层的 SST 列表
        // 语法拆解:
        // 1. `task.lower_level`: 这是一个 1-based 的层级号 (比如 L1, L2)
        // 2. `- 1`: 因为 `levels` 数组是 0-based 的 (index 0 对应 L1)，所以要减 1
        // 3. `snapshot.levels[...]`: 拿到的是一个元组 `(level_id, sst_ids)`
        // 4. `.1`: 访问元组的第二个元素，也就是那个存 SST ID 的 Vec
        // 5. `=`: 把计算好的新列表赋值进去，替换掉旧列表
        snapshot.levels[task.lower_level - 1].1 = new_lower_level_ssts; 

        // 8. 返回更新后的状态和待删除文件列表
        (snapshot, files_to_remove)
    }
}
