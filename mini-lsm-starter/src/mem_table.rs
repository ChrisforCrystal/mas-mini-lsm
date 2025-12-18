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

#![allow(unused_variables)] // TODO(you): remove this lint after implementing this mod
#![allow(dead_code)] // TODO(you): remove this lint after implementing this mod

use std::ops::Bound;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use anyhow::Result;
use bytes::Bytes;
use crossbeam_skiplist::SkipMap;
use ouroboros::self_referencing;

use crate::iterators::StorageIterator;
use crate::key::KeySlice;
use crate::table::SsTableBuilder;
use crate::wal::Wal;

/// A basic mem-table based on crossbeam-skiplist.
///
/// An initial implementation of memtable is part of week 1, day 1. It will be incrementally implemented in other
/// chapters of week 1 and week 2.
pub struct MemTable {
    map: Arc<SkipMap<Bytes, Bytes>>,
    wal: Option<Wal>,
    id: usize,
    approximate_size: Arc<AtomicUsize>,
}

/// Create a bound of `Bytes` from a bound of `&[u8]`.
pub(crate) fn map_bound(bound: Bound<&[u8]>) -> Bound<Bytes> {
    match bound {
        Bound::Included(x) => Bound::Included(Bytes::copy_from_slice(x)),
        Bound::Excluded(x) => Bound::Excluded(Bytes::copy_from_slice(x)),
        Bound::Unbounded => Bound::Unbounded,
    }
}

