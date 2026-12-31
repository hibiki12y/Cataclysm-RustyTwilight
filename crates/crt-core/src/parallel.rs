//! Zero-dependency deterministic parallel execution helpers and counter-based PRNG.
//!
//! Cold batch operations (`Catalog::load`, `BnSave` import, snapshot restore) use
//! `std::thread::scope` helpers (`par_map_indexed`, `par_try_map_indexed`,
//! `par_for_chunks_mut`). Per-turn hot loops reuse [`SessionPool`], opened once
//! for the lifetime of a session and capped to one Zen 3 CCD (`<= 8` threads) by
//! default. All reductions write into pre-allocated indexed slots and combine in
//! canonical ascending order so output, floating-point rounding, and the lowest-
//! index error are bit-identical for every thread count `T`.

use std::{
    any::Any,
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    panic::{catch_unwind, resume_unwind, AssertUnwindSafe},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Condvar, Mutex, OnceLock,
    },
    thread,
};

use crate::random::Random;

/// Hard upper bound for `CRT_THREADS` and explicit pool sizes.
pub const MAX_THREADS: usize = 64;
/// Production default cap for coarse I/O and batch mapgen (2 CCDs).
pub const DEFAULT_BATCH_CAP: usize = 16;
/// Production default cap for per-turn and per-frame hot loops (1 CCD / shared L3).
pub const DEFAULT_TURN_CAP: usize = 8;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Workload class selecting the default thread cap when `CRT_THREADS` is unset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoolKind {
    /// Coarse I/O, JSON ingestion, decompression, and batch map generation.
    Batch,
    /// Latency-sensitive per-turn simulation and per-frame view loops.
    Turn,
}

/// Resolved process-wide thread configuration (`CRT_THREADS` override + host cores).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParallelConfig {
    override_threads: Option<usize>,
    available: usize,
}

impl ParallelConfig {
    /// Parse a `CRT_THREADS` string into a clamped `1..=MAX_THREADS` override.
    /// Empty, zero, or unparseable values return `None`.
    pub fn parse_env_threads(raw: Option<&str>) -> Option<usize> {
        let value = raw?.trim().parse::<usize>().ok()?;
        if value == 0 {
            None
        } else {
            Some(value.min(MAX_THREADS))
        }
    }

    /// Process-wide configuration parsed once from `CRT_THREADS` and host parallelism.
    pub fn current() -> &'static Self {
        static CONFIG: OnceLock<ParallelConfig> = OnceLock::new();
        CONFIG.get_or_init(|| {
            let override_threads =
                Self::parse_env_threads(std::env::var("CRT_THREADS").ok().as_deref());
            let available = thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
            Self {
                override_threads,
                available,
            }
        })
    }

    /// Effective thread count for `kind`.
    ///
    /// When `CRT_THREADS` is unset, tests default to `1` so parallel test runners
    /// do not oversubscribe the machine.
    pub fn threads_for(&self, kind: PoolKind) -> usize {
        self.resolve(kind, cfg!(test))
    }

    fn resolve(&self, kind: PoolKind, in_test: bool) -> usize {
        if let Some(n) = self.override_threads {
            return n;
        }
        if in_test {
            return 1;
        }
        let cap = match kind {
            PoolKind::Batch => DEFAULT_BATCH_CAP,
            PoolKind::Turn => DEFAULT_TURN_CAP,
        };
        self.available.clamp(1, cap)
    }
}

/// Chunk dispatch order. `Reverse` exists only under `cfg(test)` to catch
/// hidden ordering dependencies even on low-core runners.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DispatchOrder {
    /// Pull chunks `0, 1, ..., K - 1`.
    #[default]
    Forward,
    /// Pull chunks `K - 1, K - 2, ..., 0` and yield on odd chunks.
    #[cfg(test)]
    Reverse,
}

impl DispatchOrder {
    fn map_chunk(self, seq: usize, total_chunks: usize) -> usize {
        match self {
            Self::Forward => {
                let _ = total_chunks;
                seq
            }
            #[cfg(test)]
            Self::Reverse => {
                let id = total_chunks - 1 - seq;
                if id % 2 == 1 {
                    thread::yield_now();
                }
                id
            }
        }
    }
}

/// Execution parameters shared by the parallel helpers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Maximum number of threads to use (`0` is treated as `1`).
    pub threads: usize,
    /// Items per work chunk (`0` is treated as `1`).
    pub grain: usize,
    /// Dispatch order (`Forward` in production).
    pub order: DispatchOrder,
}

thread_local! {
    static SCOPED_TURN_THREADS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static SCOPED_BATCH_THREADS: RefCell<Vec<Rc<usize>>> = const { RefCell::new(Vec::new()) };
}

/// Restores the calling thread's previous `PoolKind::Turn` override on drop.
pub struct TurnThreadsGuard {
    prev: Option<usize>,
}

impl Drop for TurnThreadsGuard {
    fn drop(&mut self) {
        SCOPED_TURN_THREADS.with(|cell| cell.set(self.prev));
    }
}

/// Temporarily overrides `Options::new(PoolKind::Turn).threads` on the calling
/// thread only, leaving `PoolKind::Batch`, `ParallelConfig::current()`, and
/// sibling threads unchanged.
pub fn scoped_turn_threads(threads: usize) -> TurnThreadsGuard {
    let clamped = threads.clamp(1, MAX_THREADS);
    let prev = SCOPED_TURN_THREADS.with(|cell| {
        let old = cell.get();
        cell.set(Some(clamped));
        old
    });
    TurnThreadsGuard { prev }
}

