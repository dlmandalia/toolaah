//! U1.21 least-excess bar search for one trade (FR-83; 03-hld-modules §2 M11;
//! 04-lld/01-budgets-pure M11), as the exact bitset subset-sum DP of ADR-012-m11 (CR-048).

use std::cell::RefCell;
use std::sync::atomic::AtomicBool;

use arrayvec::ArrayVec;
use bumpalo::Bump;
use toolaah_ports::{SolveBar, SolveErr};
use toolaah_types::{BarId, Qty};

/// Most bars one solve may take (04-lld/01-budgets-pure M11).
const MAX_BARS: usize = 128;

/// Work one `least_excess` call may spend before it stops with `needs_review` (ADR-012-m11
/// items 3 and 9). One unit is one 64-bit bit-set word in a sweep window, copied or scanned,
/// one word of the `u8` last-item array zeroed or written, or one search node. Fixed and the
/// same on every host: 2^27, sized from `benches/least_excess_g7.rs` at more than twice the
/// most work any measured in-envelope shape needs (evidence/CR-048).
pub const WORK_CAP: u64 = 1 << 27;

/// DP scratch budget in 64-bit words: 16 MiB (04-lld/01-budgets-pure M11; ADR-012-m11 item 5).
const SCRATCH_WORDS: usize = 2 * 1024 * 1024;

/// Most words of suffix reach tables the tie-break pass builds, deepest bars first
/// (ADR-012-m11 item 2). Part of the 16 MiB scratch.
const SUFFIX_WORDS: usize = 32 * 1024;

/// The bars chosen for one trade and the excess they carry (FR-83).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeastExcess {
    /// Ids of the chosen bars, in input order, each at most once.
    pub bars: ArrayVec<BarId, 128>,
    /// Chosen total weight minus the trade quantity; never negative.
    pub excess: Qty,
    /// The work cap tripped: `bars` is a valid cover, the best found so far, but may not be
    /// the least excess (ADR-012-m11 item 3).
    pub needs_review: bool,
}

/// Which witness reconstruction the DP uses (ADR-012-m11 item 5d). A seam for tests and the
/// G7 bench only; production always uses `Auto`.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rebuild {
    /// The `u8` last-item array when it and the bit set fit 16 MiB, else `Halves`.
    Auto,
    /// Always the `u8` last-item array, even over the 16 MiB budget.
    LastItem,
    /// Always the divide-and-conquer rebuild that keeps bit sets only.
    Halves,
}

/// Reusable DP scratch (ADR-012-m11 item 5c): grown to its high-water mark, never shrunk.
#[derive(Debug, Default)]
pub(crate) struct Scratch {
    words: Vec<u64>,
}

impl Scratch {
    /// The first `n` words, as left by the last use; grows the buffer only when it is smaller.
    fn grown(&mut self, n: usize) -> &mut [u64] {
        if self.words.len() < n {
            self.words.resize(n, 0);
        }
        self.words.get_mut(..n).unwrap_or_default()
    }
}

thread_local! {
    /// Scratch for the free `least_excess` and `solve`: one per thread (ADR-012-m11 item 5c).
    static SCRATCH: RefCell<Scratch> = RefCell::new(Scratch::default());
}

/// Runs `f` with this thread's scratch.
pub(crate) fn with_scratch<R>(f: impl FnOnce(&mut Scratch) -> R) -> R {
    SCRATCH.with(|s| f(&mut s.borrow_mut()))
}

/// Bytes this thread's scratch holds: its high-water mark (G7 bench evidence only).
#[doc(hidden)]
#[must_use]
pub fn thread_scratch_bytes() -> usize {
    SCRATCH.with(|s| s.borrow().words.capacity() * size_of::<u64>())
}

/// Picks the free bars that cover `qty` with the least excess (FR-83, "minimise carried
/// excess"; 03-hld-modules §2 M11; 04-lld/01-budgets-pure M11; ADR-012-m11).
///
/// The answer is the exact optimum over bars with positive weight. Ties go to fewer bars, then
/// to bars earlier in `bars`. The caller turns each chosen id into
/// `PlanLine::new(id, trade_id, false)` and removes the chosen bars before the next trade.
///
/// Checks, in order: more than 128 bars gives `TooMany(n)`; `qty <= 0` gives no bars and zero
/// excess; bars that cannot cover `qty` give `Infeasible`. The search is an exact bitset
/// subset-sum DP over 1e-4 kg units divided by their GCD, then a tie-break pass over the
/// optimal sum. Inputs whose DP does not fit 16 MiB use the branch-and-bound instead. All of it
/// counts work against `WORK_CAP`; when the cap trips the answer is the best valid cover so
/// far with `needs_review` set, never an error. `cancel` is never read. Bar tables live in
/// `bump` and the DP in this thread's reused scratch.
pub fn least_excess(
    qty: Qty,
    bars: &[SolveBar],
    _cancel: &AtomicBool,
    bump: &Bump,
) -> Result<LeastExcess, SolveErr> {
    with_scratch(|scratch| least_excess_in(qty, bars, bump, scratch, WORK_CAP, Rebuild::Auto))
}

