//! The real-time engine: one thread that moves audio between the DMA rings and the host.
//!
//! Host block size and hardware packet size are independent. The hardware consumes audio in
//! bursts ("ticks") and reads some way ahead of the position it reports ("fetch"), so audio is
//! late unless it lands beyond `position + fetch`. The write lead is the smallest value that
//! satisfies that for a host that uses its whole block period.
//!
//! The hardware is punctual; Windows timers are not (0.5 ms waits were measured at up to 2 ms).
//! `fast` therefore polls, and otherwise one extra burst of lead absorbs a late wake-up.
use crate::ks::*;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::*};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::*;

#[derive(Default)]
pub struct Shared {
    pub stop: AtomicBool,
    pub glitches: AtomicU64,
    pub callbacks: AtomicU64,
    pub lead: AtomicI32,
    pub max_host_us: AtomicU64,
    pub dead: AtomicBool,
}

#[derive(Clone, Debug)]
pub struct Route { pub path: Vec<u16>, pub pin: u32, pub format: Format }

/// Called with (input ring, output ring) once per host block.
pub trait Client: Send {
    /// Runs the host for one block. `input` has been filled by `pull`.
    fn process(&mut self, block_start: Instant);
    /// Copies `n` interleaved frames from the capture ring into the host input at `at`.
    /// # Safety
    /// `src` must be valid for `n` frames of the capture format.
    unsafe fn pull(&mut self, src: *const u8, f: &Format, at: usize, n: usize);
    /// Copies `n` frames of host output starting at `at` into the render ring.
    /// # Safety
    /// `dst` must be valid for `n` frames of the render format.
    unsafe fn push(&mut self, dst: *mut u8, f: &Format, at: usize, n: usize);
}

/// Blocks observed before the lead is fixed.
const SETTLE: u32 = 64;

/// Raises the system timer resolution while a stream runs.
struct TimerPeriod;
impl TimerPeriod { fn new() -> Self { unsafe { windows::Win32::Media::timeBeginPeriod(1); } TimerPeriod } }
impl Drop for TimerPeriod { fn drop(&mut self) { unsafe { windows::Win32::Media::timeEndPeriod(1); } } }

struct Track { ring: i64, last: i64, abs: i64, moved: Instant }
impl Track {
    fn new(ring: usize) -> Track { Track { ring: ring as i64, last: 0, abs: 0, moved: Instant::now() } }
    fn update(&mut self, p: usize, now: Instant) -> i64 {
        let d = (p as i64 - self.last).rem_euclid(self.ring);
        if d != 0 { self.abs += d; self.last = p as i64; self.moved = now; }
        self.abs
    }
}

pub struct Transport { render: Option<Pin>, capture: Option<Pin>, wake: Handle, pub block: usize, pub fetch: i64, fast: bool, tick: i64, _filters: Vec<Filter> }

/// Frames the hardware reads beyond its reported position.
/// The driver reports this as `FifoSize`; measured on Realtek/Intel SST it is exact.
fn fetch_frames(p: &Pin) -> i64 { (p.hw_latency().fifo_bytes as usize).div_ceil(p.format.frame_bytes()) as i64 }

fn open_pin(filter: &Filter, r: &Route, render: bool, ring: usize) -> Result<Pin, KsError> {
    let mut p = Pin::create(filter, r.pin, render, r.format)?;
    let bytes = ring * r.format.frame_bytes();
    if p.allocate(bytes, 2).is_err() { p.allocate(bytes, 0)?; }
    Ok(p)
}

