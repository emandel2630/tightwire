//! Loads any ASIO driver DLL without registration and measures its true round trip.
//! bench <level_db> <seconds> <repeats> "<dll>|<clsid>|<buffer or 0>"...
//! All drivers run in one process, interleaved, against one continuously open output observer.
//! Plays quiet noise on every output and correlates it with every input.
mod observe;
use fastaudio::abi::*;
use observe::*;
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};
use windows::core::{s, GUID, HRESULT, HSTRING, IUnknown, Interface};
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct St { bufs: Vec<BufferInfo>, types: Vec<i32>, n: usize, amp: f32, rec: Vec<Vec<f32>>, t: Vec<Instant>, or: bool, drv: *mut c_void, spin_us: u64 }
struct G(UnsafeCell<Option<St>>);
unsafe impl Sync for G {}
static ST: G = G(UnsafeCell::new(None));
static ON: AtomicBool = AtomicBool::new(false);
static CNT: AtomicUsize = AtomicUsize::new(0);
static RESETS: AtomicUsize = AtomicUsize::new(0);

unsafe fn vt(d: *mut c_void) -> &'static VTable { &**(d as *mut *const VTable) }
unsafe extern "C" fn bs(i: i32, _: i32) {
    let now = Instant::now();
    if !ON.load(Acquire) { return }
    let s = (*ST.0.get()).as_mut().unwrap();
    let k = CNT.fetch_add(1, AcqRel);
    if s.t.len() < s.t.capacity() { s.t.push(now) }
    let base = (k * s.n) as i64;
    let mut inp = 0;
    for (b, &ty) in s.bufs.iter().zip(&s.types) {
        let p = b.buffers[i as usize];
        if b.is_input != 0 {
            let r = &mut s.rec[inp]; inp += 1;
            if r.len() + s.n > r.capacity() { continue }
            for j in 0..s.n { r.push(match ty {
                INT32_LSB => *(p as *const i32).add(j) as f32 / 2147483648.0,
                INT16_LSB => *(p as *const i16).add(j) as f32 / 32768.0,
                INT24_LSB => { let q = (p as *const u8).add(j * 3); i32::from_le_bytes([0, *q, *q.add(1), *q.add(2)]) as f32 / 2147483648.0 }
                FLOAT32_LSB => *(p as *const f32).add(j), _ => 0.0 }) }
        } else { for j in 0..s.n {
            let v = noise(base + j as i64) * s.amp;
            match ty {
                INT32_LSB => *(p as *mut i32).add(j) = (v * 2147483392.0) as i32,
                INT16_LSB => *(p as *mut i16).add(j) = (v * 32767.0) as i16,
                INT24_LSB => { let b = ((v * 2147483392.0) as i32).to_le_bytes(); let q = (p as *mut u8).add(j * 3); *q = b[1]; *q.add(1) = b[2]; *q.add(2) = b[3]; }
                FLOAT32_LSB => *(p as *mut f32).add(j) = v, _ => {} }
        } }
    }
    if s.spin_us > 0 { while now.elapsed() < Duration::from_micros(s.spin_us) { std::hint::spin_loop() } }
    if s.or { (vt(s.drv).output_ready)(s.drv); }
}
unsafe extern "C" fn bsti(t: *mut Time, i: i32, d: i32) -> *mut Time { bs(i, d); t }
unsafe extern "C" fn rate(_: f64) {}
unsafe extern "C" fn msg(sel: i32, v: i32, _: *mut c_void, _: *mut f64) -> i32 {
    match sel { SEL_SUPPORTED => (v == SEL_RESET_REQUEST || v == SEL_ENGINE_VERSION || v == SEL_SUPPORTS_TIME_INFO) as i32,
        SEL_ENGINE_VERSION => 2, SEL_RESET_REQUEST => { RESETS.fetch_add(1, Relaxed); 1 } SEL_SUPPORTS_TIME_INFO => 1, _ => 0 }
}
static CB: Callbacks = Callbacks { buffer_switch: Some(bs), sample_rate_did_change: Some(rate), asio_message: Some(msg), buffer_switch_time_info: Some(bsti) };