/// `least_excess` with its work cap and reconstruction path chosen by the caller, on a fresh
/// arena and this thread's scratch. `least_excess` is `least_excess_with(qty, bars, WORK_CAP,
/// Rebuild::Auto)`. A seam for tests and the G7 bench only (CR-048 requirement 11): forcing
/// `Rebuild::LastItem` may go over the 16 MiB budget.
#[doc(hidden)]
pub fn least_excess_with(
    qty: Qty,
    bars: &[SolveBar],
    cap: u64,
    rebuild: Rebuild,
) -> Result<LeastExcess, SolveErr> {
    let bump = Bump::new();
    with_scratch(|scratch| least_excess_in(qty, bars, &bump, scratch, cap, rebuild))
}

/// `least_excess` on the caller's scratch, cap and reconstruction path.
pub(crate) fn least_excess_in(
    qty: Qty,
    bars: &[SolveBar],
    bump: &Bump,
    scratch: &mut Scratch,
    cap: u64,
    rebuild: Rebuild,
) -> Result<LeastExcess, SolveErr> {
    if bars.len() > MAX_BARS {
        return Err(SolveErr::TooMany(
            u32::try_from(bars.len()).map_or(u32::MAX, u32::from),
        ));
    }
    let need = i128::from(qty.e4());
    if need <= 0 {
        return Ok(LeastExcess {
            bars: ArrayVec::default(),
            excess: Qty::from_e4(0),
            needs_review: false,
        });
    }

    // Positive-weight bars in input order, with the weight still to come from each one on.
    // Sums are i128: 128 weights of at most i64::MAX cannot overflow it.
    let positive = || bars.iter().filter(|b| b.weight.e4() > 0);
    let empty = Slot {
        id: BarId::new(0),
        weight: 0,
        rest: 0,
    };
    let slots = bump.alloc_slice_fill_copy(positive().count(), empty);
    for (slot, bar) in slots.iter_mut().zip(positive()) {
        slot.id = bar.id;
        slot.weight = i128::from(bar.weight.e4());
    }
    let mut rest = 0i128;
    for slot in slots.iter_mut().rev() {
        rest += slot.weight;
        slot.rest = rest;
    }
    if rest < need {
        return Err(SolveErr::Infeasible);
    }

    let mut work = Work(cap);
    let mut known = None;
    let found = match Dp::plan(need, slots, rebuild, cap) {
        Some(dp) => dp.run(scratch, &mut work, &mut known),
        None => fallback(slots, need, bump, &mut work, &mut known),
    };
    let (picked, needs_review) = match found {
        Ok(picked) => (picked, false),
        Err(Trip) => (known.unwrap_or_else(|| prefix(slots, need)), true),
    };
    let sum: i128 = slots
        .iter()
        .enumerate()
        .filter(|&(at, _)| (picked >> at) & 1 == 1)
        .map(|(_, slot)| slot.weight)
        .sum();
    Ok(LeastExcess {
        bars: slots
            .iter()
            .enumerate()
            .filter(|&(at, _)| (picked >> at) & 1 == 1)
            .map(|(_, slot)| slot.id)
            .collect(),
        excess: Qty::from_e4(i64::try_from(sum - need).map_err(|_| SolveErr::Infeasible)?),
        needs_review,
    })
}

/// One positive-weight bar in the search table.
#[derive(Clone, Copy, Debug)]
struct Slot {
    id: BarId,
    weight: i128,
    /// Total weight of this slot and every later one.
    rest: i128,
}

/// Work left under the cap (ADR-012-m11 item 3).
struct Work(u64);

/// The work cap tripped.
struct Trip;

impl Work {
    /// Spends `n` units, or trips when fewer are left.
    fn spend(&mut self, n: usize) -> Result<(), Trip> {
        self.0 = u64::try_from(n)
            .ok()
            .and_then(|n| self.0.checked_sub(n))
            .ok_or(Trip)?;
        Ok(())
    }
}

/// The positive-weight bars in input order up to the first that covers `need`: the cover a
/// tripped cap returns when nothing better is known yet.
fn prefix(slots: &[Slot], need: i128) -> u128 {
    let mut sum = 0i128;
    let mut picked = 0u128;
    for (at, slot) in slots.iter().enumerate() {
        if sum >= need {
            break;
        }
        sum += slot.weight;
        picked |= 1 << at;
    }
    picked
}

