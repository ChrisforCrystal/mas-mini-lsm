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

use std::sync::Arc;

use anyhow::Result;

use crate::{
    key::KeySlice,
    table::{SsTable, SsTableIterator},
};

use super::StorageIterator;

/// SST 拼接迭代器 (Concatenation Iterator)
///
/// 用于处理 **Key 范围不重叠** 且 **整体有序** 的一组 SSTable。
/// 常见场景：Leveled Compaction 的 L1+ 层，或者 Tiered Compaction 的单个 Tier。
///
/// # 工作原理
/// 与 `MergeIterator` 不同，这里不需要用堆 (Heap) 来比较多个 SST 的 Key。
/// 因为 SST 之间没有重叠 (例如 SST1=[A-C], SST2=[E-G])，我们只需要：
/// 1. 读完 SST1
/// 2. 接着读 SST2
/// 3. ...
/// 这种"接力跑"的方式效率极高，避免了堆操作的开销。
pub struct SstConcatIterator {
    /// 当前正在读取的那个 SST 的迭代器
    current: Option<SsTableIterator>,
    /// 下一个要读取的 SST 在 `sstables` 列表中的下标
    next_sst_idx: usize,
    /// 所有待读取的 SST 列表 (必须是按 Key Range 排序且不重叠的)
    sstables: Vec<Arc<SsTable>>,
}

impl SstConcatIterator {
    fn check_sst_valid(sstables: &[Arc<SsTable>]) {
        for sst in sstables {
            assert!(sst.first_key() <= sst.last_key());
        }
        if !sstables.is_empty() {
            for i in 0..(sstables.len() - 1) {
                assert!(sstables[i].last_key() < sstables[i + 1].first_key());
            }
        }
    }

    pub fn create_and_seek_to_first(sstables: Vec<Arc<SsTable>>) -> Result<Self> {
        Self::check_sst_valid(&sstables);
        if sstables.is_empty() {
            return Ok(Self {
                current: None,
                next_sst_idx: 0,
                sstables,
            });
        }
        let mut iter = Self {
            current: Some(SsTableIterator::create_and_seek_to_first(
                sstables[0].clone(),
            )?),
            next_sst_idx: 1,
            sstables,
        };
        iter.move_until_valid()?;
        Ok(iter)
    }

    pub fn create_and_seek_to_key(sstables: Vec<Arc<SsTable>>, key: KeySlice) -> Result<Self> {
        Self::check_sst_valid(&sstables);
        
        // 1. 二分查找 (Binary Search) 定位 SSTable
        // 因为 sstables 是有序且不重叠的，我们可以用二分查找快速找到 Key 可能存在的那个 SST。
        // partition_point 找到第一个 "first_key > key" 的位置。
        // 减 1 后，idx 指向的就是最后一个 "first_key <= key" 的 SST。
        let idx: usize = sstables
            .partition_point(|table| table.first_key().as_key_slice() <= key)
            .saturating_sub(1);
        // 兜底特殊情况：如果 idx 超出范围，说明 Key 比所有 SST 的 Key 都大 
        if idx >= sstables.len() {
            return Ok(Self {
                current: None,
                next_sst_idx: sstables.len(),
                sstables,
            });
        }
        
        // 2. 初始化迭代器
        // 先尝试在找到的那个 SST (sstables[idx]) 中定位 Key。
        // 这里的 create_and_seek_to_key 会在 SST 内部进行 Block 级别的二分查找。
        let mut iter = Self {
            current: Some(SsTableIterator::create_and_seek_to_key(
                sstables[idx].clone(),
                key,
            )?),
            next_sst_idx: idx + 1, // 准备好下一个 SST 的索引 (如果当前 SST 读完了，就读这个)
            sstables,
        };
        
        // 3. 处理"未命中"或"间隙"的情况
        // 即使我们找到了"最可能"包含 Key 的 SST (sstables[idx])，也不代表 Key 一定在里面。
        // 情况 A: Key 比 sstables[idx] 的所有 Key 都大 (seek 到了 EOF)。
        // 情况 B: Key 刚好落在 sstables[idx] 和 sstables[idx+1] 之间的空隙里。
        //
        // move_until_valid 会检查当前迭代器是否有效。如果无效(EOF)，它会自动跳到下一个 SST 的开头。
        // 这确保了 create_and_seek_to_key 返回的迭代器总是指向 >= Key 的有效数据 (或者完全无效)。
        iter.move_until_valid()?;
        Ok(iter)
    }

    fn move_until_valid(&mut self) -> Result<()> {
        while let Some(iter) = self.current.as_mut() {
            if iter.is_valid() {
                break;
            }
            if self.next_sst_idx >= self.sstables.len() {
                self.current = None;
            } else {
                self.current = Some(SsTableIterator::create_and_seek_to_first(
                    self.sstables[self.next_sst_idx].clone(),
                )?);
                self.next_sst_idx += 1;
            }
        }
        Ok(())
    }
}

impl StorageIterator for SstConcatIterator {
    type KeyType<'a> = KeySlice<'a>;

    fn key(&self) -> KeySlice {
        self.current.as_ref().unwrap().key()
    }

    fn value(&self) -> &[u8] {
        self.current.as_ref().unwrap().value()
    }

    fn is_valid(&self) -> bool {
        if let Some(current) = &self.current {
            assert!(current.is_valid());
            true
        } else {
            false
        }
    }

    fn next(&mut self) -> Result<()> {
        self.current.as_mut().unwrap().next()?;
        self.move_until_valid()?;
        Ok(())
    }

    fn num_active_iterators(&self) -> usize {
        1
    }
}
