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

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use anyhow::{Context, Result};
use bytes::Bytes;
use parking_lot::{Mutex, MutexGuard, RwLock};

use crate::block::Block;
use crate::compact::{
    CompactionController, CompactionOptions, LeveledCompactionController, LeveledCompactionOptions,
    SimpleLeveledCompactionController, SimpleLeveledCompactionOptions, TieredCompactionController,
};
use crate::iterators::StorageIterator;
use crate::iterators::concat_iterator::SstConcatIterator;
use crate::iterators::merge_iterator::MergeIterator;
use crate::iterators::two_merge_iterator::TwoMergeIterator;
use crate::key::KeySlice;
use crate::lsm_iterator::{FusedIterator, LsmIterator};
use crate::manifest::{Manifest, ManifestRecord};
use crate::mem_table::{MemTable, map_bound};
use crate::mvcc::LsmMvccInner;
use crate::table::{FileObject, SsTable, SsTableBuilder, SsTableIterator};

pub type BlockCache = moka::sync::Cache<(usize, usize), Arc<Block>>;

/// Represents the state of the storage engine.
#[derive(Clone)]
pub struct LsmStorageState {
    /// The current memtable.
    pub memtable: Arc<MemTable>,
    /// Immutable memtables, from latest to earliest.
    pub imm_memtables: Vec<Arc<MemTable>>,
    /// L0 SSTs, from latest to earliest.
    pub l0_sstables: Vec<usize>,
    /// 分层/分级结构 (不含 L0): Vec<(层级编号或 tier_id, 该层的 SST 列表)>
    /// - Leveled/Simple: (L1, [sst_id...]), (L2, [sst_id...]), ... (Lmax, [...])
    /// - Tiered: (tier_id, [sst_id...]) 动态生成的 tier 列表
    /// - NoCompaction: 只有一层 L1: vec![(1, vec![])]
    pub levels: Vec<(usize, Vec<usize>)>,
    /// SST objects.
    pub sstables: HashMap<usize, Arc<SsTable>>,
}

pub enum WriteBatchRecord<T: AsRef<[u8]>> {
    Put(T, T),
    Del(T),
}

impl LsmStorageState {
    /// 根据压缩选项创建初始的 LSM 存储状态
    /// 
    /// # 参数
    /// - `options`: LSM 存储引擎的配置选项
    /// 
    /// # 返回
    /// 初始化后的 LsmStorageState 实例
    fn create(options: &LsmStorageOptions) -> Self {
        // 根据不同的压缩策略初始化 levels 结构
        let levels = match &options.compaction_options {
            // Leveled 和 Simple 压缩: 创建 L1~L_max 多个层级
            // 使用 | 操作符匹配两种模式,并提取 max_levels 字段
            CompactionOptions::Leveled(LeveledCompactionOptions { max_levels, .. })
            | CompactionOptions::Simple(SimpleLeveledCompactionOptions { max_levels, .. }) => (1
                ..=*max_levels)  // 范围: 1 到 max_levels (包含)
                .map(|level| (level, Vec::new()))  // 每层初始为 (层级号, 空 SST 列表)
                .collect::<Vec<_>>(),  // 收集成 Vec<(usize, Vec<usize>)>
            
            // Tiered 压缩: 不使用固定层级,而是动态创建 tier
            CompactionOptions::Tiered(_) => Vec::new(),
            
            // NoCompaction 模式(Week 1): 只有一个 L1 层
            CompactionOptions::NoCompaction => vec![(1, Vec::new())],
        };
        
        // 构造初始状态
        Self {
            memtable: Arc::new(MemTable::create(0)),  // 创建 ID=0 的活跃 MemTable
            imm_memtables: Vec::new(),                // 不可变 MemTable 列表(初始为空)
            l0_sstables: Vec::new(),                  // L0 层 SSTable ID 列表(初始为空)
            levels,                                   // 根据压缩策略初始化的层级结构
            sstables: Default::default(),             // SSTable 对象映射表(HashMap, 初始为空)
        }
    }
}

#[derive(Debug, Clone)]
pub struct LsmStorageOptions {
    // Block size in bytes
    pub block_size: usize,
    // SST size in bytes, also the approximate memtable capacity limit
    pub target_sst_size: usize,
    // Maximum number of memtables in memory, flush to L0 when exceeding this limit
    pub num_memtable_limit: usize,
    pub compaction_options: CompactionOptions,
    pub enable_wal: bool,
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

fn range_overlap(
    user_begin: Bound<&[u8]>,
    user_end: Bound<&[u8]>,
    table_begin: KeySlice,
    table_end: KeySlice,
) -> bool {
    match user_end {
        Bound::Excluded(key) if key <= table_begin.raw_ref() => {
            return false;
        }
        Bound::Included(key) if key < table_begin.raw_ref() => {
            return false;
        }
        _ => {}
    }
    match user_begin {
        Bound::Excluded(key) if key >= table_end.raw_ref() => {
            return false;
        }
        Bound::Included(key) if key > table_end.raw_ref() => {
            return false;
        }
        _ => {}
    }
    true
}

fn key_within(user_key: &[u8], table_begin: KeySlice, table_end: KeySlice) -> bool {
    table_begin.raw_ref() <= user_key && user_key <= table_end.raw_ref()
}

#[derive(Clone, Debug)]
pub enum CompactionFilter {
    Prefix(Bytes),
}
/// LSM 树的存储接口核心结构
/// 
/// 这是 LSM 引擎的核心实现,负责管理所有的读写操作、内存表冻结、刷盘、压缩等功能
pub(crate) struct LsmStorageInner {
    /// 存储引擎的状态快照 (Copy-on-Write 模式)
    /// - 外层 Arc: 允许多个线程持有状态的引用
    /// - RwLock: 读写锁,允许多个读者或一个写者
    /// - 内层 Arc: 指向实际的状态对象,支持廉价克隆
    /// 
    /// 读取流程: 获取读锁 → 克隆内层 Arc → 释放锁 → 无锁读取
    /// 写入流程: 获取写锁 → 克隆状态 → 修改副本 → 替换指针 → 释放锁
    pub(crate) state: Arc<RwLock<Arc<LsmStorageState>>>,
    
