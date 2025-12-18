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

use std::collections::HashMap;
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use anyhow::Result;
use bytes::Bytes;
use parking_lot::{Mutex, MutexGuard, RwLock};

use crate::block::Block;
use crate::compact::{
    CompactionController, CompactionOptions, LeveledCompactionController, LeveledCompactionOptions,
    SimpleLeveledCompactionController, SimpleLeveledCompactionOptions, TieredCompactionController,
};
use crate::lsm_iterator::{FusedIterator, LsmIterator};
use crate::manifest::Manifest;
use crate::mem_table::MemTable;
use crate::mvcc::LsmMvccInner;
use crate::table::SsTable;

/// Block 缓存：键为 (SST_ID, Block_Index)，值为缓存的 Block 数据块
pub type BlockCache = moka::sync::Cache<(usize, usize), Arc<Block>>;

/// 存储引擎的状态快照（不可变）
/// 
/// 使用 Copy-on-Write 模式管理：新的修改创建新快照并原子替换指针。
/// 这样读操作可以在快照上进行，不被并发写阻塞。
#[derive(Clone)]
pub struct LsmStorageState {
    /// 当前活跃的 Memtable（可写入）。内存中最新的写入都先进这里。
    pub memtable: Arc<MemTable>,
    /// 已冻结的不可变 Memtable 列表。
    /// 顺序：最新冻结的在前 (imm_memtables[0])，越往后越旧。
    /// 读取时按顺序搜索，确保获取最新版本的数据。
    pub imm_memtables: Vec<Arc<MemTable>>,
    /// L0 层的 SST 列表（还未分层）。SST ID 列表。
    /// 顺序：最新 flush 的在前。Week 1 Day 6 实现 flush 后才有数据。
    pub l0_sstables: Vec<usize>,
    /// 各层的 SST 列表。每层的格式为 (层级, SST_ID列表)。
    /// L1 - L_max: 用于 Leveled Compaction
    /// 分级：用于 Tiered Compaction
    /// Week 2 Compaction 时会填充此字段。
    pub levels: Vec<(usize, Vec<usize>)>,
    /// SST 对象的缓存映射：SST_ID -> Arc<SsTable>。
    /// 加载过的 SST 存在这里，避免重复打开文件。
    pub sstables: HashMap<usize, Arc<SsTable>>,
}

pub enum WriteBatchRecord<T: AsRef<[u8]>> {
    Put(T, T),
    Del(T),
}

impl LsmStorageState {
    fn create(options: &LsmStorageOptions) -> Self {
        let levels = match &options.compaction_options {
            CompactionOptions::Leveled(LeveledCompactionOptions { max_levels, .. })
            | CompactionOptions::Simple(SimpleLeveledCompactionOptions { max_levels, .. }) => (1
                ..=*max_levels)
                .map(|level| (level, Vec::new()))
                .collect::<Vec<_>>(),
            CompactionOptions::Tiered(_) => Vec::new(),
            CompactionOptions::NoCompaction => vec![(1, Vec::new())],
        };
        Self {
            memtable: Arc::new(MemTable::create(0)),
            imm_memtables: Vec::new(),
            l0_sstables: Vec::new(),
            levels,
            sstables: Default::default(),
        }
    }
}

/// LSM 存储引擎的配置项
#[derive(Debug, Clone)]
pub struct LsmStorageOptions {
    /// Block 数据块的大小（字节）。Day 3 开始使用。
    /// 一个 SST 包含多个 Block；Block 是 I/O 和缓存的基本单位。
    pub block_size: usize,
    /// SST（不可变表）的目标大小（字节）。也是 Memtable 冻结的阈值。
    /// 当 Memtable 的 approximate_size 超过此值时触发冻结。
    /// 典型值：2 MB (2 << 20)
    pub target_sst_size: usize,
    /// 内存中最多保留的 Memtable 数（活跃 + 冻结）。
    /// 超过此数则必须强制刷盘（flush）最老的冻结表，否则会 block 新写入。
    /// Day 6 实现 flush 后生效。
    pub num_memtable_limit: usize,
    /// 压缩策略配置：NoCompaction / Simple / Leveled / Tiered。
    /// Week 1 使用 NoCompaction；Week 2 开始选择具体策略。
    pub compaction_options: CompactionOptions,
    /// 是否启用 Write-Ahead Log（WAL）持久化。
    /// false: 宕机丢失；true: 宕机可恢复。Day 6 实现。
    pub enable_wal: bool,
    /// 是否启用可串行化隔离级别（SERIALIZABLE）。
    /// 需要 MVCC 支持，Week 3 实现。
    pub serializable: bool,
}