/// Each guard belongs to its creating thread. Removing it by identity also
/// handles overlapping scopes that finish in a different order.
struct BatchThreadsGuard(Rc<usize>);

impl Drop for BatchThreadsGuard {
    fn drop(&mut self) {
        SCOPED_BATCH_THREADS.with(|limits| {
            limits.borrow_mut().retain(|n| !Rc::ptr_eq(n, &self.0));
        });
    }
}

/// Override the default batch thread count here until the guard drops.
/// Use one thread to keep map generation in the room's Lua script scope
/// when restoring several regions. Turn workers and other rooms are unchanged.
#[must_use = "keep the guard while the override is needed"]
pub fn scoped_batch_threads(threads: usize) -> impl Drop {
    let limit = Rc::new(threads.clamp(1, MAX_THREADS));
    SCOPED_BATCH_THREADS.with(|limits| limits.borrow_mut().push(Rc::clone(&limit)));
    BatchThreadsGuard(limit)
}

impl Options {
    /// Build options using the resolved [`ParallelConfig`] default for `kind`.
    pub fn new(kind: PoolKind) -> Self {
        let scoped = match kind {
            PoolKind::Turn => SCOPED_TURN_THREADS.with(std::cell::Cell::get),
            PoolKind::Batch => {
                SCOPED_BATCH_THREADS.with(|limits| limits.borrow().last().map(|n| **n))
            }
        };
        Self {
            threads: scoped.unwrap_or_else(|| ParallelConfig::current().threads_for(kind)),
            grain: 1,
            order: DispatchOrder::Forward,
        }
    }

    /// Override the thread count, clamped to `1..=MAX_THREADS`.
    pub fn with_threads(mut self, threads: usize) -> Self {
        self.threads = threads.clamp(1, MAX_THREADS);
        self
    }

    /// Override the chunk size (minimum `1`).
    pub fn with_grain(mut self, grain: usize) -> Self {
        self.grain = grain.max(1);
        self
    }

    /// Override chunk dispatch order in tests.
    #[cfg(test)]
    pub fn with_order(mut self, order: DispatchOrder) -> Self {
        self.order = order;
        self
    }

    fn effective_threads(self) -> usize {
        self.threads.clamp(1, MAX_THREADS)
    }

    fn effective_grain(self) -> usize {
        self.grain.max(1)
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct AbortGuard<'a> {
    flag: &'a AtomicBool,
}

impl Drop for AbortGuard<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.flag.store(true, Ordering::Release);
        }
    }
}

fn run_chunk_loop<F>(
    total_chunks: usize,
    order: DispatchOrder,
    next: &AtomicUsize,
    aborted: &AtomicBool,
    f: &F,
) where
    F: Fn(usize) + Sync,
{
    let _guard = AbortGuard { flag: aborted };
    loop {
        if aborted.load(Ordering::Acquire) {
            break;
        }
        let seq = next.fetch_add(1, Ordering::Relaxed);
        if seq >= total_chunks {
            break;
        }
        let chunk_id = order.map_chunk(seq, total_chunks);
        f(chunk_id);
    }
}

fn run_scoped<F>(threads: usize, total_chunks: usize, order: DispatchOrder, f: F)
where
    F: Fn(usize) + Sync,
{
    if total_chunks == 0 {
        return;
    }
    let workers = threads.clamp(1, MAX_THREADS).min(total_chunks);
    if workers == 1 {
        for seq in 0..total_chunks {
            f(order.map_chunk(seq, total_chunks));
        }
        return;
    }
    let next = AtomicUsize::new(0);
    let aborted = AtomicBool::new(false);
    let next_ref = &next;
    let aborted_ref = &aborted;
    let f_ref = &f;
    thread::scope(|scope| {
        let work = move || run_chunk_loop(total_chunks, order, next_ref, aborted_ref, f_ref);
        // Dropping a handle detaches its thread. glibc's `pthread_detach`
        // reads the thread once more after that, and crashes when a thread
        // without work has already ended and freed its stack.
        let helpers: Vec<_> = (1..workers).map(|_| scope.spawn(work)).collect();
        work();
        for helper in helpers {
            if let Err(panic) = helper.join() {
                resume_unwind(panic);
            }
        }
    });
}

/// Apply `f(index, &item)` over `items` and return outputs in exact `0..items.len()` order.
///
/// Runs inline on the calling thread with zero OS threads spawned when
/// `opts.threads <= 1` or only one chunk exists.
pub fn par_map_indexed<T, R, F>(items: &[T], opts: Options, f: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(usize, &T) -> R + Sync,
{
    if items.is_empty() {
        return Vec::new();
    }
    let grain = opts.effective_grain();
    let threads = opts.effective_threads();
    let total_chunks = items.len().div_ceil(grain);
    if threads == 1 || total_chunks == 1 {
        if matches!(opts.order, DispatchOrder::Forward) {
            return items
                .iter()
                .enumerate()
                .map(|(i, item)| f(i, item))
                .collect();
        }
        let mut out: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
        for seq in 0..total_chunks {
            let chunk_id = opts.order.map_chunk(seq, total_chunks);
            let start = chunk_id * grain;
            let end = start.saturating_add(grain).min(items.len());
            for (idx, item) in items[start..end].iter().enumerate() {
                out[start + idx] = Some(f(start + idx, item));
            }
        }
        return out.into_iter().flatten().collect();
    }

    let slots: Vec<Mutex<Option<Vec<R>>>> = (0..total_chunks).map(|_| Mutex::new(None)).collect();
    run_scoped(threads, total_chunks, opts.order, |chunk_id| {
        let start = chunk_id * grain;
        let end = start.saturating_add(grain).min(items.len());
        let mut local = Vec::with_capacity(end - start);
        for (offset, item) in items[start..end].iter().enumerate() {
            local.push(f(start + offset, item));
        }
        *lock_unpoisoned(&slots[chunk_id]) = Some(local);
    });

    let mut out = Vec::with_capacity(items.len());
    for slot in slots {
        if let Some(chunk) = slot
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            out.extend(chunk);
        }
    }
    out
}