    /// 状态变更锁 (用于序列化关键操作)
    /// - 防止并发的冻结(freeze)、刷盘(flush)、压缩(compaction)操作
    /// - 使用空元组 Mutex<()> 作为互斥标记
    /// - 确保 manifest 记录的顺序性
    pub(crate) state_lock: Mutex<()>,
    
    /// LSM 树的存储目录路径
    /// 用于构建 SSTable 文件路径、WAL 文件路径等
    path: PathBuf,
    
    /// 块缓存 (用于缓存 SSTable 的数据块)
    /// - 使用 moka 缓存库实现 LRU 策略
    /// - 键: (sst_id, block_id) 元组
    /// - 值: Arc<Block> 支持多线程共享
    /// - 减少磁盘 I/O,提升读取性能
    pub(crate) block_cache: Arc<BlockCache>,
    
    /// 下一个 SSTable 的 ID (原子递增)
    /// - 使用 AtomicUsize 实现无锁递增
    /// - 通过 fetch_add 原子操作分配新 ID
    /// - 用于生成 MemTable ID 和 SSTable ID
    next_sst_id: AtomicUsize,
    
    /// LSM 存储引擎的配置选项
    /// 包括: 块大小、目标 SST 大小、内存表数量限制、压缩选项等
    pub(crate) options: Arc<LsmStorageOptions>,
    
    /// 压缩控制器 (决定压缩策略)
    /// 支持多种压缩策略:
    /// - Leveled: 分层压缩 (RocksDB 默认策略)
    /// - Tiered: 分级压缩 (Cassandra 策略)
    /// - Simple: 简化分层压缩
    /// - NoCompaction: 无压缩 (测试用)
    pub(crate) compaction_controller: CompactionController,
    
    /// Manifest 文件管理器 (记录 LSM 树的元数据变更)
    /// 记录内容包括:
    /// - NewMemtable: 新建内存表
    /// - Flush: 内存表刷盘到 SST
    /// - Compaction: 压缩任务及结果
    /// 用于崩溃恢复时重建 LSM 树状态
    pub(crate) manifest: Option<Manifest>,
    
    /// MVCC (多版本并发控制) 内部实现
    /// 用于支持事务隔离和快照读
    #[allow(dead_code)]
    pub(crate) mvcc: Option<LsmMvccInner>,
    
    /// 压缩过滤器列表 (用于在压缩时过滤特定数据)
    /// 例如: 按前缀过滤删除某些键
    #[allow(dead_code)]
    pub(crate) compaction_filters: Arc<Mutex<Vec<CompactionFilter>>>,
}
/// The storage interface of the LSM tree.
/// A thin wrapper for `LsmStorageInner` and the user interface for MiniLSM.
pub struct MiniLsm {
    pub(crate) inner: Arc<LsmStorageInner>,
    /// Notifies the L0 flush thread to stop working. (In week 1 day 6)
    flush_notifier: crossbeam_channel::Sender<()>,
    /// The handle for the flush thread. (In week 1 day 6)
    flush_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Notifies the compaction thread to stop working. (In week 2)
    compaction_notifier: crossbeam_channel::Sender<()>,
    /// The handle for the compaction thread. (In week 2)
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
        self.inner.sync_dir()?;
        self.compaction_notifier.send(()).ok();
        self.flush_notifier.send(()).ok();

        let mut compaction_thread = self.compaction_thread.lock();
        if let Some(compaction_thread) = compaction_thread.take() {
            compaction_thread
                .join()
                .map_err(|e| anyhow::anyhow!("{:?}", e))?;
        }
        let mut flush_thread = self.flush_thread.lock();
        if let Some(flush_thread) = flush_thread.take() {
            flush_thread
                .join()
                .map_err(|e| anyhow::anyhow!("{:?}", e))?;
        }

        if self.inner.options.enable_wal {
            self.inner.sync()?;
            self.inner.sync_dir()?;
            return Ok(());
        }

        // create memtable and skip updating manifest
        if !self.inner.state.read().memtable.is_empty() {
            self.inner
                .freeze_memtable_with_memtable(Arc::new(MemTable::create(
                    self.inner.next_sst_id(),
                )))?;
        }

        while {
            let snapshot = self.inner.state.read();
            !snapshot.imm_memtables.is_empty()
        } {
            self.inner.force_flush_next_imm_memtable()?;
        }
        self.inner.sync_dir()?;

        Ok(())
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

    pub fn add_compaction_filter(&self, compaction_filter: CompactionFilter) {
        self.inner.add_compaction_filter(compaction_filter)
    }

    pub fn get(&self, key: &[u8]) -> Result<Option<Bytes>> {
        self.inner.get(key)
    }

