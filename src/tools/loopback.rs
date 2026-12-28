//! Digital round-trip experiment: render noise, capture it back, report latency and glitches.
//! loopback <render-substr> <render-pin> <capture-substr> <capture-pin> <level_db> cfg...
//! cfg = block:ring:lead:wake   (frames; wake = ev | tm)
use fastaudio::ks::*;
use std::time::Instant;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::*;

fn noise(n: i64) -> f32 {
    let mut x = (n as u64).wrapping_mul(0x9E3779B97F4A7C15);
    x ^= x >> 31; x = x.wrapping_mul(0xBF58476D1CE4E5B9); x ^= x >> 29;
    (x as i32) as f32 / 2147483648.0
}
struct Track { ring: i64, last: i64, abs: i64 }
impl Track {
    fn update(&mut self, p: i64) -> i64 { self.abs += (p - self.last).rem_euclid(self.ring); self.last = p; self.abs }
}
fn find(s: &str) -> Filter {
    let f = filters().into_iter().find(|f| f.realtime && f.path_str().ends_with(s)).expect("no such filter");
    Filter::open(&f.path).unwrap()
}
fn run(rf: &Filter, rp: u32, cf: &Filter, cp: u32, amp: f32, b: i64, ring: usize, lead: i64, wake: &str) -> Result<String, KsError> {
    let fmt = Format { rate: 48000, channels: 2, container: 32, valid: 24, float: false };
    let mut r = Pin::create(rf, rp, true, fmt)?;
    r.allocate(ring * 8, 2)?;
    let mut c = Pin::create(cf, cp, false, fmt)?;
    c.allocate(ring * 8, 2)?;
    let ev = new_event()?;
    let timer = unsafe { CreateWaitableTimerExW(None, windows::core::PCWSTR::null(), 2, 0x1F0003) }.unwrap();
    if wake == "ev" { r.register_event(ev.0)?; }
    let (rr, cr) = ((r.buf_bytes / 8) as i64, (c.buf_bytes / 8) as i64);
    unsafe { std::ptr::write_bytes(r.buf, 0, r.buf_bytes) };
    for p in [&r, &c] { p.set_state(STATE_ACQUIRE)?; p.set_state(STATE_PAUSE)?; }
    c.set_state(STATE_RUN)?; r.set_state(STATE_RUN)?;
    let mut ht = Track { ring: rr, last: 0, abs: 0 };
    let mut ct = Track { ring: cr, last: 0, abs: 0 };
    let secs = 0.75;
    let mut cap = Vec::with_capacity(80000);
    let (mut rd, mut wr, mut on, mut under, mut over, mut late) = (0i64, -1i64, 0i64, 0, 0, 0f64);
    let t0 = Instant::now();
    let mut last = t0;
    while t0.elapsed().as_secs_f64() < secs {
        unsafe {
            if wake == "ev" { WaitForSingleObject(ev.0, 20); }
            else { let due = -5000i64; let _ = SetWaitableTimer(timer, &due, 0, None, None, false); WaitForSingleObject(HANDLE(timer.0), 20); }
        }
        let now = Instant::now(); late = late.max((now - last).as_secs_f64() * 1e3); last = now;
        let hw = ht.update(r.position()? as i64);
        let ci = ct.update(c.position()? as i64);
        if ci == 0 || hw == 0 { continue }
        if wr < 0 { wr = hw + lead; rd = ci - b.min(ci); }
        if ci - rd > cr { over += 1; rd = ci - b; }
        while ci - rd >= b {
            if wr < hw { under += 1; wr = hw + lead; }
            unsafe {
                for i in 0..b { cap.push(*(c.buf as *const i32).add((((rd + i) % cr) * 2) as usize) as f32 / 2147483648.0); }
                for i in 0..b {
                    let v = (noise(on + i) * amp * 2147483392.0) as i32;
                    let p = (r.buf as *mut i32).add((((wr + i) % rr) * 2) as usize);
                    *p = v; *p.add(1) = v;
                }
                std::arch::x86_64::_mm_sfence();
            }
            rd += b; wr += b; on += b;
        }
    }
    drop(r); drop(c);
    // Lag by correlation over a 2048-sample window, then check every 256 samples at that lag.
    let corr = |start: usize, n: usize, lag: i64| -> f32 {
        let (mut xy, mut xx, mut yy) = (0f32, 1e-20f32, 1e-20f32);
        for i in start..start + n { let (x, y) = (cap[i], noise(i as i64 - lag)); xy += x * y; xx += x * x; yy += y * y; }
        xy / (xx * yy).sqrt()
    };
    if cap.len() < 26000 { return Ok(format!("only {} frames captured", cap.len())) }
    let mut best = (0f32, 0i64);
    for lag in 0..4000 { let k = corr(20000, 1024, lag).abs(); if k > best.0 { best = (k, lag) } }
    let rms = (cap[20000..].iter().map(|x| x * x).sum::<f32>() / (cap.len() - 20000) as f32).sqrt();
    let (mut bad, mut n) = (0, 0);
    let mut i = 12000; while i + 256 < cap.len().min(34000) { n += 1; if corr(i, 256, best.1).abs() < best.0 * 0.9 { bad += 1 } i += 256; }
    Ok(format!("b={b:<4} ring={rr:<5} lead={lead:<4} {wake}  RTL={:<5} ({:.2} ms) corr={:.3} rms={:.0} dB  bad windows {bad}/{n}  under={under} over={over} maxgap={late:.2}ms",
        best.1, best.1 as f64 / 48.0, best.0, 20.0 * (rms + 1e-9).log10()))
}
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    unsafe { let mut i = 0; if let Ok(h) = AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut i) { let _ = AvSetMmThreadPriority(h, AVRT_PRIORITY_CRITICAL); } }
    let (rf, cf) = (find(&a[0]), if a[0] == a[2] { None } else { Some(find(&a[2])) });
    let amp = 10f32.powf(a[4].parse::<f32>().unwrap() / 20.0);
    for cfg in &a[5..] {
        let p: Vec<&str> = cfg.split(':').collect();
        let n = |i: usize| p[i].parse::<i64>().unwrap();
        match run(&rf, a[1].parse().unwrap(), cf.as_ref().unwrap_or(&rf), a[3].parse().unwrap(), amp, n(0), n(1) as usize, n(2), p[3]) {
            Ok(s) => println!("{s}"), Err(e) => println!("{cfg}: {e}"),
        }
    }
}