impl LsmStorageOptions {
    pub fn default_for_week1_test() -> Self {
        Self {
            block_size: 4096,
            target_sst_size: 2 << 20,
            compaction_options: CompactionOptions::NoCompaction,
            enable_wal: false,
            num_memtable_limit: 50,
            serializable: false,
        }
    }

    pub fn default_for_week1_day6_test() -> Self {
        Self {
            block_size: 4096,
            target_sst_size: 2 << 20,
            compaction_options: CompactionOptions::NoCompaction,
            enable_wal: false,
            num_memtable_limit: 2,
            serializable: false,
        }
    }

    pub fn default_for_week2_test(compaction_options: CompactionOptions) -> Self {
        Self {
            block_size: 4096,
            target_sst_size: 1 << 20, // 1MB
            compaction_options,
            enable_wal: false,
            num_memtable_limit: 2,
            serializable: false,
        }
    }
}

/// Compaction 过滤器：在压缩时可以删除满足条件的数据。
/// 例如 Prefix 过滤器可以删除特定前缀的所有 KV。
#[derive(Clone, Debug)]
pub enum CompactionFilter {
    Prefix(Bytes),
}

/// LSM 树的存储引擎核心实现
/// 
/// 包含所有读写操作、状态管理、冻结/刷盘/压缩逻辑。
/// 外部通过 MiniLsm 包装器访问。
pub(crate) struct LsmStorageInner {
    /// Copy-on-Write 状态管理：
    /// - 外层 RwLock: 保护当前活跃状态指针（读锁快，写锁罕见）
    /// - 内层 Arc<LsmStorageState>: 不可变快照（克隆廉价，可安全共享）
    /// 读操作：获取读锁 → 克隆 Arc → 释放锁 → 在快照上操作（无锁）
    pub(crate) state: Arc<RwLock<Arc<LsmStorageState>>>,
    /// 状态修改锁：串行化冻结、刷盘、压缩等状态变更操作。
    /// 防止并发修改导致的竞态条件（如两个线程同时冻结）。
    pub(crate) state_lock: Mutex<()>,
    /// 数据文件存储目录路径。
    path: PathBuf,
    /// Block 缓存：缓存最近访问的数据块，加速重复查询。
    pub(crate) block_cache: Arc<BlockCache>,
    /// SST ID 生成器：保证每个新 SST 有唯一 ID。原子操作，无需锁。
    next_sst_id: AtomicUsize,
    /// 存储引擎配置项（容量限制、压缩策略等）。
    pub(crate) options: Arc<LsmStorageOptions>,
    /// 压缩控制器：管理 Leveled/Tiered/Simple 等压缩策略。Week 2 启用。
    pub(crate) compaction_controller: CompactionController,
    /// 元数据清单：记录 SST 文件列表、版本号等。用于持久化与恢复。Week 1 Day 6 启用。
    pub(crate) manifest: Option<Manifest>,
    /// MVCC 模块：事务、可见性、时间戳水位线管理。Week 3 启用。
    pub(crate) mvcc: Option<LsmMvccInner>,
    /// Compaction 过滤器列表：压缩时应用这些过滤器删除数据。
    pub(crate) compaction_filters: Arc<Mutex<Vec<CompactionFilter>>>,
}

/// LSM 存储引擎的外部接口（用户应该使用这个）
/// 
/// 包装 LsmStorageInner 并管理后台线程（刷盘、压缩）。
/// 对外提供 get/put/delete/scan 等标准数据库操作。
pub struct MiniLsm {
    /// 内核引擎实现
    pub(crate) inner: Arc<LsmStorageInner>,
    /// Memtable 刷盘线程的关闭信号发送器。
    /// 向 flush_notifier 发送信号以优雅关闭刷盘线程。（Week 1 Day 6）
    flush_notifier: crossbeam_channel::Sender<()>,
    /// 刷盘线程的句柄：等待线程结束或中止。（Week 1 Day 6）
    flush_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Compaction 线程的关闭信号发送器。
    /// 向 compaction_notifier 发送信号以停止后台压缩。（Week 2）
    compaction_notifier: crossbeam_channel::Sender<()>,
    /// 压缩线程的句柄：等待线程结束或中止。（Week 2）
    compaction_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Drop for MiniLsm {
    fn drop(&mut self) {
        self.compaction_notifier.send(()).ok();
        self.flush_notifier.send(()).ok();
    }
}

impl MiniLsm {
    pub fn close(&self) -> Result<()> {
        unimplemented!()
    }

