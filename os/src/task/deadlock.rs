//! 死锁检测器：基于银行家算法的死锁避免/检测
//!
//! 维护三张表（资源用统一编号空间，互斥锁编号偏移 [`MUTEX_BASE`] 与信号量错开）：
//!
//! - `total[res]`      ：资源 `res` 的总数量（信号量为初始计数，互斥锁恒为 1）
//! - `alloc[tid][res]` ：线程 `tid` 当前持有的资源数（Allocation 矩阵）
//! - `need[tid][res]`  ：线程 `tid` 当前阻塞等待的资源数（Need 矩阵）
//!
//! 由此可得 `available[res] = total[res] - Σ alloc[tid][res]`。
//!
//! 仅在 `enable_deadlock_detect(true)` 之后生效；未开启时除登记资源总量外均为
//! 不改变原有行为的空操作，因此不会影响基线测例。

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
type ThreadId = usize;

/// 互斥锁资源在统一编号空间中的基址，与信号量编号错开。
const MUTEX_BASE: usize = 1 << 20;

/// 将信号量编号转换为统一资源编号空间中的编号。
#[inline]
pub fn sem_resource(id: usize) -> usize {
    id
}

/// 将互斥锁编号转换为统一资源编号空间中的编号（加上偏移以避开信号量）。
#[inline]
pub fn mutex_resource(id: usize) -> usize {
    MUTEX_BASE + id
}

/// 死锁检测器
#[derive(Default)]
pub struct DeadlockDetector {
    enabled: bool,
    total: BTreeMap<usize, usize>,
    alloc: BTreeMap<ThreadId, BTreeMap<usize, usize>>,
    need: BTreeMap<ThreadId, BTreeMap<usize, usize>>,
}

impl DeadlockDetector {
    /// 创建空检测器
    pub fn new() -> Self {
        Self::default()
    }

    /// 开启/关闭死锁检测
    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
    }

    /// 检测是否已开启
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 登记信号量资源总量
    pub fn add_semaphore(&mut self, id: usize, count: usize) {
        self.total.insert(sem_resource(id), count);
    }

    /// 登记互斥锁资源总量（恒为 1）
    pub fn add_mutex(&mut self, id: usize) {
        self.total.insert(mutex_resource(id), 1);
    }

    /// 计算资源 `res` 的可用数量 = 总量 - 已分配总量
    pub(crate) fn avail(&self, res: usize) -> usize {
        let total = self.total.get(&res).copied().unwrap_or(0);
        let held: usize = self
            .alloc
            .values()
            .map(|m| m.get(&res).copied().unwrap_or(0))
            .sum();
        total.saturating_sub(held)
    }

    /// 尝试获取 `amount` 个资源 `res`，用银行家算法判定授权后是否仍安全。
    ///
    /// 返回 `true`：可以继续执行真实的 `down`/`lock`（可能立即成功，也可能阻塞）；
    /// 返回 `false`：检测到死锁，调用方应直接向用户返回 `-0xdead`，且不能真正加锁。
    pub fn try_acquire(&mut self, tid: ThreadId, res: usize, amount: usize) -> bool {
        if !self.enabled {
            return true;
        }
        if self.avail(res) >= amount {
            // 资源足够：试探性分配，再做安全性判定
            *self.alloc.entry(tid).or_default().entry(res).or_insert(0) += amount;
            if self.is_safe() {
                return true;
            }
            // 不安全：回滚试探分配
            let m = self.alloc.get_mut(&tid).unwrap();
            *m.get_mut(&res).unwrap() -= amount;
            if m[&res] == 0 {
                m.remove(&res);
            }
            if m.is_empty() {
                self.alloc.remove(&tid);
            }
            false
        } else {
            // 资源不足：线程将阻塞，先记入 Need 再判定是否形成死锁
            *self.need.entry(tid).or_default().entry(res).or_insert(0) += amount;
            if self.is_safe() {
                return true;
            }
            // 不安全：撤销等待登记，不阻塞
            let m = self.need.get_mut(&tid).unwrap();
            *m.get_mut(&res).unwrap() -= amount;
            if m[&res] == 0 {
                m.remove(&res);
            }
            if m.is_empty() {
                self.need.remove(&tid);
            }
            false
        }
    }

    /// 持有线程释放资源（对应 `up` / `unlock`）
    pub fn release(&mut self, tid: ThreadId, res: usize, amount: usize) {
        if !self.enabled {
            return;
        }
        if let Some(m) = self.alloc.get_mut(&tid) {
            if let Some(v) = m.get_mut(&res) {
                *v = v.saturating_sub(amount);
                if *v == 0 {
                    m.remove(&res);
                }
            }
            if m.is_empty() {
                self.alloc.remove(&tid);
            }
        }
    }

    /// 被唤醒的等待者实际获得资源：将其 Need 转为 Allocation，
    /// 与 `up`/`unlock` 中真实的资源转移保持一致。
    pub fn on_wake(&mut self, tid: ThreadId, res: usize, amount: usize) {
        if !self.enabled {
            return;
        }
        if let Some(m) = self.need.get_mut(&tid) {
            if let Some(v) = m.get_mut(&res) {
                *v = v.saturating_sub(amount);
                if *v == 0 {
                    m.remove(&res);
                }
            }
            if m.is_empty() {
                self.need.remove(&tid);
            }
        }
        *self.alloc.entry(tid).or_default().entry(res).or_insert(0) += amount;
    }

    /// 线程退出：清除其记账（持有资源视为归还、等待需求撤销），保持状态一致
    pub fn on_thread_exit(&mut self, tid: ThreadId) {
        self.alloc.remove(&tid);
        self.need.remove(&tid);
    }

    /// 银行家安全性判定：是否存在一个安全序列，使所有相关线程都能执行完成
    fn is_safe(&self) -> bool {
        // Work = Available
        let mut work: BTreeMap<usize, usize> = BTreeMap::new();
        for res in self.total.keys() {
            work.insert(*res, self.avail(*res));
        }
        // 只需关心持有资源或正在等待的线程
        let mut tids: Vec<ThreadId> = self.alloc.keys().copied().collect();
        for t in self.need.keys() {
            if !tids.contains(t) {
                tids.push(*t);
            }
        }
        let mut finish: BTreeMap<ThreadId, bool> = BTreeMap::new();
        for t in &tids {
            finish.insert(*t, false);
        }

        loop {
            let mut progressed = false;
            for tid in &tids {
                if *finish.get(tid).unwrap_or(&true) {
                    continue;
                }
                // 检查 need[tid] <= work 是否对所有资源成立
                let mut ok = true;
                if let Some(need_m) = self.need.get(tid) {
                    for (res, n) in need_m {
                        if *n > work.get(res).copied().unwrap_or(0) {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    finish.insert(*tid, true);
                    // 该线程完成，释放其持有的全部资源
                    if let Some(alloc_m) = self.alloc.get(tid) {
                        for (res, a) in alloc_m {
                            *work.entry(*res).or_insert(0) += *a;
                        }
                    }
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }
        finish.values().all(|f| *f)
    }
}