/// Euclid's greatest common divisor.
fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// Bit `s` of `set`; false past its end.
fn bit(set: &[u64], s: u64) -> bool {
    usize::try_from(s / 64)
        .ok()
        .and_then(|k| set.get(k))
        .is_some_and(|word| (word >> (s % 64)) & 1 == 1)
}

/// One sweep step for weight `w` on a set whose highest sum is `top`, keeping sums in
/// `[low, end]`: the new highest sum, the words that become live, and the words the shift
/// reads and writes.
fn pass(top: u64, w: u64, low: u64, end: u64) -> (u64, usize, usize) {
    let new_top = top.saturating_add(w).min(end);
    let grown = new_top / 64 - top / 64;
    let from = low.max(w) / 64;
    let words = if w > new_top || from > new_top / 64 {
        0
    } else {
        new_top / 64 - from + 1
    };
    let size = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    (new_top, size(grown), size(words))
}

/// Byte `i` of the result is 0xFF when bit `i` of the byte `f` is set.
fn spread(f: u64) -> u64 {
    let x = (f | (f << 28)) & 0x0000_000F_0000_000F;
    let x = (x | (x << 14)) & 0x0003_0003_0003_0003;
    let x = (x | (x << 7)) & 0x0101_0101_0101_0101;
    x * 0xFF
}

/// The bits of `p` that a shift up by `bs` carries into the next word; 0 when `bs` is 0.
fn carry(p: u64, bs: u32) -> u64 {
    (p >> 1) >> (63 - bs)
}

/// `dst[j] |= src shifted up by bs bits`, where `prev` is the word below `src[0]`.
fn or_shifted(dst: &mut [u64], src: &[u64], prev: u64, bs: u32) {
    let mut p = prev;
    for (d, &s) in dst.iter_mut().zip(src) {
        *d |= (s << bs) | carry(p, bs);
        p = s;
    }
}

/// `or_shifted`, also recording `tag` in the packed `u8` array `last` for every sum the words
/// gain; `dst[0]` is word `k` of the set. Blocks of 64 words that gain nothing are only read.
/// Gives the number of words that gained a sum.
fn or_shifted_tagged(
    dst: &mut [u64],
    src: &[u64],
    prev: u64,
    bs: u32,
    k: usize,
    last: &mut [u64],
    tag: u64,
) -> usize {
    let tags = tag * 0x0101_0101_0101_0101;
    let mut gained = 0;
    let mut p = prev;
    for (n, (block, from)) in dst.chunks_mut(64).zip(src.chunks(64)).enumerate() {
        let mut q = p;
        let mut gains = 0u64;
        for (&d, &s) in block.iter().zip(from) {
            gains |= ((s << bs) | carry(q, bs)) & !d;
            q = s;
        }
        if gains != 0 {
            let mut q = p;
            for (j, (d, &s)) in block.iter_mut().zip(from).enumerate() {
                let fresh = ((s << bs) | carry(q, bs)) & !*d;
                q = s;
                *d |= fresh;
                gained += usize::from(fresh != 0);
                let at = 8 * (k + 64 * n + j);
                for (b, byte) in last.iter_mut().skip(at).take(8).enumerate() {
                    *byte |= spread((fresh >> (8 * b)) & 0xFF) & tags;
                }
            }
        }
        p = q;
    }
    gained
}

/// A 0/1-knapsack sweep over a bit set (ADR-012-m11 item 1). Every set bit is a real subset
/// sum of the bars added so far. After each bar, the sums in `[low, top]` are exactly the
/// reachable ones, where the caller picks `low` as the least partial sum that can still end
/// at its target; partial sums of every set that reaches the target stay in that window, so
/// the words below it are left as they are. Words above `top / 64` are not live yet: they are
/// zeroed as `top` grows, so a reused scratch needs no clearing. A summary bit per block of
/// 64 words is clear while the block is known to be all zero, so sparse sets skip their gaps.
struct Sweep<'a> {
    set: &'a mut [u64],
    /// Packed `u8` last-item array, eight per word, or empty.
    last: &'a mut [u64],
    /// Highest sum the set can hold so far.
    top: u64,
    /// One bit per block of `BLOCK` words: set once the block may hold a sum.
    busy: [u64; SUMMARY],
}

/// Words per summary block.
const BLOCK: usize = 64;
/// Summary words: one bit per block of the 16 MiB scratch.
const SUMMARY: usize = SCRATCH_WORDS / BLOCK / 64;