    /// Start the storage engine by either loading an existing directory or creating a new one if the directory does
    /// not exist.
    pub fn open(path: impl AsRef<Path>, options: LsmStorageOptions) -> Result<Arc<Self>> {
        let inner = Arc::new(LsmStorageInner::open(path, options)?);
        let (tx1, rx) = crossbeam_channel::unbounded();
        let compaction_thread = inner.spawn_compaction_thread(rx)?;
        let (tx2, rx) = crossbeam_channel::unbounded();
        let flush_thread = inner.spawn_flush_thread(rx)?;
        Ok(Arc::new(Self {
            inner,
            flush_notifier: tx2,
            flush_thread: Mutex::new(flush_thread),
            compaction_notifier: tx1,
            compaction_thread: Mutex::new(compaction_thread),
        }))
    }

    pub fn new_txn(&self) -> Result<()> {
        self.inner.new_txn()
    }

    pub fn write_batch<T: AsRef<[u8]>>(&self, batch: &[WriteBatchRecord<T>]) -> Result<()> {
        self.inner.write_batch(batch)
    }

    pub fn add_compaction_filter(&self, compaction_filter: CompactionFilter) {
        self.inner.add_compaction_filter(compaction_filter)
    }

    pub fn get(&self, key: &[u8]) -> Result<Option<Bytes>> {
        self.inner.get(key)
    }

    pub fn put(&self, key: &[u8], value: &[u8]) -> Result<()> {
        self.inner.put(key, value)
    }

    pub fn delete(&self, key: &[u8]) -> Result<()> {
        self.inner.delete(key)
    }

    pub fn sync(&self) -> Result<()> {
        self.inner.sync()
    }

    pub fn scan(
        &self,
        lower: Bound<&[u8]>,
        upper: Bound<&[u8]>,
    ) -> Result<FusedIterator<LsmIterator>> {
        self.inner.scan(lower, upper)
    }

    /// Only call this in test cases due to race conditions
    pub fn force_flush(&self) -> Result<()> {
        if !self.inner.state.read().memtable.is_empty() {
            self.inner
                .force_freeze_memtable(&self.inner.state_lock.lock())?;
        }
        if !self.inner.state.read().imm_memtables.is_empty() {
            self.inner.force_flush_next_imm_memtable()?;
        }
        Ok(())
    }

    pub fn force_full_compaction(&self) -> Result<()> {
        self.inner.force_full_compaction()
    }
}

impl LsmStorageInner {
    /// 获取下一个 SST ID（线程安全，无锁）
    /// 
    /// 用于创建新 Memtable 或新 SST。返回值全局递增，保证唯一性。
    pub(crate) fn next_sst_id(&self) -> usize {
        // 原子操作，多线程安全。SeqCst 保证全局可见性。
        self.next_sst_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    }

    pub(crate) fn mvcc(&self) -> &LsmMvccInner {
        self.mvcc.as_ref().unwrap()
    }

    /// Start the storage engine by either loading an existing directory or creating a new one if the directory does
    /// not exist.
    pub(crate) fn open(path: impl AsRef<Path>, options: LsmStorageOptions) -> Result<Self> {
        let path = path.as_ref();
        let state = LsmStorageState::create(&options);

        let compaction_controller = match &options.compaction_options {
            CompactionOptions::Leveled(options) => {
                CompactionController::Leveled(LeveledCompactionController::new(options.clone()))
            }
            CompactionOptions::Tiered(options) => {
                CompactionController::Tiered(TieredCompactionController::new(options.clone()))
            }
            CompactionOptions::Simple(options) => CompactionController::Simple(
                SimpleLeveledCompactionController::new(options.clone()),
            ),
            CompactionOptions::NoCompaction => CompactionController::NoCompaction,
        };

        let storage = Self {
            state: Arc::new(RwLock::new(Arc::new(state))),
            state_lock: Mutex::new(()),
            path: path.to_path_buf(),
            block_cache: Arc::new(BlockCache::new(1024)),
            next_sst_id: AtomicUsize::new(1),
            compaction_controller,
            manifest: None,
            options: options.into(),
            mvcc: None,
            compaction_filters: Arc::new(Mutex::new(Vec::new())),
        };

        Ok(storage)
    }