/// Apply fallible `f(index, &item)` over `items`, returning all results in order
/// or the error from the lowest logical index.
pub fn par_try_map_indexed<T, R, E, F>(items: &[T], opts: Options, f: F) -> Result<Vec<R>, E>
where
    T: Sync,
    R: Send,
    E: Send,
    F: Fn(usize, &T) -> Result<R, E> + Sync,
{
    collect_lowest_err(par_map_indexed(items, opts, f))
}

/// Evaluate `f(index)` for `0..len` and return outputs in exact `0..len` order.
pub fn par_map_range<R, F>(len: usize, opts: Options, f: F) -> Vec<R>
where
    R: Send,
    F: Fn(usize) -> R + Sync,
{
    if len == 0 {
        return Vec::new();
    }
    let grain = opts.effective_grain();
    let threads = opts.effective_threads();
    let total_chunks = len.div_ceil(grain);
    if threads == 1 || total_chunks == 1 {
        if matches!(opts.order, DispatchOrder::Forward) {
            return (0..len).map(f).collect();
        }
        let mut out: Vec<Option<R>> = (0..len).map(|_| None).collect();
        for seq in 0..total_chunks {
            let chunk_id = opts.order.map_chunk(seq, total_chunks);
            let start = chunk_id * grain;
            let end = start.saturating_add(grain).min(len);
            for (idx, slot) in out[start..end].iter_mut().enumerate() {
                *slot = Some(f(start + idx));
            }
        }
        return out.into_iter().flatten().collect();
    }

    let slots: Vec<Mutex<Option<Vec<R>>>> = (0..total_chunks).map(|_| Mutex::new(None)).collect();
    run_scoped(threads, total_chunks, opts.order, |chunk_id| {
        let start = chunk_id * grain;
        let end = start.saturating_add(grain).min(len);
        let mut local = Vec::with_capacity(end - start);
        for idx in start..end {
            local.push(f(idx));
        }
        *lock_unpoisoned(&slots[chunk_id]) = Some(local);
    });

    let mut out = Vec::with_capacity(len);
    for slot in slots {
        if let Some(chunk) = slot
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            out.extend(chunk);
        }
    }
    out
}

/// Mutate disjoint `grain`-sized slices of `data`, passing `(start_index, slice)` to `f`.
///
/// Uses one uncontended `Option::take` slot per chunk for dynamic work distribution
/// without any `unsafe` code.
pub fn par_for_chunks_mut<T, F>(data: &mut [T], opts: Options, f: F)
where
    T: Send,
    F: Fn(usize, &mut [T]) + Sync,
{
    if data.is_empty() {
        return;
    }
    let grain = opts.effective_grain();
    let threads = opts.effective_threads();
    let total_chunks = data.len().div_ceil(grain);
    if threads == 1 || total_chunks == 1 {
        if matches!(opts.order, DispatchOrder::Forward) {
            for (chunk_id, slice) in data.chunks_mut(grain).enumerate() {
                f(chunk_id * grain, slice);
            }
            return;
        }
        let mut chunks: Vec<(usize, &mut [T])> = data
            .chunks_mut(grain)
            .enumerate()
            .map(|(chunk_id, slice)| (chunk_id * grain, slice))
            .collect();
        let mut pending: Vec<Option<(usize, &mut [T])>> = chunks.drain(..).map(Some).collect();
        for seq in 0..total_chunks {
            let chunk_id = opts.order.map_chunk(seq, total_chunks);
            if let Some((start, slice)) = pending[chunk_id].take() {
                f(start, slice);
            }
        }
        return;
    }

    type ChunkSlot<'a, U> = Mutex<Option<(usize, &'a mut [U])>>;
    let queue: Vec<ChunkSlot<'_, T>> = data
        .chunks_mut(grain)
        .enumerate()
        .map(|(chunk_id, slice)| Mutex::new(Some((chunk_id * grain, slice))))
        .collect();
    run_scoped(threads, total_chunks, opts.order, |chunk_id| {
        let item = lock_unpoisoned(&queue[chunk_id]).take();
        if let Some((start, slice)) = item {
            f(start, slice);
        }
    });
}

/// Collect results in ascending index order so the lowest-index `Err` always wins.
pub fn collect_lowest_err<T, E>(results: Vec<Result<T, E>>) -> Result<Vec<T>, E> {
    results.into_iter().collect()
}

/// Merge keyed outputs in ascending slice order into a deterministic `BTreeMap`.
pub fn merge_btreemap_ordered<K: Ord, V>(parts: Vec<BTreeMap<K, V>>) -> BTreeMap<K, V> {
    let mut merged = BTreeMap::new();
    for part in parts {
        merged.extend(part);
    }
    merged
}

/// Merge sets in ascending slice order into a deterministic `BTreeSet`.
pub fn merge_btreeset_ordered<T: Ord>(parts: Vec<BTreeSet<T>>) -> BTreeSet<T> {
    let mut merged = BTreeSet::new();
    for part in parts {
        merged.extend(part);
    }
    merged
}