    pub fn write_batch<T: AsRef<[u8]>>(&self, batch: &[WriteBatchRecord<T>]) -> Result<()> {
        self.inner.write_batch(batch)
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

    pub fn new_txn(&self) -> Result<()> {
        self.inner.new_txn()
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
    pub(crate) fn next_sst_id(&self) -> usize {
        self.next_sst_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    }

    /// 启动存储引擎: 若目录存在就恢复,否则创建全新实例
    ///
    /// - 恢复流程: 读取 manifest → 回放 flush/compact 记录 → 打开 SST/WAL → 重建 state
    /// - 新建流程: 初始化空状态 → 创建 manifest → 准备首个活跃 memtable
    pub(crate) fn open(path: impl AsRef<Path>, options: LsmStorageOptions) -> Result<Self> {
        let mut state = LsmStorageState::create(&options); // 基于配置构造最初的状态骨架
        let path: &Path = path.as_ref();
        let mut next_sst_id = 1; // 记录下一个可用的 SST/WAL 编号
        let block_cache = Arc::new(BlockCache::new(1 << 20)); // 4GB block cache, 共享块缓存
        let manifest: Manifest;

        // 依据压缩策略生成对应的控制器,后续 flush/compaction 逻辑都会查询它
        let compaction_controller: CompactionController = match &options.compaction_options {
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

        if !path.exists() {
            std::fs::create_dir_all(path).context("failed to create DB dir")?;
        }
        // 路径拼接 /temp/db/MANIFEST
        let manifest_path: PathBuf = path.join("MANIFEST");
        if !manifest_path.exists() {
            // 全新实例: 为当前活跃 memtable 准备 WAL,并写入第一条 manifest 记录
            if options.enable_wal {
                state.memtable = Arc::new(MemTable::create_with_wal(
                    state.memtable.id(),
                    Self::path_of_wal_static(path, state.memtable.id()),
                )?);
            }
            manifest = Manifest::create(&manifest_path).context("failed to create manifest")?;
            manifest.add_record_when_init(ManifestRecord::NewMemtable(state.memtable.id()))?;
        } else {
            // ========== 崩溃恢复流程: 从 Manifest 重建 LSM 树状态 ==========
            
            // 1. 读取 MANIFEST 文件,获取所有历史记录
            // - m: Manifest 文件句柄(保持打开,后续追加新记录)
            // - records: 按时间顺序排列的操作历史(NewMemtable/Flush/Compaction)
            let (m, records) = Manifest::recover(&manifest_path)?;
            
            // 2. 准备回放状态
            // - memtables: 追踪哪些 MemTable ID 还未刷盘(崩溃时可能在内存中)
            // - 用 BTreeSet 保证有序且去重
            let mut memtables = BTreeSet::new();
            
            // 3. 逐条回放 Manifest 记录,重建 LSM 树结构
            for record in records {
                match record {
                    // 记录类型 1: MemTable 已刷盘成 SSTable
                    ManifestRecord::Flush(sst_id) => {
                        // 这里的 `sst_id` 也是模式匹配赋值
                        // 意思是：如果 `record` 是 `Flush` 类型，就把里面的那个 ID 值取出来，赋给变量 `sst_id`
                        
                        // 3.1 从"未刷盘列表"移除该 ID
                        // - remove() 返回 bool,表示是否存在
                        // - 如果不存在说明 manifest 损坏(记录了不存在的 flush)
                        let res: bool = memtables.remove(&sst_id);
                        assert!(res, "memtable not exist?");
                        
                        // 3.2 根据压缩策略决定 SST 存放位置
                        if compaction_controller.flush_to_l0() {
                            // Leveled/Simple 压缩: 刷到 L0 层
                            // - insert(0, sst_id): 插入到列表开头(最新的在前)
                            state.l0_sstables.insert(0, sst_id);
                        } else {
                            // Tiered 压缩: 创建新的 tier
                            // - (sst_id, vec![sst_id]): (tier_id, [该 tier 包含的 SST])
                            state.levels.insert(0, (sst_id, vec![sst_id]));
                        }
                        
                        // 3.3 更新下一个可用 SST ID
                        // - max(): 取较大值,确保 ID 不会重复
                        next_sst_id = next_sst_id.max(sst_id);
                    }
                    
                    // 记录类型 2: 创建了新的 MemTable
                    ManifestRecord::NewMemtable(x) => {
                        // 3.4 更新 ID 并标记为"活跃/未刷盘"
                        next_sst_id = next_sst_id.max(x);
                        memtables.insert(x);  // 加入"未刷盘列表"
                    }
                    
                    // 记录类型 3: 压缩任务完成
                    ManifestRecord::Compaction(task, output) => {
                        // 这里的 `task` 和 `output` 是模式匹配的语法
                        // 意思是：把 `record` 里的第一个字段赋值给 `task`，第二个字段赋值给 `output`
                        // 这些数据是之前运行的时候写入 MANIFEST 文件的，现在读出来直接用

                        // 注意: 恢复阶段不会重新生成任务(generate_compaction_task)
                        // manifest 已经持久化了当时的 task/output, 这里直接重放即可
                        // 3.5 应用压缩结果到状态
                        // - task: 压缩任务描述(哪些 SST 参与)
                        // - output: 新生成的 SST ID 列表
                        // - true: 表示这是恢复阶段,不需要删除物理文件
                        let (new_state, _) = compaction_controller
                            .apply_compaction_result(&state, &task, &output, true);
                        // TODO: apply remove again
                        state = new_state;
                        
                        // 3.6 更新 ID(找出 output 中最大的 ID)
                        next_sst_id =
                            next_sst_id.max(output.iter().max().copied().unwrap_or_default());
                    }
                }
            }

            // 4. 打开所有 SSTable 文件并加载到内存
            let mut sst_cnt = 0;
            
            // 4.1 遍历所有 SST ID: L0 层 + L1~Ln 层
            // - state.l0_sstables.iter(): L0 层的 SST ID 列表
            // - .chain(): 链接迭代器
            // - state.levels.iter(): 每层是 (层级ID, [SST ID列表])
            // - .flat_map(|(_, files)| files): 展平,只取出 SST ID
            for table_id in state
                .l0_sstables
                .iter()
                .chain(state.levels.iter().flat_map(|(_, files)| files))
            {
                let table_id = *table_id;  // 解引用
                
                // 4.2 打开 SST 文件
                // - SsTable::open(): 解析 SST 文件头(索引、布隆过滤器等)
                // - block_cache: 共享块缓存,减少磁盘 I/O
                // - FileObject::open(): 打开文件句柄,支持 mmap
                let sst = SsTable::open(
                    table_id,
                    Some(block_cache.clone()),
                    FileObject::open(&Self::path_of_sst_static(path, table_id))
                        .with_context(|| format!("failed to open SST: {}", table_id))?,
                )?;
                
                // 4.3 存入 sstables 映射表(HashMap<usize, Arc<SsTable>>)
                // - Arc: 支持多线程共享 SSTable 对象
                state.sstables.insert(table_id, Arc::new(sst));
                sst_cnt += 1;
            }
            println!("{} SSTs opened", sst_cnt);

            // 4.4 ID 自增,为新 MemTable 分配 ID
            next_sst_id += 1;

            // Sort SSTs on each level (only for leveled compaction)
            if let CompactionController::Leveled(_) = &compaction_controller {
                for (_id, ssts) in &mut state.levels {
                    ssts.sort_by(|x, y| {
                        state
                            .sstables
                            .get(x)
                            .unwrap()
                            .first_key()
                            .cmp(state.sstables.get(y).unwrap().first_key())
                    })
                }
            }

            // recover memtables
            if options.enable_wal {
                let mut wal_cnt = 0;
                // 从旧 WAL 恢复不可变 memtable,若文件为空则跳过
                for id in memtables.iter() {
                    let memtable =
                        MemTable::recover_from_wal(*id, Self::path_of_wal_static(path, *id))?;
                    if !memtable.is_empty() {
                        state.imm_memtables.insert(0, Arc::new(memtable));
                        wal_cnt += 1;
                    }
                }
                println!("{} WALs recovered", wal_cnt);
                state.memtable = Arc::new(MemTable::create_with_wal(
                    next_sst_id,
                    Self::path_of_wal_static(path, next_sst_id),
                )?);
            } else {
                // 无 WAL 模式: 直接创建空的活跃 memtable
                state.memtable = Arc::new(MemTable::create(next_sst_id));
            }
            m.add_record_when_init(ManifestRecord::NewMemtable(state.memtable.id()))?;
            next_sst_id += 1;
            manifest = m;
        };

        // 将恢复后的状态封装进 LsmStorageInner,并初始化后续所需的线程安全结构
        let storage: LsmStorageInner = Self {
            state: Arc::new(RwLock::new(Arc::new(state))),
            state_lock: Mutex::new(()),
            path: path.to_path_buf(),
            block_cache,
            next_sst_id: AtomicUsize::new(next_sst_id),
            compaction_controller,
            manifest: Some(manifest),
            options: options.into(),
            mvcc: None,
            compaction_filters: Arc::new(Mutex::new(Vec::new())),
        };
        storage.sync_dir()?;

        Ok(storage)
    }

    pub fn sync(&self) -> Result<()> {
        self.state.read().memtable.sync_wal()
    }

    pub fn add_compaction_filter(&self, compaction_filter: CompactionFilter) {
        let mut compaction_filters = self.compaction_filters.lock();
        compaction_filters.push(compaction_filter);
    }

    /// Get a key from the storage. In day 7, this can be further optimized by using a bloom filter.
    /// 获取键对应的值 (Get)
    ///
    /// # 读取路径 (Read Path)
    /// LSM Tree 的读取顺序非常关键，必须严格遵循 **"从新到旧"** 的顺序：
    /// 1. **活跃 MemTable** (内存，最新)
    /// 2. **不可变 MemTables** (内存，准备刷盘，次新)
    /// 3. **L0 SSTables** (磁盘，刚刷下去，可能有重叠)
    /// 4. **L1...Ln SSTables** (磁盘，已压缩，更旧)
    ///
    /// 一旦在任何一层找到 Key，就立即返回，因为那肯定是最新的版本。
    pub fn get(&self, key: &[u8]) -> Result<Option<Bytes>> {
        // 1. 获取快照 (Snapshot)
        // 我们只需要短时间持有读锁来克隆 Arc 指针。
        // 这样可以避免长时间阻塞写操作。
        let snapshot = {
            let guard = self.state.read();
            Arc::clone(&guard)
        }; // 锁在这里释放

        // 2. 查询活跃 MemTable (Active MemTable)
        // 这是当前正在写入的表，数据最新。
        if let Some(value) = snapshot.memtable.get(key) {
            if value.is_empty() {
                // 发现"墓碑" (Tombstone)，说明这个 key 被删除了。
                // 必须立刻返回 None，不能继续往下找旧数据。
                return Ok(None);
            }
            return Ok(Some(value));
        }

        // 3. 查询不可变 MemTables (Immutable MemTables)
        // 这些是已经冻结准备刷盘的表。
        // 注意：snapshot.imm_memtables 是按时间倒序排列的 (最新的在前面)，
        // 所以直接遍历就是正确的顺序。
        for memtable in snapshot.imm_memtables.iter() {
            if let Some(value) = memtable.get(key) {
                if value.is_empty() {
                    // 同样，发现墓碑就停止
                    return Ok(None);
                }
                return Ok(Some(value));
            }
        }

        // 4. 准备查询磁盘上的 SSTables
        // 从这里开始涉及磁盘 I/O，比较慢。
        
        // 定义一个辅助闭包：判断是否需要读取某个 SST
        // `|key: &[u8], table: &SsTable|` 是闭包的参数列表。
        // 这里的 `table` 是**参数名定义**，不是赋值。它的值会在后面调用时传入。
        //
        // [读优化核心]
        // 这里使用了两层过滤来避免不必要的磁盘 I/O：
        // 1. **Range Filter**: 检查 Key 是否在 SST 的 [min, max] 范围内。
        // 2. **Bloom Filter**: 检查 Key 是否在 Bloom Filter 中 (概率性过滤)。
        let keep_table = |key: &[u8], table: &SsTable| {
            // 检查 Key 是否在 SST 的 [min_key, max_key] 范围内
            if key_within(
                key,
                table.first_key().as_key_slice(),
                table.last_key().as_key_slice(),
            ) {
                // 如果有布隆过滤器，进一步检查
                if let Some(bloom) = &table.bloom {
                    if bloom.may_contain(farmhash::fingerprint32(key)) {
                        return true; // 可能存在
                    }
                } else {
                    return true; // 没有布隆过滤器，只能认为可能存在
                }
            }
            false // 肯定不存在，跳过
        };

        // 5. 查询 L0 SSTables
        // L0 层的特点是：文件之间 Key Range 可能重叠 (因为是直接从 MemTable 刷下来的)。
        // 所以我们需要把所有可能包含该 Key 的 L0 SST 都找出来，创建一个合并迭代器。
        let mut l0_iters: Vec<Box<SsTableIterator>> = Vec::with_capacity(snapshot.l0_sstables.len());
        // 遍历 L0 层的每个 SST ID
        // 修正命名：这里遍历出来的是 ID，所以叫 table_id 更合适
        for table_id in snapshot.l0_sstables.iter() {
            // 1. snapshot.sstables[table_id]: 用 ID 去 HashMap 里查找到对应的 SST 对象 (Arc<SsTable>)
            // 2. .clone(): 克隆 Arc 指针 (增加引用计数)
            let table: Arc<SsTable> = snapshot.sstables[table_id].clone();
            
            if keep_table(key, &table) {
                // 核心动作：创建迭代器并"跳"到目标 Key
                // 1. SsTableIterator::create: 为这个 SST 文件创建一个读取游标
                // 2. seek_to_key: 利用 SST 内部的索引(Block Index)快速定位，
                //    直接跳到可能包含该 Key 的数据块，而不是从头扫描。
                // 3. push: 将这个游标加入候选列表，稍后由 MergeIterator 统一调度。
                l0_iters.push(Box::new(SsTableIterator::create_and_seek_to_key(
                    table,
                    KeySlice::from_slice(key),
                )?));
            }
        }
        // 核心逻辑：合并 (Merge)
        // L0 层的 SSTable 之间是允许 Key 重叠的。同一个 Key 可能出现在 sst_1 (旧) 和 sst_2 (新) 中。
        // MergeIterator 内部维护了一个二叉堆 (Binary Heap)，它能实时对比所有迭代器的当前 Key，
        // 并总是输出 1. Key 最小 2. Key 相同时版本最新 (SST ID 最大) 的那个数据。
        // 这就是 LSM "读路径" 解决数据版本冲突的核心机制。
        let l0_iter = MergeIterator::create(l0_iters);

        // 6. 查询 L1...Ln SSTables
        // 其他层级通常是经过压缩的。
        let mut level_iters = Vec::with_capacity(snapshot.levels.len());
        for (_, level_sst_ids) in &snapshot.levels {
            let mut level_ssts = Vec::with_capacity(level_sst_ids.len());
            for table in level_sst_ids {
                let table = snapshot.sstables[table].clone();
                if keep_table(key, &table) {
                    level_ssts.push(table);
                }
            }
            // SstConcatIterator 用于处理不重叠的 SST 序列 (Sorted Run)
            let level_iter: SstConcatIterator =
                SstConcatIterator::create_and_seek_to_key(level_ssts, KeySlice::from_slice(key))?;
            level_iters.push(Box::new(level_iter));
        }

        // 7. 合并所有结果 (The Grand Merge)
        // 我们现在有两类迭代器：
        // 1. l0_iter: 合并了所有 L0 SST 的结果 (可能包含 Key 的最新磁盘版本)
        // 2. level_iters: 合并了 L1+ 所有层的结果 (数据较旧)
        //
        // TwoMergeIterator 再次执行合并操作。如果 L0 和 L1+ 都有同一个 Key，
        // 它会优先选择 L0 的版本 (因为 L0 的数据更新)。
        //
        // 最终构造出的 `iter` 提供了一个全局有序、版本正确的视图。
        // 当我们调用 `iter.next()` 时，就像在读取一个普通的排序数组一样简单，
        // 底层的复杂性(多文件、多版本、重叠)全被 MergeIterator 屏蔽了。
        //
        // [MVCC 关键点]: 这里是磁盘数据版本仲裁的"总决赛"。
        // TwoMergeIterator 确保了如果 L0 有新版本(或墓碑)，它会"遮挡"(Shadow)住 L1+ 的旧版本。
        // 结合前面的 MemTable 查询，这就构成了完整的"从新到旧"读取链路。
        let iter: TwoMergeIterator<MergeIterator<SsTableIterator>, MergeIterator<SstConcatIterator>> = TwoMergeIterator::create(l0_iter, MergeIterator::create(level_iters))?;

        // 8. 检查最终结果
        if iter.is_valid() && iter.key().raw_ref() == key && !iter.value().is_empty() {
            return Ok(Some(Bytes::copy_from_slice(iter.value())));
        }
        Ok(None)
    }

    pub fn write_batch<T: AsRef<[u8]>>(&self, batch: &[WriteBatchRecord<T>]) -> Result<()> {
        for record in batch {
            match record {
                WriteBatchRecord::Del(key) => {
                    let key = key.as_ref();
                    assert!(!key.is_empty(), "key cannot be empty");
                    let size;
                    {
                        // 1. 获取读锁 (注意: 这里只用读锁,因为 MemTable 内部是并发安全的 SkipMap)
                        let guard = self.state.read();
                        // 2. 写入 MemTable (删除操作本质是写入一个空值作为墓碑)
                        guard.memtable.put(key, b"")?;
                        // 3. 获取写入后的近似大小
                        size = guard.memtable.approximate_size();
                    } // <--- 关键点：这里大括号结束，`guard` 离开作用域，读锁被自动释放！
                    
                    // 为什么必须释放锁？
                    // 因为 `try_freeze` 可能会调用 `force_freeze_memtable`，后者需要获取 `state.write()` 写锁。
                    // 如果我们手里拿着读锁不放，又去申请写锁，就会导致死锁 (Deadlock)！
                    // (自己等自己释放读锁，永远等不到)
                    
                    // 4. 检查是否需要冻结 MemTable
                    self.try_freeze(size)?;
                }
                WriteBatchRecord::Put(key, value) => {
                    let key = key.as_ref();
                    let value = value.as_ref();
                    assert!(!key.is_empty(), "key cannot be empty");
                    assert!(!value.is_empty(), "value cannot be empty");
                    let size;
                    {
                        // 1. 获取读锁
                        let guard = self.state.read();
                        // 2. 写入 MemTable
                        guard.memtable.put(key, value)?;
                        // 3. 获取大小
                        size = guard.memtable.approximate_size();
                    }
                    // 4. 尝试冻结
                    self.try_freeze(size)?;
                }
            }
        }
        Ok(())
    }

    /// Put a key-value pair into the storage by writing into the current memtable.
    pub fn put(&self, key: &[u8], value: &[u8]) -> Result<()> {
        self.write_batch(&[WriteBatchRecord::Put(key, value)])
    }

    /// Remove a key from the storage by writing an empty value.
    pub fn delete(&self, key: &[u8]) -> Result<()> {
        self.write_batch(&[WriteBatchRecord::Del(key)])
    }

    fn try_freeze(&self, estimated_size: usize) -> Result<()> {
        // 1. 初步检查: 如果估计大小超过阈值
        if estimated_size >= self.options.target_sst_size {
            // 2. 获取状态锁 (Mutex), 保证只有一个线程能执行冻结操作
            let state_lock = self.state_lock.lock();
            let guard = self.state.read();
            // 3. Double Check: 再次检查大小,防止在获取锁的过程中已经被其他线程冻结过了
            if guard.memtable.approximate_size() >= self.options.target_sst_size {
                // 必须手动释放读锁！
                // 因为 force_freeze_memtable 内部会请求写锁 (self.state.write())。
                // 如果这里不 drop，当前线程拿着读锁去请求写锁，就会死锁。
                drop(guard);
                // 4. 执行强制冻结
                self.force_freeze_memtable(&state_lock)?;
            }
        }
        Ok(())
    }

    /// 构造 SSTable 文件的完整路径 (静态方法)
    /// 
    /// 格式: `<path>/00001.sst`, `<path>/00002.sst` 等
    /// {:05} 表示用 0 填充到 5 位数字,方便按文件名排序
    pub(crate) fn path_of_sst_static(path: impl AsRef<Path>, id: usize) -> PathBuf {
        path.as_ref().join(format!("{:05}.sst", id))
    }

    /// 构造 SSTable 文件的完整路径 (实例方法)
    pub(crate) fn path_of_sst(&self, id: usize) -> PathBuf {
        Self::path_of_sst_static(&self.path, id)
    }

    /// 构造 WAL 文件的完整路径 (静态方法)
    /// 
    /// 格式: `<path>/00001.wal`, `<path>/00002.wal` 等
    /// {:05} 表示用 0 填充到 5 位数字,例如 id=1 -> "00001", id=123 -> "00123"
    pub(crate) fn path_of_wal_static(path: impl AsRef<Path>, id: usize) -> PathBuf {
        // 强的一批
        path.as_ref().join(format!("{:05}.wal", id))
    }

    pub(crate) fn path_of_wal(&self, id: usize) -> PathBuf {
        Self::path_of_wal_static(&self.path, id)
    }

    pub(super) fn sync_dir(&self) -> Result<()> {
        File::open(&self.path)?.sync_all()?;
        Ok(())
    }

    fn freeze_memtable_with_memtable(&self, memtable: Arc<MemTable>) -> Result<()> {
        let mut guard = self.state.write();
        // Swap the current memtable with a new one.
        let mut snapshot = guard.as_ref().clone();
        let old_memtable = std::mem::replace(&mut snapshot.memtable, memtable);
        // Add the memtable to the immutable memtables.
        // [关键点] 为什么这里没有变成 SsTable？
        // 这里的操作仅仅是"冻结" (Freeze)。
        // 1. 将当前活跃的 MemTable 移入 imm_memtables 列表 (变成只读)。
        // 2. 此时数据仍然在内存中 (SkipMap)。
        // 3. 真正的刷盘 (Flush) 变成 SsTable 是由后台线程或 force_flush_next_imm_memtable 异步执行的。
        // 这样做的好处是写操作 (put) 不需要等待慢速的磁盘 I/O，只需要内存操作即可完成，极大地提高了写入吞吐量。
        snapshot.imm_memtables.insert(0, old_memtable.clone());
        // Update the snapshot.
        *guard = Arc::new(snapshot);

        drop(guard);
        old_memtable.sync_wal()?;

        Ok(())
    }

    /// Force freeze the current memtable to an immutable memtable
    pub fn force_freeze_memtable(&self, state_lock_observer: &MutexGuard<'_, ()>) -> Result<()> {
        // 1. 分配新 ID
        // 这个 ID 将用于新的 MemTable，以及它对应的 WAL 文件。
        // 将来这个 MemTable 刷盘变成 SSTable 时，也会继续使用这个 ID。
        let memtable_id = self.next_sst_id();
        
        // 2. 创建新的 MemTable
        // 如果开启了 WAL，需要同时在磁盘上创建对应的 .wal 文件。
        let memtable = if self.options.enable_wal {
            Arc::new(MemTable::create_with_wal(
                memtable_id,
                self.path_of_wal(memtable_id),
            )?)
        } else {
            Arc::new(MemTable::create(memtable_id))
        };

        // 3. 执行"交接棒" (Swap)
        // 调用辅助函数，将全局状态里的 `memtable` 替换为刚才创建的这个新的。
        // 旧的 `memtable` 会被移入 `imm_memtables` 列表，变成只读状态。
        self.freeze_memtable_with_memtable(memtable)?;

        // 4. 记录 Manifest (元数据持久化)
        // 在 Manifest 文件中记一笔："ID 为 memtable_id 的新 MemTable 诞生了"。
        // 这样崩溃恢复时，系统才知道要去加载对应的 WAL 文件。
        self.manifest.as_ref().unwrap().add_record(
            state_lock_observer,
            ManifestRecord::NewMemtable(memtable_id),
        )?;
        
        // 5. 同步目录元数据
        // 在 Linux/Unix 文件系统中，创建新文件(WAL)后，必须 fsync 父目录，
        // 才能保证"文件存在"这个事实被持久化。
        self.sync_dir()?;

        Ok(())
    }

    /// Force flush the earliest-created immutable memtable to disk
    pub fn force_flush_next_imm_memtable(&self) -> Result<()> {
        // 1. 获取全局互斥锁
        // 保证同一时刻只有一个线程在执行 flush 操作，避免并发冲突。
        let state_lock = self.state_lock.lock();

        let flush_memtable;

        {
            // 2. 挑选要刷盘的 MemTable
            // 我们总是从最旧的那个开始刷 (FIFO)，这样才能保证 L0 层 SSTable 的时序性。
            // imm_memtables 是按 [新, ..., 旧] 排列的，所以取 last() 就是最旧的。
            let guard = self.state.read();
            flush_memtable = guard
                .imm_memtables
                .last()
                .expect("no imm memtables!")
                .clone();
        }

        // 3. 构建 SSTable (核心 I/O 步骤)
        // 这里会遍历 MemTable 中的所有数据 (SkipMap 是有序的)，
        // 逐条写入 SsTableBuilder，最终生成磁盘文件。
        // 这个过程比较耗时，但因为我们只持有 state_lock (互斥锁) 而没有持有 state.read/write 锁，
        // 所以不会阻塞其他的读写请求 (get/put)！
        let mut builder = SsTableBuilder::new(self.options.block_size);
        
        // [关键解释] 这一步是将"内存数据"搬运到"构建器"中
        // 1. flush_memtable 内部是一个 SkipMap (跳表)，数据在内存中是有序的。
        // 2. flush() 方法会创建一个迭代器，从头到尾遍历这个跳表。
        // 3. 对于跳表中的每一个 (Key, Value)，它调用 builder.add(key, value)。
        // 4. SsTableBuilder 接收到数据后，会按 Block (默认 4KB) 进行切分和编码。
        // 注意：这一步还没有生成最终的 .sst 文件，只是把数据喂给了 Builder。
        flush_memtable.flush(&mut builder)?;
        
        let sst_id = flush_memtable.id();
        let sst = Arc::new(builder.build(
            sst_id,
            Some(self.block_cache.clone()),
            self.path_of_sst(sst_id),
        )?);

        // Add the flushed L0 table to the list.
        {
            // 4. 更新全局状态
            // 这一步需要获取写锁，但因为只是简单的列表操作，速度极快。
            let mut guard = self.state.write();
            let mut snapshot = guard.as_ref().clone();
            // Remove the memtable from the immutable memtables.
            let mem = snapshot.imm_memtables.pop().unwrap();
            assert_eq!(mem.id(), sst_id);
            // Add L0 table
            // [L0 的特性]
            // 1. L0 SSTable 就是直接由 MemTable 刷盘生成的。
            // 2. 因为 MemTable 是按时间顺序生成的，所以 L0 层的不同 SSTable 之间，Key Range 是会重叠的！
            //    例如：SST_1 包含 keys [a, z], SST_2 后来生成，也可能包含 [a, z]。
            // 3. 这就是为什么读取 L0 时需要用 MergeIterator 把所有 L0 SSTable 合并起来看。
            if self.compaction_controller.flush_to_l0() {
                // In leveled compaction or no compaction, simply flush to L0
                snapshot.l0_sstables.insert(0, sst_id);
            } else {
                // In tiered compaction, create a new tier
                snapshot.levels.insert(0, (sst_id, vec![sst_id]));
            }
            println!("flushed {}.sst with size={}", sst_id, sst.table_size());
            snapshot.sstables.insert(sst_id, sst);
            // Update the snapshot.
            *guard = Arc::new(snapshot);
        }

        // 5. 清理 WAL
        // 数据已经安全落盘变成 SSTable 了，对应的 WAL 文件就可以删除了。
        if self.options.enable_wal {
            std::fs::remove_file(self.path_of_wal(sst_id))?;
        }

        // 6. 记录 Manifest
        // 持久化"Flush 完成"这个事件，崩溃恢复时看到这条记录，就知道不用再恢复这个 ID 的 WAL 了。
        self.manifest
            .as_ref()
            .unwrap()
            .add_record(&state_lock, ManifestRecord::Flush(sst_id))?;

        self.sync_dir()?;

        Ok(())
    }

    pub fn new_txn(&self) -> Result<()> {
        // no-op
        Ok(())
    }

    /// Create an iterator over a range of keys.
    pub fn scan(
        &self,
        lower: Bound<&[u8]>,
        upper: Bound<&[u8]>,
    ) -> Result<FusedIterator<LsmIterator>> {
        let snapshot = {
            let guard = self.state.read();
            Arc::clone(&guard)
        }; // drop global lock here

        let mut memtable_iters = Vec::with_capacity(snapshot.imm_memtables.len() + 1);
        memtable_iters.push(Box::new(snapshot.memtable.scan(lower, upper)));
        for memtable in snapshot.imm_memtables.iter() {
            memtable_iters.push(Box::new(memtable.scan(lower, upper)));
        }
        let memtable_iter = MergeIterator::create(memtable_iters);

        let mut table_iters = Vec::with_capacity(snapshot.l0_sstables.len());
        for table_id in snapshot.l0_sstables.iter() {
            let table = snapshot.sstables[table_id].clone();
            if range_overlap(
                lower,
                upper,
                table.first_key().as_key_slice(),
                table.last_key().as_key_slice(),
            ) {
                let iter = match lower {
                    Bound::Included(key) => {
                        SsTableIterator::create_and_seek_to_key(table, KeySlice::from_slice(key))?
                    }
                    Bound::Excluded(key) => {
                        let mut iter = SsTableIterator::create_and_seek_to_key(
                            table,
                            KeySlice::from_slice(key),
                        )?;
                        if iter.is_valid() && iter.key().raw_ref() == key {
                            iter.next()?;
                        }
                        iter
                    }
                    Bound::Unbounded => SsTableIterator::create_and_seek_to_first(table)?,
                };

                table_iters.push(Box::new(iter));
            }
        }

        let l0_iter = MergeIterator::create(table_iters);
        let mut level_iters = Vec::with_capacity(snapshot.levels.len());
        for (_, level_sst_ids) in &snapshot.levels {
            let mut level_ssts = Vec::with_capacity(level_sst_ids.len());
            for table in level_sst_ids {
                let table = snapshot.sstables[table].clone();
                if range_overlap(
                    lower,
                    upper,
                    table.first_key().as_key_slice(),
                    table.last_key().as_key_slice(),
                ) {
                    level_ssts.push(table);
                }
            }

            let level_iter = match lower {
                Bound::Included(key) => SstConcatIterator::create_and_seek_to_key(
                    level_ssts,
                    KeySlice::from_slice(key),
                )?,
                Bound::Excluded(key) => {
                    let mut iter = SstConcatIterator::create_and_seek_to_key(
                        level_ssts,
                        KeySlice::from_slice(key),
                    )?;
                    if iter.is_valid() && iter.key().raw_ref() == key {
                        iter.next()?;
                    }
                    iter
                }
                Bound::Unbounded => SstConcatIterator::create_and_seek_to_first(level_ssts)?,
            };
            level_iters.push(Box::new(level_iter));
        }

        let iter = TwoMergeIterator::create(memtable_iter, l0_iter)?;
        let iter = TwoMergeIterator::create(iter, MergeIterator::create(level_iters))?;

        Ok(FusedIterator::new(LsmIterator::new(
            iter,
            map_bound(upper),
        )?))
    }
}