/// Whether block `b` may hold a sum; true past the summary's end.
fn busy(summary: &[u64; SUMMARY], b: usize) -> bool {
    summary
        .get(b / 64)
        .is_none_or(|word| (word >> (b % 64)) & 1 == 1)
}

/// Marks block `b` as one that may hold a sum. The first time, its words of the packed `u8`
/// array `last` (if any) are zeroed: only busy blocks ever gain sums, so only they need it.
/// Gives the `u8` words zeroed.
fn mark(summary: &mut [u64; SUMMARY], b: usize, last: &mut [u64]) -> usize {
    if busy(summary, b) {
        return 0;
    }
    summary
        .iter_mut()
        .skip(b / 64)
        .take(1)
        .for_each(|word| *word |= 1 << (b % 64));
    let mut zeroed = 0;
    for byte in last.iter_mut().skip(8 * BLOCK * b).take(8 * BLOCK) {
        *byte = 0;
        zeroed += 1;
    }
    zeroed
}

impl<'a> Sweep<'a> {
    /// The set `{0}`.
    fn new(set: &'a mut [u64], last: &'a mut [u64], work: &mut Work) -> Result<Self, Trip> {
        set.iter_mut().take(1).for_each(|word| *word = 1);
        let mut summary = [0u64; SUMMARY];
        work.spend(1 + mark(&mut summary, 0, last))?;
        Ok(Self {
            set,
            last,
            top: 0,
            busy: summary,
        })
    }

    /// Adds bar `item` of weight `w`, keeping the sums in `[low, end]` exact.
    fn add(
        &mut self,
        item: usize,
        w: u64,
        low: u64,
        end: u64,
        work: &mut Work,
    ) -> Result<(), Trip> {
        let (top, grown, words) = pass(self.top, w, low, end);
        let tagged = !self.last.is_empty();
        work.spend(grown + words)?;
        // Word and bit counts below are bounded by the set's length, so `as usize` is exact.
        let live = (self.top / 64 + 1) as usize;
        for word in self.set.iter_mut().skip(live).take(grown) {
            *word = 0;
        }
        self.top = top;
        if words == 0 {
            return Ok(());
        }
        let (ws, to) = ((w / 64) as usize, (top / 64) as usize);
        let from = to + 1 - words;
        let bs = u32::try_from(w % 64).unwrap_or(0);
        let tag = u64::try_from(item).unwrap_or(0);
        let Self {
            set,
            last,
            busy: summary,
            ..
        } = self;
        // The `u8` words zeroed and written, counted once the step is done.
        let mut extra = 0;
        if ws == 0 {
            // The shift stays inside a word: ascending, carrying the old lower word.
            let mut carry = from
                .checked_sub(1)
                .and_then(|p| set.get(p))
                .copied()
                .unwrap_or(0);
            for (k, x) in set.iter_mut().enumerate().take(to + 1).skip(from) {
                extra += mark(summary, k / BLOCK, last);
                let old = *x;
                let mut cell = [old];
                if tagged {
                    extra += 8 * or_shifted_tagged(&mut cell, &[old], carry, bs, k, last, tag);
                } else {
                    or_shifted(&mut cell, &[old], carry, bs);
                }
                *x = cell[0];
                carry = old;
            }
            return work.spend(extra);
        }
        // Chunks of at most `ws` words, top down: each reads only words below itself. Within a
        // chunk, each block of the destination is skipped when every source block is clear.
        let mut b = to + 1;
        while b > from {
            let a = from.max(b.saturating_sub(ws));
            let (below, above) = set.split_at_mut(a);
            let mut s = a;
            while s < b {
                let e = b.min((s / BLOCK + 1) * BLOCK);
                let sources = (s - ws).saturating_sub(1) / BLOCK..=(e - 1 - ws) / BLOCK;
                if sources.into_iter().any(|blk| busy(summary, blk)) {
                    extra += mark(summary, s / BLOCK, last);
                    let prev = (s - ws)
                        .checked_sub(1)
                        .and_then(|p| below.get(p))
                        .copied()
                        .unwrap_or(0);
                    let src = below.get(s - ws..e - ws).unwrap_or_default();
                    let dst = above.get_mut(s - a..e - a).unwrap_or_default();
                    if tagged {
                        extra += 8 * or_shifted_tagged(dst, src, prev, bs, s, last, tag);
                    } else {
                        or_shifted(dst, src, prev, bs);
                    }
                }
                s = e;
            }
            b = a;
        }
        work.spend(extra)
    }