/// Sum `f64` values sequentially from index `0` so IEEE-754 rounding stays invariant to `T`.
pub fn sum_f64_ordered(values: &[f64]) -> f64 {
    values.iter().copied().fold(0.0, |acc, v| acc + v)
}

/// Sum `f32` values sequentially from index `0` so IEEE-754 rounding stays invariant to `T`.
pub fn sum_f32_ordered(values: &[f32]) -> f32 {
    values.iter().copied().fold(0.0, |acc, v| acc + v)
}

type TaskFn<'scope> = dyn Fn(usize) + Send + Sync + 'scope;
type PanicPayload = Box<dyn Any + Send + 'static>;

struct Epoch<'scope> {
    id: u64,
    total_chunks: usize,
    order: DispatchOrder,
    next: AtomicUsize,
    aborted: AtomicBool,
    run: Arc<TaskFn<'scope>>,
}

struct PoolState<'scope> {
    stop: bool,
    last_epoch_id: u64,
    epoch: Option<Arc<Epoch<'scope>>>,
    active_workers: usize,
    panic: Option<(usize, PanicPayload)>,
}

struct PoolShared<'scope> {
    state: Mutex<PoolState<'scope>>,
    cv_work: Condvar,
    cv_done: Condvar,
}

impl<'scope> PoolShared<'scope> {
    fn record_panic(&self, chunk_id: usize, payload: PanicPayload) {
        let mut state = lock_unpoisoned(&self.state);
        match &state.panic {
            Some((existing, _)) if *existing <= chunk_id => {}
            _ => state.panic = Some((chunk_id, payload)),
        }
    }

    fn run_epoch(&self, epoch: Arc<Epoch<'scope>>) {
        let mut first_panic: Option<(usize, PanicPayload)> = None;
        loop {
            if epoch.aborted.load(Ordering::Acquire) {
                break;
            }
            let seq = epoch.next.fetch_add(1, Ordering::Relaxed);
            if seq >= epoch.total_chunks {
                break;
            }
            let chunk_id = epoch.order.map_chunk(seq, epoch.total_chunks);
            let run = Arc::clone(&epoch.run);
            if let Err(payload) = catch_unwind(AssertUnwindSafe(move || run(chunk_id))) {
                epoch.aborted.store(true, Ordering::Release);
                first_panic = Some((chunk_id, payload));
                break;
            }
        }
        // Drop the caller's epoch handle before marking completion so `'scope` borrows
        // held inside `epoch.run` are released before `dispatch` returns.
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| drop(epoch))) {
            self.record_panic(usize::MAX, payload);
        }
        if let Some((chunk_id, payload)) = first_panic {
            self.record_panic(chunk_id, payload);
        }
    }

    fn worker_loop(&self) {
        struct WorkerDone<'a, 'scope>(&'a PoolShared<'scope>);
        impl Drop for WorkerDone<'_, '_> {
            fn drop(&mut self) {
                let mut state = lock_unpoisoned(&self.0.state);
                if thread::panicking() {
                    state.stop = true;
                }
                state.active_workers = state.active_workers.saturating_sub(1);
                if state.active_workers == 0 {
                    self.0.cv_done.notify_all();
                }
            }
        }

        let mut seen_epoch = 0_u64;
        loop {
            let epoch = {
                let mut state = lock_unpoisoned(&self.state);
                loop {
                    if state.stop {
                        return;
                    }
                    match &state.epoch {
                        Some(epoch) if epoch.id != seen_epoch => {
                            let cloned = Arc::clone(epoch);
                            break cloned;
                        }
                        _ => {
                            state = self
                                .cv_work
                                .wait(state)
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                        }
                    }
                }
            };
            seen_epoch = epoch.id;
            let _done = WorkerDone(self);
            self.run_epoch(epoch);
        }
    }
}

/// Session-scoped reusable worker pool for per-turn hot loops.
///
/// Spawn workers once around a session with [`SessionPool::with_turn_pool`] (capped
/// to [`DEFAULT_TURN_CAP`]) or [`SessionPool::with_threads`], then dispatch indexed
/// epochs with zero thread respawn overhead and zero `unsafe`.
pub struct SessionPool<'scope> {
    threads: usize,
    shared: Option<Arc<PoolShared<'scope>>>,
}