    pub fn sync(&self) -> Result<()> {
        unimplemented!()
    }

    pub fn add_compaction_filter(&self, compaction_filter: CompactionFilter) {
        let mut compaction_filters = self.compaction_filters.lock();
        compaction_filters.push(compaction_filter);
    }

    /// Get a key from the storage. In day 7, this can be further optimized by using a bloom filter.
    ///
    /// 从存储引擎中读取指定键的值。
    ///
    /// # Arguments
    /// * `key` - 要查询的键（字节切片）
    ///
    /// # Returns
    /// - `Ok(Some(Bytes))`: 键存在且值非空
    /// - `Ok(None)`: 键不存在或已被删除（tombstone）
    ///
    /// # Note
    /// 本方法采用 Copy-on-Write 模式获取状态快照，最小化锁持有时间。
    /// 搜索顺序：活跃 Memtable → 冻结 Memtables（从新到旧）
    pub fn get(&self, _key: &[u8]) -> Result<Option<Bytes>> {
        // Step 1: 获取状态快照（Copy-on-Write 模式）
        // 获取读锁 → 克隆 Arc → 立即释放锁
        // 这样后续操作在快照上进行，不阻塞其他读写
        let snapshot = {
            let guard = self.state.read();
            Arc::clone(&guard)
        };

        // Step 2: 先搜索活跃 Memtable
        // 活跃 Memtable 是最新的数据来源
        if let Some(value) = snapshot.memtable.get(_key) {
            // 检查是否为 tombstone（空值表示已删除）
            if value.is_empty() {
                return Ok(None);
            }
            return Ok(Some(value));
        }

        // Step 3: 搜索冻结的 Memtables（从新到旧）
        // imm_memtables[0] 是最新冻结的，依次往后越旧
        for imm_memtable in &snapshot.imm_memtables {
            if let Some(value) = imm_memtable.get(_key) {
                // 检查是否为 tombstone
                if value.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(value));
            }
        }

        // Step 4: 全部未找到，返回 None
        Ok(None)
    }

    /// Write a batch of data into the storage. Implement in week 2 day 7.
    pub fn write_batch<T: AsRef<[u8]>>(&self, _batch: &[WriteBatchRecord<T>]) -> Result<()> {
        unimplemented!()
    }

    /// Put a key-value pair into the storage by writing into the current memtable.
    ///
    /// 向存储引擎写入一个键值对。
    ///
    /// # Arguments
    /// * `key` - 键（字节切片）
    /// * `value` - 值（字节切片）
    ///
    /// # Returns
    /// `Ok(())` 表示成功
    ///
    /// # Note
    /// - 写入到当前活跃的 Memtable
    /// - 写入后检查容量，可能触发 Memtable 冻结
    /// - 支持并发调用
    pub fn put(&self, _key: &[u8], _value: &[u8]) -> Result<()> {
        // Step 1: 写入活跃 Memtable
        // SkipMap 的 insert 是无锁的，只需要 &self
        self.state.read().memtable.put(_key, _value)?;

        // Step 2: 检查是否需要冻结 Memtable
        self.try_freeze_memtable()?;

        Ok(())
    }

    /// Remove a key from the storage by writing an empty value.
    ///
    /// 从存储引擎中删除一个键（写入 tombstone）。
    ///
    /// # Arguments
    /// * `key` - 要删除的键（字节切片）
    ///
    /// # Returns
    /// `Ok(())` 表示成功
    ///
    /// # Note
    /// LSM 树的删除是延迟删除，通过写入空值（tombstone）实现。
    /// 实际的数据清理发生在后台 Compaction 阶段。
    pub fn delete(&self, _key: &[u8]) -> Result<()> {
        // Step 1: 写入空值作为 tombstone
        self.state.read().memtable.put(_key, b"")?;

        // Step 2: 检查是否需要冻结 Memtable
        self.try_freeze_memtable()?;

        Ok(())
    }