    /// The least set bit at or above `from`, up to `top`; the words scanned count as work.
    fn first_from(&self, from: u64, work: &mut Work) -> Result<u64, Trip> {
        let start = (from / 64) as usize;
        let (k, hit) = self
            .live()
            .skip(start)
            .map(|(k, word)| {
                (
                    k,
                    if k == start {
                        word & (u64::MAX << (from % 64))
                    } else {
                        word
                    },
                )
            })
            .find(|&(_, hit)| hit != 0)
            .ok_or(Trip)?;
        work.spend(k + 1 - start)?;
        Ok((k as u64) * 64 + u64::from(hit.trailing_zeros()))
    }

    /// The live words with their index; bits above `top` in the last one are masked off.
    fn live(&self) -> impl Iterator<Item = (usize, u64)> {
        let last = (self.top / 64) as usize;
        let high = u64::MAX >> (63 - self.top % 64);
        self.set
            .iter()
            .enumerate()
            .take(last + 1)
            .map(move |(k, &word)| (k, if k == last { word & high } else { word }))
    }

    /// Whether sum `s` is set; false above `top`.
    fn has(&self, s: u64) -> bool {
        s <= self.top && bit(self.set, s)
    }
}

/// One DP solve over GCD-scaled weights (ADR-012-m11 items 1 and 5).
struct Dp {
    /// Positive weights divided by the GCD, in input order.
    w: ArrayVec<u64, 128>,
    /// `need` divided by the GCD.
    target: u64,
    /// Sums the bit set holds: `target + max weight`.
    bits: u64,
    /// Bit-set words.
    len: usize,
    /// Words of the packed `u8` last-item array; 0 on the `Halves` path.
    lasts: usize,
}

impl Dp {
    /// Scales and sizes the DP, or `None` when it does not fit 16 MiB as two bit sets or its
    /// predicted work exceeds `cap`; the branch-and-bound then runs instead.
    fn plan(need: i128, slots: &[Slot], rebuild: Rebuild, cap: u64) -> Option<Self> {
        let need = u64::try_from(need).ok()?;
        let mut g = need;
        let mut max = 0u64;
        for slot in slots {
            let w = u64::try_from(slot.weight).ok()?;
            g = gcd(g, w);
            max = max.max(w);
        }
        let target = need / g;
        // Both are at most i64::MAX, so the sum fits a u64.
        let bits = target + max / g;
        let len = usize::try_from(bits.div_ceil(64)).ok()?;
        if len.checked_mul(2)? > SCRATCH_WORDS {
            return None;
        }
        let packed = 8 * len;
        let last_item = match rebuild {
            Rebuild::Auto => len + packed <= SCRATCH_WORDS,
            Rebuild::LastItem => true,
            Rebuild::Halves => false,
        };
        let dp = Self {
            w: slots
                .iter()
                .map(|s| u64::try_from(s.weight).unwrap_or(0) / g)
                .collect(),
            target,
            bits,
            len,
            lasts: if last_item { packed } else { 0 },
        };
        // The forward sweep's window words at their largest: every bar, no early stop.
        let mut predicted = 1u64;
        let mut top = 0u64;
        let mut rest: u64 = dp.w.iter().sum();
        for &w in &dp.w {
            rest -= w;
            let (next, grown, words) = pass(top, w, target.saturating_sub(rest), bits - 1);
            predicted = predicted.saturating_add(u64::try_from(grown + words).ok()?);
            top = next;
        }
        (predicted <= cap).then_some(dp)
    }