impl<'scope> SessionPool<'scope> {
    /// Open a pool sized by `ParallelConfig::current().threads_for(PoolKind::Turn)`.
    pub fn with_turn_pool<'env, R, F>(body: F) -> R
    where
        F: FnOnce(&mut SessionPool<'env>) -> R,
    {
        let threads = ParallelConfig::current().threads_for(PoolKind::Turn);
        Self::with_threads(threads, body)
    }

    /// Open a pool with an explicit thread count clamped to `1..=MAX_THREADS`.
    /// Passing `1` spawns zero background worker threads.
    pub fn with_threads<'env, R, F>(threads: usize, body: F) -> R
    where
        F: FnOnce(&mut SessionPool<'env>) -> R,
    {
        let threads = threads.clamp(1, MAX_THREADS);
        if threads == 1 {
            let mut pool = SessionPool {
                threads: 1,
                shared: None,
            };
            return body(&mut pool);
        }
        let shared = Arc::new(PoolShared {
            state: Mutex::new(PoolState {
                stop: false,
                last_epoch_id: 0,
                epoch: None,
                active_workers: 0,
                panic: None,
            }),
            cv_work: Condvar::new(),
            cv_done: Condvar::new(),
        });
        thread::scope(|scope| {
            for _ in 0..threads - 1 {
                let worker_shared = Arc::clone(&shared);
                scope.spawn(move || worker_shared.worker_loop());
            }
            let mut pool = SessionPool {
                threads,
                shared: Some(Arc::clone(&shared)),
            };
            body(&mut pool)
        })
    }

    /// Effective thread count owned by this pool.
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// Dispatch `total_chunks` indexed tasks across the reusable workers and wait for
    /// all workers to drop their references before returning.
    ///
    /// Taking `&mut self` prevents concurrent or re-entrant dispatches statically.
    /// If any task panics, the panic from the lowest failing chunk index is resumed
    /// on the calling thread after all workers finish the epoch.
    pub fn dispatch<F>(&mut self, total_chunks: usize, order: DispatchOrder, task: F)
    where
        F: Fn(usize) + Send + Sync + 'scope,
    {
        if total_chunks == 0 {
            return;
        }
        let Some(shared) = &self.shared else {
            for seq in 0..total_chunks {
                task(order.map_chunk(seq, total_chunks));
            }
            return;
        };
        if total_chunks == 1 {
            task(order.map_chunk(0, total_chunks));
            return;
        }
        let run: Arc<TaskFn<'scope>> = Arc::new(task);
        let epoch = {
            let mut state = lock_unpoisoned(&shared.state);
            state.last_epoch_id = state.last_epoch_id.wrapping_add(1).max(1);
            let epoch = Arc::new(Epoch {
                id: state.last_epoch_id,
                total_chunks,
                order,
                next: AtomicUsize::new(0),
                aborted: AtomicBool::new(false),
                run,
            });
            state.epoch = Some(Arc::clone(&epoch));
            state.active_workers = self.threads - 1;
            state.panic = None;
            shared.cv_work.notify_all();
            epoch
        };
        shared.run_epoch(epoch);
        let (leftover, panic) = {
            let mut state = lock_unpoisoned(&shared.state);
            while state.active_workers > 0 {
                state = shared
                    .cv_done
                    .wait(state)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            (state.epoch.take(), state.panic.take())
        };
        drop(leftover);
        if let Some((_, payload)) = panic {
            resume_unwind(payload);
        }
    }

    /// Map an `Arc`-shared slice into ordered results using the reusable worker threads.
    pub fn par_map_indexed<T, R, F>(
        &mut self,
        items: Arc<[T]>,
        grain: usize,
        order: DispatchOrder,
        f: F,
    ) -> Vec<R>
    where
        T: Send + Sync + 'scope,
        R: Send + 'scope,
        F: Fn(usize, &T) -> R + Send + Sync + 'scope,
    {
        if items.is_empty() {
            return Vec::new();
        }
        let grain = grain.max(1);
        let total_chunks = items.len().div_ceil(grain);
        if self.threads == 1 || total_chunks == 1 {
            if matches!(order, DispatchOrder::Forward) {
                return items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| f(i, item))
                    .collect();
            }
            let mut out: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
            for seq in 0..total_chunks {
                let chunk_id = order.map_chunk(seq, total_chunks);
                let start = chunk_id * grain;
                let end = start.saturating_add(grain).min(items.len());
                for (offset, item) in items[start..end].iter().enumerate() {
                    out[start + offset] = Some(f(start + offset, item));
                }
            }
            return out.into_iter().flatten().collect();
        }
        let slots: Arc<Vec<Mutex<Option<Vec<R>>>>> =
            Arc::new((0..total_chunks).map(|_| Mutex::new(None)).collect());
        let task_slots = Arc::clone(&slots);
        let task_items = Arc::clone(&items);
        self.dispatch(total_chunks, order, move |chunk_id| {
            let start = chunk_id * grain;
            let end = start.saturating_add(grain).min(task_items.len());
            let mut local = Vec::with_capacity(end - start);
            for (offset, item) in task_items[start..end].iter().enumerate() {
                local.push(f(start + offset, item));
            }
            *lock_unpoisoned(&task_slots[chunk_id]) = Some(local);
        });
        let mut out = Vec::with_capacity(items.len());
        match Arc::try_unwrap(slots) {
            Ok(owned) => {
                for slot in owned {
                    if let Some(chunk) = slot
                        .into_inner()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                    {
                        out.extend(chunk);
                    }
                }
            }
            Err(shared) => {
                for slot in shared.iter() {
                    if let Some(chunk) = lock_unpoisoned(slot).take() {
                        out.extend(chunk);
                    }
                }
            }
        }
        out
    }

    /// Fallible variant of [`SessionPool::par_map_indexed`] preserving lowest-index errors.
    pub fn par_try_map_indexed<T, R, E, F>(
        &mut self,
        items: Arc<[T]>,
        grain: usize,
        order: DispatchOrder,
        f: F,
    ) -> Result<Vec<R>, E>
    where
        T: Send + Sync + 'scope,
        R: Send + 'scope,
        E: Send + 'scope,
        F: Fn(usize, &T) -> Result<R, E> + Send + Sync + 'scope,
    {
        collect_lowest_err(self.par_map_indexed(items, grain, order, f))
    }
}

impl Drop for SessionPool<'_> {
    fn drop(&mut self) {
        if let Some(shared) = &self.shared {
            let mut state = lock_unpoisoned(&shared.state);
            state.stop = true;
            state.epoch = None;
            shared.cv_work.notify_all();
        }
    }
}

/// Stable 64-bit FNV-1a hash for domain tags and canonical zone identifiers.
pub const fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
        i += 1;
    }
    hash
}

