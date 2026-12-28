//! The COM object an ASIO host talks to.
use crate::abi::*;
use crate::config;
use crate::device::{self, Device};
use crate::engine::{Client, Shared, Transport};
use crate::ks::Format;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{JoinHandle, ThreadId};
use std::time::Instant;
use windows::core::{GUID, HRESULT};
use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, S_OK};

pub const CLSID: GUID = GUID::from_u128(0x5b0f7a52_3c1e_4d0b_9e6f_2a7c41d8e913);
pub const NAME: &str = "Fast Audio Driver";
const IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
pub static OBJECTS: AtomicU32 = AtomicU32::new(0);
const MIN: i32 = 32;
const MAX: i32 = 2048;
const STEP: i32 = 16;

/// State read by the host from inside its callback, so it must never lock.
#[derive(Default)]
struct Live { seq: AtomicU32, pos: AtomicU64, time: AtomicU64, time_info: AtomicBool }
impl Live {
    fn set(&self, pos: u64, time: u64) {
        self.seq.fetch_add(1, AcqRel); self.pos.store(pos, Release); self.time.store(time, Release); self.seq.fetch_add(1, Release);
    }
    fn get(&self) -> (u64, u64) {
        loop {
            let a = self.seq.load(Acquire);
            let v = (self.pos.load(Acquire), self.time.load(Acquire));
            if a & 1 == 0 && self.seq.load(Acquire) == a { return v }
            std::hint::spin_loop();
        }
    }
}

struct Buffers { mem: Vec<i32>, inputs: Vec<(usize, usize)>, outputs: Vec<(usize, usize)>, frames: usize, cb: Callbacks }
struct Running { shared: Arc<Shared>, join: JoinHandle<()>, thread: ThreadId }
#[derive(Default)]
struct Inner {
    out: Option<Device>, inp: Option<Device>, rate: u32, error: String,
    buffers: Option<Arc<Buffers>>, ready: Option<Transport>, latency: Option<(i32, i32)>, running: Option<Running>,
}

#[repr(C)]
pub struct Driver { vt: *const VTable, refs: AtomicU32, live: Arc<Live>, inner: Mutex<Inner> }

fn copy_name(dst: *mut u8, max: usize, s: &str) {
    let n = (0..=s.len().min(max - 1)).rev().find(|&n| s.is_char_boundary(n)).unwrap_or(0);
    unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), dst, n); *dst.add(n) = 0; }
}

struct HostClient { b: Arc<Buffers>, live: Arc<Live>, rate: f64, half: usize, pos: u64, epoch: Instant, epoch_ns: u64 }
// The buffers outlive the engine thread: they are freed only after it has been joined.
unsafe impl Send for HostClient {}
unsafe impl Send for Buffers {}
unsafe impl Sync for Buffers {}
impl HostClient {
    fn chan(&self, slot: usize) -> *mut i32 { unsafe { (self.b.mem.as_ptr() as *mut i32).add((slot * 2 + self.half) * self.b.frames) } }
}
impl Client for HostClient {
    fn process(&mut self, now: Instant) {
        let t = self.epoch_ns + now.saturating_duration_since(self.epoch).as_nanos() as u64;
        self.live.set(self.pos, t);
        let i = self.half as i32;
        unsafe {
            match (self.live.time_info.load(Relaxed), self.b.cb.buffer_switch_time_info, self.b.cb.buffer_switch) {
                (true, Some(f), _) => {
                    let mut ti: Time = std::mem::zeroed();
                    ti.info.speed = 1.0; ti.info.system_time = A64::new(t); ti.info.sample_pos = A64::new(self.pos);
                    ti.info.rate = self.rate; ti.info.flags = 1 | 2 | 4;
                    f(&mut ti, i, 0);
                }
                (_, _, Some(f)) => f(i, 0),
                _ => {}
            }
        }
        self.pos += self.b.frames as u64;
        self.half ^= 1;
    }
    unsafe fn pull(&mut self, src: *const u8, f: &Format, at: usize, n: usize) {
        for &(slot, ch) in &self.b.inputs { crate::convert::deinterleave(src, f, ch, self.chan(slot).add(at), n) }
    }
    unsafe fn push(&mut self, dst: *mut u8, f: &Format, at: usize, n: usize) {
        // `process` already advanced `half`; the block the host just filled is the other one.
        self.half ^= 1;
        for &(slot, ch) in &self.b.outputs { crate::convert::interleave(self.chan(slot).add(at), dst, f, ch, n) }
        self.half ^= 1;
    }
}

