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

use std::cmp::{self};
use std::collections::BinaryHeap;
use std::collections::binary_heap::PeekMut;

use anyhow::Result;

use crate::key::KeySlice;

use super::StorageIterator;

struct HeapWrapper<I: StorageIterator>(pub usize, pub Box<I>);

impl<I: StorageIterator> PartialEq for HeapWrapper<I> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == cmp::Ordering::Equal
    }
}

impl<I: StorageIterator> Eq for HeapWrapper<I> {}

impl<I: StorageIterator> PartialOrd for HeapWrapper<I> {
    fn partial_cmp(&self, other: &Self) -> Option<cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<I: StorageIterator> Ord for HeapWrapper<I> {
    fn cmp(&self, other: &Self) -> cmp::Ordering {
        self.1
            .key()
            .cmp(&other.1.key())
            .then(self.0.cmp(&other.0))
            .reverse()
    }
}

/// Merge multiple iterators of the same type. If the same key occurs multiple times in some
/// iterators, prefer the one with smaller index.
pub struct MergeIterator<I: StorageIterator> {
    iters: BinaryHeap<HeapWrapper<I>>,
    current: Option<HeapWrapper<I>>,
}

impl<I: StorageIterator> MergeIterator<I> {
    pub fn create(iters: Vec<Box<I>>) -> Self {
        if iters.is_empty() {
            return Self {
                iters: BinaryHeap::new(),
                current: None,
            };
        }

        let mut heap = BinaryHeap::new();

        if iters.iter().all(|x| !x.is_valid()) {
            // All invalid, select the last one as the current.
            let mut iters = iters;
            return Self {
                iters: heap,
                current: Some(HeapWrapper(0, iters.pop().unwrap())),
            };
        }

        // 初始化堆 (Build Heap)：
        // 遍历所有传入的迭代器，只把"有效"的 (is_valid() 为 true) 放入堆中。
        // HeapWrapper(idx, iter) 包装了两个关键信息：
        // 1. idx: 迭代器在列表中的下标。在 LSM 中，下标越小通常代表数据越"新" (例如 l0_sstables[0] 是最新的)。
        // 2. iter: 迭代器本身。
        for (idx, iter) in iters.into_iter().enumerate() {
            if iter.is_valid() {
                heap.push(HeapWrapper(idx, iter));
            }
        }

        // 选出当前的领跑者 (Pick the Winner)：
        // 从堆中弹出"最小"的那个作为当前的 `current`。
        //
        // 这里有一个巧妙的机制：Rust 的 BinaryHeap 是最大堆 (Max Heap)。
        // 但是我们在 HeapWrapper 的 Ord 实现里调用了 `reverse()`。
        // 所以这里 pop() 出来的实际上是：
        // 1. Key 最小的那个 (按字典序排序)。
        // 2. 如果 Key 相同，idx 最小的那个 (也就是版本最新的)。
        //
        // 这样 `current` 就永远指向了所有迭代器中 Key 最小且版本最新的那个数据。
        let current = heap.pop().unwrap();
        Self {
            iters: heap,
            current: Some(current),
        }
    }
}

impl<I: 'static + for<'a> StorageIterator<KeyType<'a> = KeySlice<'a>>> StorageIterator
    for MergeIterator<I>
{
    type KeyType<'a> = KeySlice<'a>;

    fn key(&self) -> KeySlice {
        self.current.as_ref().unwrap().1.key()
    }

    fn value(&self) -> &[u8] {
        self.current.as_ref().unwrap().1.value()
    }

    fn is_valid(&self) -> bool {
        self.current
            .as_ref()
            .map(|x| x.1.is_valid())
            .unwrap_or(false)
    }

    fn next(&mut self) -> Result<()> {
        // current 指向的是当前最小 Key 的那个迭代器
        let current = self.current.as_mut().unwrap();
        
        // 1. 处理"被覆盖"的旧版本数据 (Shadowing)
        // 检查堆顶 (Heap Top) 的迭代器，看它的 Key 是否和 current 的 Key 相同。
        // 如果相同，说明堆顶的是该 Key 的"旧版本" (因为 current 的 idx 更小，代表更新)。
        // 我们需要把这些旧版本统统跳过 (pop 出来并 next)。
        while let Some(mut inner_iter) = self.iters.peek_mut() {
            debug_assert!(
                inner_iter.1.key() >= current.1.key(),
                "heap invariant violated"
            );
            if inner_iter.1.key() == current.1.key() {
                // 发现相同 Key 的旧版本！
                
                // 让旧版本迭代器前进一步 (跳过当前这个旧 Key)
                if let e @ Err(_) = inner_iter.1.next() {
                    PeekMut::pop(inner_iter);
                    return e;
                }

                // 如果旧版本迭代器走完了 (invalid)，就把它从堆里移除
                if !inner_iter.1.is_valid() {
                    PeekMut::pop(inner_iter);
                }
            } else {
                // 堆顶 Key 比 current 大，说明没有更多重复 Key 了，退出循环
                break;
            }
        }

        // 2. 推进当前领跑者 (current)
        // 既然 current 的 Key 已经对外输出过了 (或者被上层消费了)，现在它需要走向下一个 Key。
        current.1.next()?;

        // 3. 维护堆的性质 (Re-balance)
        // 此时 current 刚刚向前走了一步，它的 Key 变了（变大了）。
        // 我们需要判断它是否还能继续当"领跑者"（即是否仍然拥有所有迭代器中最小的 Key）。

        // 情况 A: current 走完了 (invalid)
        if !current.1.is_valid() {
            // 如果堆里还有其他迭代器，就弹出一个新的作为 current
            if let Some(iter) = self.iters.pop() {
                *current = iter;
            }
            // 如果堆也空了，current 保持 invalid，整个 MergeIterator 也就结束了
            return Ok(());
        }

        // 情况 B: current 还有数据，但可能不再是最小的了
        // 我们看一眼堆顶 (peek)，堆顶是目前堆里 Key 最小的那个迭代器。
        if let Some(mut inner_iter) = self.iters.peek_mut() {
            // 注意：HeapWrapper 的比较逻辑是反的 (Reverse)。
            // *current < *inner_iter 意味着 current 的优先级比堆顶低。
            // 翻译过来就是：current.key > inner_iter.key。
            //
            // 举例：
            // current 刚读完 'A'，next() 到了 'C'。
            // 堆顶 inner_iter 停在 'B'。
            // 此时 'C' > 'B'，所以 current 应该把位置让给 inner_iter。
            if *current < *inner_iter {
                // 交换它们！
                // 1. 堆顶的 inner_iter ('B') 被拿出来变成新的 current。
                // 2. 原来的 current ('C') 被放进堆顶。
                // 3. peek_mut 结束时，堆会自动调整 (Sift Down)，把 'C' 放到正确的位置。
                std::mem::swap(&mut *inner_iter, current);
            }
        }

        Ok(())
    }

    fn num_active_iterators(&self) -> usize {
        self.iters
            .iter()
            .map(|x| x.1.num_active_iterators())
            .sum::<usize>()
            + self
                .current
                .as_ref()
                .map(|x| x.1.num_active_iterators())
                .unwrap_or(0)
    }
}