    /// Runs the DP: forward sweep to the least reachable sum at or above the target, one
    /// witness set for it, then the tie-break pass. `known` gets the witness once there is one.
    fn run(
        &self,
        scratch: &mut Scratch,
        work: &mut Work,
        known: &mut Option<u128>,
    ) -> Result<u128, Trip> {
        // LastItem: [set | u8 array]. Halves: [set | snapshot], the snapshot being the sweep
        // after the first half of the bars, which is the left half's reach for the rebuild.
        let extra = if self.lasts > 0 { self.lasts } else { self.len };
        let buf = scratch.grown(self.len + extra);
        let (set, other) = buf.split_at_mut(self.len);
        let (last, snap) = if self.lasts > 0 {
            (other, &mut [][..])
        } else {
            (&mut [][..], other)
        };
        let mut sweep = Sweep::new(set, last, work)?;
        let m = self.w.len();
        let mid = m / 2;
        let mut half = None;

        // Forward sweep. It stops once the target itself is reachable: no sum can beat it.
        let mut rest: u64 = self.w.iter().sum();
        let mut used = 0usize;
        for (item, &w) in self.w.iter().enumerate() {
            if item == mid && self.lasts == 0 {
                let live = (sweep.top / 64 + 1) as usize;
                work.spend(live)?;
                for (dst, src) in snap.iter_mut().zip(sweep.set.iter()).take(live) {
                    *dst = *src;
                }
                half = Some((sweep.top, sweep.busy, rest));
            }
            rest -= w;
            sweep.add(
                item,
                w,
                self.target.saturating_sub(rest),
                self.bits - 1,
                work,
            )?;
            used = item + 1;
            if sweep.has(self.target) {
                break;
            }
        }
        let best = sweep.first_from(self.target, work)?;

        let witness = if self.lasts > 0 {
            walk(sweep.last, &self.w, best, work)?
        } else {
            let mut picked = 0u128;
            let (left, right) = self.w.split_at(mid);
            match half.filter(|_| used == m) {
                // Every bar was swept: the snapshot is the left half's reach for the top split.
                Some((top, busy, right_total)) => {
                    let left_total = self.w.iter().sum::<u64>() - right_total;
                    let a = {
                        let xs = Sweep {
                            set: &mut *snap,
                            last: &mut [],
                            top,
                            busy,
                        };
                        let ys = reach(sweep.set, right, best, left_total, work)?;
                        pair(&xs, &ys, best, right_total, work)?
                    };
                    halves(left, 0, a, snap, sweep.set, work, &mut picked)?;
                    halves(right, mid, best - a, snap, sweep.set, work, &mut picked)?;
                }
                None => {
                    let used = self.w.get(..used).unwrap_or_default();
                    halves(used, 0, best, snap, sweep.set, work, &mut picked)?;
                }
            }
            picked
        };
        *known = Some(witness);
        ties(&self.w, best, witness, scratch, work)
    }
}

/// Witness from the packed `u8` last-item array: each reachable sum records the first bar
/// that reached it, so walking down from `best` picks bars of strictly falling index.
fn walk(last: &[u64], w: &[u64], best: u64, work: &mut Work) -> Result<u128, Trip> {
    let mut s = best;
    let mut picked = 0u128;
    while s > 0 {
        work.spend(1)?;
        let byte = usize::try_from(s / 8)
            .ok()
            .and_then(|b| last.get(b))
            .map_or(0, |word| (word >> (8 * (s % 8))) & 0xFF);
        let item = usize::try_from(byte).unwrap_or(0);
        picked |= 1 << item;
        s = s
            .checked_sub(w.get(item).copied().ok_or(Trip)?)
            .ok_or(Trip)?;
    }
    Ok(picked)
}

/// Sweeps `items` into `set` for the sums up to `t` that can still reach `t` once at most
/// `others` more weight is added.
fn reach<'a>(
    set: &'a mut [u64],
    items: &[u64],
    t: u64,
    others: u64,
    work: &mut Work,
) -> Result<Sweep<'a>, Trip> {
    let mut sweep = Sweep::new(set, &mut [], work)?;
    let mut rest: u64 = items.iter().sum();
    for (item, &w) in items.iter().enumerate() {
        rest -= w;
        sweep.add(item, w, t.saturating_sub(others + rest), t, work)?;
    }
    Ok(sweep)
}

/// Divide-and-conquer witness for sum `t` over `w` (bars `base..`), keeping bit sets only
/// (ADR-012-m11 item 5d): reach each half up to `t`, take the least left sum `a` whose
/// partner `t - a` the right half reaches, and recurse on both halves. `x` and `y` hold sums
/// `0..=t` and are reused all the way down.
fn halves(
    w: &[u64],
    base: usize,
    t: u64,
    x: &mut [u64],
    y: &mut [u64],
    work: &mut Work,
    picked: &mut u128,
) -> Result<(), Trip> {
    if t == 0 {
        return Ok(());
    }
    if let [_] = w {
        *picked |= 1 << base;
        return Ok(());
    }
    let mid = w.len() / 2;
    let (left, right) = w.split_at(mid);
    let (left_total, right_total) = (left.iter().sum::<u64>(), right.iter().sum::<u64>());
    let a = {
        let xs = reach(x, left, t, right_total, work)?;
        let ys = reach(y, right, t, left_total, work)?;
        pair(&xs, &ys, t, right_total, work)?
    };
    halves(left, base, a, x, y, work, picked)?;
    halves(right, base + mid, t - a, x, y, work, picked)
}

