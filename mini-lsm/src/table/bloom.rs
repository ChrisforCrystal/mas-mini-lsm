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

// Copyright 2021 TiKV Project Authors. Licensed under Apache-2.0.

use anyhow::{Result, bail};
use bytes::{Buf, BufMut, Bytes, BytesMut};

/// Implements a bloom filter
///
/// # 什么是布隆过滤器 (Bloom Filter)?
/// 布隆过滤器是一种**概率型**数据结构，用于快速判断一个元素**是否可能存在**于一个集合中。
///
/// # 特点
/// 1. **空间效率极高**: 只需要很少的位 (Bits) 就能存储大量数据的信息。
/// 2. **查询速度极快**: 只需要几次哈希计算和位操作。
/// 3. **存在误判 (False Positive)**:
///    - 如果它说"不存在"，那就**一定不存在** (100% 准确)。
///    - 如果它说"存在"，那**可能不存在** (有一定的误判率)。
///
/// # 在 LSM Tree 中的作用
/// 在读取 SSTable 之前，先查 Bloom Filter。
/// - 如果返回 `false` (不存在): 直接跳过这个文件，**完全避免了一次昂贵的磁盘 I/O**。
/// - 如果返回 `true` (可能存在): 再去读 Block Index 和 Data Block 进行确认。
///
/// # 实现细节
/// 本实现采用了 **Double Hashing** (双重哈希) 策略来模拟 k 个哈希函数：
/// `hash_i(x) = (hash1(x) + i * hash2(x)) % m`
/// 这样只需要计算两个哈希值，就能生成 k 个位置，性能更好。
pub struct Bloom {
    /// data of filter in bits
    pub(crate) filter: Bytes,
    /// number of hash functions
    pub(crate) k: u8,
}

pub trait BitSlice {
    fn get_bit(&self, idx: usize) -> bool;
    fn bit_len(&self) -> usize;
}

pub trait BitSliceMut {
    fn set_bit(&mut self, idx: usize, val: bool);
}

impl<T: AsRef<[u8]>> BitSlice for T {
    fn get_bit(&self, idx: usize) -> bool {
        let pos = idx / 8;
        let offset = idx % 8;
        (self.as_ref()[pos] & (1 << offset)) != 0
    }

    fn bit_len(&self) -> usize {
        self.as_ref().len() * 8
    }
}

impl<T: AsMut<[u8]>> BitSliceMut for T {
    fn set_bit(&mut self, idx: usize, val: bool) {
        let pos = idx / 8;
        let offset = idx % 8;
        if val {
            self.as_mut()[pos] |= 1 << offset;
        } else {
            self.as_mut()[pos] &= !(1 << offset);
        }
    }
}

impl Bloom {
    /// Decode a bloom filter
    pub fn decode(buf: &[u8]) -> Result<Self> {
        let checksum = (&buf[buf.len() - 4..buf.len()]).get_u32();
        if checksum != crc32fast::hash(&buf[..buf.len() - 4]) {
            bail!("checksum mismatched for bloom filters");
        }
        let filter = &buf[..buf.len() - 5];
        let k = buf[buf.len() - 5];
        Ok(Self {
            filter: filter.to_vec().into(),
            k,
        })
    }

    /// Encode a bloom filter
    pub fn encode(&self, buf: &mut Vec<u8>) {
        let offset = buf.len();
        buf.extend(&self.filter);
        buf.put_u8(self.k);
        let checksum = crc32fast::hash(&buf[offset..]);
        buf.put_u32(checksum);
    }

    /// Get bloom filter bits per key from entries count and FPR
    pub fn bloom_bits_per_key(entries: usize, false_positive_rate: f64) -> usize {
        let size =
            -1.0 * (entries as f64) * false_positive_rate.ln() / std::f64::consts::LN_2.powi(2);
        let locs = (size / (entries as f64)).ceil();
        locs as usize
    }

    /// Build bloom filter from key hashes
    ///
    /// # 构建过程
    /// 1. **计算参数**: 根据 Key 的数量和期望的误判率，计算出需要的总位数 (nbits) 和哈希函数个数 (k)。
    /// 2. **初始化**: 创建一个全 0 的位数组。
    /// 3. **映射**: 对每个 Key 的哈希值，计算出 k 个位置，把这些位置的 Bit 设为 1。
    pub fn build_from_key_hashes(keys: &[u32], bits_per_key: usize) -> Self {
        // k = ln(2) * (m/n) ≈ 0.69 * bits_per_key
        // 这是理论上的最优哈希函数个数
        let k = (bits_per_key as f64 * 0.69) as u32;
        let k = k.clamp(1, 30);
        let nbits = (keys.len() * bits_per_key).max(64);
        let nbytes = (nbits + 7) / 8;
        let nbits = nbytes * 8;
        let mut filter = BytesMut::with_capacity(nbytes);
        filter.resize(nbytes, 0);
        
        // 对每个 Key 进行处理
        for h in keys {
            let mut h = *h;
            // 使用 Double Hashing 模拟 k 个哈希函数
            // delta 相当于 hash2(x)
            let delta = h.rotate_left(15);
            for _ in 0..k {
                let bit_pos = (h as usize) % nbits;
                filter.set_bit(bit_pos, true);
                // 下一个哈希位置: h = h + delta
                h = h.wrapping_add(delta);
            }
        }
        Self {
            filter: filter.freeze(),
            k: k as u8,
        }
    }

    /// Check if a bloom filter may contain some data
    ///
    /// # 查询过程
    /// 1. 使用同样的 Double Hashing 策略，计算出 k 个位置。
    /// 2. 检查位数组中这 k 个位置是否**全为 1**。
    ///    - 只要有一个位置是 0，说明这个 Key **肯定不存在** (返回 false)。
    ///    - 如果全都是 1，说明这个 Key **可能存在** (返回 true)。
    pub fn may_contain(&self, mut h: u32) -> bool {
        if self.k > 30 {
            // potential new encoding for short bloom filters
            true
        } else {
            let nbits = self.filter.bit_len();
            let delta = h.rotate_left(15);
            for _ in 0..self.k {
                let bit_pos = h % (nbits as u32);
                // 只要有一位是 0，就直接返回 false (不存在)
                if !self.filter.get_bit(bit_pos as usize) {
                    return false;
                }
                h = h.wrapping_add(delta);
            }
            // 所有位都是 1，返回 true (可能存在)
            true
        }
    }
}