impl Transport {
    pub fn open(render: Option<&Route>, capture: Option<&Route>, block: usize, fast: bool) -> Result<Transport, KsError> {
        let rate = render.or(capture).ok_or(KsError { what: "no device", code: 1168 })?.format.rate as usize;
        let tick = rate.div_ceil(1000).next_multiple_of(4);
        let wake = new_event()?;
        let mut filters: Vec<(Vec<u16>, Filter)> = Vec::new();
        let mut filter = |path: &Vec<u16>| -> Result<usize, KsError> {
            if let Some(i) = filters.iter().position(|f| &f.0 == path) { return Ok(i) }
            filters.push((path.clone(), Filter::open(path)?)); Ok(filters.len() - 1)
        };
        let ri = render.map(|r| filter(&r.path)).transpose()?;
        let ci = capture.map(|c| filter(&c.path)).transpose()?;
        let mut fetch = 0;
        let mut rp = None;
        if let (Some(r), Some(i)) = (render, ri) {
            // Smallest ring that holds the fetch-ahead, the host's budget and one block.
            // Fetch grows with the ring, so step up until everything fits.
            let slack = Self::allowance(fast, block, tick) + tick / 3;
            let mut ring = (2 * tick).max((block + slack).next_multiple_of(tick));
            loop {
                let p = open_pin(&filters[i].1, r, true, ring)?;
                fetch = fetch_frames(&p);
                let got = p.buf_bytes / r.format.frame_bytes();
                if fetch as usize + slack + block <= got { rp = Some(p); break }
                if ring > 16 * (block + tick) { return Err(KsError { what: "render ring too small", code: 87 }) }
                drop(p);
                ring += tick;
            }
        }
        if std::env::var_os("FASTAUDIO_DEBUG").is_some() { eprintln!("open: render {:?} ring {:?} fetch {fetch}", render.map(|r| (r.pin, r.format)), rp.as_ref().map(|p| p.buf_bytes / p.format.frame_bytes())); }
        let mut cp = None;
        if let (Some(c), Some(i)) = (capture, ci) {
            // Capture latency does not depend on ring size, so leave room for a late wake-up.
            let mut p = open_pin(&filters[i].1, c, false, (2 * block + 4 * tick).next_multiple_of(tick))?;
            if rp.is_none() && p.notifies { let _ = p.register_event(wake.0); }
            cp = Some(p);
        }
        if let Some(p) = rp.as_mut() { if p.notifies { let _ = p.register_event(wake.0); } }
        Ok(Transport { render: rp, capture: cp, wake, block, fetch, fast, tick: tick as i64, _filters: filters.into_iter().map(|f| f.1).collect() })
    }
    /// Furthest the hardware can move between a callback being due and its output being written.
    fn allowance(fast: bool, block: usize, tick: usize) -> usize { block.next_multiple_of(tick) + if fast { 0 } else { tick } }
    pub fn input_latency(&self) -> i32 { if self.capture.is_some() { self.block as i32 + self.tick as i32 } else { self.block as i32 } }
    pub fn output_latency(&self) -> i32 { (self.fetch + Self::allowance(self.fast, self.block, self.tick as usize) as i64) as i32 + self.block as i32 }