/// The least left-half sum `a` in `xs` whose partner `t - a` is in `ys`; `a` can only pair
/// when `t - a` is at most `right_total`. The words and sums tried count as work.
fn pair(xs: &Sweep, ys: &Sweep, t: u64, right_total: u64, work: &mut Work) -> Result<u64, Trip> {
    let from = t.saturating_sub(right_total);
    let start = (from / 64) as usize;
    let mut tried = 0;
    let found = xs.live().skip(start).find_map(|(k, word)| {
        tried += 1;
        let mut bits = if k == start {
            word & (u64::MAX << (from % 64))
        } else {
            word
        };
        while bits != 0 {
            let a = (k as u64) * 64 + u64::from(bits.trailing_zeros());
            tried += 1;
            if ys.has(t - a) {
                return Some(a);
            }
            bits &= bits - 1;
        }
        None
    });
    work.spend(tried)?;
    found.ok_or(Trip)
}

/// Tie-break pass over the optimal sum `best` (ADR-012-m11 items 2 and 8): the fewest bars,
/// then the earliest input positions, among the sets that sum to exactly `best`. Tries each
/// count from the least possible up to the witness's, include before exclude, pruned by the
/// least and greatest sums each count can make from each suffix and, for the deepest bars, by
/// exact suffix reach tables. Gives the witness if no count below its own matches.
fn ties(
    w: &[u64],
    best: u64,
    witness: u128,
    scratch: &mut Scratch,
    work: &mut Work,
) -> Result<u128, Trip> {
    let m = w.len();
    let stride = m + 1;
    let cells = stride * stride;

    // Suffix reach tables for the deepest bars that fit `SUFFIX_WORDS`.
    let mut spans = [(0usize, 0usize); MAX_BARS];
    let mut first = m;
    let mut words = 0usize;
    let mut suffix = 0u64;
    for ((at, &wt), span) in w.iter().enumerate().zip(spans.iter_mut()).rev() {
        suffix += wt;
        let len = (suffix.min(best) / 64 + 1) as usize;
        if words + len > SUFFIX_WORDS {
            break;
        }
        *span = (words, len);
        words += len;
        first = at;
    }

    // Nothing here needs clearing: every `lo` cell is set, `hi` is read only where `lo` is a
    // real sum, and each table starts as a copy and zeroes the words it grows into.
    let buf = scratch.grown(2 * cells + words);
    let (bounds, tabs) = buf.split_at_mut(2 * cells);
    let (lo, hi) = bounds.split_at_mut(cells);

    // lo/hi[at * stride + c]: the least and greatest sums of `c` bars from `at` on.
    lo.fill(u64::MAX);
    work.spend(cells)?;
    let mut sorted: ArrayVec<u64, 128> = ArrayVec::new();
    for at in (0..=m).rev() {
        if let Some(&wt) = w.get(at) {
            let pos = sorted.partition_point(|&s| s < wt);
            sorted.insert(pos, wt);
        }
        let row = at * stride;
        let (mut small, mut large) = (0u64, 0u64);
        let cells = lo.iter_mut().zip(hi.iter_mut()).skip(row);
        for (c, (l, h)) in cells.take(sorted.len() + 1).enumerate() {
            *l = small;
            *h = large;
            small += sorted.get(c).copied().unwrap_or(0);
            large += sorted.iter().rev().nth(c).copied().unwrap_or(0);
        }
    }

    // tabs: the sums up to `best` that the bars from `at` on reach, built from the last bar up.
    let mut top = 0u64;
    let mut summary = [0u64; SUMMARY];
    mark(&mut summary, 0, &mut []);
    for at in (first..m).rev() {
        let (start, len) = spans.get(at).copied().unwrap_or_default();
        let (below, rest) = tabs.split_at_mut(start);
        let tab = rest.get_mut(..len).unwrap_or_default();
        if at + 1 < m {
            // Starts as the table of the bars after this one.
            let (from, n) = spans.get(at + 1).copied().unwrap_or_default();
            work.spend(n)?;
            for (dst, src) in tab
                .iter_mut()
                .zip(below.get(from..from + n).unwrap_or_default())
            {
                *dst = *src;
            }
        } else {
            tab.iter_mut().take(1).for_each(|word| *word = 1);
        }
        let wt = w.get(at).copied().unwrap_or(u64::MAX);
        let mut sweep = Sweep {
            set: tab,
            last: &mut [],
            top,
            busy: summary,
        };
        sweep.add(at, wt, 0, best, work)?;
        top = sweep.top;
        summary = sweep.busy;
    }

    let k_lo = (0..=m)
        .find(|&c| hi.get(c).is_some_and(|&h| h >= best))
        .unwrap_or(m);
    let k_hi = usize::try_from(witness.count_ones()).unwrap_or(m);
    let mut search = Ties {
        w,
        lo,
        hi,
        stride,
        tabs,
        spans: &spans,
        first,
        work,
    };
    let mut found = None;
    for k in k_lo..=k_hi {
        found = search.find(0, best, k, 0)?;
        if found.is_some() {
            break;
        }
    }
    Ok(found.unwrap_or(witness))
}