impl MemTable {
    /// Create a new mem-table.
    ///
    /// 创建一个新的空 Memtable 实例。
    ///
    /// # Arguments
    /// * `id` - Memtable 的唯一标识符，用于后续 SST 文件命名
    ///
    /// # Returns
    /// 返回一个新的 `MemTable` 实例，包含：
    /// - 空的 SkipMap 作为底层存储
    /// - 无 WAL 关联（本阶段不需要）
    /// - approximate_size 初始化为 0
    pub fn create(_id: usize) -> Self {
        Self {
            // 使用 crossbeam-skiplist 的 SkipMap 作为底层存储
            // SkipMap 支持无锁并发读写，insert 操作只需要 &self
            map: Arc::new(SkipMap::new()),
            // Week 1 Day 1 不需要 WAL，设置为 None
            wal: None,
            // 存储 Memtable 的唯一标识符
            id: _id,
            // 使用 AtomicUsize 跟踪近似大小，支持无锁并发更新
            approximate_size: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Create a new mem-table with WAL
    pub fn create_with_wal(_id: usize, _path: impl AsRef<Path>) -> Result<Self> {
        unimplemented!()
    }

    /// Create a memtable from WAL
    pub fn recover_from_wal(_id: usize, _path: impl AsRef<Path>) -> Result<Self> {
        unimplemented!()
    }

    pub fn for_testing_put_slice(&self, key: &[u8], value: &[u8]) -> Result<()> {
        self.put(key, value)
    }

    pub fn for_testing_get_slice(&self, key: &[u8]) -> Option<Bytes> {
        self.get(key)
    }

    pub fn for_testing_scan_slice(
        &self,
        lower: Bound<&[u8]>,
        upper: Bound<&[u8]>,
    ) -> MemTableIterator {
        // This function is only used in week 1 tests, so during the week 3 key-ts refactor, you do
        // not need to consider the bound exclude/include logic. Simply provide `DEFAULT_TS` as the
        // timestamp for the key-ts pair.
        self.scan(lower, upper)
    }

    /// Get a value by key.
    ///
    /// 根据键查询对应的值。
    ///
    /// # Arguments
    /// * `key` - 要查询的键（字节切片）
    ///
    /// # Returns
    /// - `Some(Bytes)`: 如果键存在，返回对应的值（零拷贝克隆）
    /// - `None`: 如果键不存在
    ///
    /// # Note
    /// 此方法是无锁的，SkipMap 的 get 操作线程安全。
    /// 返回的 Bytes 是零拷贝的引用，只增加引用计数。
    pub fn get(&self, _key: &[u8]) -> Option<Bytes> {
        // 使用 SkipMap 的 get 方法查询键
        // get 返回 Entry，需要通过 value() 获取值并克隆
        // Bytes 的 clone() 是零拷贝的，只增加引用计数
        self.map.get(_key).map(|entry| entry.value().clone())
    }

    /// Put a key-value pair into the mem-table.
    ///
    /// 向 Memtable 中插入或更新一个键值对。
    ///
    /// # Arguments
    /// * `key` - 键（字节切片）
    /// * `value` - 值（字节切片，空值表示 tombstone 删除标记）
    ///
    /// # Returns
    /// `Ok(())` 表示成功
    ///
    /// # Note
    /// - 此方法是无锁的，SkipMap 的 insert 操作只需要 &self
    /// - 同键会覆盖旧值
    /// - 写入后立即对其他线程可见
    /// - approximate_size 会累加 key.len() + value.len()
    ///
    /// In week 1, day 1, simply put the key-value pair into the skipmap.
    /// In week 2, day 6, also flush the data to WAL.
    /// In week 3, day 5, modify the function to use the batch API.
    pub fn put(&self, _key: &[u8], _value: &[u8]) -> Result<()> {
        // 将字节切片转换为 Bytes 类型
        // Bytes::copy_from_slice 会复制数据，创建新的 Bytes 实例
        let key = Bytes::copy_from_slice(_key);
        let value = Bytes::copy_from_slice(_value);

        // 更新近似大小（用于容量判断）
        // 使用 Relaxed 顺序，因为不需要同步其他内存操作
        // 注意：重复写入同一个键会重复累加大小，这是预期行为
        self.approximate_size.fetch_add(
            _key.len() + _value.len(),
            std::sync::atomic::Ordering::Relaxed,
        );

        // 插入到 SkipMap
        // SkipMap 的 insert 是无锁操作，只需要 &self
        // 如果键已存在，会覆盖旧值
        self.map.insert(key, value);

        Ok(())
    }

    /// Implement this in week 3, day 5; if you want to implement this earlier, use `&[u8]` as the key type.
    pub fn put_batch(&self, _data: &[(KeySlice, &[u8])]) -> Result<()> {
        unimplemented!()
    }

    pub fn sync_wal(&self) -> Result<()> {
        if let Some(ref wal) = self.wal {
            wal.sync()?;
        }
        Ok(())
    }

    /// Get an iterator over a range of keys.
    pub fn scan(&self, _lower: Bound<&[u8]>, _upper: Bound<&[u8]>) -> MemTableIterator {
        let lower = map_bound(_lower);
        let upper = map_bound(_upper);
        
        let mut iter = MemTableIteratorBuilder {
            map: self.map.clone(),
            iter_builder: |map| map.range((lower, upper)),
            item: (Bytes::new(), Bytes::new()),
        }
        .build();
        let _ = iter.next();
        iter
    }

    /// Flush the mem-table to SSTable. Implement in week 1 day 6.
    pub fn flush(&self, _builder: &mut SsTableBuilder) -> Result<()> {
        unimplemented!()
    }

    pub fn id(&self) -> usize {
        self.id
    }

    pub fn approximate_size(&self) -> usize {
        self.approximate_size
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Only use this function when closing the database
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

type SkipMapRangeIter<'a> =
    crossbeam_skiplist::map::Range<'a, Bytes, (Bound<Bytes>, Bound<Bytes>), Bytes, Bytes>;

/// An iterator over a range of `SkipMap`. This is a self-referential structure and please refer to week 1, day 2
/// chapter for more information.
///
/// This is part of week 1, day 2.
#[self_referencing]
pub struct MemTableIterator {
    /// Stores a reference to the skipmap.
    map: Arc<SkipMap<Bytes, Bytes>>,
    /// Stores a skipmap iterator that refers to the lifetime of `MemTableIterator` itself.
    #[borrows(map)]
    #[not_covariant]
    iter: SkipMapRangeIter<'this>,
    /// Stores the current key-value pair.
    item: (Bytes, Bytes),
}

impl MemTableIterator {
    fn entry_to_item(entry: Option<crossbeam_skiplist::map::Entry<'_, Bytes, Bytes>>) -> (Bytes, Bytes) {
        entry
            .map(|x| (x.key().clone(), x.value().clone()))
            .unwrap_or_else(|| (Bytes::new(), Bytes::new()))
    }
}

impl StorageIterator for MemTableIterator {
    type KeyType<'a> = KeySlice<'a>;

    fn value(&self) -> &[u8] {
        &self.borrow_item().1[..]
    }

    fn key(&self) -> KeySlice {
        KeySlice::from_slice(&self.borrow_item().0[..])
    }

    fn is_valid(&self) -> bool {
        !self.borrow_item().0.is_empty()
    }

    fn next(&mut self) -> Result<()> {
        let entry = self.with_iter_mut(|iter| MemTableIterator::entry_to_item(iter.next()));
        self.with_mut(|x| *x.item = entry);
        Ok(())
    }
}
