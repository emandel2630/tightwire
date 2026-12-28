//! Finds how far ahead of its reported position the hardware really reads.
//! Ring frame p always holds noise(p). Each step writes it only `lead` frames early; once that
//! is too late, the hardware plays the previous lap, noise(p - ring), which the observer sees.
mod observe;
use tightwire::ks::*;
use observe::*;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::*;

fn main() {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || observe(tx));
    assert!(rx.recv().unwrap());
    std::thread::sleep(Duration::from_millis(350));
    unsafe { let mut i = 0; let h = AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut i).unwrap(); let _ = AvSetMmThreadPriority(h, AVRT_PRIORITY_CRITICAL); }
    let fi = filters().into_iter().find(|f| f.realtime && f.path_str().ends_with("rearlineoutwavesst")).unwrap();
    let rings: Vec<i64> = std::env::args().skip(1).map(|a| a.parse().unwrap()).collect();
    for ring in rings {
        let f = Filter::open(&fi.path).unwrap();
        let mut p = Pin::create(&f, 0, true, Format { rate: 48000, channels: 2, container: 32, valid: 24, float: false }).unwrap();
        p.allocate(ring as usize * 8, 2).unwrap();
        unsafe { std::ptr::write_bytes(p.buf, 0, p.buf_bytes) }
        for s in [STATE_ACQUIRE, STATE_PAUSE, STATE_RUN] { p.set_state(s).unwrap(); }
        let (mut hw, mut last, mut wr) = (0i64, 0i64, 0i64);
        let fifo = p.hw_latency().fifo_bytes / 8;
        let mut segs = vec![];
        let step = (ring / 12).max(8);
        for k in 0..12 {
            let lead = ring - 4 - k * step;
            if lead < 0 { break }
            let t0 = Instant::now(); let mut mid = None;
            while t0.elapsed() < Duration::from_millis(110) {
                let q = p.position().unwrap() as i64; hw += (q - last).rem_euclid(ring); last = q;
                if mid.is_none() && t0.elapsed() > Duration::from_millis(60) { mid = Some((Instant::now(), hw)); }
                unsafe { while wr < hw + lead {
                    let v = (noise(wr) * 0.01 * 2147483392.0) as i32; let d = (p.buf as *mut i32).add((wr % ring) as usize * 2);
                    *d = v; *d.add(1) = v; wr += 1;
                } std::arch::x86_64::_mm_sfence(); }
            }
            segs.push((lead, mid.unwrap()));
        }
        std::thread::sleep(Duration::from_millis(350));
        drop(p);
        let g = OBS.lock().unwrap(); let o = g.as_ref().unwrap();
        println!("ring {ring} driver fifo hint {fifo}");
        let mut line = String::new();
        for (lead, (t, h)) in segs {
            let at = obs_index(o, t).round() as usize;
            // Observed sample index minus hardware position at the same moment.
            let (mut b1, mut b2) = ((0f32, 0i64), 0f32);
            for lag in -1500i64..1500 {
                let (mut xy, mut xx, mut yy) = (0f32, 1e-20f32, 1e-20f32);
                for i in 0..1200usize { let (x, y) = (o.x[at + i], noise(h + i as i64 - lag)); xy += x * y; xx += x * x; yy += y * y; }
                let c = (xy / (xx * yy).sqrt()).abs();
                if c > b1.0 { b2 = b1.0; b1 = (c, lag); } else if c > b2 { b2 = c }
            }
            line += &format!("   lead {lead:>4}: plays (position {:+}) corr {:.2} runner-up {:.2}\n", -b1.1, b1.0, b2);
        }
        print!("{line}");
    }
}