/// Depth-first search for `count` bars summing to exactly the remainder, include before
/// exclude, so the first set found has the earliest input positions.
struct Ties<'a> {
    w: &'a [u64],
    lo: &'a [u64],
    hi: &'a [u64],
    stride: usize,
    tabs: &'a [u64],
    spans: &'a [(usize, usize); MAX_BARS],
    /// First bar with a suffix reach table.
    first: usize,
    work: &'a mut Work,
}

impl Ties<'_> {
    /// A set of `c` bars from `at` on summing to `r`, added to `picked`.
    fn find(&mut self, at: usize, r: u64, c: usize, picked: u128) -> Result<Option<u128>, Trip> {
        self.work.spend(1)?;
        if c == 0 {
            return Ok((r == 0).then_some(picked));
        }
        let cell = at * self.stride + c;
        let fits = self.lo.get(cell).is_some_and(|&l| l <= r)
            && self.hi.get(cell).is_some_and(|&h| r <= h);
        if !fits || (at >= self.first && !self.reaches(at, r)) {
            return Ok(None);
        }
        let w = self.w.get(at).copied().unwrap_or(u64::MAX);
        if w <= r
            && let Some(found) = self.find(at + 1, r - w, c - 1, picked | (1 << at))?
        {
            return Ok(Some(found));
        }
        self.find(at + 1, r, c, picked)
    }

    /// Whether the bars from `at` on reach the sum `r`.
    fn reaches(&self, at: usize, r: u64) -> bool {
        let (start, len) = self.spans.get(at).copied().unwrap_or_default();
        self.tabs
            .get(start..start + len)
            .is_some_and(|tab| bit(tab, r))
    }
}

/// Exact branch-and-bound for inputs whose DP does not fit (U1.21; ADR-012-m11 requirement 6),
/// with nodes counted against the cap. `known` gets the best cover found so far.
fn fallback(
    slots: &[Slot],
    need: i128,
    bump: &Bump,
    work: &mut Work,
    known: &mut Option<u128>,
) -> Result<u128, Trip> {
    // Fewest bars any cover can use: the heaviest ones first. A zero-excess set of this size
    // found first cannot be beaten under the tie-break.
    let heaviest = bump.alloc_slice_fill_copy(slots.len(), 0i128);
    for (w, slot) in heaviest.iter_mut().zip(slots.iter()) {
        *w = slot.weight;
    }
    heaviest.sort_unstable_by(|a, b| b.cmp(a));
    let mut covered = 0i128;
    let mut min_count = 0usize;
    for w in heaviest.iter() {
        if covered >= need {
            break;
        }
        covered += w;
        min_count += 1;
    }

    let mut search = Search {
        slots,
        need,
        min_count,
        work,
        best: None,
        done: false,
    };
    let finished = search.visit(0, 0, 0, 0);
    *known = search.best.map(|(_, _, picked)| picked);
    finished?;
    // The whole positive set covers `need`, so a finished search always has a best set.
    known.ok_or(Trip)
}

/// Depth-first branch-and-bound over the slots, include before exclude. That order visits
/// covers in ascending order of their input positions, so keeping only strictly better
/// (excess, count) keys applies the tie-break. A selection is a bit set over slot positions;
/// at most 128 slots fit in a `u128`.
struct Search<'a> {
    slots: &'a [Slot],
    need: i128,
    min_count: usize,
    work: &'a mut Work,
    /// Best (excess, count, selection) so far.
    best: Option<(i128, usize, u128)>,
    done: bool,
}

impl Search<'_> {
    /// Decides slot `at` given the running total `sum` of the `count` bars in `picked`.
    fn visit(&mut self, at: usize, sum: i128, count: usize, picked: u128) -> Result<(), Trip> {
        self.work.spend(1)?;
        if sum >= self.need {
            // Covered: going deeper only adds weight.
            self.offer(sum - self.need, count, picked);
            return Ok(());
        }
        let Some(slot) = self.slots.get(at).copied() else {
            return Ok(());
        };
        if sum + slot.rest < self.need {
            return Ok(());
        }
        self.visit(at + 1, sum + slot.weight, count + 1, picked | (1 << at))?;
        if self.done {
            return Ok(());
        }
        self.visit(at + 1, sum, count, picked)
    }

    /// Keeps `picked` when it beats the best so far.
    fn offer(&mut self, excess: i128, count: usize, picked: u128) {
        if self.best.is_some_and(|(e, c, _)| (excess, count) >= (e, c)) {
            return;
        }
        self.best = Some((excess, count, picked));
        self.done = excess == 0 && count == self.min_count;
    }
}
