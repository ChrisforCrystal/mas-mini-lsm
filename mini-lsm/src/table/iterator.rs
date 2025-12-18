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

use super::SsTable;
use crate::block::BlockIterator;
use crate::iterators::StorageIterator;
use crate::key::KeySlice;

/// An iterator over the contents of an SSTable.
/// SSTable 迭代器
///
/// 负责在单个 SSTable 文件内部进行遍历。
/// SSTable 在物理上被切分为多个 Block (通常 4KB)。
/// 这个迭代器维护了"当前在读哪个 Block" (`blk_idx`) 以及"该 Block 内部读到了哪里" (`blk_iter`)。
pub struct SsTableIterator {
    /// 正在遍历的 SSTable 对象引用
    table: Arc<SsTable>,
    /// 当前 Block 的迭代器 (负责读取 Block 内部的 KV)
    blk_iter: BlockIterator,
    /// 当前正在处理第几个 Block (Block Index)
    blk_idx: usize,
}

impl SsTableIterator {
    fn seek_to_first_inner(table: &Arc<SsTable>) -> Result<(usize, BlockIterator)> {
        Ok((
            0,
            BlockIterator::create_and_seek_to_first(table.read_block_cached(0)?),
        ))
    }

    /// Create a new iterator and seek to the first key-value pair.
    pub fn create_and_seek_to_first(table: Arc<SsTable>) -> Result<Self> {
        let (blk_idx, blk_iter) = Self::seek_to_first_inner(&table)?;
        let iter = Self {
            blk_iter,
            table,
            blk_idx,
        };
        Ok(iter)
    }

    /// Seek to the first key-value pair.
    pub fn seek_to_first(&mut self) -> Result<()> {
        let (blk_idx, blk_iter) = Self::seek_to_first_inner(&self.table)?;
        self.blk_idx = blk_idx;
        self.blk_iter = blk_iter;
        Ok(())
    }

    fn seek_to_key_inner(table: &Arc<SsTable>, key: KeySlice) -> Result<(usize, BlockIterator)> {
        // 1. 找到可能包含该 Key 的 Block 索引 (基于 Block Meta 的二分查找)
        let mut blk_idx = table.find_block_idx(key);
        // 2. 读取该 Block 并尝试在内部 Seek 到 Key
        let mut blk_iter =
            
            BlockIterator::create_and_seek_to_key(
                // 把数据读取到内存里，准备开始找key 
                table.read_block_cached(blk_idx)?, key);
        
        // 3. 处理边界情况：
        // 如果在当前 Block 中 Seek 到了末尾 (invalid)，说明目标 Key 比当前 Block 的所有 Key 都大。
        // 这种情况下，我们需要跳到下一个 Block 的开头。
        // 例如：Block 0 是 [A, C]，Block 1 是 [E, G]。我们要 Seek 'D'。
        // find_block_idx 会定位到 Block 0。但在 Block 0 中 Seek 'D' 会停在末尾。
        // 此时我们需要移动到 Block 1 的开头 ('E')，因为 'E' 是第一个 >= 'D' 的 Key。
        if !blk_iter.is_valid() {
            blk_idx += 1;
            if blk_idx < table.num_of_blocks() {
                blk_iter =
                    BlockIterator::create_and_seek_to_first(table.read_block_cached(blk_idx)?);
            }
        }
        Ok((blk_idx, blk_iter))
    }

    /// Create a new iterator and seek to the first key-value pair which >= `key`.
    pub fn create_and_seek_to_key(table: Arc<SsTable>, key: KeySlice) -> Result<Self> {
        let (blk_idx, blk_iter) = Self::seek_to_key_inner(&table, key)?;
        let iter = Self {
            blk_iter,
            table,
            blk_idx,
        };
        Ok(iter)
    }

    /// Seek to the first key-value pair which >= `key`.
    pub fn seek_to_key(&mut self, key: KeySlice) -> Result<()> {
        let (blk_idx, blk_iter) = Self::seek_to_key_inner(&self.table, key)?;
        self.blk_iter = blk_iter;
        self.blk_idx = blk_idx;
        Ok(())
    }
}

impl StorageIterator for SsTableIterator {
    type KeyType<'a> = KeySlice<'a>;

    fn value(&self) -> &[u8] {
        self.blk_iter.value()
    }

    fn key(&self) -> KeySlice {
        self.blk_iter.key()
    }

    fn is_valid(&self) -> bool {
        self.blk_iter.is_valid()
    }

    fn next(&mut self) -> Result<()> {
        self.blk_iter.next();
        if !self.blk_iter.is_valid() {
            self.blk_idx += 1;
            if self.blk_idx < self.table.num_of_blocks() {
                self.blk_iter = BlockIterator::create_and_seek_to_first(
                    self.table.read_block_cached(self.blk_idx)?,
                );
            }
        }
        Ok(())
    }
}