    /// Try to freeze the current memtable if it exceeds the size limit.
    ///
    /// 尝试冻结当前 Memtable（如果超过容量限制）。
    ///
    /// # Note
    /// - 使用双重检查锁定模式（Double-Checked Locking）避免不必要的锁竞争
    /// - 第一次检查：无锁检查是否需要冻结
    /// - 第二次检查：获取 state_lock 后再次确认（防止并发冻结）
    fn try_freeze_memtable(&self) -> Result<()> {
        // Step 1: 第一次检查（无锁）
        // 如果当前 Memtable 大小未达到阈值，直接返回
        let should_freeze = {
            let guard = self.state.read();
            guard.memtable.approximate_size() >= self.options.target_sst_size
        };

        if !should_freeze {
            return Ok(());
        }

        // Step 2: 获取 state_lock（防止并发冻结）
        // 只有一个线程能获取此锁并执行冻结
        let state_lock = self.state_lock.lock();

        // Step 3: 第二次检查（持有锁）
        // 另一个线程可能已经完成了冻结，需要再次确认
        let should_freeze = {
            let guard = self.state.read();
            guard.memtable.approximate_size() >= self.options.target_sst_size
        };

        if should_freeze {
            // 执行冻结
            self.force_freeze_memtable(&state_lock)?;
        }

        Ok(())
    }

    pub(crate) fn path_of_sst_static(path: impl AsRef<Path>, id: usize) -> PathBuf {
        path.as_ref().join(format!("{:05}.sst", id))
    }

    pub(crate) fn path_of_sst(&self, id: usize) -> PathBuf {
        Self::path_of_sst_static(&self.path, id)
    }

    pub(crate) fn path_of_wal_static(path: impl AsRef<Path>, id: usize) -> PathBuf {
        path.as_ref().join(format!("{:05}.wal", id))
    }

    pub(crate) fn path_of_wal(&self, id: usize) -> PathBuf {
        Self::path_of_wal_static(&self.path, id)
    }

    pub(super) fn sync_dir(&self) -> Result<()> {
        unimplemented!()
    }

    /// Force freeze the current memtable to an immutable memtable
    ///
    /// 强制冻结当前活跃的 Memtable，将其移入不可变列表。
    ///
    /// # Arguments
    /// * `_state_lock_observer` - 状态锁的观察者，证明调用方已获取 state_lock
    ///
    /// # Returns
    /// `Ok(())` 表示成功
    ///
    /// # Note
    /// - 必须在持有 state_lock 的情况下调用
    /// - 创建新的空 Memtable 作为活跃表
    /// - 将旧的活跃 Memtable 移入 imm_memtables[0]（最新冻结的在前）
    /// - 使用 Copy-on-Write 模式更新状态
    pub fn force_freeze_memtable(&self, _state_lock_observer: &MutexGuard<'_, ()>) -> Result<()> {
        // Step 1: 创建新的空 Memtable
        // 使用 next_sst_id() 获取下一个唯一 ID
        let new_memtable_id = self.next_sst_id();
        let new_memtable = Arc::new(MemTable::create(new_memtable_id));

        // Step 2: 获取写锁并更新状态（Copy-on-Write）
        {
            // 获取当前状态的写锁
            let mut guard = self.state.write();

            // 克隆当前状态以进行修改
            let mut snapshot = guard.as_ref().clone();

            // Step 3: 交换 Memtable
            // 将新的空 Memtable 设置为活跃表，获取旧的活跃表
            let old_memtable = std::mem::replace(&mut snapshot.memtable, new_memtable);

            // Step 4: 将旧的活跃表插入冻结列表头部
            // imm_memtables[0] 是最新冻结的，确保读取时从新到旧搜索
            snapshot.imm_memtables.insert(0, old_memtable);

            // Step 5: 原子替换状态指针
            *guard = Arc::new(snapshot);
        }

        Ok(())
    }

    /// Force flush the earliest-created immutable memtable to disk
    pub fn force_flush_next_imm_memtable(&self) -> Result<()> {
        unimplemented!()
    }

    pub fn new_txn(&self) -> Result<()> {
        // no-op
        Ok(())
    }

    /// Create an iterator over a range of keys.
    pub fn scan(
        &self,
        _lower: Bound<&[u8]>,
        _upper: Bound<&[u8]>,
    ) -> Result<FusedIterator<LsmIterator>> {
        unimplemented!()
    }
}