impl Driver {
    pub fn create() -> *mut c_void {
        OBJECTS.fetch_add(1, AcqRel);
        Box::into_raw(Box::new(Driver { vt: &VT, refs: AtomicU32::new(1), live: Default::default(), inner: Mutex::new(Inner { rate: 48000, ..Default::default() }) })) as _
    }
    fn lock(&self) -> MutexGuard<'_, Inner> { self.inner.lock().unwrap_or_else(|e| e.into_inner()) }

    fn find(&self, g: &mut Inner, rate: u32) -> bool {
        let (o, i) = device::defaults(rate);
        g.error = match (&o, &i) { (Err(a), Err(b)) => format!("{a}. {b}."), (Err(a), _) => a.clone(), (_, Err(b)) => b.clone(), _ => String::new() };
        if o.is_err() && i.is_err() { return false }
        g.out = o.ok(); g.inp = i.ok(); g.rate = rate;
        true
    }
    fn open(g: &Inner, b: &Buffers) -> Result<Transport, String> {
        let o = if b.outputs.is_empty() { None } else { g.out.as_ref().map(|d| &d.route) };
        // With outputs only, the render stream is the clock, so leave the input device alone.
        let i = if b.inputs.is_empty() { None } else { g.inp.as_ref().map(|d| &d.route) };
        Transport::open(o, i, b.frames, config::load().fast).map_err(|e| e.to_string())
    }
    fn stop(&self) {
        let r = self.lock().running.take();
        if let Some(r) = r {
            r.shared.stop.store(true, Release);
            // A host may stop from inside its own callback; that thread cannot join itself.
            if std::thread::current().id() != r.thread { let _ = r.join.join(); }
        }
    }
}

unsafe fn me<'a>(t: *mut c_void) -> &'a Driver { &*(t as *const Driver) }
fn guard<T>(fail: T, f: impl FnOnce() -> T) -> T { catch_unwind(AssertUnwindSafe(f)).unwrap_or(fail) }