/// Domain tag for parallel monster AI wave streams.
pub const DOMAIN_MON_AI: u64 = fnv1a_64(b"crt.mon_ai");
/// Domain tag for parallel offscreen zone tick streams.
pub const DOMAIN_ZONE_TICK: u64 = fnv1a_64(b"crt.zone_tick");

/// Coordinate key identifying one independent counter-based RNG stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RngKey {
    /// Root campaign or world seed.
    pub world_seed: u64,
    /// Stable FNV-1a subsystem tag (for example [`DOMAIN_MON_AI`]).
    pub domain: u64,
    /// Simulation tick (`elapsed_moves` or calendar second/minute).
    pub tick: u64,
    /// Canonical zone hash produced by [`fnv1a_64`].
    pub zone_hash: u64,
    /// Entity identifier (`spawn_index`, `npc.id`, or tile index).
    pub entity_id: u64,
}

const fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Pure `O(1)` counter-based stream for wave-gated parallel actors and zones.
///
/// Invariant to thread count `T`, scheduling order, and sibling lifecycles.
// Wired in Phase P3 (wave-gated parallel AI / offscreen zones).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const fn split_rng(key: RngKey) -> Random {
    let s0 = mix64(key.world_seed ^ key.domain);
    let s1 = mix64(s0.wrapping_add(key.tick));
    let s2 = mix64(s1 ^ key.zone_hash);
    Random(mix64(s2.wrapping_add(
        key.entity_id.wrapping_mul(0x9e37_79b9_7f4a_7c15),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_THREADS: [usize; 4] = [1, 2, 7, 32];
    const TEST_ORDERS: [DispatchOrder; 2] = [DispatchOrder::Forward, DispatchOrder::Reverse];

    /// Verify `CRT_THREADS` parsing, clamping, test defaults, and production caps.
    /// Why: oversubscribing test binaries or breaching 1-CCD/2-CCD caps hurts throughput.
    /// How: test edge strings and compare `resolve()` in test vs production mode.
    #[test]
    fn config_parses_and_caps_threads() {
        assert_eq!(ParallelConfig::parse_env_threads(None), None);
        assert_eq!(ParallelConfig::parse_env_threads(Some("")), None);
        assert_eq!(ParallelConfig::parse_env_threads(Some("0")), None);
        assert_eq!(ParallelConfig::parse_env_threads(Some("abc")), None);
        assert_eq!(ParallelConfig::parse_env_threads(Some(" 7 ")), Some(7));
        assert_eq!(ParallelConfig::parse_env_threads(Some("999")), Some(64));

        let auto = ParallelConfig {
            override_threads: None,
            available: 64,
        };
        assert_eq!(auto.resolve(PoolKind::Batch, true), 1);
        assert_eq!(auto.resolve(PoolKind::Turn, true), 1);
        assert_eq!(auto.resolve(PoolKind::Batch, false), DEFAULT_BATCH_CAP);
        assert_eq!(auto.resolve(PoolKind::Turn, false), DEFAULT_TURN_CAP);

        let forced = ParallelConfig {
            override_threads: Some(5),
            available: 64,
        };
        assert_eq!(forced.resolve(PoolKind::Batch, true), 5);
        assert_eq!(forced.resolve(PoolKind::Turn, false), 5);
    }

    /// Verify scoped indexed mapping, range mapping, and chunk mutation match
    /// across `T in [1, 2, 7, 32]` and both `Forward` and `Reverse` dispatch orders.
    /// Why: prime `T = 7`, oversubscribed `T = 32`, and reversed chunks catch off-by-one
    /// and order-dependence bugs. How: compare every output against the `T = 1` forward baseline.
    #[test]
    fn scoped_helpers_match_across_thread_counts_and_reverse_order() {
        let input: Vec<u64> = (0_u64..137).map(|i| i.wrapping_mul(17) ^ 0x5a).collect();
        let compute = |idx: usize, v: &u64| v.wrapping_mul(idx as u64 + 3) ^ (idx as u64);
        let expected: Vec<u64> = input
            .iter()
            .enumerate()
            .map(|(i, v)| compute(i, v))
            .collect();

        for threads in TEST_THREADS {
            for order in TEST_ORDERS {
                let opts = Options::new(PoolKind::Batch)
                    .with_threads(threads)
                    .with_grain(5)
                    .with_order(order);
                assert_eq!(
                    par_map_indexed(&input, opts, compute),
                    expected,
                    "par_map_indexed T={threads} order={order:?}"
                );
                assert_eq!(
                    par_map_range(input.len(), opts, |i| compute(i, &input[i])),
                    expected,
                    "par_map_range T={threads} order={order:?}"
                );
                let mut buf = input.clone();
                par_for_chunks_mut(&mut buf, opts, |start, slice| {
                    for (offset, slot) in slice.iter_mut().enumerate() {
                        *slot = compute(start + offset, slot);
                    }
                });
                assert_eq!(
                    buf, expected,
                    "par_for_chunks_mut T={threads} order={order:?}"
                );
            }
        }
    }

    /// The scoped helpers join their threads. A panic inside one of them must
    /// still reach the caller with its own message, and no other item may be
    /// lost when helpers start and end again and again without work.
    #[test]
    fn scoped_helpers_pass_on_panics_and_end_cleanly() {
        let opts = Options::new(PoolKind::Batch)
            .with_threads(MAX_THREADS)
            .with_grain(1);
        let items: Vec<u32> = (0..64).collect();
        for _ in 0..200 {
            assert_eq!(par_map_indexed(&items, opts, |_, &n| n), items);
        }
        let caught = catch_unwind(|| {
            par_map_indexed(&items, opts, |_, &n| {
                assert!(n != 40, "item forty");
                n
            })
        });
        let panic = caught.expect_err("the panic of an item");
        let text = panic.downcast_ref::<&str>().copied();
        assert_eq!(text, Some("item forty"));
    }

    /// Verify lowest-index error precedence holds under `T in [1, 2, 7, 32]` and
    /// `DispatchOrder::Reverse`.
    /// Why: arriving errors from later chunks must never mask an earlier logical error.
    /// How: fail at indices `19` and `41` in a `64`-item input and assert index `19` wins.
    #[test]
    fn try_map_reports_lowest_index_error() {
        let input: Vec<usize> = (0..64).collect();
        let run_one = |_: usize, &i: &usize| -> Result<usize, usize> {
            if i == 19 || i == 41 {
                Err(i)
            } else {
                Ok(i * 2)
            }
        };
        for threads in TEST_THREADS {
            for order in TEST_ORDERS {
                let opts = Options::new(PoolKind::Batch)
                    .with_threads(threads)
                    .with_grain(4)
                    .with_order(order);
                assert_eq!(
                    par_try_map_indexed(&input, opts, run_one),
                    Err(19),
                    "T={threads} order={order:?}"
                );
            }
        }
    }

    /// Verify ordered `BTreeMap`/`BTreeSet` merges and sequential float sums stay
    /// bit-identical across `T in [1, 2, 7, 32]` and `DispatchOrder::Reverse`.
    /// Why: IEEE-754 addition is non-associative and key overwrites depend on slot order.
    /// How: compute non-uniform float terms and overlapping keys in parallel, then fold.
    #[test]
    fn deterministic_reductions_match_bit_for_bit() {
        let terms_f64: Vec<f64> = (0..97)
            .map(|i| {
                if i % 13 == 0 {
                    1e16
                } else {
                    1.0 / (i as f64 + 3.0)
                }
            })
            .collect();
        let terms_f32: Vec<f32> = (0..97)
            .map(|i| {
                if i % 13 == 0 {
                    1e7
                } else {
                    1.0 / (i as f32 + 3.0)
                }
            })
            .collect();
        let expected_f64 = sum_f64_ordered(&terms_f64).to_bits();
        let expected_f32 = sum_f32_ordered(&terms_f32).to_bits();
        let expected_map: BTreeMap<usize, usize> = (0..97).map(|i| (i % 11, i)).collect();
        let expected_set: BTreeSet<usize> = (0..97).map(|i| i % 17).collect();

        for threads in TEST_THREADS {
            for order in TEST_ORDERS {
                let opts = Options::new(PoolKind::Batch)
                    .with_threads(threads)
                    .with_grain(7)
                    .with_order(order);
                let got_f64 = par_map_indexed(&terms_f64, opts, |_, &v| v);
                let got_f32 = par_map_indexed(&terms_f32, opts, |_, &v| v);
                let maps = par_map_range(terms_f64.len(), opts, |i| BTreeMap::from([(i % 11, i)]));
                let sets = par_map_range(terms_f64.len(), opts, |i| BTreeSet::from([i % 17]));
                assert_eq!(sum_f64_ordered(&got_f64).to_bits(), expected_f64);
                assert_eq!(sum_f32_ordered(&got_f32).to_bits(), expected_f32);
                assert_eq!(merge_btreemap_ordered(maps), expected_map);
                assert_eq!(merge_btreeset_ordered(sets), expected_set);
            }
        }
    }

    /// Verify `SessionPool` reuses workers across multiple epochs, matches `T = 1`
    /// parity for `T in [1, 2, 7, 32]` and `Reverse`, preserves lowest-index errors,
    /// and propagates panics cleanly without deadlocking.
    /// Why: per-turn loops depend on reusable workers and clean unwind on panic.
    /// How: run repeated epochs per pool handle, then test a panicking task.
    #[test]
    fn session_pool_reuses_workers_and_matches_parity() {
        let items: Arc<[usize]> = Arc::from((0..113).collect::<Vec<_>>());
        let expected: Vec<usize> = items.iter().map(|&i| i * i + 5).collect();

        for threads in TEST_THREADS {
            SessionPool::with_threads(threads, |pool| {
                assert_eq!(pool.threads(), threads);
                for order in TEST_ORDERS {
                    let got = pool.par_map_indexed(Arc::clone(&items), 6, order, |idx, &v| {
                        assert_eq!(idx, v);
                        v * v + 5
                    });
                    assert_eq!(got, expected, "T={threads} order={order:?}");
                    let err = pool.par_try_map_indexed(
                        Arc::clone(&items),
                        6,
                        order,
                        |_, &v| -> Result<usize, usize> {
                            if v == 17 || v == 83 {
                                Err(v)
                            } else {
                                Ok(v)
                            }
                        },
                    );
                    assert_eq!(err, Err(17), "T={threads} order={order:?}");
                }
            });
        }

        let caught = catch_unwind(|| {
            SessionPool::with_threads(4, |pool| {
                pool.dispatch(16, DispatchOrder::Reverse, |chunk| {
                    if chunk == 5 || chunk == 11 {
                        panic!("chunk {chunk}");
                    }
                });
            });
        });
        assert!(caught.is_err());
    }

    /// Verify `SessionPool` accepts non-`'static` stack borrows (matching `&'a Catalog`)
    /// and never deadlocks if a captured value's `Drop` panics on a worker thread.
    /// Why: higher-ranked lifetimes block borrowing `World`/`Catalog` data, and an
    /// uncaught `Epoch` drop panic would strand `cv_done` forever. How: borrow a local
    /// `String` and `Arc<[&str]>` into `with_threads`, then drop a panicking guard in `dispatch`.
    #[test]
    fn session_pool_borrows_non_static_data_and_survives_drop_panic() {
        let salt = String::from("stack-salt");
        let labels = ["alpha", "beta", "gamma", "delta", "epsilon"];
        let items: Arc<[&str]> = Arc::from(labels.as_slice());
        let hits = Mutex::new(Vec::new());
        SessionPool::with_threads(4, |pool| {
            let mapped = pool.par_map_indexed(
                Arc::clone(&items),
                2,
                DispatchOrder::Reverse,
                |idx, &label| format!("{}:{idx}:{label}", salt.as_str()),
            );
            let expected: Vec<String> = labels
                .iter()
                .enumerate()
                .map(|(idx, label)| format!("stack-salt:{idx}:{label}"))
                .collect();
            assert_eq!(mapped, expected);

            let salt_ref = salt.as_str();
            let hits_ref = &hits;
            pool.dispatch(6, DispatchOrder::Reverse, move |chunk| {
                lock_unpoisoned(hits_ref).push((chunk, salt_ref.len()));
            });
            assert_eq!(lock_unpoisoned(&hits).len(), 6);
        });

        struct PanicOnDrop;
        impl Drop for PanicOnDrop {
            fn drop(&mut self) {
                panic!("drop boom");
            }
        }
        let caught = catch_unwind(|| {
            SessionPool::with_threads(3, |pool| {
                let guard = PanicOnDrop;
                pool.dispatch(6, DispatchOrder::Forward, move |chunk| {
                    let _ = (&guard, chunk);
                });
            });
        });
        assert!(caught.is_err());
    }

    /// Verify `split_rng` is repeatable and separates domains, ticks, zones, and entities.
    /// Why: counter-based PRNG streams must stay independent of thread count and lifecycle order.
    /// How: assert identical draws for equal keys and distinct draws when any field changes.
    #[test]
    fn split_rng_is_deterministic_and_domain_separated() {
        let base = RngKey {
            world_seed: 42,
            domain: DOMAIN_MON_AI,
            tick: 120,
            zone_hash: fnv1a_64(b"valley"),
            entity_id: 7,
        };
        assert_eq!(split_rng(base).next(), split_rng(base).next());
        let first = split_rng(base).next();
        assert_ne!(
            first,
            split_rng(RngKey {
                domain: DOMAIN_ZONE_TICK,
                ..base
            })
            .next()
        );
        assert_ne!(first, split_rng(RngKey { tick: 121, ..base }).next());
        assert_ne!(
            first,
            split_rng(RngKey {
                zone_hash: fnv1a_64(b"level/0/0/1"),
                ..base
            })
            .next()
        );
        assert_ne!(
            first,
            split_rng(RngKey {
                entity_id: 8,
                ..base
            })
            .next()
        );
    }

    /// Lua map generation needs the room's thread-local scripts on every
    /// region. Check the actual worker IDs, sibling defaults and nested limits.
    #[test]
    fn scoped_batch_threads_keep_region_builds_on_the_caller() {
        let base = Options::new(PoolKind::Batch).threads;
        let _turn = scoped_turn_threads(7);
        let outer = scoped_batch_threads(MAX_THREADS + 1);
        assert_eq!(Options::new(PoolKind::Batch).threads, MAX_THREADS);
        let sibling = thread::spawn(|| Options::new(PoolKind::Batch).threads);
        assert_eq!(sibling.join().unwrap(), base);
        {
            let _room = scoped_batch_threads(1);
            let opts = Options::new(PoolKind::Batch);
            assert_eq!(opts.threads, 1);
            assert_eq!(Options::new(PoolKind::Turn).threads, 7);
            let ids = par_map_indexed(&[0; 8], opts, |_, _| thread::current().id());
            assert_eq!(ids, [thread::current().id(); 8]);
        }
        assert_eq!(Options::new(PoolKind::Batch).threads, MAX_THREADS);
        let inner = scoped_batch_threads(0);
        drop(outer);
        assert_eq!(Options::new(PoolKind::Batch).threads, 1);
        drop(inner);
        assert_eq!(Options::new(PoolKind::Batch).threads, base);
    }

    /// Verify `scoped_turn_threads` isolates `PoolKind::Turn` overrides to the
    /// calling thread, restores nested guards, leaves `PoolKind::Batch` untouched,
    /// and resets cleanly on drop.
    #[test]
    fn scoped_turn_threads_isolates_thread_and_restores_on_drop() {
        let base_turn = Options::new(PoolKind::Turn).threads;
        let base_batch = Options::new(PoolKind::Batch).threads;
        {
            let _g1 = scoped_turn_threads(1);
            assert_eq!(Options::new(PoolKind::Turn).threads, 1);
            assert_eq!(Options::new(PoolKind::Batch).threads, base_batch);
            let other = thread::spawn(|| Options::new(PoolKind::Turn).threads)
                .join()
                .unwrap();
            assert_eq!(other, base_turn);
            {
                let _g2 = scoped_turn_threads(4);
                assert_eq!(Options::new(PoolKind::Turn).threads, 4);
            }
            assert_eq!(Options::new(PoolKind::Turn).threads, 1);
        }
        assert_eq!(Options::new(PoolKind::Turn).threads, base_turn);
    }
}
