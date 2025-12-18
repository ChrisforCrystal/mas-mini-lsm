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

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use bytes::{Buf, BufMut};
use parking_lot::{Mutex, MutexGuard};
use serde::{Deserialize, Serialize};

use crate::compact::CompactionTask;

pub struct Manifest {
    file: Arc<Mutex<File>>,
}

#[derive(Serialize, Deserialize)]
pub enum ManifestRecord {
    Flush(usize),
    NewMemtable(usize),
    Compaction(CompactionTask, Vec<usize>),
}

impl Manifest {
    /// 创建新的 Manifest 文件
    pub fn create(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self {
            file: Arc::new(Mutex::new(
                OpenOptions::new()
                    .read(true)          // 允许读取
                    .create_new(true)    // 仅当文件不存在时创建,存在则报错
                    .write(true)         // 允许写入
                    .open(path)
                    .context("failed to create manifest")?,
            )),
        })
    }

    /// 从磁盘恢复 Manifest 文件并解析所有历史记录
    /// 
    /// 用于系统重启时重建 LSM 树的状态(哪些 SST 存在、哪些 MemTable 曾经刷盘等)
    /// 
    /// 返回值: (Manifest 文件句柄, 按时间顺序排列的所有历史记录)
    /// 
    /// 读取格式: [8字节长度][JSON数据][4字节CRC校验和] 循环
    pub fn recover(path: impl AsRef<Path>) -> Result<(Self, Vec<ManifestRecord>)> {
        // 1. 打开已存在的 Manifest 文件
        // - read(true): 需要读取文件内容
        // - append(true): 后续追加新记录时不覆盖已有数据
        // - 注意: 不用 create_new(),因为文件必须已存在(否则说明是首次启动,应该调用 create())
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .open(path)
            .context("failed to recover manifest")?;
        
        // 2. 将整个文件读入内存
        // - Vec<u8>: 字节数组,存储文件的原始二进制内容
        // - read_to_end(): 从当前位置读到文件末尾
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)?;
        
        // 3. 准备解析缓冲区
        // - as_slice(): 将 Vec<u8> 转为 &[u8] 切片
        // - buf_ptr: 可移动的指针,用于逐步解析文件内容
        let mut buf_ptr = buf.as_slice();
        let mut records = Vec::new();
        
        // 4. 循环解析每一条记录,直到文件末尾
        // - has_remaining(): 检查是否还有未读数据 (来自 bytes::Buf trait)
        while buf_ptr.has_remaining() {
            // 4.1 读取 JSON 数据的长度 (大端序 u64, 8 字节)
            // - get_u64(): 自动移动 buf_ptr 指针 8 字节
            let len = buf_ptr.get_u64();
            
            // 4.2 切出 JSON 数据部分 (不包括后面的 CRC32)
            // - &buf_ptr[..len as usize]: 从当前位置取 len 字节
            // - 此时 buf_ptr 指针还在 JSON 开头,未移动
            let slice = &buf_ptr[..len as usize];
            
            // 4.3 反序列化 JSON → ManifestRecord 枚举
            // - serde_json::from_slice(): 将字节数组解析为结构体
            // - turbofish 语法 ::<ManifestRecord> 显式指定类型
            let json: ManifestRecord = serde_json::from_slice::<ManifestRecord>(slice)?;
            
            // 4.4 跳过 JSON 数据部分
            // - advance(len): 移动指针 len 字节,现在 buf_ptr 指向 CRC32
            buf_ptr.advance(len as usize);
            
            // 4.5 读取并验证 CRC32 校验和 (4 字节)
            // - get_u32(): 读取 CRC32 并自动移动指针 4 字节
            let checksum: u32 = buf_ptr.get_u32();
            
            // 4.6 重新计算 JSON 数据的 CRC32 并对比
            // - crc32fast::hash(): 快速 CRC32 算法
            // - 如果不匹配说明文件损坏或被篡改
            if checksum != crc32fast::hash(slice) {
                bail!("checksum mismatched!");
            }
            
            // 4.7 验证通过,保存记录
            records.push(json);
        }
        
        // 5. 返回 Manifest 对象和所有解析出的记录
        // - file 句柄保持打开状态,用于后续追加新记录
        // - records 按写入顺序排列,调用方可以重放这些操作重建状态
        Ok((
            Self {
                file: Arc::new(Mutex::new(file)),
            },
            records,
        ))
    }

    /// 向 Manifest 文件追加一条记录 (需持有 state_lock)
    /// 
    /// _state_lock_observer 确保调用者已持有 state_lock,保证并发安全
    pub fn add_record(
        &self,
        _state_lock_observer: &MutexGuard<()>,
        record: ManifestRecord,
    ) -> Result<()> {
        self.add_record_when_init(record)
    }

    /// 向 Manifest 文件追加一条记录的实际实现
    /// 
    /// 写入格式: [8字节长度][JSON数据][4字节CRC校验和]
    /// 
    /// 写入流程:
    /// 1. 将记录序列化为 JSON 字节数组
    /// 2. 计算 JSON 数据的 CRC32 校验和
    /// 3. 先写入 JSON 长度 (大端序 u64)
    /// 4. 再写入 JSON 数据 + CRC32 校验和
    /// 5. 强制刷盘确保持久化
    pub fn add_record_when_init(&self, record: ManifestRecord) -> Result<()> {
        let mut file = self.file.lock();  // 获取文件锁
        let mut buf = serde_json::to_vec(&record)?;  // 将记录序列化为 JSON 字节数组
        let hash = crc32fast::hash(&buf);  // 计算 CRC32 校验和
        file.write_all(&(buf.len() as u64).to_be_bytes())?;  // 写入 JSON 长度(8字节大端序)
        buf.put_u32(hash);  // 将 CRC32 追加到 buf 末尾
        file.write_all(&buf)?;  // 一次性写入 JSON 数据 + CRC32
        file.sync_all()?;  // 强制刷盘,确保数据持久化到磁盘
        Ok(())
    }
}