    pub fn start<C: Client + 'static>(self, client: C, shared: Arc<Shared>) -> Result<JoinHandle<()>, KsError> {
        let (tx, rx) = mpsc::channel();
        let h = std::thread::Builder::new().name("fastaudio-rt".into()).spawn(move || {
            unsafe {
                let mut i = 0;
                match AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut i) {
                    Ok(h) => { let _ = AvSetMmThreadPriority(h, AVRT_PRIORITY_CRITICAL); }
                    Err(_) => { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL); }
                }
            }
            let mut client = client;
            let r = self.run(&mut client, &shared, &tx);
            if std::env::var_os("FASTAUDIO_DEBUG").is_some() { eprintln!("engine: {r:?} glitches={} callbacks={} lead={} max_host_us={}", shared.glitches.load(Relaxed), shared.callbacks.load(Relaxed), shared.lead.load(Relaxed), shared.max_host_us.load(Relaxed)); }
            if r.is_err() { shared.dead.store(true, Release); }
        }).map_err(|_| KsError { what: "spawn", code: 8 })?;
        match rx.recv() {
            Ok(Ok(())) => Ok(h),
            Ok(Err(e)) => { let _ = h.join(); Err(e) }
            Err(_) => { let _ = h.join(); Err(KsError { what: "engine thread died", code: 1 }) }
        }
    }

    fn begin(&self) -> Result<(), KsError> {
        if let Some(r) = &self.render { unsafe { std::ptr::write_bytes(r.buf, 0, r.buf_bytes) } }
        for p in self.capture.iter().chain(&self.render) { p.set_state(STATE_ACQUIRE)?; p.set_state(STATE_PAUSE)?; }
        for p in self.capture.iter().chain(&self.render) { p.set_state(STATE_RUN)?; }
        Ok(())
    }

    fn run<C: Client>(self, client: &mut C, sh: &Shared, tx: &mpsc::Sender<Result<(), KsError>>) -> Result<(), KsError> {
        // Device events arrive only at ring halves, so a timer fills in between. Asking for less than
        // is needed, at raised resolution, measurably reduces oversleeping.
        let _period = (!self.fast).then(TimerPeriod::new);
        let timer = unsafe { CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0) }.ok().map(Handle);
        if let Err(e) = self.begin() { let _ = tx.send(Err(e.clone())); return Err(e) }
        let _ = tx.send(Ok(()));
        let b = self.block as i64;
        let t0 = Instant::now();
        let mut rt = self.render.as_ref().map(|r| Track::new(r.buf_bytes / r.format.frame_bytes()));
        let mut ct = self.capture.as_ref().map(|c| Track::new(c.buf_bytes / c.format.frame_bytes()));
        let worst = Self::allowance(self.fast, self.block, self.tick as usize) as i64;
        let mut extra = 0i64; // added after each glitch
        let (mut rd, mut wr, mut started) = (0i64, 0i64, false);
        let mut settle = 0u32; // callbacks since the lead was last set
        let mut spare = i64::MAX; // smallest unused lead seen while settling
        let handles = [self.wake.0, timer.as_ref().map_or(HANDLE::default(), |t| t.0)];
        while !sh.stop.load(Acquire) {
            if self.fast { for _ in 0..200 { std::hint::spin_loop() } } else { unsafe {
                if let Some(t) = &timer { let due = -1_000i64; let _ = SetWaitableTimer(t.0, &due, 0, None, None, false); }
                WaitForMultipleObjects(&handles[..1 + timer.is_some() as usize], false, if timer.is_some() { 20 } else { 1 });
            } }
            let mut stalled = false;
            loop {
                let now = Instant::now();
                let hw = match (&self.render, &mut rt) { (Some(r), Some(t)) => { let v = t.update(r.position()?, now); stalled |= (now - t.moved).as_millis() > 500; v } _ => 0 };
                let cap = match (&self.capture, &mut ct) { (Some(c), Some(t)) => { let v = t.update(c.position()?, now); stalled |= (now - t.moved).as_millis() > 500; v } _ => 0 };
                if stalled || sh.stop.load(Acquire) { break }
                // Lead needed at the start of a callback so its data is on time after `budget` frames
                // of work, whatever the phase between our wake-up and the hardware's bursts.
                let need = (self.fetch + worst + extra).min(rt.as_ref().map_or(i64::MAX, |t| t.ring - b));
                if !started {
                    if (rt.is_some() && hw == 0) || (ct.is_some() && cap < b) { break }
                    started = true;
                    rd = cap - b;
                    wr = hw + need;
                }
                let ready = match (&ct, &rt) {
                    (Some(_), _) => cap - rd >= b,
                    (None, Some(_)) => wr - hw <= need,
                    _ => false,
                };
                if !ready { break }
                if let (Some(c), Some(t)) = (&self.capture, &ct) {
                    if cap - rd > t.ring - self.tick { sh.glitches.fetch_add(1, Relaxed); rd = cap - b; }
                    std::sync::atomic::fence(SeqCst);
                    let (fb, mut at) = (c.format.frame_bytes(), 0);
                    while at < b {
                        let o = (rd + at) % t.ring; let n = (b - at).min(t.ring - o);
                        unsafe { client.pull(c.buf.add(o as usize * fb), &c.format, at as usize, n as usize) }
                        at += n;
                    }
                    rd += b;
                }
                client.process(now);
                sh.callbacks.fetch_add(1, Relaxed);
                let us = now.elapsed().as_micros() as u64;
                if t0.elapsed().as_millis() > 200 { sh.max_host_us.fetch_max(us, Relaxed); }
                if let (Some(r), Some(t)) = (&self.render, &mut rt) {
                    let h = t.update(r.position()?, Instant::now());
                    if wr < h + self.fetch {
                        // Too late: part of this block would miss its slot. Jump to a safe lead, and
                        // once settled, keep some extra margin for good so it does not recur.
                        if settle >= SETTLE { sh.glitches.fetch_add(1, Relaxed); extra += self.tick / 2; }
                        wr = h + need;
                        settle = 0; spare = i64::MAX;
                    } else if settle < SETTLE {
                        // Both streams share a clock, so the lead varies only with their phase.
                        // After enough blocks to see every phase, return what is never needed.
                        spare = spare.min(wr - hw - need); settle += 1;
                        if settle == SETTLE && ct.is_some() { wr -= spare; }
                    }
                    wr = wr.min(h + t.ring - b);
                    let (fb, mut at) = (r.format.frame_bytes(), 0);
                    while at < b {
                        let o = (wr + at) % t.ring; let n = (b - at).min(t.ring - o);
                        unsafe { client.push(r.buf.add(o as usize * fb), &r.format, at as usize, n as usize) }
                        at += n;
                    }
                    store_fence();
                    wr += b;
                    sh.lead.store((wr - h) as i32, Relaxed);
                }
            }
            if stalled { return Err(KsError { what: "device stopped", code: 1167 }) }
        }
        Ok(())
    }
}

/// Flushes write-combined stores so the DMA engine sees them.
#[inline]
fn store_fence() {
    #[cfg(target_arch = "x86_64")] unsafe { std::arch::x86_64::_mm_sfence() }
    #[cfg(target_arch = "x86")] unsafe { std::arch::x86::_mm_sfence() }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))] std::sync::atomic::fence(SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn track_unwraps_ring_positions() {
        let mut t = Track::new(96);
        let abs: Vec<i64> = [48, 90, 42, 42, 0].into_iter().map(|p| t.update(p, Instant::now())).collect();
        assert_eq!(abs, [48, 90, 138, 138, 192]);
    }
    #[test]
    fn allowance_covers_whole_bursts() {
        for (b, want) in [(32, 48), (48, 48), (64, 96), (128, 144), (256, 288)] { assert_eq!(Transport::allowance(true, b, 48), want); assert_eq!(Transport::allowance(false, b, 48), want + 48); }
    }
}
