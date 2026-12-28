//! Test-only: listens to the sound card's own output.
use std::time::{Duration, Instant};

/// Watches the sound card's own output through the DSP loopback pin, independently of the driver.
/// It stays open for the whole run, so its unknown start-up delay is the same for every driver.
#[derive(Default)]
pub struct Obs { pub x: Vec<f32>, pub t: Vec<(Instant, i64)> }
pub static OBS: std::sync::Mutex<Option<Obs>> = std::sync::Mutex::new(None);
pub fn observe(ready: std::sync::mpsc::Sender<bool>) {
    use fastaudio::ks::*;
    let open = || -> Option<(Filter, Pin)> {
        let f = Filter::open(&filters().into_iter().find(|f| f.realtime && f.path_str().ends_with(if std::env::var_os("STEREO_MIX").is_none() { "rearlineoutwavesst" } else { "rtstereomixwave" }))?.path).ok()?;
        let mut p = Pin::create(&f, if std::env::var_os("STEREO_MIX").is_none() { 3 } else { 0 }, false, Format { rate: 48000, channels: 2, container: 32, valid: 24, float: false }).ok()?;
        p.allocate(4800 * 8, 2).ok()?;
        for s in [STATE_ACQUIRE, STATE_PAUSE, STATE_RUN] { p.set_state(s).ok()?; }
        Some((f, p))
    };
    let Some((_f, p)) = open() else { let _ = ready.send(false); return };
    *OBS.lock().unwrap() = Some(Obs::default());
    let _ = ready.send(true);
    let (ring, mut last, mut abs) = (p.buf_bytes / 8, 0usize, 0i64);
    loop {
        std::thread::sleep(Duration::from_millis(2));
        let Ok(q) = p.position() else { return };
        let now = Instant::now();
        let mut g = OBS.lock().unwrap(); let o = g.as_mut().unwrap();
        while last != q { o.x.push(unsafe { *(p.buf as *const i32).add(last * 2) } as f32 / 2147483648.0); last = (last + 1) % ring; abs += 1; }
        o.t.push((now, abs));
    }
}
/// Observer sample index at time `t`, averaged over nearby polls.
pub fn obs_index(o: &Obs, t: Instant) -> f64 {
    let sec = |a: Instant, b: Instant| if a > b { (a - b).as_secs_f64() } else { -(b - a).as_secs_f64() };
    let v: Vec<f64> = o.t.iter().filter(|p| sec(p.0, t).abs() < 0.3).map(|p| p.1 as f64 + sec(t, p.0) * 48000.0).collect();
    v.iter().sum::<f64>() / v.len().max(1) as f64
}

/// Repeatable white noise, addressable by sample index.
pub fn noise(n: i64) -> f32 {
    let mut x = (n as u64).wrapping_mul(0x9E3779B97F4A7C15);
    x ^= x >> 31; x = x.wrapping_mul(0xBF58476D1CE4E5B9); x ^= x >> 29;
    (x as i32) as f32 / 2147483648.0
}

/// Best alignment: returns (k, peak ratio) with x[i] = signal(k + i), k in lo..hi.
#[allow(dead_code)]
pub fn align(x: &[f32], lo: i64, hi: i64, signal: impl Fn(i64) -> f32) -> (i64, f32) {
    let s: Vec<f32> = (lo..hi + x.len() as i64).map(signal).collect();
    let (mut best, mut sq) = ((0f32, 0i64), 0f64);
    for k in 0..(hi - lo) as usize {
        let mut acc = [0f32; 8]; // written so the compiler vectorises it
        for (a, b) in x.chunks_exact(8).zip(s[k..].chunks_exact(8)) { for j in 0..8 { acc[j] += a[j] * b[j]; } }
        let c = acc.iter().sum::<f32>().abs(); sq += (c as f64).powi(2);
        if c > best.0 { best = (c, lo + k as i64) }
    }
    (best.1, best.0 / ((sq / (hi - lo) as f64).sqrt() as f32).max(1e-20))
}