unsafe fn load(dll: &str, id: &GUID) -> *mut c_void {
    let h = LoadLibraryExW(&HSTRING::from(dll), None, LOAD_WITH_ALTERED_SEARCH_PATH).expect("LoadLibrary");
    let f: unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT = std::mem::transmute(GetProcAddress(h, s!("DllGetClassObject")).expect("DllGetClassObject"));
    let mut p = std::ptr::null_mut();
    f(id, &IClassFactory::IID, &mut p).ok().expect("class object");
    let cf = IClassFactory::from_raw(p);
    let mut d = std::ptr::null_mut();
    let hr = (Interface::vtable(&cf).CreateInstance)(cf.as_raw(), std::ptr::null_mut(), id, &mut d);
    hr.ok().expect("CreateInstance");
    let _: Option<IUnknown> = None;
    d
}
fn pump(ms: u64) { unsafe {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end { let mut m = MSG::default(); while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { let _ = TranslateMessage(&m); DispatchMessageW(&m); } std::thread::sleep(Duration::from_millis(5)); }
} }
/// Returns (lag, peak-to-background ratio) where x[i] = noise(base + i - lag), searching 0..9600 frames.
fn find(x: &[f32], from: usize, base: i64) -> (i64, f32) {
    let n = (x.len() - from).min(24000);
    let r: Vec<f32> = (0..n + 9600).map(|i| noise(base - 9600 + i as i64)).collect();
    let x = &x[from..from + n];
    let mut c: Vec<f32> = Vec::with_capacity(9600);
    for lag in 0..9600 { let y = &r[9600 - lag..9600 - lag + n]; c.push(x.iter().zip(y).map(|(a, b)| a * b).sum::<f32>().abs()); }
    let (l, m) = c.iter().enumerate().fold((0, 0f32), |a, (i, &v)| if v > a.1 { (i, v) } else { a });
    // First arrival: earliest peak at least half the strongest (room reflections come later).
    let first = c.iter().position(|&v| v > m * 0.5).unwrap_or(l);
    let bg = (c.iter().map(|v| v * v).sum::<f32>() / 9600.0).sqrt();
    (first as i64, m / bg.max(1e-20))
}
fn main() { unsafe {
    let a: Vec<String> = std::env::args().collect();
    let (db, secs, reps) = (a[1].parse::<f32>().unwrap(), a[2].parse::<f64>().unwrap(), a[3].parse::<usize>().unwrap());
    let specs: Vec<(String, GUID, i32)> = a[4..].iter().map(|s| { let p: Vec<&str> = s.split('|').collect(); (p[0].to_string(), GUID::try_from(p[1]).expect("clsid"), p[2].parse().unwrap()) }).collect();
    let mut sum: Vec<(String, i32, i32, (), usize, usize, Vec<f64>)> = vec![Default::default(); specs.len()];
    let spin_pct: u64 = std::env::var("SPIN").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || observe(tx));
    if !rx.recv().unwrap_or(false) { println!("(output observer unavailable)") }
    for rep in 0..reps { for (si, (dll, id, want)) in specs.iter().enumerate() {
        let want = *want;
        let d = load(dll, id); let v = vt(d);
        if (v.init)(d, GetDesktopWindow().0) <= 0 { let mut e = [0u8; 256]; (v.get_error_message)(d, e.as_mut_ptr()); println!("init failed: {}", String::from_utf8_lossy(&e).trim_end_matches('\0')); (v.release)(d); continue }
        let mut nm = [0u8; 64]; (v.get_driver_name)(d, nm.as_mut_ptr());
        let (mut ni, mut no, mut mn, mut mx, mut pf, mut gr, mut sr) = (0, 0, 0, 0, 0, 0, 0f64);
        (v.get_channels)(d, &mut ni, &mut no); (v.get_buffer_size)(d, &mut mn, &mut mx, &mut pf, &mut gr); 
        (v.set_sample_rate)(d, 48000.0); (v.get_sample_rate)(d, &mut sr);
        let or = (v.output_ready)(d) == ASE_OK;
        let n = if want > 0 { want } else { pf };
        if rep == 0 { println!("{} v{} | in {ni} out {no} | buffer {mn}..{mx} pref {pf} gran {gr} | {sr} Hz | outputReady {or}", String::from_utf8_lossy(&nm).trim_end_matches('\0'), (v.get_driver_version)(d)); }
        let mut bi: Vec<BufferInfo> = (0..ni).map(|c| (1, c)).chain((0..no).map(|c| (0, c))).map(|(i, c)| BufferInfo { is_input: i, channel: c, buffers: [std::ptr::null_mut(); 2] }).collect();
        let r = (v.create_buffers)(d, bi.as_mut_ptr(), bi.len() as i32, n, &CB);
        if r != 0 { let mut e = [0u8; 256]; (v.get_error_message)(d, e.as_mut_ptr()); println!("createBuffers({n}) = {r}: {}", String::from_utf8_lossy(&e).trim_end_matches('\0')); (v.release)(d); continue }
        let mut names = vec![]; let mut types = vec![];
        for b in &bi { let mut c: ChannelInfo = std::mem::zeroed(); c.channel = b.channel; c.is_input = b.is_input; (v.get_channel_info)(d, &mut c); types.push(c.ty); names.push(String::from_utf8_lossy(&c.name).split('\0').next().unwrap().to_string()); }
        let (mut li, mut lo) = (0, 0); (v.get_latencies)(d, &mut li, &mut lo);
        let cap = (secs * sr) as usize + 4096;
        CNT.store(0, SeqCst);
        *ST.0.get() = Some(St { bufs: bi.clone(), types, n: n as usize, amp: 10f32.powf(db / 20.0), rec: (0..ni).map(|_| Vec::with_capacity(cap)).collect(), t: Vec::with_capacity(400_000), or, drv: d, spin_us: spin_pct * n as u64 * 10_000 / sr as u64 });
        ON.store(true, SeqCst);
        let r = (v.start)(d);
        if r != 0 { let mut e = [0u8; 256]; (v.get_error_message)(d, e.as_mut_ptr()); println!("start = {r}: {}", String::from_utf8_lossy(&e).trim_end_matches('\0')); }
        pump((secs * 1000.0) as u64);
        ON.store(false, SeqCst);
        (v.stop)(d); (v.dispose_buffers)(d); (v.release)(d);
        let s = (*ST.0.get()).take().unwrap();
        let per = n as f64 / sr * 1e3;
        let mut iv: Vec<f64> = s.t.windows(2).skip(20).map(|w| (w[1] - w[0]).as_secs_f64() * 1e3).collect(); iv.sort_by(f64::total_cmp);
        let q = |p: f64| if iv.is_empty() { 0.0 } else { iv[((iv.len() - 1) as f64 * p) as usize] };
        let q99 = q(0.99); let e = &mut sum[si];
        e.0 = String::from_utf8_lossy(&nm).split('\0').next().unwrap().to_string(); e.1 = n; e.2 = li + lo; e.6.push(q99);
        print!("  B={n} reported in+out {li}+{lo}={} | {} callbacks ({:.0}% of expected), interval p50 {:.2} p99 {:.2} max {:.2} ms (nominal {per:.2})", li + lo, s.t.len(), s.t.len() as f64 * per / secs / 10.0, q(0.5), q(0.99), q(1.0));
        for (c, x) in s.rec.iter().enumerate() {
            if std::env::var_os("MIC").is_none() { continue }
            if x.len() < 30000 { print!(" | in{c}: short"); continue }
            let (lag, pk) = find(x, 9600, 9600);
            let rms = 20.0 * ((x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt() + 1e-9).log10();
            if pk > 8.0 { print!("\n    in{c} {:<28} RTL {lag} frames = {:.2} ms (peak x{pk:.0}, {rms:.0} dB)", names[c], lag as f64 / sr * 1e3); }
            else if rep == 0 { print!("\n    in{c} {:<28} no signal found (x{pk:.1}, {rms:.0} dB)", names[c]); }
        }
        if let Some(o) = OBS.lock().unwrap().as_ref() {
            // Skip the first 0.5 s, while the sound card's DSP settles after the stream starts.
            let k = (24000 / n) as usize;
            if s.t.len() > k + 2 {
                let (at, base) = (obs_index(o, s.t[k]).round() as usize, (k as i32 * n) as i64);
                if at + 19200 < o.x.len() {
                    let x = &o.x[at + 3000..at + 19000];
                    let (d, pk) = align(x, base - 6000, base + 6000, noise);
                    let (xy, yy) = x.iter().enumerate().fold((0f64, 0f64), |a, (i, v)| { let y = noise(d + i as i64) as f64; (a.0 + *v as f64 * y, a.1 + y * y) });
                    let len = x.len() / 256;
                    let whole = { let xx: f64 = x.iter().map(|v| (*v as f64).powi(2)).sum(); (xy.abs() / (xx * yy).sqrt()) as f32 };
                    let bad = (0..len).filter(|w| { let (mut xy, mut xx, mut yy) = (0f32, 1e-20f32, 1e-20f32);
                        for i in w * 256..w * 256 + 256 { let (a, b) = (x[i], noise(d + i as i64)); xy += a * b; xx += a * a; yy += b * b; }
                        (xy / (xx * yy).sqrt()).abs() < whole * 0.7 }).count();
                    let e = &mut sum[si]; e.4 += bad; e.5 += len;
                    print!("\n    output integrity: damaged windows {bad}/{len} (peak x{pk:.0} corr {whole:.2})");
                }
            }
        }
        println!("{}", if RESETS.load(Relaxed) > 0 { " | RESET REQUESTED" } else { "" });
    } }
    println!("\n{:<20} {:>5} {:>18} {:>12} {:>12}", "driver", "block", "self-reported RTL", "damaged", "p99 gap ms");
    for (n, b, r, _, bad, tot, g) in sum { println!("{n:<20} {b:>5} {:>15.2} ms {bad:>6}/{tot:<5} {:>10.2}", r as f64 / 48.0, g.iter().cloned().fold(0.0, f64::max)); }
} }