macro_rules! methods { ($($(#[$m:meta])* fn $n:ident($t:ident $(, $a:ident: $ty:ty)*) -> $r:ty = $fail:expr; $b:block)*) => { $(
    #[cfg(target_arch = "x86")] $(#[$m])* unsafe extern "thiscall" fn $n($t: *mut c_void $(, $a: $ty)*) -> $r { guard($fail, || $b) }
    #[cfg(not(target_arch = "x86"))] $(#[$m])* unsafe extern "system" fn $n($t: *mut c_void $(, $a: $ty)*) -> $r { guard($fail, || $b) }
)* } }

unsafe extern "system" fn qi(t: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() || iid.is_null() { return E_POINTER }
    if *iid == IUNKNOWN || *iid == CLSID { add_ref(t); *out = t; S_OK } else { *out = std::ptr::null_mut(); E_NOINTERFACE }
}
unsafe extern "system" fn add_ref(t: *mut c_void) -> u32 { me(t).refs.fetch_add(1, AcqRel) + 1 }
unsafe extern "system" fn release(t: *mut c_void) -> u32 {
    let n = me(t).refs.fetch_sub(1, AcqRel) - 1;
    if n == 0 { guard((), || { me(t).stop(); drop(Box::from_raw(t as *mut Driver)); }); OBJECTS.fetch_sub(1, AcqRel); }
    n
}

methods! {
    fn init(t, _sys: *mut c_void) -> i32 = 0; { let d = me(t); let mut g = d.lock(); let r = g.rate; d.find(&mut g, r) as i32 }
    fn get_driver_name(_t, n: *mut u8) -> () = (); { copy_name(n, 32, NAME) }
    fn get_driver_version(_t) -> i32 = 1; { 1 }
    fn get_error_message(t, s: *mut u8) -> () = (); { copy_name(s, 124, &me(t).lock().error) }
    fn start(t) -> Err = ASE_HW_MALFUNCTION; {
        let d = me(t); let mut g = d.lock();
        if g.running.is_some() { return ASE_OK }
        let Some(b) = g.buffers.clone() else { return ASE_INVALID_MODE };
        let tr = match g.ready.take() { Some(t) => t, None => match Driver::open(&g, &b) { Ok(t) => t, Err(e) => { g.error = e; return ASE_HW_MALFUNCTION } } };
        let shared = Arc::new(Shared::default());
        d.live.set(0, 0);
        let c = HostClient { b, live: d.live.clone(), rate: g.rate as f64, half: 0, pos: 0, epoch: Instant::now(), epoch_ns: windows::Win32::Media::timeGetTime() as u64 * 1_000_000 };
        match tr.start(c, shared.clone()) {
            Ok(join) => { let thread = join.thread().id(); g.running = Some(Running { shared, join, thread }); ASE_OK }
            Err(e) => { g.error = e.to_string(); ASE_HW_MALFUNCTION }
        }
    }
    fn stop(t) -> Err = ASE_HW_MALFUNCTION; { me(t).stop(); ASE_OK }
    fn get_channels(t, i: *mut i32, o: *mut i32) -> Err = ASE_HW_MALFUNCTION; {
        let g = me(t).lock();
        if g.out.is_none() && g.inp.is_none() { return ASE_NOT_PRESENT }
        *i = g.inp.as_ref().map_or(0, |d| d.route.format.channels as i32);
        *o = g.out.as_ref().map_or(0, |d| d.route.format.channels as i32);
        ASE_OK
    }
    fn get_latencies(t, i: *mut i32, o: *mut i32) -> Err = ASE_HW_MALFUNCTION; {
        let g = me(t).lock();
        (*i, *o) = g.latency.unwrap_or((preferred() + 48, 2 * preferred() + 96));
        ASE_OK
    }
    fn get_buffer_size(_t, mn: *mut i32, mx: *mut i32, pf: *mut i32, gr: *mut i32) -> Err = ASE_HW_MALFUNCTION; {
        *mn = MIN; *mx = MAX; *pf = preferred(); *gr = STEP; ASE_OK
    }
    fn can_sample_rate(t, r: f64) -> Err = ASE_HW_MALFUNCTION; {
        let g = me(t).lock();
        let ok = |d: &Option<Device>| d.as_ref().is_none_or(|d| d.ranges.iter().any(|x| r >= x.min_rate as f64 && r <= x.max_rate as f64));
        if r > 0.0 && ok(&g.out) && ok(&g.inp) { ASE_OK } else { ASE_NO_CLOCK }
    }
    fn get_sample_rate(t, r: *mut f64) -> Err = ASE_HW_MALFUNCTION; { *r = me(t).lock().rate as f64; ASE_OK }
    fn set_sample_rate(t, r: f64) -> Err = ASE_HW_MALFUNCTION; {
        if can_sample_rate(t, r) != ASE_OK { return ASE_NO_CLOCK }
        let d = me(t); let mut g = d.lock();
        if g.rate as f64 == r { return ASE_OK }
        if g.buffers.is_some() { return ASE_INVALID_MODE }
        let old = g.rate;
        if d.find(&mut g, r as u32) { ASE_OK } else { d.find(&mut g, old); ASE_NO_CLOCK }
    }
    fn get_clock_sources(_t, c: *mut ClockSource, n: *mut i32) -> Err = ASE_HW_MALFUNCTION; {
        if *n < 1 { return ASE_INVALID_PARAMETER }
        let mut s = ClockSource { index: 0, channel: -1, group: -1, current: 1, name: [0; 32] };
        copy_name(s.name.as_mut_ptr(), 32, "Internal"); *c = s; *n = 1; ASE_OK
    }
    fn set_clock_source(_t, r: i32) -> Err = ASE_HW_MALFUNCTION; { if r == 0 { ASE_OK } else { ASE_INVALID_PARAMETER } }
    fn get_sample_position(t, p: *mut A64, ts: *mut A64) -> Err = ASE_HW_MALFUNCTION; {
        let (a, b) = me(t).live.get(); *p = A64::new(a); *ts = A64::new(b); ASE_OK
    }
    fn get_channel_info(t, i: *mut ChannelInfo) -> Err = ASE_HW_MALFUNCTION; {
        let g = me(t).lock(); let i = &mut *i;
        let Some(d) = (if i.is_input != 0 { &g.inp } else { &g.out }) else { return ASE_INVALID_PARAMETER };
        if i.channel < 0 || i.channel >= d.route.format.channels as i32 { return ASE_INVALID_PARAMETER }
        i.is_active = g.buffers.as_ref().is_some_and(|b| (if i.is_input != 0 { &b.inputs } else { &b.outputs }).iter().any(|c| c.1 == i.channel as usize)) as i32;
        i.group = 0; i.ty = INT32_LSB;
        let short: String = d.name.chars().take(26).collect();
        copy_name(i.name.as_mut_ptr(), 32, &format!("{short} {}", i.channel + 1));
        ASE_OK
    }
    fn create_buffers(t, bi: *mut BufferInfo, n: i32, size: i32, cb: *const Callbacks) -> Err = ASE_HW_MALFUNCTION; {
        dispose_buffers(t);
        let d = me(t); let mut g = d.lock();
        if bi.is_null() || cb.is_null() || n <= 0 { return ASE_INVALID_PARAMETER }
        if !(MIN..=MAX).contains(&size) || size % STEP != 0 { return ASE_INVALID_MODE }
        let (mut inputs, mut outputs) = (vec![], vec![]);
        for k in 0..n as usize {
            let b = bi.add(k).read_unaligned();
            let (list, dev) = if b.is_input != 0 { (&mut inputs, &g.inp) } else { (&mut outputs, &g.out) };
            if b.channel < 0 || b.channel >= dev.as_ref().map_or(0, |d| d.route.format.channels as i32) { return ASE_INVALID_PARAMETER }
            list.push((k, b.channel as usize));
        }
        let cb = cb.read_unaligned();
        let f = size as usize;
        let b = Arc::new(Buffers { mem: vec![0; f * 2 * n as usize], inputs, outputs, frames: f, cb });
        match Driver::open(&g, &b) {
            Ok(tr) => { g.latency = Some((tr.input_latency(), tr.output_latency())); g.ready = Some(tr); }
            Err(e) => { g.error = e; return ASE_HW_MALFUNCTION }
        }
        for k in 0..n as usize {
            let mut x = bi.add(k).read_unaligned();
            let p = (b.mem.as_ptr() as *mut i32).add(k * 2 * f);
            x.buffers = [p as _, p.add(f) as _];
            bi.add(k).write_unaligned(x);
        }
        g.buffers = Some(b);
        drop(g); // never call the host while holding the lock
        let ti = cb.asio_message.is_some_and(|m| m(SEL_SUPPORTS_TIME_INFO, 0, std::ptr::null_mut(), std::ptr::null_mut()) == 1);
        d.live.time_info.store(ti, Release);
        ASE_OK
    }
    fn dispose_buffers(t) -> Err = ASE_HW_MALFUNCTION; {
        let d = me(t); d.stop();
        let mut g = d.lock(); g.ready = None; g.buffers = None; g.latency = None; ASE_OK
    }
    fn control_panel(_t) -> Err = ASE_NOT_PRESENT; { ASE_NOT_PRESENT }
    fn future(_t, s: i32, _o: *mut c_void) -> Err = ASE_INVALID_PARAMETER; { if s == FUT_CAN_TIME_INFO { ASE_SUCCESS } else { ASE_INVALID_PARAMETER } }
    // Output is taken as soon as the callback returns, so there is nothing for this to speed up.
    fn output_ready(_t) -> Err = ASE_NOT_PRESENT; { ASE_NOT_PRESENT }
}
fn preferred() -> i32 { config::load().buffer }

static VT: VTable = VTable { qi, add_ref, release, init, get_driver_name, get_driver_version, get_error_message, start, stop, get_channels, get_latencies,
    get_buffer_size, can_sample_rate, get_sample_rate, set_sample_rate, get_clock_sources, set_clock_source, get_sample_position, get_channel_info,
    create_buffers, dispose_buffers, control_panel, future, output_ready };
